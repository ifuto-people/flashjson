use crate::ast::{EscapePolicy, SurrogatePolicy, UnicodeNorm};
use crate::error::{Error, ErrorKind};
use crate::norm::normalize;
use crate::num::{BigInt, Decimal};

#[derive(Clone, Debug)]
pub struct LexOpts {
    pub comments: bool,
    pub multiline: bool,
    pub raw: bool,
    pub num_sep: bool,
    pub hex: bool,
    pub single: bool,
    pub hyphen: bool,
    pub ban_bidi: bool,
    pub escape: EscapePolicy,
    pub surrogate: SurrogatePolicy,
    pub unicode_norm: UnicodeNorm,
    pub max_string_len: Option<usize>,
    pub rs_ws: bool,

    pub glue_unit: bool,

    pub hex_blob: bool,
}

impl Default for LexOpts {
    fn default() -> Self {
        Self {
            comments: false,
            multiline: true,
            raw: true,
            num_sep: true,
            hex: true,
            single: false,
            hyphen: false,
            ban_bidi: true,
            escape: EscapePolicy::Standard,
            surrogate: SurrogatePolicy::Reject,
            unicode_norm: UnicodeNorm::Off,
            max_string_len: None,
            rs_ws: false,
            glue_unit: false,
            hex_blob: false,
        }
    }
}

impl LexOpts {
    pub fn from_cfg(c: &crate::ast::Config) -> Self {
        Self {
            comments: c.comments,
            multiline: c.multiline,
            raw: c.raw,
            num_sep: c.num_sep,
            hex: c.hex,
            single: c.single,
            hyphen: false,
            ban_bidi: c.ban_bidi || matches!(c.bidi, crate::ast::BidiPolicy::RejectAll),
            escape: c.escape,
            surrogate: c.surrogate,
            unicode_norm: c.unicode_norm,
            max_string_len: c.max_string_len,
            rs_ws: matches!(c.stream, Some(crate::ast::StreamMode::JsonSeq)),
            glue_unit: false,
            hex_blob: false,
        }
    }
}

#[derive(Debug)]
pub enum NumLit {
    Int(BigInt),
    Dec(Decimal),
}

#[derive(Debug)]
pub enum TokKind {
    Eof,
    LBrace,
    RBrace,
    LBrack,
    RBrack,
    LParen,
    RParen,
    Colon,
    Comma,
    Semi,
    Dot,
    At,
    Lt,
    Gt,
    QMark,
    QMarkQMark,
    Eq,
    EqEq,
    NotEq,
    Le,
    Ge,
    AndAnd,
    OrOr,
    Plus,
    Minus,
    Star,
    Amp,
    Dollar,
    Slash,
    Bang,
    Word,
    Str(String),
    Num(NumLit),
    NumUnit(NumLit, String),
    Tagged(String, String),
}

#[derive(Debug)]
pub struct Tok {
    pub kind: TokKind,
    pub start: u32,
    pub end: u32,
    pub sep: bool,
}

pub struct Lexer<'a> {
    pub src: &'a str,
    pub i: usize,
    pub opts: LexOpts,

    pub pending_doc: Option<String>,
}

impl<'a> Lexer<'a> {
    pub fn new(src: &'a str) -> Self {
        Self {
            src,
            i: 0,
            opts: LexOpts::default(),
            pending_doc: None,
        }
    }

    pub fn next(&mut self) -> Result<Tok, Error> {
        let sep = self.skip_ws_and_comments()?;
        let start = self.i;
        let Some(b) = self.b() else {
            return Ok(self.tok(TokKind::Eof, start, sep));
        };
        let kind = match b {
            b'{' => {
                self.i += 1;
                TokKind::LBrace
            }
            b'}' => {
                self.i += 1;
                TokKind::RBrace
            }
            b'[' => {
                self.i += 1;
                TokKind::LBrack
            }
            b']' => {
                self.i += 1;
                TokKind::RBrack
            }
            b'(' => {
                self.i += 1;
                TokKind::LParen
            }
            b')' => {
                self.i += 1;
                TokKind::RParen
            }
            b':' => {
                self.i += 1;
                TokKind::Colon
            }
            b',' => {
                self.i += 1;
                TokKind::Comma
            }
            b';' => {
                self.i += 1;
                TokKind::Semi
            }
            b'.' => {
                self.i += 1;
                TokKind::Dot
            }
            b'@' => {
                self.i += 1;
                TokKind::At
            }
            b'?' => {
                self.i += 1;
                if self.b() == Some(b'?') {
                    self.i += 1;
                    TokKind::QMarkQMark
                } else {
                    TokKind::QMark
                }
            }
            b'+' => {
                self.i += 1;
                TokKind::Plus
            }
            b'-' => {
                self.i += 1;
                TokKind::Minus
            }
            b'*' => {
                self.i += 1;
                TokKind::Star
            }
            b'!' => self.bang()?,
            b'=' => self.eq()?,
            b'<' => self.lt()?,
            b'>' => self.gt()?,
            b'&' => self.amp()?,
            b'$' => {
                self.i += 1;
                TokKind::Dollar
            }
            b'|' => self.pipe()?,
            b'/' => self.slash(start)?,
            b'"' => self.string(b'"')?,
            b'\'' => self.string(b'\'')?,
            b'0'..=b'9' if self.opts.hex_blob => {
                self.hex_blob();
                TokKind::Word
            }
            b'0'..=b'9' => self.number()?,
            b'r' if self.raw_ahead() => self.raw_string()?,
            c if is_ident_start(c) => {
                if let Some(tag) = self.tagged_ahead() {
                    self.tagged_string(&tag)?
                } else {
                    self.word();
                    TokKind::Word
                }
            }
            _ => {
                let ch = self.src[self.i..].chars().next().unwrap_or('\u{FFFD}');
                if self.opts.ban_bidi && is_bidi(ch) {
                    return self.err(ErrorKind::Security, "双方向制御文字は禁止されています", start);
                }
                return self.err(ErrorKind::Lex, format!("予期しない文字です: {ch:?}"), start);
            }
        };
        if start > u32::MAX as usize || self.i > u32::MAX as usize {
            return self.err(ErrorKind::Limit, "入力が大きすぎます", start);
        }
        Ok(self.tok(kind, start, sep))
    }

    fn tok(&self, kind: TokKind, start: usize, sep: bool) -> Tok {
        Tok {
            kind,
            start: start as u32,
            end: self.i as u32,
            sep,
        }
    }

    fn skip_ws_and_comments(&mut self) -> Result<bool, Error> {
        let begin = self.i;
        loop {
            match self.b() {
                Some(b' ' | b'\t' | b'\n' | b'\r') => self.i += 1,
                Some(0x1e) if self.opts.rs_ws => self.i += 1,
                Some(b'/') if self.doc_ahead() => self.consume_doc()?,
                Some(b'/') if self.comment_ahead() => self.consume_comment()?,
                _ => break,
            }
        }
        Ok(self.i > begin)
    }

    fn comment_ahead(&self) -> bool {
        let n = self.src.as_bytes().get(self.i + 1).copied();
        matches!(n, Some(b'/') | Some(b'*'))
    }

    fn doc_ahead(&self) -> bool {
        self.src.as_bytes().get(self.i + 1) == Some(&b'/')
            && self.src.as_bytes().get(self.i + 2) == Some(&b'/')
    }

    fn consume_doc(&mut self) -> Result<(), Error> {
        self.i += 3;
        let c0 = self.i;
        while let Some(c) = self.b() {
            if c == b'\n' {
                break;
            }
            self.i += 1;
        }
        let text = self.src[c0..self.i].trim().to_string();
        self.pending_doc = Some(match self.pending_doc.take() {
            Some(prev) => format!("{prev}\n{text}"),
            None => text,
        });
        Ok(())
    }

    fn consume_comment(&mut self) -> Result<(), Error> {
        let start = self.i;
        if !self.opts.comments {
            return self.err(ErrorKind::Lex, "コメントは許可されていません", start);
        }
        let n = self.src.as_bytes().get(self.i + 1).copied();
        if n == Some(b'/') {
            self.i += 2;
            let c0 = self.i;
            while let Some(c) = self.b() {
                if c == b'\n' {
                    break;
                }
                self.i += 1;
            }
            self.check_bidi_span(c0, self.i)?;
            return Ok(());
        }
        self.i += 2;
        let c0 = self.i;
        while self.i + 1 < self.src.len() {
            if self.b() == Some(b'*') && self.src.as_bytes().get(self.i + 1) == Some(&b'/') {
                self.check_bidi_span(c0, self.i)?;
                self.i += 2;
                return Ok(());
            }
            self.i += 1;
        }
        self.err(ErrorKind::Lex, "ブロックコメントが閉じていません", start)
    }

    fn bang(&mut self) -> Result<TokKind, Error> {
        self.i += 1;
        if self.b() == Some(b'=') {
            self.i += 1;
            Ok(TokKind::NotEq)
        } else {
            Ok(TokKind::Bang)
        }
    }

    fn eq(&mut self) -> Result<TokKind, Error> {
        self.i += 1;
        if self.b() == Some(b'=') {
            self.i += 1;
            Ok(TokKind::EqEq)
        } else {
            Ok(TokKind::Eq)
        }
    }

    fn lt(&mut self) -> Result<TokKind, Error> {
        self.i += 1;
        if self.b() == Some(b'=') {
            self.i += 1;
            Ok(TokKind::Le)
        } else {
            Ok(TokKind::Lt)
        }
    }

    fn gt(&mut self) -> Result<TokKind, Error> {
        self.i += 1;
        if self.b() == Some(b'=') {
            self.i += 1;
            Ok(TokKind::Ge)
        } else {
            Ok(TokKind::Gt)
        }
    }

    fn amp(&mut self) -> Result<TokKind, Error> {
        self.i += 1;
        if self.b() == Some(b'&') {
            self.i += 1;
            Ok(TokKind::AndAnd)
        } else {
            Ok(TokKind::Amp)
        }
    }

    fn pipe(&mut self) -> Result<TokKind, Error> {
        let start = self.i;
        self.i += 1;
        if self.b() == Some(b'|') {
            self.i += 1;
            Ok(TokKind::OrOr)
        } else {
            self.err(ErrorKind::Lex, "'||' が必要です", start)
        }
    }

    fn slash(&mut self, start: usize) -> Result<TokKind, Error> {
        if self.comment_ahead() {
            self.consume_comment()?;

            return self.err(ErrorKind::Lex, "コメントの位置が不正です", start);
        }
        self.i += 1;
        Ok(TokKind::Slash)
    }

    fn raw_ahead(&self) -> bool {
        let n = self.src.as_bytes().get(self.i + 1).copied();
        matches!(n, Some(b'"') | Some(b'#'))
    }

    fn raw_string(&mut self) -> Result<TokKind, Error> {
        let start = self.i;
        if !self.opts.raw {
            return self.err(ErrorKind::Lex, "raw 文字列は許可されていません", start);
        }
        self.i += 1;
        let mut hashes = 0usize;
        while self.b() == Some(b'#') {
            hashes += 1;
            self.i += 1;
        }
        if self.b() != Some(b'"') {
            return self.err(ErrorKind::Lex, "raw 文字列の開始が不正です", start);
        }
        self.i += 1;
        let body = self.i;
        loop {
            if self.i >= self.src.len() {
                return self.err(ErrorKind::Lex, "raw 文字列が閉じていません", start);
            }
            if self.b() == Some(b'"') {
                let mut ok = true;
                for k in 0..hashes {
                    if self.src.as_bytes().get(self.i + 1 + k) != Some(&b'#') {
                        ok = false;
                        break;
                    }
                }
                if ok {
                    let text = self.src[body..self.i].to_string();
                    self.i += 1 + hashes;
                    return self.finish_string(text, start);
                }
            }
            let ch = self.src[self.i..].chars().next().unwrap();
            self.i += ch.len_utf8();
        }
    }

    fn string(&mut self, quote: u8) -> Result<TokKind, Error> {
        let start = self.i;
        if quote == b'\'' && !self.opts.single {
            return self.err(ErrorKind::Lex, "単一引用符は許可されていません", start);
        }
        if quote == b'"'
            && self.opts.multiline
            && self.src.as_bytes().get(self.i + 1) == Some(&b'"')
            && self.src.as_bytes().get(self.i + 2) == Some(&b'"')
        {
            return self.multiline();
        }
        if quote == b'"'
            && self.src.as_bytes().get(self.i + 1) == Some(&b'"')
            && self.src.as_bytes().get(self.i + 2) == Some(&b'"')
        {
            return self.err(ErrorKind::Lex, "複数行文字列は許可されていません", start);
        }
        self.i += 1;
        let mut out = String::new();
        while let Some(c) = self.b() {
            if c == quote {
                self.i += 1;
                return self.finish_string(out, start);
            }
            if c == b'\\' {
                out.push(self.escape(start)?);
                continue;
            }
            if c == b'\n' || c == b'\r' {
                return self.err(ErrorKind::Lex, "文字列に生の改行は書けません", self.i);
            }
            let ch = self.src[self.i..].chars().next().unwrap();
            self.i += ch.len_utf8();
            out.push(ch);
        }
        self.err(ErrorKind::Lex, "文字列が閉じていません", start)
    }

    fn multiline(&mut self) -> Result<TokKind, Error> {
        let start = self.i;
        self.i += 3;
        let body = self.i;
        loop {
            if self.i + 2 >= self.src.len() {
                return self.err(ErrorKind::Lex, "複数行文字列が閉じていません", start);
            }
            if self.b() == Some(b'"')
                && self.src.as_bytes().get(self.i + 1) == Some(&b'"')
                && self.src.as_bytes().get(self.i + 2) == Some(&b'"')
            {
                let raw = &self.src[body..self.i];
                self.i += 3;
                return self.finish_string(dedent(raw), start);
            }
            let ch = self.src[self.i..].chars().next().unwrap();
            self.i += ch.len_utf8();
        }
    }

    fn escape(&mut self, start: usize) -> Result<char, Error> {
        let esc_at = self.i;
        self.i += 1;
        let Some(c) = self.b() else {
            return self.err(ErrorKind::Lex, "エスケープが完了していません", start);
        };
        self.i += 1;
        let ch = match c {
            b'"' => '"',
            b'\'' => '\'',
            b'\\' => '\\',
            b'/' => {
                if self.opts.escape == EscapePolicy::NoRedundant {
                    return self.err(
                        ErrorKind::Security,
                        "冗長なエスケープ \\/ は拒否されます",
                        esc_at,
                    );
                }
                '/'
            }
            b'b' => '\u{0008}',
            b'f' => '\u{000c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => return self.unicode_escape(esc_at),
            _ => return self.err(ErrorKind::Lex, "未知のエスケープです", esc_at),
        };
        Ok(ch)
    }

    fn unicode_escape(&mut self, at: usize) -> Result<char, Error> {
        let cp = self.hex4(at)?;
        if (0xD800..=0xDBFF).contains(&cp) {
            if self.b() == Some(b'\\') && self.src.as_bytes().get(self.i + 1) == Some(&b'u') {
                let save = self.i;
                self.i += 2;
                let low = self.hex4(at)?;
                if (0xDC00..=0xDFFF).contains(&low) {
                    let u = 0x10000 + (((cp - 0xD800) << 10) | (low - 0xDC00));
                    return self.finish_cp(u, at);
                }
                self.i = save;
            }
            return self.bad_surrogate(at);
        }
        if (0xDC00..=0xDFFF).contains(&cp) {
            return self.bad_surrogate(at);
        }
        self.finish_cp(cp, at)
    }

    fn bad_surrogate(&self, at: usize) -> Result<char, Error> {
        match self.opts.surrogate {
            SurrogatePolicy::Reject => self.err(ErrorKind::Lex, "対でないサロゲートです", at),
            SurrogatePolicy::ReplaceFffd => Ok('\u{FFFD}'),
        }
    }

    fn finish_cp(&self, cp: u32, at: usize) -> Result<char, Error> {
        if self.opts.escape == EscapePolicy::NoRedundant && cp < 0x80 {
            return self.err(
                ErrorKind::Security,
                "ASCII を \\u で書く冗長エスケープは拒否されます",
                at,
            );
        }
        char::from_u32(cp).ok_or_else(|| {
            Error::at(ErrorKind::Lex, "不正なコードポイントです", at, self.src)
        })
    }

    fn hex4(&mut self, at: usize) -> Result<u32, Error> {
        if self.i + 4 > self.src.len() {
            return self.err(ErrorKind::Lex, "\\u には 4 桁の十六進数が必要です", at);
        }
        let hex = &self.src[self.i..self.i + 4];
        self.i += 4;
        u32::from_str_radix(hex, 16)
            .map_err(|_| Error::at(ErrorKind::Lex, "\\u の十六進数が不正です", at, self.src))
    }

    fn finish_string(&self, text: String, start: usize) -> Result<TokKind, Error> {
        if self.opts.ban_bidi && has_bidi(&text) {
            return self.err(ErrorKind::Security, "文字列に双方向制御文字があります", start);
        }
        if let Some(max) = self.opts.max_string_len {
            if text.chars().count() > max {
                return self.err(ErrorKind::Limit, "文字列が max_string_len を超えています", start);
            }
        }
        let text = normalize(&text, self.opts.unicode_norm);
        Ok(TokKind::Str(text))
    }

    fn number(&mut self) -> Result<TokKind, Error> {
        let start = self.i;
        let bytes = self.src.as_bytes();
        if bytes[self.i] == b'0' {
            if let Some(sig) = bytes.get(self.i + 1).copied() {
                if matches!(sig, b'x' | b'X' | b'b' | b'B' | b'o' | b'O') {
                    if !self.opts.hex {
                        return self.err(
                            ErrorKind::Lex,
                            "十六進・二進・八進リテラルは許可されていません",
                            start,
                        );
                    }
                    let radix = match sig {
                        b'x' | b'X' => 16,
                        b'b' | b'B' => 2,
                        _ => 8,
                    };
                    self.i += 2;
                    let digits = self.read_digits(radix, start)?;
                    if digits.is_empty() {
                        return self.err(ErrorKind::Lex, "基数リテラルに数字がありません", start);
                    }
                    self.reject_ident_suffix(start)?;
                    let n = BigInt::from_radix(&digits, radix).map_err(|_| {
                        Error::at(ErrorKind::Lex, "整数リテラルが不正です", start, self.src)
                    })?;
                    return Ok(TokKind::Num(NumLit::Int(n)));
                }
            }
        }
        let int_digits = self.read_digits(10, start)?;
        if int_digits.len() > 1 && int_digits.starts_with('0') {
            return self.err(ErrorKind::Lex, "10進数の先行ゼロは禁止です", start);
        }
        let mut saw_dot = false;
        let mut frac = String::new();
        if self.b() == Some(b'.') && self.src.as_bytes().get(self.i + 1).is_some_and(|c| c.is_ascii_digit())
        {
            saw_dot = true;
            self.i += 1;
            frac = self.read_digits(10, start)?;
            if frac.is_empty() {
                return self.err(ErrorKind::Lex, "小数点の後に数字が必要です", start);
            }
        }
        let mut saw_exp = false;
        let mut exp_neg = false;
        let mut exp_digits = String::new();
        if matches!(self.b(), Some(b'e') | Some(b'E')) {
            saw_exp = true;
            self.i += 1;
            if matches!(self.b(), Some(b'+') | Some(b'-')) {
                exp_neg = self.b() == Some(b'-');
                self.i += 1;
            }
            exp_digits = self.read_digits(10, start)?;
            if exp_digits.is_empty() {
                return self.err(ErrorKind::Lex, "指数に数字が必要です", start);
            }
        }
        if let Some(unit) = self.take_unit(start)? {
            let lit = if !saw_dot && !saw_exp {
                let n = BigInt::from_dec_str(&int_digits).map_err(|_| {
                    Error::at(ErrorKind::Limit, "整数が扱える桁数を超えています", start, self.src)
                })?;
                NumLit::Int(n)
            } else {
                let exp_mag: i32 = if exp_digits.is_empty() {
                    0
                } else {
                    exp_digits.parse().map_err(|_| {
                        Error::at(ErrorKind::Limit, "指数が大きすぎます", start, self.src)
                    })?
                };
                let exp_val = if exp_neg { -exp_mag } else { exp_mag };
                let combined = format!("{int_digits}{frac}");
                let digits = strip_leading_zeros(&combined);
                let exp = exp_val - frac.len() as i32;
                let dec = Decimal::from_parts(false, digits, exp).map_err(|_| {
                    Error::at(ErrorKind::Limit, "小数が扱える桁数を超えています", start, self.src)
                })?;
                NumLit::Dec(dec)
            };
            return Ok(TokKind::NumUnit(lit, unit));
        }
        self.reject_ident_suffix(start)?;
        if !saw_dot && !saw_exp {
            let n = BigInt::from_dec_str(&int_digits).map_err(|_| {
                Error::at(ErrorKind::Limit, "整数が扱える桁数を超えています", start, self.src)
            })?;
            return Ok(TokKind::Num(NumLit::Int(n)));
        }
        let exp_mag: i32 = if exp_digits.is_empty() {
            0
        } else {
            exp_digits.parse().map_err(|_| {
                Error::at(ErrorKind::Limit, "指数が大きすぎます", start, self.src)
            })?
        };
        let exp_val = if exp_neg { -exp_mag } else { exp_mag };
        let combined = format!("{int_digits}{frac}");
        let digits = strip_leading_zeros(&combined);
        let exp = exp_val - frac.len() as i32;
        let dec = Decimal::from_parts(false, digits, exp).map_err(|_| {
            Error::at(ErrorKind::Limit, "小数が扱える桁数を超えています", start, self.src)
        })?;
        Ok(TokKind::Num(NumLit::Dec(dec)))
    }

    fn read_digits(&mut self, radix: u32, start: usize) -> Result<String, Error> {
        let mut out = String::new();
        let mut prev_us = true;
        loop {
            let Some(c) = self.b() else { break };
            if c == b'_' {
                if !self.opts.num_sep {
                    return self.err(ErrorKind::Lex, "数値の区切り '_' は許可されていません", self.i);
                }
                if prev_us {
                    return self.err(ErrorKind::Lex, "'_' の位置が不正です", self.i);
                }
                prev_us = true;
                self.i += 1;
                continue;
            }
            let digit = match c {
                b'0'..=b'9' => u32::from(c - b'0'),
                b'a'..=b'f' => u32::from(c - b'a') + 10,
                b'A'..=b'F' => u32::from(c - b'A') + 10,
                _ => break,
            };
            if digit >= radix {
                if radix == 10 {
                    break;
                }
                return self.err(ErrorKind::Lex, "この基数では使えない数字です", self.i);
            }
            prev_us = false;
            out.push(c as char);
            self.i += 1;
        }
        if prev_us && !out.is_empty() {
            return self.err(ErrorKind::Lex, "数値は '_' で終われません", start);
        }
        if out.is_empty() && prev_us && self.src.as_bytes().get(start) == Some(&b'_') {
            return self.err(ErrorKind::Lex, "'_' の位置が不正です", start);
        }
        Ok(out)
    }

    fn take_unit(&mut self, start: usize) -> Result<Option<String>, Error> {
        if self.opts.glue_unit {
            return Ok(None);
        }
        let Some(c) = self.b() else {
            return Ok(None);
        };
        if !(is_ident_start(c) || c == b'%') {
            return Ok(None);
        }
        let u0 = self.i;
        if c == b'%' {
            self.i += 1;
        } else {
            while let Some(ch) = self.b() {
                if is_ident_continue(ch) || ch == b'/' {
                    self.i += 1;
                } else {
                    break;
                }
            }
        }
        let unit = self.src[u0..self.i].to_string();
        if crate::data::known_unit(&unit) {
            Ok(Some(unit))
        } else {
            self.err(
                ErrorKind::Lex,
                format!("未知の単位、または数値と識別子が連結しています: {unit}"),
                start,
            )
        }
    }

    fn tagged_ahead(&self) -> Option<String> {
        let rest = &self.src[self.i..];
        let tag = ["sha256", "semver", "email", "ipv4", "ipv6", "color", "ulid", "dur", "hex", "b64", "re", "d", "t", "u"]
            .into_iter()
            .find(|t| rest.starts_with(t) && matches!(rest.as_bytes().get(t.len()), Some(b'"') | Some(b'#')))?;
        Some(tag.to_string())
    }

    fn tagged_string(&mut self, tag: &str) -> Result<TokKind, Error> {
        let start = self.i;
        self.i += tag.len();
        let mut hashes = 0usize;
        while self.b() == Some(b'#') {
            hashes += 1;
            self.i += 1;
        }
        if self.b() != Some(b'"') {
            return self.err(ErrorKind::Lex, "タグ付き文字列が不正です", start);
        }
        self.i += 1;
        let body_at = self.i;
        loop {
            if self.i >= self.src.len() {
                return self.err(ErrorKind::Lex, "タグ付き文字列が閉じていません", start);
            }
            if self.b() == Some(b'"') {
                let mut ok = true;
                for k in 0..hashes {
                    if self.src.as_bytes().get(self.i + 1 + k) != Some(&b'#') {
                        ok = false;
                        break;
                    }
                }
                if ok {
                    let text = self.src[body_at..self.i].to_string();
                    self.i += 1 + hashes;
                    return Ok(TokKind::Tagged(tag.to_string(), text));
                }
            }
            let ch = self.src[self.i..].chars().next().unwrap();
            self.i += ch.len_utf8();
        }
    }

    fn reject_ident_suffix(&self, start: usize) -> Result<(), Error> {
        if self.opts.glue_unit {
            return Ok(());
        }
        if self.b().is_some_and(is_ident_start) {
            return self.err(
                ErrorKind::Lex,
                "数値と識別子の間には空白が必要です",
                start,
            );
        }
        Ok(())
    }

    fn hex_blob(&mut self) {
        while self.b().is_some_and(|c| c.is_ascii_hexdigit()) {
            self.i += 1;
        }
    }

    fn word(&mut self) {
        let start = self.i;
        self.i += 1;
        while let Some(c) = self.b() {
            if is_ident_continue(c) || (self.opts.hyphen && c == b'-') {
                self.i += 1;
            } else {
                break;
            }
        }
        if self.opts.hyphen {
            while self.i > start && self.src.as_bytes()[self.i - 1] == b'-' {
                self.i -= 1;
            }
        }
    }

    fn check_bidi_span(&self, from: usize, to: usize) -> Result<(), Error> {
        if self.opts.ban_bidi && has_bidi(&self.src[from..to]) {
            return self.err(ErrorKind::Security, "コメントに双方向制御文字があります", from);
        }
        Ok(())
    }

    fn b(&self) -> Option<u8> {
        self.src.as_bytes().get(self.i).copied()
    }

    fn err<T>(&self, kind: ErrorKind, msg: impl Into<String>, at: usize) -> Result<T, Error> {
        Err(Error::at(kind, msg, at, self.src))
    }
}

fn dedent(s: &str) -> String {
    let s = s
        .strip_prefix("\r\n")
        .or_else(|| s.strip_prefix('\n'))
        .unwrap_or(s);
    let lines: Vec<&str> = s.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    let mut min = usize::MAX;
    for line in &lines {
        if line.chars().all(|c| c == ' ' || c == '\t') {
            continue;
        }
        let ind = line.chars().take_while(|c| *c == ' ' || *c == '\t').count();
        min = min.min(ind);
    }
    if min == usize::MAX {
        min = 0;
    }
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if line.chars().all(|c| c == ' ' || c == '\t') {
            continue;
        }
        out.extend(line.chars().skip(min));
    }
    if out.ends_with('\n') {
        out.pop();
    }
    out
}

fn strip_leading_zeros(s: &str) -> &str {
    let t = s.trim_start_matches('0');
    if t.is_empty() { "0" } else { t }
}

fn is_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}

fn is_ident_continue(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

pub fn has_bidi(s: &str) -> bool {
    s.chars().any(is_bidi)
}

fn is_bidi(c: char) -> bool {
    matches!(
        c,
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}'
    )
}
