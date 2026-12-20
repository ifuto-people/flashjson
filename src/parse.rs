

use crate::ast::*;
use crate::check::check_tree;
use crate::error::{Error, ErrorKind, Warning};
use crate::gens::GenArg;
use crate::hash::{parse_hex32, sha256};
use crate::lex::{has_bidi, LexOpts, Lexer, NumLit, Tok, TokKind};
use crate::num::Decimal;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const HARD_DEPTH: u32 = 4096;

#[derive(Clone, Debug, Default)]
pub struct ParseOptions {
    pub filename: Option<String>,
    pub base_dir: Option<PathBuf>,
}

pub struct Parsed {
    pub node: Node,
    pub cfg: Config,
    pub warnings: Vec<Warning>,
    pub aliases: HashMap<String, TypeExpr>,
    pub used_import: bool,
    pub volatile: bool,
}

#[derive(Clone, Copy, Default)]
struct Inherit {
    immutable: bool,
    logmask: bool,
}

#[derive(Default)]
struct BrcBuild {
    ty: Option<TypeExpr>,
    immutable: bool,
    logmask: bool,
    closed: bool,
    unique: bool,
    sorted: Option<SortDir>,
    ordered: bool,
    derct: bool,
    asserts: Vec<Expr>,
}

struct Parser<'a> {
    lx: Lexer<'a>,
    tok: Tok,
    tok2: Option<Tok>,
    cfg: Config,
    aliases: HashMap<String, TypeExpr>,
    warnings: Vec<Warning>,
    depth: u32,
    saw_compat: bool,
    syntax_flashjson: bool,
    allow_empty: bool,
    base_dir: PathBuf,
    import_stack: Vec<PathBuf>,
    used_import: bool,
    volatile: bool,
    anchors: HashMap<String, Anchor>,
    alias_expansions: u32,
    defining: Vec<String>,
    alias_depth_seen: u32,
}

struct Anchor {
    node: Node,
    depth: u32,
    weight: u32,
}

pub fn parse_source(src: &str, opt: &ParseOptions) -> Result<Parsed, Error> {
    let src = crate::ext::rewrite_src(src, opt).map_err(crate::ext::map_err)?;
    if let Some(mut parsed) = crate::ext::try_parse(&src, opt).map_err(crate::ext::map_err)? {
        crate::ext::after_parse(&mut parsed).map_err(crate::ext::map_err)?;
        return Ok(parsed);
    }
    let mut parsed = parse_source_inner(&src, opt, false, &[])?;
    crate::ext::after_parse(&mut parsed).map_err(crate::ext::map_err)?;
    Ok(parsed)
}

fn parse_source_inner(
    src: &str,
    opt: &ParseOptions,
    allow_empty: bool,
    stack: &[PathBuf],
) -> Result<Parsed, Error> {
    if src.len() > u32::MAX as usize {
        return Err(Error::bare(
            ErrorKind::Limit,
            "4GiB を超える入力は扱えません",
        ));
    }
    let syntax_flashjson = contains_flashjson_syntax(src);
    let base_dir = opt.base_dir.clone().unwrap_or_else(|| {
        opt.filename
            .as_ref()
            .and_then(|f| Path::new(f).parent().map(|p| p.to_path_buf()))
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| PathBuf::from("."))
    });
    let mut p = Parser {
        lx: Lexer::new(src),
        tok: Tok {
            kind: TokKind::Eof,
            start: 0,
            end: 0,
            sep: false,
        },
        tok2: None,
        cfg: Config::default(),
        aliases: HashMap::new(),
        warnings: Vec::new(),
        depth: 0,
        saw_compat: false,
        syntax_flashjson,
        allow_empty,
        base_dir,
        import_stack: stack.to_vec(),
        used_import: false,
        volatile: false,
        anchors: HashMap::new(),
        alias_expansions: 0,
        defining: Vec::new(),
        alias_depth_seen: 0,
    };
    if src.starts_with('\u{feff}') {
        p.cfg.had_bom = true;
        p.lx.i = '\u{feff}'.len_utf8();
    }
    p.sync_lex();
    p.bump()?;
    let mut node = p.parse_top()?;
    let skip = p.allow_empty && matches!(node.kind, NodeKind::Null) && node.ty.is_none();
    if !skip {
        check_tree(
            &mut node,
            &p.cfg,
            &p.aliases,
            p.lx.src,
            &mut p.warnings,
        )?;
    }
    Ok(Parsed {
        node,
        cfg: p.cfg,
        warnings: p.warnings,
        aliases: p.aliases,
        used_import: p.used_import,
        volatile: p.volatile,
    })
}

impl<'a> Parser<'a> {
    fn parse_top(&mut self) -> Result<Node, Error> {
        let mut dummy = BrcBuild::default();
        while self.at(TokKind::At) {
            self.parse_directive(false, &mut dummy)?;
        }
        self.resolve_mode()?;
        self.enforce_file_policy()?;
        if self.cfg.stream.is_some() {
            self.sync_lex();
            let start = self.tok.start;
            let mut items = Vec::new();
            while !self.at_eof() {
                items.push(self.parse_element(Inherit::default())?);
            }
            let mut node = Node::new(NodeKind::Array(items), self.span_from(start));
            node.container.synthetic = true;
            return Ok(node);
        }
        if self.at_eof() {
            if self.allow_empty {
                return Ok(Node::new(NodeKind::Null, self.span_from(self.tok.start)));
            }
            return self.err(ErrorKind::Parse, "値がありません");
        }
        let mut node = self.parse_element(Inherit::default())?;
        if self.at_word("patch") {
            if !self.cfg.diff {
                return self.err(ErrorKind::Directive, "patch には @diff が必要です");
            }
            self.apply_patch_block(&mut node)?;
        }
        if !self.at_eof() {
            return self.err(ErrorKind::Parse, "末尾に余分な入力があります");
        }
        Ok(node)
    }

    fn resolve_mode(&mut self) -> Result<(), Error> {
        if self.cfg.saw_strict && self.cfg.saw_no_as {
            return self.err(
                ErrorKind::Directive,
                "@strict と @no-as-any は同時に指定できません",
            );
        }
        if self.cfg.saw_strict {
            self.cfg.strict = true;
            self.cfg.no_as_any = false;
        } else if self.cfg.saw_no_as || self.saw_compat {
            self.cfg.strict = false;
            self.cfg.no_as_any = true;
        } else if self.syntax_flashjson {
            self.cfg.strict = true;
            self.cfg.no_as_any = false;
        } else {
            self.cfg.strict = false;
            self.cfg.no_as_any = true;
        }
        Ok(())
    }

    fn enforce_file_policy(&self) -> Result<(), Error> {
        if let Some(max) = self.cfg.max_size {
            if self.lx.src.len() > max {
                return self.err(ErrorKind::Limit, "入力が max_size を超えています");
            }
        }
        if let Some(v) = &self.cfg.version {
            let major = v.split('.').next().unwrap_or("");
            if major != "1" && major != "3" {
                return self.err(ErrorKind::Directive, "未対応の @version です");
            }
        }
        match self.cfg.encoding {
            Encoding::Ascii => {
                if self.lx.src.bytes().any(|b| b >= 0x80) {
                    return self.err(ErrorKind::Security, "encoding.ascii では非 ASCII を拒否します");
                }
            }
            Encoding::Utf8Printable => {
                if self.lx.src.chars().any(|c| {
                    let u = c as u32;
                    (u < 0x20 && c != '\t' && c != '\n' && c != '\r') || u == 0x7f
                }) {
                    return self.err(
                        ErrorKind::Security,
                        "utf8-printable では制御文字を拒否します",
                    );
                }
            }
            Encoding::Utf8Strict | Encoding::Utf8StrictBomReject if self.cfg.had_bom => {
                return self.err(ErrorKind::Security, "BOM は禁止されています");
            }
            _ => {}
        }
        Ok(())
    }

    fn parse_directive(&mut self, in_container: bool, brc: &mut BrcBuild) -> Result<(), Error> {

        self.lx.opts.hyphen = true;
        self.tok2 = None;
        self.bump()?;
        if !self.is_word() {
            return self.err(ErrorKind::Directive, "宣言名が必要です");
        }
        let name = self.word().to_string();
        match name.as_str() {
            "strict" => {
                self.cfg.saw_strict = true;
                self.leave()?;
            }
            "no-as-any" => {
                self.cfg.saw_no_as = true;
                self.leave()?;
            }
            "binparse" => {
                self.cfg.binparse = true;
                self.leave()?;
            }
            "warn_only" => {
                self.cfg.warn_only = true;
                self.leave()?;
            }
            "strict_interop" => {
                self.need(Profile::Sec, "@strict_interop")?;
                self.cfg.apply_strict_interop();
                self.leave()?;
            }
            "allow_comments" => {
                self.cfg.comments = self.optional_bool(true)?;
                self.leave()?;
            }
            "deny_comments" => {
                self.cfg.comments = false;
                self.leave()?;
            }
            "allow_multiline_str" => {
                self.cfg.multiline = self.optional_bool(true)?;
                self.leave()?;
            }
            "allow_raw_str" => {
                self.cfg.raw = self.optional_bool(true)?;
                self.leave()?;
            }
            "allow_num_sep" => {
                self.cfg.num_sep = self.optional_bool(true)?;
                self.leave()?;
            }
            "allow_hex_bin_oct" => {
                self.cfg.hex = self.optional_bool(true)?;
                self.leave()?;
            }
            "allow_unquoted_keys" => {
                self.cfg.unquoted = self.optional_bool(true)?;
                self.leave()?;
            }
            "allow_single_quotes" => {
                self.cfg.single = self.optional_bool(true)?;
                self.leave()?;
            }
            "allow_nan" => {
                self.cfg.nan = self.optional_bool(true)?;
                self.leave()?;
            }
            "allow_inf" => {
                self.cfg.inf = self.optional_bool(true)?;
                self.leave()?;
            }
            "normalize_neg_zero" => {
                self.cfg.norm_neg_zero = self.optional_bool(true)?;
                self.leave()?;
            }
            "can_immutable" => {
                self.cfg.can_immutable = self.optional_bool(true)?;
                self.leave()?;
            }
            "zero_copy" => {
                self.cfg.zero_copy = self.optional_bool(true)?;
                self.leave()?;
            }
            "redact_secrets" => {
                self.need(Profile::Sec, "@redact_secrets")?;
                self.cfg.redact_secrets = self.optional_bool(true)?;
                self.leave()?;
            }
            "trailing_comma" => {
                self.dot_value()?;
                self.cfg.trailing_comma = self.bool_word()?;
                self.leave()?;
            }
            "version" => {
                self.dot_value()?;
                let v = self.slurp_dotted()?;
                self.cfg.version = Some(v);
                self.leave()?;
            }
            "profile" => {
                self.dot_value()?;
                let w = self.word_owned()?;
                self.cfg.profile = Profile::parse(&w).ok_or_else(|| {
                    self.error(ErrorKind::Directive, "未知のプロファイルです")
                })?;
                self.leave()?;
            }
            "language" => {
                self.dot_value()?;
                self.cfg.language = Some(self.slurp_dotted()?);
                self.leave()?;
            }
            "compat" => {
                let which = self.dot_ident()?;
                match which.as_str() {
                    "json" => self.cfg.apply_json_compat(),
                    "json5" => self.cfg.apply_json5_compat(),
                    _ => return self.err(ErrorKind::Directive, "未知の compat です"),
                }
                self.saw_compat = true;
                self.leave()?;
            }
            "require" => {
                let which = self.dot_ident()?;
                let flag = self.dot_ident()?;
                let on = match flag.as_str() {
                    "true" => true,
                    "false" => false,
                    _ => return self.err(ErrorKind::Directive, "true または false が必要です"),
                };
                match which.as_str() {
                    "container_types" => self.cfg.require_container_types = on,
                    "explicit_null" => self.cfg.require_explicit_null = on,
                    _ => return self.err(ErrorKind::Directive, "未知の @require です"),
                }
                self.leave()?;
            }
            "duplicate_keys" => {
                let w = self.dot_ident()?;
                self.cfg.dup_keys = match w.as_str() {
                    "deny" => DupKeys::Deny,
                    "overwrite" => DupKeys::Overwrite,
                    "firstkey" => DupKeys::First,
                    _ => return self.err(ErrorKind::Directive, "未知の duplicate_keys です"),
                };
                self.leave()?;
            }
            "overflow" => {
                let w = self.dot_ident()?;
                self.cfg.overflow = match w.as_str() {
                    "reject" => Overflow::Reject,
                    "clamp" => Overflow::Clamp,
                    "promote" => Overflow::Promote,
                    "wrap" => Overflow::Wrap,
                    _ => return self.err(ErrorKind::Directive, "未知の overflow です"),
                };
                self.leave()?;
            }
            "rounding" => {
                let w = self.dot_ident()?;
                self.cfg.rounding = match w.as_str() {
                    "half-up" => Rounding::HalfUp,
                    "ceil" => Rounding::Ceil,
                    "floor" => Rounding::Floor,
                    "half-even" => Rounding::HalfEven,
                    "reject" => Rounding::Reject,
                    _ => return self.err(ErrorKind::Directive, "未知の rounding です"),
                };
                self.leave()?;
            }
            "endian" => {
                let w = self.dot_ident()?;
                self.cfg.endian = match w.as_str() {
                    "little" | "lit" | "le" => Endian::Little,
                    "big" => Endian::Big,
                    _ => return self.err(ErrorKind::Directive, "未知の endian です"),
                };
                self.leave()?;
            }
            "encoding" => {
                self.dot_value()?;
                let w = self.slurp_dotted()?;
                self.cfg.encoding = match w.as_str() {
                    "utf8" => Encoding::Utf8,
                    "utf8-strict" => Encoding::Utf8Strict,
                    "utf8-strict.bom.reject" => Encoding::Utf8StrictBomReject,
                    "utf8-strict.bom.deleteuse" => Encoding::Utf8StrictBomDelete,
                    "utf8-printable" => Encoding::Utf8Printable,
                    "ascii" => Encoding::Ascii,
                    _ => return self.err(ErrorKind::Directive, "未知の encoding です"),
                };
                self.leave()?;
            }
            "unicode_norm" => {
                let w = self.dot_ident()?;
                self.cfg.unicode_norm = match w.as_str() {
                    "off" => UnicodeNorm::Off,
                    "nfc" => UnicodeNorm::Nfc,
                    "nfd" => UnicodeNorm::Nfd,
                    "nfkc" => UnicodeNorm::Nfkc,
                    _ => return self.err(ErrorKind::Directive, "未知の unicode_norm です"),
                };
                self.leave()?;
            }
            "target_arch" => {
                let w = self.dot_ident()?;
                self.cfg.target_arch = match w.as_str() {
                    "64bit" => Arch::Bit64,
                    "32bit" => Arch::Bit32,
                    "wasm" => Arch::Wasm,
                    _ => return self.err(ErrorKind::Directive, "未知の target_arch です"),
                };
                self.leave()?;
            }
            "ban_proto_keys" => {
                self.need(Profile::Sec, "@ban_proto_keys")?;
                self.dot_value()?;
                self.cfg.ban_proto = self.bool_word()?;
                self.leave()?;
            }
            "ban_bidi_controls" => {
                self.need(Profile::Sec, "@ban_bidi_controls")?;
                self.dot_value()?;
                self.cfg.ban_bidi = self.bool_word()?;
                self.leave()?;
            }
            "key_case" => {
                self.need(Profile::Sec, "@key_case")?;
                let w = self.dot_ident()?;
                self.cfg.key_case = match w.as_str() {
                    "sensitive" => KeyCase::Sensitive,
                    "insensitive_deny" => KeyCase::InsensitiveDeny,
                    _ => return self.err(ErrorKind::Directive, "未知の key_case です"),
                };
                self.leave()?;
            }
            "escape_policy" => {
                self.need(Profile::Sec, "@escape_policy")?;
                let w = self.dot_ident()?;
                self.cfg.escape = match w.as_str() {
                    "canonical_decode" | "standard" => EscapePolicy::CanonicalDecode,
                    "no_redundant" => EscapePolicy::NoRedundant,
                    _ => return self.err(ErrorKind::Directive, "未知の escape_policy です"),
                };
                self.leave()?;
            }
            "unpaired_surrogate" => {
                self.need(Profile::Sec, "@unpaired_surrogate")?;
                let w = self.dot_ident()?;
                self.cfg.surrogate = match w.as_str() {
                    "reject" => SurrogatePolicy::Reject,
                    "replace_fffd" => SurrogatePolicy::ReplaceFffd,
                    _ => return self.err(ErrorKind::Directive, "未知の unpaired_surrogate です"),
                };
                self.leave()?;
            }
            "max_depth" => {
                self.dot_value()?;
                if self.at_word("off") {
                    self.cfg.max_depth = None;
                } else {
                    self.cfg.max_depth = Some(self.u32_here()?);
                }
                self.leave()?;
            }
            "max_array_len" => {
                self.dot_value()?;
                self.cfg.max_array_len = Some(self.u32_here()? as usize);
                self.leave()?;
            }
            "max_string_len" => {
                self.dot_value()?;
                self.cfg.max_string_len = Some(self.u32_here()? as usize);
                self.leave()?;
            }
            "max_size" => {
                self.lx.opts.glue_unit = true;
                self.tok2 = None;
                self.dot_value()?;
                if self.at_word("off") {
                    self.cfg.max_size = None;
                } else {
                    let mut text = self.token_text();
                    if self.is_num() && self.peek_glued_word()? {
                        self.bump()?;
                        text.push_str(self.word());
                    }
                    self.cfg.max_size = Some(parse_size(&text).ok_or_else(|| {
                        self.error(ErrorKind::Directive, "max_size の大きさが不正です")
                    })?);
                }
                self.lx.opts.glue_unit = false;
                self.leave()?;
            }
            "canonical" => {
                self.need(Profile::Sec, "@canonical.jcs")?;
                let w = self.dot_ident()?;
                if w != "jcs" {
                    return self.err(ErrorKind::Directive, "@canonical.jcs 以外は未知です");
                }
                self.cfg.canonical = true;
                self.leave()?;
            }
            "stream" => {
                let w = self.dot_ident()?;
                self.cfg.stream = Some(match w.as_str() {
                    "ndjson" => StreamMode::Ndjson,
                    "json_seq" => StreamMode::JsonSeq,
                    _ => return self.err(ErrorKind::Directive, "未知の stream です"),
                });
                self.leave()?;
            }
            "type" => {
                self.parse_type_alias(false)?;
            }
            "deltype" => {
                self.parse_type_alias(true)?;
            }
            "import" => {
                self.parse_import()?;
            }
            "units" => {
                let which = self.dot_ident()?;
                if which != "strict" {
                    return self.err(ErrorKind::Directive, "未知の @units です");
                }
                self.cfg.units_strict = self.dot_bool_or_true()?;
                self.leave()?;
            }
            "allow_env" => {
                self.cfg.allow_env = self.dot_bool_or_true()?;
                self.leave()?;
            }
            "max_anchor_depth" => {
                self.dot_value()?;
                self.cfg.max_anchor_depth = self.u32_here()?;
                self.leave()?;
            }
            "max_alias_expansions" => {
                self.dot_value()?;
                self.cfg.max_alias_expansions = self.u32_here()?;
                self.leave()?;
            }
            "max_range_elems" => {
                self.dot_value()?;
                self.cfg.max_range_elems = self.u32_here()?;
                self.leave()?;
            }
            "diff" => {
                self.cfg.diff = true;
                self.leave()?;
            }
            "compress" => {
                let w = self.dot_ident()?;
                self.cfg.compress = match w.as_str() {
                    "auto" => 255,
                    "none" => 0,
                    "zstd" => 1,
                    "lz4" => 2,
                    "deflate" => 3,
                    _ => return self.err(ErrorKind::Directive, "未知の @compress です"),
                };
                self.leave()?;
            }
            "map_semantics" => {
                let w = self.dot_ident()?;
                self.cfg.map_semantics = match w.as_str() {
                    "isolated" => crate::ast::MapSemantics::Isolated,
                    "host_object" => crate::ast::MapSemantics::HostObject,
                    _ => return self.err(ErrorKind::Directive, "未知の map_semantics です"),
                };
                self.leave()?;
            }
            "bidi_policy" => {
                let w = self.dot_ident()?;
                self.cfg.bidi = match w.as_str() {
                    "keys_only" => crate::ast::BidiPolicy::KeysOnly,
                    "reject_all" => crate::ast::BidiPolicy::RejectAll,
                    "allow" => crate::ast::BidiPolicy::Allow,
                    _ => return self.err(ErrorKind::Directive, "未知の bidi_policy です"),
                };
                self.cfg.ban_bidi = matches!(self.cfg.bidi, crate::ast::BidiPolicy::RejectAll);
                self.sync_lex();
                self.leave()?;
            }
            "brc" => {
                if !in_container {
                    return self.err(ErrorKind::Directive, "@brc はコンテナの中で使います");
                }
                self.parse_brc(brc)?;
            }
            "assert" => {
                if !in_container {
                    return self.err(ErrorKind::Directive, "@assert はコンテナの中で使います");
                }
                self.lx.opts.hyphen = false;
                self.tok2 = None;
                self.bump()?;
                if !self.at(TokKind::LParen) {
                    return self.err(ErrorKind::Parse, "'(' が必要です");
                }
                self.bump()?;
                let expr = self.parse_expr(0)?;
                if !self.at(TokKind::RParen) {
                    return self.err(ErrorKind::Parse, "')' が必要です");
                }
                self.bump()?;
                brc.asserts.push(expr);
                self.done_directive();
            }
            _ => {
                return self.err(
                    ErrorKind::Directive,
                    format!("未知の宣言です: @{name}"),
                );
            }
        }
        Ok(())
    }

    fn parse_brc(&mut self, brc: &mut BrcBuild) -> Result<(), Error> {
        let second = self.dot_ident()?;
        match second.as_str() {
            "as" => {
                self.lx.opts.hyphen = false;
                self.tok2 = None;
                self.bump()?;
                if !self.at(TokKind::Dot) {
                    return self.err(ErrorKind::Directive, "'@brc.as.<型>' の形で書きます");
                }
                self.bump()?;
                brc.ty = Some(self.parse_type()?);
                self.done_directive();
            }
            "immutable" => {
                brc.immutable = true;
                self.leave()?;
            }
            "deimmutable" => {
                brc.immutable = false;
                self.leave()?;
            }
            "logmask" => {
                self.need(Profile::Sec, "@brc.logmask")?;
                brc.logmask = true;
                self.leave()?;
            }
            "derct" => {
                brc.derct = true;
                self.leave()?;
            }
            "closed" => {
                brc.closed = true;
                self.leave()?;
            }
            "unique" => {
                brc.unique = true;
                self.leave()?;
            }
            "ordered" => {
                brc.ordered = true;
                self.leave()?;
            }
            "sorted" => {
                let dir = if self.peek_dot()? {
                    let w = self.dot_ident()?;
                    match w.as_str() {
                        "asc" => SortDir::Asc,
                        "desc" => SortDir::Desc,
                        _ => return self.err(ErrorKind::Directive, "sorted は asc か desc です"),
                    }
                } else {
                    SortDir::Asc
                };
                brc.sorted = Some(dir);
                self.leave()?;
            }
            other => {
                return self.err(
                    ErrorKind::Directive,
                    format!("未知の @brc です: {other}"),
                );
            }
        }
        Ok(())
    }

    fn parse_type_alias(&mut self, delete: bool) -> Result<(), Error> {
        self.bump()?;
        let name = if self.at(TokKind::Dot) {
            self.bump()?;
            self.word_owned()?
        } else {
            self.word_owned()?
        };
        self.bump()?;
        if delete {
            if self.aliases.remove(&name).is_none() {
                return self.err(ErrorKind::Directive, "削除する型エイリアスがありません");
            }
            self.done_directive();
            return Ok(());
        }
        if !self.at(TokKind::Eq) {
            return self.err(ErrorKind::Directive, "'=' が必要です");
        }
        self.lx.opts.hyphen = false;
        self.tok2 = None;
        self.bump()?;
        let ty = self.parse_type()?;
        if self.aliases.contains_key(&name) {
            return self.err(ErrorKind::Directive, "型エイリアスが重複しています");
        }
        self.aliases.insert(name, ty);
        self.done_directive();
        Ok(())
    }

    fn parse_import(&mut self) -> Result<(), Error> {
        self.bump()?;
        if !self.at(TokKind::Dot) {
            return self.err(ErrorKind::Directive, "'@import.\"path\"' の形で書きます");
        }
        self.bump()?;
        let path = self.take_str()?;
        self.bump()?;
        let mut hash = None;
        if self.at_word("sha256") {
            self.bump()?;
            if !self.at(TokKind::Colon) {
                return self.err(ErrorKind::Directive, "sha256: のコロンが必要です");
            }
            self.lx.opts.hex_blob = true;
            self.tok2 = None;
            self.bump()?;
            let hex = self.token_text();
            hash = Some(parse_hex32(&hex).ok_or_else(|| {
                self.error(ErrorKind::Directive, "sha256 は 64 桁の十六進です")
            })?);
            self.lx.opts.hex_blob = false;
            self.bump()?;
        }
        self.load_import(&path, hash)?;
        self.done_directive();
        Ok(())
    }

    fn load_import(&mut self, spec: &str, hash: Option<[u8; 32]>) -> Result<(), Error> {
        let rel = PathBuf::from(spec);
        let full = if rel.is_absolute() {
            rel
        } else {
            self.base_dir.join(rel)
        };
        let canon = std::fs::canonicalize(&full).map_err(|e| {
            Error::at(
                ErrorKind::Io,
                format!("import を読めません: {e}"),
                self.tok.start as usize,
                self.lx.src,
            )
        })?;
        if self.import_stack.iter().any(|p| p == &canon) {
            return self.err(ErrorKind::Directive, "import が循環しています");
        }
        let bytes = std::fs::read(&canon).map_err(|e| {
            Error::bare(ErrorKind::Io, format!("import を読めません: {e}"))
        })?;
        if let Some(expect) = hash {
            if sha256(&bytes) != expect {
                return self.err(ErrorKind::Security, "import の sha256 が一致しません");
            }
        }
        let text = std::str::from_utf8(&bytes).map_err(|_| {
            Error::bare(ErrorKind::Io, "import が UTF-8 ではありません")
        })?;
        let opt = ParseOptions {
            filename: Some(canon.display().to_string()),
            base_dir: canon.parent().map(|p| p.to_path_buf()),
        };
        let mut stack = self.import_stack.clone();
        stack.push(canon);
        let parsed = parse_source_inner(text, &opt, true, &stack)?;
        for (k, v) in parsed.aliases {
            self.aliases.insert(k, v);
        }
        self.used_import = true;
        if parsed.volatile {
            self.volatile = true;
        }
        Ok(())
    }

    fn parse_container(&mut self, object: bool) -> Result<Node, Error> {
        let start = self.tok.start;
        self.depth += 1;
        let limit = self.cfg.max_depth.unwrap_or(HARD_DEPTH).min(HARD_DEPTH);
        if self.depth > limit {
            return self.err(ErrorKind::Limit, "ネストが max_depth を超えています");
        }
        self.bump()?;
        let mut brc = BrcBuild::default();
        let mut entries = Vec::new();
        let mut items = Vec::new();
        loop {
            if self.closes(object) {
                break;
            }
            if self.at_eof() {
                return self.err(ErrorKind::Parse, "コンテナが閉じていません");
            }
            if self.at(TokKind::At) {
                self.parse_directive(true, &mut brc)?;
                if self.at(TokKind::Comma) {
                    self.bump()?;
                }
                continue;
            }
            let inherit = Inherit {
                immutable: brc.immutable,
                logmask: brc.logmask,
            };
            if object && self.at(TokKind::Dot) {
                self.spread_into(&mut entries)?;
                if self.at(TokKind::Comma) {
                    self.bump()?;
                }
                continue;
            }
            if object {
                let key = self.parse_key()?;
                let doc = self.lx.pending_doc.take();
                if self.at(TokKind::Eq) {
                    if self.saw_compat {
                        return self.err(ErrorKind::Parse, "'=' は @compat では使えません");
                    }
                } else if !self.at(TokKind::Colon) {
                    return self.err(ErrorKind::Parse, "':' が必要です");
                }
                self.bump()?;
                let mut value = self.parse_element(inherit)?;
                if value.doc.is_none() {
                    value.doc = doc;
                }
                self.insert_key(&mut entries, key, value)?;
            } else {
                if let Some(max) = self.cfg.max_array_len {
                    if items.len() >= max {
                        return self.err(ErrorKind::Limit, "配列が max_array_len を超えています");
                    }
                }
                items.push(self.parse_element(inherit)?);
            }
            if self.at(TokKind::Comma) {
                self.ensure2()?;
                if self.tok2_closes(object) {
                    if !self.cfg.trailing_comma {
                        return self.err(ErrorKind::Parse, "末尾カンマは許可されていません");
                    }
                    self.bump()?;
                    break;
                }
                self.bump()?;
                continue;
            }
            if self.closes(object) {
                break;
            }
            return self.err(ErrorKind::Parse, "カンマか閉じ括弧が必要です");
        }
        if !self.closes(object) {
            return self.err(ErrorKind::Parse, "コンテナが閉じていません");
        }
        self.bump()?;
        self.depth -= 1;
        let kind = if object {
            NodeKind::Object(entries)
        } else {
            NodeKind::Array(items)
        };
        let mut node = Node::new(kind, self.span_from(start));
        node.elem_ty = brc.ty;
        node.container.unique = brc.unique;
        node.container.sorted = brc.sorted;
        node.container.closed = brc.closed;
        node.container.ordered = brc.ordered;
        node.container.derct = brc.derct;
        node.asserts = brc.asserts;
        Ok(node)
    }

    fn parse_element(&mut self, inherit: Inherit) -> Result<Node, Error> {
        let mut node = self.parse_value_as()?;
        let mut immutable = inherit.immutable;
        let mut mask = if inherit.logmask {
            LogMask::Full
        } else {
            LogMask::None
        };
        let mut default_value: Option<Node> = None;
        loop {
            if self.at_word("with") {
                self.bump()?;
                self.one_modifier(&mut node, &mut immutable, &mut mask, &mut default_value)?;
                while self.comma_then_modifier()? {
                    self.bump()?;
                    self.one_modifier(&mut node, &mut immutable, &mut mask, &mut default_value)?;
                }
                continue;
            }
            if self.comma_then_modifier()? {
                self.bump()?;
                self.one_modifier(&mut node, &mut immutable, &mut mask, &mut default_value)?;
                continue;
            }
            break;
        }
        if (immutable || inherit.immutable) && !self.cfg.can_immutable && immutable {

        }
        node.mods.immutable = immutable;
        node.mods.logmask = mask;
        self.apply_text_ops(&mut node)?;
        if let Some(def) = default_value {
            if matches!(node.kind, NodeKind::Null | NodeKind::Unloaded) {
                let ty = node.ty.clone();
                let mods = node.mods.clone();
                let span = node.span;
                node = def;
                if node.ty.is_none() {
                    node.ty = ty;
                }
                node.mods.immutable = mods.immutable;
                node.mods.logmask = mods.logmask;
                node.mods.deprecated = mods.deprecated.or(node.mods.deprecated);
                node.span = span;
            }
        }
        if let Some(reason) = node.mods.deprecated.clone() {
            self.warnings.push(Warning::at(
                format!("非推奨: {reason}"),
                node.span.start as usize,
                self.lx.src,
            ));
        }
        Ok(node)
    }

    fn one_modifier(
        &mut self,
        node: &mut Node,
        immutable: &mut bool,
        mask: &mut LogMask,
        default_value: &mut Option<Node>,
    ) -> Result<(), Error> {
        if !self.is_word() {
            return self.err(ErrorKind::Parse, "修飾子が必要です");
        }
        let w = self.word().to_string();
        match w.as_str() {
            "immutable" => {
                if !self.cfg.can_immutable {
                    return self.err(ErrorKind::Directive, "immutable は禁止されています");
                }
                *immutable = true;
                self.bump()?;
            }
            "logmask" => {
                self.need(Profile::Sec, "logmask")?;
                self.bump()?;
                if self.at(TokKind::Dot) {
                    self.bump()?;
                    if self.at_word("partial") {
                        self.bump()?;
                        if !self.at(TokKind::Lt) {
                            return self.err(ErrorKind::Parse, "'<' が必要です");
                        }
                        self.bump()?;
                        let n = self.u32_here()?;
                        if n > 255 {
                            return self.err(ErrorKind::Type, "logmask.partial の桁が大きすぎます");
                        }
                        self.bump()?;
                        if !self.at(TokKind::Gt) {
                            return self.err(ErrorKind::Parse, "'>' が必要です");
                        }
                        self.bump()?;
                        *mask = LogMask::Partial(n as u8);
                    } else if self.at_word("hash") {
                        self.bump()?;
                        *mask = LogMask::Hash;
                    } else {
                        return self.err(ErrorKind::Parse, "logmask の指定が不正です");
                    }
                } else {
                    *mask = LogMask::Full;
                }
            }
            "debrc" => {
                self.bump()?;
                if !self.at(TokKind::Dot) {
                    return self.err(ErrorKind::Parse, "debrc.immutable か debrc.logmask です");
                }
                self.bump()?;
                if self.at_word("immutable") {
                    if !self.cfg.can_immutable {
                        return self.err(ErrorKind::Directive, "immutable は禁止されています");
                    }
                    *immutable = false;
                    self.bump()?;
                } else if self.at_word("logmask") {
                    self.need(Profile::Sec, "debrc.logmask")?;
                    *mask = LogMask::None;
                    self.bump()?;
                } else {
                    return self.err(ErrorKind::Parse, "未知の debrc です");
                }
            }
            "trim" => {
                node.mods.transforms.push(Transform::Trim);
                self.bump()?;
            }
            "to_lower" => {
                node.mods.transforms.push(Transform::Lower);
                self.bump()?;
            }
            "to_upper" => {
                node.mods.transforms.push(Transform::Upper);
                self.bump()?;
            }
            "deprecated" => {
                self.bump()?;
                if !self.at(TokKind::LParen) {
                    return self.err(ErrorKind::Parse, "'(' が必要です");
                }
                self.bump()?;
                let reason = self.take_str()?;
                self.bump()?;
                if !self.at(TokKind::RParen) {
                    return self.err(ErrorKind::Parse, "')' が必要です");
                }
                self.bump()?;
                node.mods.deprecated = Some(reason);
            }
            "default" => {
                self.bump()?;
                if !self.at(TokKind::LParen) {
                    return self.err(ErrorKind::Parse, "'(' が必要です");
                }
                self.bump()?;
                let v = self.parse_value_as()?;
                if !self.at(TokKind::RParen) {
                    return self.err(ErrorKind::Parse, "')' が必要です");
                }
                self.bump()?;
                *default_value = Some(v);
            }
            _ => return self.err(ErrorKind::Parse, format!("未知の修飾子です: {w}")),
        }
        Ok(())
    }

    fn parse_value_as(&mut self) -> Result<Node, Error> {
        let mut node = self.parse_value_atom()?;
        while self.at(TokKind::QMarkQMark) {
            self.bump()?;
            let alt = self.parse_value_atom()?;
            if matches!(node.kind, NodeKind::Null) {
                node = alt;
            }
        }
        Ok(node)
    }

    fn parse_value_atom(&mut self) -> Result<Node, Error> {
        if self.at_word("null") {
            return self.parse_null();
        }
        let mut node = self.parse_atom()?;
        if self.at_word("as") {
            self.bump()?;
            if self.is_word() && !self.tok.sep {
                return self.err(ErrorKind::Parse, "as と型名の間に空白が必要です");
            }
            node.ty = Some(self.parse_type()?);
        } else if self.is_word() {
            let w = self.word();
            if w.starts_with("as") && w != "as" {
                return self.err(ErrorKind::Parse, "as と型名は離して書いてください");
            }
        }
        Ok(node)
    }

    fn parse_null(&mut self) -> Result<Node, Error> {
        let start = self.tok.start;
        self.bump()?;
        let mut ty = None;
        let mut typed_null = false;
        if self.at(TokKind::Dot) {
            self.bump()?;
            ty = Some(self.parse_type()?);
            typed_null = true;
        }
        let mut reason = None;
        if typed_null && self.at(TokKind::LParen) {
            self.bump()?;
            let r = if matches!(self.tok.kind, TokKind::Str(_)) {
                let s = self.take_str()?;
                self.bump()?;
                s
            } else if self.is_word() {
                let s = self.word().to_string();
                self.bump()?;
                s
            } else {
                return self.err(ErrorKind::Parse, "欠損理由が必要です");
            };
            if !matches!(
                r.as_str(),
                "unknown" | "redacted" | "not_applicable" | "pending"
            ) {
                return self.err(ErrorKind::Parse, "未知の欠損理由です");
            }
            if !self.at(TokKind::RParen) {
                return self.err(ErrorKind::Parse, "')' が必要です");
            }
            self.bump()?;
            reason = Some(r);
        }
        if self.at_word("as") {
            if ty.is_some() {
                return self.err(ErrorKind::Parse, "null.T と as は同時に書けません");
            }
            self.bump()?;
            if self.is_word() && !self.tok.sep {
                return self.err(ErrorKind::Parse, "as と型名の間に空白が必要です");
            }
            ty = Some(self.parse_type()?);
        }
        let mut node = Node::new(NodeKind::Null, self.span_from(start));
        node.ty = ty;
        node.typed_null = typed_null;
        node.null_reason = reason;
        Ok(node)
    }

    fn parse_atom(&mut self) -> Result<Node, Error> {
        let start = self.tok.start;
        if self.at(TokKind::Semi) {
            return self.parse_gen();
        }
        if self.at(TokKind::Dollar) {
            return self.parse_env();
        }
        if self.at(TokKind::Amp) {
            return self.parse_anchor();
        }
        if self.at(TokKind::Star) {
            return self.parse_alias();
        }
        if matches!(self.tok.kind, TokKind::Tagged(_, _)) {
            return self.parse_tagged();
        }
        if self.at(TokKind::LBrace) {
            return self.parse_container(true);
        }
        if self.at(TokKind::LBrack) {
            return self.parse_container(false);
        }
        if matches!(self.tok.kind, TokKind::Str(_)) {
            let s = self.take_str()?;
            let end = self.tok.end;
            self.bump()?;
            return Ok(Node::new(NodeKind::Str(s), Span::new(start, end)));
        }
        if self.at(TokKind::Minus) || self.at(TokKind::Plus) {
            return self.parse_signed(start);
        }
        if matches!(self.tok.kind, TokKind::Num(_) | TokKind::NumUnit(_, _)) {
            let node = self.take_number(false, start)?;
            return self.maybe_range(node);
        }
        if self.at_word("true") {
            self.bump()?;
            return Ok(Node::new(NodeKind::Bool(true), self.span_from(start)));
        }
        if self.at_word("false") {
            self.bump()?;
            return Ok(Node::new(NodeKind::Bool(false), self.span_from(start)));
        }
        if self.at_word("NaN") {
            if !self.cfg.nan {
                return self.err(ErrorKind::Parse, "NaN は許可されていません");
            }
            self.bump()?;
            return Ok(Node::new(
                NodeKind::FloatSpecial { neg: false, nan: true },
                self.span_from(start),
            ));
        }
        if self.at_word("Infinity") {
            if !self.cfg.inf {
                return self.err(ErrorKind::Parse, "Infinity は許可されていません");
            }
            self.bump()?;
            return Ok(Node::new(
                NodeKind::FloatSpecial {
                    neg: false,
                    nan: false,
                },
                self.span_from(start),
            ));
        }
        self.err(ErrorKind::Parse, "値が必要です")
    }

    fn parse_gen(&mut self) -> Result<Node, Error> {
        let start = self.tok.start;
        self.bump()?;
        if !self.is_word() {
            return self.err(ErrorKind::Parse, "生成名が必要です");
        }
        let name = self.word_owned()?;
        self.bump()?;
        let mut args = Vec::new();
        if self.at(TokKind::Lt) {
            self.bump()?;
            if !self.at(TokKind::Gt) {
                loop {
                    args.push(self.parse_gen_arg()?);
                    if self.at(TokKind::Comma) {
                        self.bump()?;
                        if self.at(TokKind::Gt) {
                            if !self.cfg.trailing_comma {
                                return self.err(
                                    ErrorKind::Parse,
                                    "生成の末尾カンマは許可されていません",
                                );
                            }
                            break;
                        }
                        continue;
                    }
                    break;
                }
            }
            if !self.at(TokKind::Gt) {
                return self.err(ErrorKind::Parse, "'>' が必要です");
            }
            self.bump()?;
        }
        match crate::gens::eval(&name, args, self.span_from(start)) {
            Ok(out) => {
                if out.volatile {
                    self.volatile = true;
                }
                Ok(out.node)
            }
            Err(msg) => Err(Error::at(
                ErrorKind::Parse,
                msg,
                start as usize,
                self.lx.src,
            )),
        }
    }

    fn parse_gen_arg(&mut self) -> Result<GenArg, Error> {
        if self.is_word() {
            let w = self.word().to_string();
            if w == "crypt" {
                self.ensure2()?;
                if matches!(
                    self.tok2.as_ref().unwrap().kind,
                    TokKind::Comma | TokKind::Gt
                ) {
                    self.bump()?;
                    return Ok(GenArg::Crypt);
                }
            }
            if w == "s" {
                self.ensure2()?;
                if matches!(self.tok2.as_ref().unwrap().kind, TokKind::Minus) {
                    self.bump()?;
                    self.bump()?;
                    let node = if self.at(TokKind::LParen) {
                        self.bump()?;
                        let node = self.parse_value_as()?;
                        if !self.at(TokKind::RParen) {
                            return self.err(ErrorKind::Parse, "')' が必要です");
                        }
                        self.bump()?;
                        node
                    } else {
                        self.parse_atom()?
                    };
                    return Ok(GenArg::Seed(node));
                }
            }
            self.ensure2()?;
            if matches!(
                self.tok2.as_ref().unwrap().kind,
                TokKind::Comma | TokKind::Gt
            ) && !matches!(
                w.as_str(),
                "true" | "false" | "null" | "NaN" | "Infinity"
            ) {
                let start = self.tok.start;
                self.bump()?;
                return Ok(GenArg::Value(Node::new(
                    NodeKind::Str(w),
                    self.span_from(start),
                )));
            }
        }
        Ok(GenArg::Value(self.parse_value_as()?))
    }

    fn parse_signed(&mut self, start: u32) -> Result<Node, Error> {
        let neg = self.at(TokKind::Minus);
        if !neg && !self.cfg.plus {
            return self.err(ErrorKind::Parse, "単項 + は許可されていません");
        }
        self.bump()?;
        if self.tok.sep {
            return self.err(ErrorKind::Lex, "符号と値の間に空白は置けません");
        }
        if self.at_word("Infinity") {
            if !self.cfg.inf {
                return self.err(ErrorKind::Parse, "Infinity は許可されていません");
            }
            self.bump()?;
            return Ok(Node::new(
                NodeKind::FloatSpecial { neg, nan: false },
                self.span_from(start),
            ));
        }
        if !matches!(self.tok.kind, TokKind::Num(_) | TokKind::NumUnit(_, _)) {
            return self.err(ErrorKind::Parse, "符号の後は数値が必要です");
        }
        let node = self.take_number(neg, start)?;
        self.maybe_range(node)
    }

    fn take_number(&mut self, neg: bool, start: u32) -> Result<Node, Error> {
        let unit = match &self.tok.kind {
            TokKind::NumUnit(_, u) => Some(u.clone()),
            _ => None,
        };
        let lit = self.take_num()?;
        let end = self.tok.end;
        self.bump()?;
        let kind = match lit {
            NumLit::Int(n) => {
                let n = if neg { n.neg() } else { n };
                NodeKind::Int(n)
            }
            NumLit::Dec(d) => {
                let mut d = d.with_neg(neg);
                if self.cfg.norm_neg_zero {
                    d = d.cleared_neg_zero();
                }
                NodeKind::Dec(d)
            }
        };
        let mut node = Node::new(kind, Span::new(start, end));
        node.unit = unit;
        Ok(node)
    }

    fn parse_key(&mut self) -> Result<String, Error> {
        if matches!(self.tok.kind, TokKind::Str(_)) {
            let s = self.take_str()?;
            self.bump()?;
            if self.key_bidi_banned() && has_bidi(&s) {
                return self.err(ErrorKind::Security, "キーに双方向制御文字があります");
            }
            return Ok(s);
        }
        if self.cfg.unquoted && self.is_word() {
            let s = self.word().to_string();
            self.bump()?;
            return Ok(s);
        }
        self.err(ErrorKind::Parse, "オブジェクトのキーが必要です")
    }

    fn insert_key(&mut self, entries: &mut Vec<(String, Node)>, key: String, value: Node) -> Result<(), Error> {
        if self.cfg.ban_proto && is_proto(&key) {
            return self.err(
                ErrorKind::Security,
                format!("プロトタイプ汚染につながるキーは拒否します: {key}"),
            );
        }
        if self.cfg.key_case == KeyCase::InsensitiveDeny
            && entries.iter().any(|(k, _)| k.eq_ignore_ascii_case(&key) && k != &key)
        {
            return self.err(
                ErrorKind::Security,
                "大文字小文字だけが違うキーは拒否します",
            );
        }
        if let Some(idx) = entries.iter().position(|(k, _)| k == &key) {
            match self.cfg.dup_keys {
                DupKeys::Deny => return self.err(ErrorKind::Parse, "キーが重複しています"),
                DupKeys::First => return Ok(()),
                DupKeys::Overwrite => {
                    entries[idx].1 = value;
                    return Ok(());
                }
            }
        }
        entries.push((key, value));
        Ok(())
    }

    fn parse_type(&mut self) -> Result<TypeExpr, Error> {
        self.parse_or_type()
    }

    fn parse_or_type(&mut self) -> Result<TypeExpr, Error> {
        let first = self.parse_and_type()?;
        if !self.at_word("or") {
            return Ok(first);
        }
        let mut xs = vec![first];
        while self.at_word("or") {
            self.bump()?;
            xs.push(self.parse_and_type()?);
        }
        Ok(TypeExpr::Or(xs))
    }

    fn parse_and_type(&mut self) -> Result<TypeExpr, Error> {
        let first = self.parse_unary_type()?;
        if !self.at_word("and") {
            return Ok(first);
        }
        let mut xs = vec![first];
        while self.at_word("and") {
            self.bump()?;
            xs.push(self.parse_unary_type()?);
        }
        Ok(TypeExpr::And(xs))
    }

    fn parse_unary_type(&mut self) -> Result<TypeExpr, Error> {
        let mut t = self.parse_primary_type()?;
        if self.at(TokKind::QMark) {
            self.bump()?;
            t = TypeExpr::Optional(Box::new(t));
        }
        Ok(t)
    }

    fn parse_primary_type(&mut self) -> Result<TypeExpr, Error> {
        if self.at(TokKind::LParen) {
            self.bump()?;
            let t = self.parse_type()?;
            if !self.at(TokKind::RParen) {
                return self.err(ErrorKind::Parse, "')' が必要です");
            }
            self.bump()?;
            return Ok(t);
        }
        if !self.is_word() && !matches!(self.tok.kind, TokKind::Word) {

        }
        if !self.is_word() {
            return self.err(ErrorKind::Parse, "型名が必要です");
        }
        let name = self.word().to_string();
        self.bump()?;
        let args = if self.at(TokKind::Lt) {
            self.parse_type_args(&name)?
        } else {
            Vec::new()
        };
        Ok(TypeExpr::Name { name, args })
    }

    fn parse_type_args(&mut self, name: &str) -> Result<Vec<TypeArg>, Error> {
        self.bump()?;
        if name == "range" && (self.at(TokKind::LBrack) || self.at(TokKind::LParen)) {
            let iv = self.parse_interval()?;
            if !self.at(TokKind::Gt) {
                return self.err(ErrorKind::Parse, "'>' が必要です");
            }
            self.bump()?;
            return Ok(vec![TypeArg::Interval(iv)]);
        }
        let mut args = Vec::new();
        if !self.at(TokKind::Gt) {
            loop {
                args.push(self.parse_arg()?);
                if self.at(TokKind::Comma) {
                    self.bump()?;
                    if self.at(TokKind::Gt) {
                        return self.err(ErrorKind::Parse, "型引数の末尾カンマは使えません");
                    }
                    continue;
                }
                break;
            }
        }
        if !self.at(TokKind::Gt) {
            return self.err(ErrorKind::Parse, "'>' が必要です");
        }
        self.bump()?;
        Ok(args)
    }

    fn parse_arg(&mut self) -> Result<TypeArg, Error> {
        if self.at(TokKind::Minus) || self.at(TokKind::Plus) || self.is_num() {
            return Ok(TypeArg::Dec(self.parse_signed_dec()?));
        }
        if matches!(self.tok.kind, TokKind::Str(_)) {
            let s = self.take_str()?;
            self.bump()?;
            return Ok(TypeArg::Str(s));
        }
        if self.at(TokKind::LBrack) {
            return Ok(TypeArg::List(self.parse_arg_list()?));
        }
        if self.at_word("true") {
            self.bump()?;
            return Ok(TypeArg::Bool(true));
        }
        if self.at_word("false") {
            self.bump()?;
            return Ok(TypeArg::Bool(false));
        }
        if self.at_word("null") {
            self.bump()?;
            return Ok(TypeArg::Null);
        }
        Ok(TypeArg::Type(self.parse_type()?))
    }

    fn parse_arg_list(&mut self) -> Result<Vec<TypeArg>, Error> {
        self.bump()?;
        let mut xs = Vec::new();
        if !self.at(TokKind::RBrack) {
            loop {
                xs.push(self.parse_arg()?);
                if self.at(TokKind::Comma) {
                    self.bump()?;
                    if self.at(TokKind::RBrack) {
                        break;
                    }
                    continue;
                }
                break;
            }
        }
        if !self.at(TokKind::RBrack) {
            return self.err(ErrorKind::Parse, "']' が必要です");
        }
        self.bump()?;
        Ok(xs)
    }

    fn parse_interval(&mut self) -> Result<Interval, Error> {
        let lo_incl = self.at(TokKind::LBrack);
        self.bump()?;
        let lo = self.parse_bound()?;
        if !self.at(TokKind::Comma) {
            return self.err(ErrorKind::Parse, "区間にはカンマが必要です");
        }
        self.bump()?;
        let hi = self.parse_bound()?;
        let hi_incl = if self.at(TokKind::RBrack) {
            true
        } else if self.at(TokKind::RParen) {
            false
        } else {
            return self.err(ErrorKind::Parse, "区間の閉じ括弧が必要です");
        };
        self.bump()?;
        Ok(Interval {
            lo_incl,
            hi_incl,
            lo,
            hi,
        })
    }

    fn parse_bound(&mut self) -> Result<Bound, Error> {
        if self.at_word("_") {
            self.bump()?;
            return Ok(Bound::Inf);
        }
        Ok(Bound::Dec(self.parse_signed_dec()?))
    }

    fn parse_signed_dec(&mut self) -> Result<Decimal, Error> {
        let neg = if self.at(TokKind::Minus) {
            self.bump()?;
            if self.tok.sep {
                return self.err(ErrorKind::Lex, "符号と数値の間に空白は置けません");
            }
            true
        } else if self.at(TokKind::Plus) {
            if !self.cfg.plus {
                return self.err(ErrorKind::Parse, "単項 + は許可されていません");
            }
            self.bump()?;
            if self.tok.sep {
                return self.err(ErrorKind::Lex, "符号と数値の間に空白は置けません");
            }
            false
        } else {
            false
        };
        let lit = self.take_num()?;
        self.bump()?;
        Ok(match lit {
            NumLit::Int(n) => {
                let n = if neg { n.neg() } else { n };
                Decimal::from_bigint(&n)
            }
            NumLit::Dec(d) => d.with_neg(neg),
        })
    }

    fn parse_expr(&mut self, depth: u32) -> Result<Expr, Error> {
        if depth > 32 {
            return self.err(ErrorKind::Assert, "表明式が深すぎます");
        }
        self.parse_or_expr(depth)
    }

    fn parse_or_expr(&mut self, depth: u32) -> Result<Expr, Error> {
        let mut left = self.parse_and_expr(depth)?;
        while self.at(TokKind::OrOr) {
            self.bump()?;
            let right = self.parse_and_expr(depth)?;
            left = Expr::Binary {
                op: BinOp::Or,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_and_expr(&mut self, depth: u32) -> Result<Expr, Error> {
        let mut left = self.parse_cmp_expr(depth)?;
        while self.at(TokKind::AndAnd) {
            self.bump()?;
            let right = self.parse_cmp_expr(depth)?;
            left = Expr::Binary {
                op: BinOp::And,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_cmp_expr(&mut self, depth: u32) -> Result<Expr, Error> {
        let left = self.parse_sum(depth)?;
        let op = if self.at(TokKind::EqEq) {
            BinOp::Eq
        } else if self.at(TokKind::NotEq) {
            BinOp::Ne
        } else if self.at(TokKind::Lt) {
            BinOp::Lt
        } else if self.at(TokKind::Le) {
            BinOp::Le
        } else if self.at(TokKind::Gt) {
            BinOp::Gt
        } else if self.at(TokKind::Ge) {
            BinOp::Ge
        } else {
            return Ok(left);
        };
        self.bump()?;
        let right = self.parse_sum(depth)?;
        Ok(Expr::Binary {
            op,
            left: Box::new(left),
            right: Box::new(right),
        })
    }

    fn parse_sum(&mut self, depth: u32) -> Result<Expr, Error> {
        let mut left = self.parse_prod(depth)?;
        loop {
            let op = if self.at(TokKind::Plus) {
                BinOp::Add
            } else if self.at(TokKind::Minus) {
                BinOp::Sub
            } else {
                break;
            };
            self.bump()?;
            let right = self.parse_prod(depth)?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_prod(&mut self, depth: u32) -> Result<Expr, Error> {
        let mut left = self.parse_unary_expr(depth)?;
        loop {
            let op = if self.at(TokKind::Star) {
                BinOp::Mul
            } else if self.at(TokKind::Slash) {
                BinOp::Div
            } else {
                break;
            };
            self.bump()?;
            let right = self.parse_unary_expr(depth)?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_unary_expr(&mut self, depth: u32) -> Result<Expr, Error> {
        if self.at(TokKind::Bang) {
            self.bump()?;
            return Ok(Expr::Unary {
                not: true,
                neg: false,
                expr: Box::new(self.parse_unary_expr(depth + 1)?),
            });
        }
        if self.at(TokKind::Minus) {
            self.bump()?;
            return Ok(Expr::Unary {
                not: false,
                neg: true,
                expr: Box::new(self.parse_unary_expr(depth + 1)?),
            });
        }
        self.parse_primary_expr(depth)
    }

    fn parse_primary_expr(&mut self, depth: u32) -> Result<Expr, Error> {
        if self.at(TokKind::LParen) {
            self.bump()?;
            let e = self.parse_expr(depth + 1)?;
            if !self.at(TokKind::RParen) {
                return self.err(ErrorKind::Parse, "')' が必要です");
            }
            self.bump()?;
            return Ok(e);
        }
        if matches!(self.tok.kind, TokKind::Str(_)) {
            let s = self.take_str()?;
            self.bump()?;
            return Ok(Expr::Str(s));
        }
        if self.is_num() || self.at(TokKind::Minus) || self.at(TokKind::Plus) {
            let d = self.parse_signed_dec()?;
            return Ok(Expr::Num(d));
        }
        if self.at_word("true") {
            self.bump()?;
            return Ok(Expr::Bool(true));
        }
        if self.at_word("false") {
            self.bump()?;
            return Ok(Expr::Bool(false));
        }
        if self.at_word("null") {
            self.bump()?;
            return Ok(Expr::Null);
        }
        if self.is_word() {
            return self.parse_path();
        }
        self.err(ErrorKind::Parse, "表明式が必要です")
    }

    fn parse_path(&mut self) -> Result<Expr, Error> {
        let mut segs = vec![Seg::Key(self.word().to_string())];
        self.bump()?;
        loop {
            if self.at(TokKind::Dot) {
                self.bump()?;
                if !self.is_word() {
                    return self.err(ErrorKind::Parse, "フィールド名が必要です");
                }
                segs.push(Seg::Key(self.word().to_string()));
                self.bump()?;
            } else if self.at(TokKind::LBrack) {
                self.bump()?;
                let n = self.u32_here()? as usize;
                self.bump()?;
                if !self.at(TokKind::RBrack) {
                    return self.err(ErrorKind::Parse, "']' が必要です");
                }
                self.bump()?;
                segs.push(Seg::Index(n));
            } else {
                break;
            }
        }
        if segs.len() > 16 {
            return self.err(ErrorKind::Assert, "表明のパスが長すぎます");
        }
        Ok(Expr::Path(segs))
    }

    fn apply_text_ops(&self, node: &mut Node) -> Result<(), Error> {
        if node.mods.transforms.is_empty() {
            return Ok(());
        }
        if !matches!(node.kind, NodeKind::Str(_)) {
            return self.err(
                ErrorKind::Type,
                "trim / to_lower / to_upper は文字列にだけ使えます",
            );
        }
        if let NodeKind::Str(s) = &mut node.kind {
            for op in &node.mods.transforms {
                match op {
                    Transform::Trim => *s = s.trim().to_string(),
                    Transform::Lower => *s = s.to_lowercase(),
                    Transform::Upper => *s = s.to_uppercase(),
                }
            }
        }
        Ok(())
    }

    fn optional_bool(&mut self, default: bool) -> Result<bool, Error> {

        if !self.raw_dot_ahead() {
            return Ok(default);
        }
        self.bump()?;
        self.bump()?;
        self.bool_word()
    }

    fn raw_dot_ahead(&self) -> bool {
        let b = self.lx.src.as_bytes();
        let mut i = self.lx.i;
        while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r') {
            i += 1;
        }
        b.get(i) == Some(&b'.')
    }

    fn bool_word(&self) -> Result<bool, Error> {
        if self.at_word("true") {
            Ok(true)
        } else if self.at_word("false") {
            Ok(false)
        } else {
            self.err(ErrorKind::Directive, "true または false が必要です")
        }
    }

    fn dot_ident(&mut self) -> Result<String, Error> {
        self.bump()?;
        if !self.at(TokKind::Dot) {
            return self.err(ErrorKind::Directive, "'.' が必要です");
        }
        self.bump()?;
        self.word_owned()
    }

    fn dot_value(&mut self) -> Result<(), Error> {
        self.bump()?;
        if !self.at(TokKind::Dot) {
            return self.err(ErrorKind::Directive, "'.' が必要です");
        }
        self.bump()?;
        Ok(())
    }

    fn slurp_dotted(&mut self) -> Result<String, Error> {
        if !self.is_word() && !self.is_num() {
            return self.err(ErrorKind::Directive, "値が必要です");
        }
        let mut s = self.token_text();
        while self.peek_dot()? {
            self.bump()?;
            self.bump()?;
            if !self.is_word() && !self.is_num() {
                return self.err(ErrorKind::Directive, "値が必要です");
            }
            s.push('.');
            s.push_str(&self.token_text());
        }
        Ok(s)
    }

    fn comma_then_modifier(&mut self) -> Result<bool, Error> {
        if !self.at(TokKind::Comma) {
            return Ok(false);
        }
        self.ensure2()?;
        Ok(self.tok_is_modifier(self.tok2.as_ref().unwrap()))
    }

    fn tok_is_modifier(&self, tok: &Tok) -> bool {
        if !matches!(tok.kind, TokKind::Word) {
            return false;
        }
        let w = &self.lx.src[tok.start as usize..tok.end as usize];
        matches!(
            w,
            "immutable"
                | "logmask"
                | "trim"
                | "to_lower"
                | "to_upper"
                | "deprecated"
                | "default"
                | "debrc"
        )
    }

    fn leave(&mut self) -> Result<(), Error> {

        if let Some(t) = self.tok2.take() {
            self.lx.i = t.start as usize;
        }
        self.sync_lex();
        self.bump()
    }

    fn done_directive(&mut self) {
        self.sync_lex();
    }

    fn sync_lex(&mut self) {
        let glue = self.lx.opts.glue_unit;
        let hex_blob = self.lx.opts.hex_blob;
        self.lx.opts = LexOpts::from_cfg(&self.cfg);
        self.lx.opts.glue_unit = glue;
        self.lx.opts.hex_blob = hex_blob;
        self.tok2 = None;
    }

    fn bump(&mut self) -> Result<(), Error> {
        if let Some(next) = self.tok2.take() {
            self.tok = next;
        } else {
            self.tok = self.lx.next()?;
        }
        Ok(())
    }

    fn ensure2(&mut self) -> Result<(), Error> {
        if self.tok2.is_none() {
            self.tok2 = Some(self.lx.next()?);
        }
        Ok(())
    }

    fn peek_dot(&mut self) -> Result<bool, Error> {
        self.ensure2()?;
        Ok(matches!(self.tok2.as_ref().unwrap().kind, TokKind::Dot))
    }

    fn peek_glued_word(&mut self) -> Result<bool, Error> {
        self.ensure2()?;
        let t = self.tok2.as_ref().unwrap();
        Ok(matches!(t.kind, TokKind::Word) && !t.sep)
    }

    fn at(&self, kind: TokKind) -> bool {
        std::mem::discriminant(&self.tok.kind) == std::mem::discriminant(&kind)
    }

    fn at_eof(&self) -> bool {
        matches!(self.tok.kind, TokKind::Eof)
    }

    fn closes(&self, object: bool) -> bool {
        if object {
            self.at(TokKind::RBrace)
        } else {
            self.at(TokKind::RBrack)
        }
    }

    fn tok2_closes(&self, object: bool) -> bool {
        match self.tok2.as_ref().map(|t| &t.kind) {
            Some(TokKind::RBrace) if object => true,
            Some(TokKind::RBrack) if !object => true,
            _ => false,
        }
    }

    fn is_word(&self) -> bool {
        matches!(self.tok.kind, TokKind::Word)
    }

    fn at_word(&self, s: &str) -> bool {
        self.is_word() && self.word() == s
    }

    fn is_num(&self) -> bool {
        matches!(self.tok.kind, TokKind::Num(_))
    }

    fn word(&self) -> &str {
        &self.lx.src[self.tok.start as usize..self.tok.end as usize]
    }

    fn word_owned(&self) -> Result<String, Error> {
        if !self.is_word() {
            return self.err(ErrorKind::Directive, "識別子が必要です");
        }
        Ok(self.word().to_string())
    }

    fn token_text(&self) -> String {
        self.lx.src[self.tok.start as usize..self.tok.end as usize].to_string()
    }

    fn u32_here(&self) -> Result<u32, Error> {
        let text = self.token_text().replace('_', "");
        if !self.is_num() {
            return self.err(ErrorKind::Parse, "数値が必要です");
        }
        text.parse::<u32>()
            .map_err(|_| self.error(ErrorKind::Parse, "数が大きすぎます"))
    }

    fn take_str(&mut self) -> Result<String, Error> {
        match std::mem::replace(&mut self.tok.kind, TokKind::Eof) {
            TokKind::Str(s) => Ok(s),
            other => {
                self.tok.kind = other;
                self.err(ErrorKind::Parse, "文字列が必要です")
            }
        }
    }

    fn take_num(&mut self) -> Result<NumLit, Error> {
        match std::mem::replace(&mut self.tok.kind, TokKind::Eof) {
            TokKind::Num(n) | TokKind::NumUnit(n, _) => Ok(n),
            other => {
                self.tok.kind = other;
                self.err(ErrorKind::Parse, "数値が必要です")
            }
        }
    }

    fn key_bidi_banned(&self) -> bool {
        self.cfg.ban_bidi || matches!(self.cfg.bidi, crate::ast::BidiPolicy::KeysOnly)
    }

    fn dot_bool_or_true(&mut self) -> Result<bool, Error> {
        self.ensure2()?;
        if matches!(self.tok2.as_ref().map(|t| &t.kind), Some(TokKind::Dot)) {
            self.dot_value()?;
            self.bool_word()
        } else {
            Ok(true)
        }
    }

    fn maybe_range(&mut self, start_node: Node) -> Result<Node, Error> {
        if !self.at(TokKind::Dot) {
            return Ok(start_node);
        }
        self.ensure2()?;
        if !matches!(self.tok2.as_ref().map(|t| &t.kind), Some(TokKind::Dot)) {
            return Ok(start_node);
        }
        let span = start_node.span;
        self.bump()?;
        self.bump()?;
        let inclusive = if self.at(TokKind::Eq) {
            self.bump()?;
            true
        } else {
            false
        };
        let end_node = if self.at(TokKind::Minus) {
            self.parse_signed(self.tok.start)?
        } else if matches!(self.tok.kind, TokKind::Num(_) | TokKind::NumUnit(_, _)) {
            self.take_number(false, self.tok.start)?
        } else {
            return self.err(ErrorKind::Parse, "レンジの終端が必要です");
        };
        let mut step = 1i64;
        if self.at_word("step") {
            self.bump()?;
            let step_node = if self.at(TokKind::Minus) {
                self.parse_signed(self.tok.start)?
            } else if matches!(self.tok.kind, TokKind::Num(_)) {
                self.take_number(false, self.tok.start)?
            } else {
                return self.err(ErrorKind::Parse, "step の値が必要です");
            };
            step = step_node
                .as_i64()
                .ok_or_else(|| self.error(ErrorKind::Parse, "step は整数です"))?;
        }
        if step == 0 {
            return self.err(ErrorKind::Parse, "step は 0 にできません");
        }
        let start = start_node
            .as_i64()
            .ok_or_else(|| self.error(ErrorKind::Parse, "レンジは整数です"))?;
        let end = end_node
            .as_i64()
            .ok_or_else(|| self.error(ErrorKind::Parse, "レンジは整数です"))?;
        let mut items = Vec::new();
        let mut cur = start;
        loop {
            let done = if step > 0 {
                if inclusive { cur > end } else { cur >= end }
            } else if inclusive {
                cur < end
            } else {
                cur <= end
            };
            if done {
                break;
            }
            if items.len() as u32 >= self.cfg.max_range_elems {
                return self.err(ErrorKind::Limit, "レンジが max_range_elems を超えています");
            }
            let mut n = Node::new(NodeKind::Int(crate::num::BigInt::from_i64(cur)), span);
            n.unit = start_node.unit.clone();
            items.push(n);
            cur = cur
                .checked_add(step)
                .ok_or_else(|| self.error(ErrorKind::Limit, "レンジが桁あふれしました"))?;
        }
        let mut node = Node::new(NodeKind::Array(items), span);
        node.container.synthetic = true;
        Ok(node)
    }

    fn parse_tagged(&mut self) -> Result<Node, Error> {
        let start = self.tok.start;
        let (tag, body) = match std::mem::replace(&mut self.tok.kind, TokKind::Eof) {
            TokKind::Tagged(tag, body) => (tag, body),
            other => {
                self.tok.kind = other;
                return self.err(ErrorKind::Parse, "タグ付き文字列が必要です");
            }
        };
        let end = self.tok.end;
        self.bump()?;
        let span = Span::new(start, end);
        match tag.as_str() {
            "d" => {
                if body.is_empty() || body.matches('.').count() > 1 {
                    return self.err(ErrorKind::Parse, "d\"\" の小数が不正です");
                }
                let dec = crate::num::Decimal::from_plain(&body)
                    .map_err(|_| self.error(ErrorKind::Parse, "d\"\" の小数が不正です"))?;
                Ok(Node::new(NodeKind::Dec(dec), span))
            }
            "t" => {
                crate::text::check_string("rfc3339", &body)
                    .map_err(|_| self.error(ErrorKind::Parse, "t\"\" は RFC 3339 ではありません"))?;
                Ok(Node::new(NodeKind::Str(body), span))
            }
            "dur" => {
                if !is_short_duration(&body) {
                    crate::text::check_string("duration", &body).map_err(|_| {
                        self.error(ErrorKind::Parse, "dur\"\" の期間が不正です")
                    })?;
                }
                Ok(Node::new(NodeKind::Str(body), span))
            }
            "hex" => {
                let cleaned: String = body.chars().filter(|c| *c != '_').collect();
                if cleaned.len() % 2 != 0 || !cleaned.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return self.err(ErrorKind::Parse, "hex\"\" は偶数桁の十六進です");
                }
                Ok(Node::new(NodeKind::Str(cleaned), span))
            }
            "b64" => {
                crate::text::check_string("base64", &body)
                    .map_err(|_| self.error(ErrorKind::Parse, "b64\"\" が不正です"))?;
                Ok(Node::new(NodeKind::Str(body), span))
            }
            "re" => {
                crate::re::Regex::compile(&body)
                    .map_err(|_| self.error(ErrorKind::Parse, "re\"\" の正規表現が不正です"))?;
                Ok(Node::new(NodeKind::Str(body), span))
            }
            "u" => {
                if !is_uuid(&body) {
                    return self.err(ErrorKind::Parse, "u\"\" は UUID ではありません");
                }
                Ok(Node::new(NodeKind::Str(body.to_ascii_lowercase()), span))
            }
            "ulid" => {
                if !is_ulid(&body) {
                    return self.err(ErrorKind::Parse, "ulid\"\" は ULID ではありません");
                }
                Ok(Node::new(NodeKind::Str(body.to_ascii_uppercase()), span))
            }
            "ipv4" => {
                if body.parse::<std::net::Ipv4Addr>().is_err() {
                    return self.err(ErrorKind::Parse, "ipv4\"\" が不正です");
                }
                Ok(Node::new(NodeKind::Str(body), span))
            }
            "ipv6" => {
                if body.parse::<std::net::Ipv6Addr>().is_err() {
                    return self.err(ErrorKind::Parse, "ipv6\"\" が不正です");
                }
                Ok(Node::new(NodeKind::Str(body), span))
            }
            "email" => {
                if !is_email(&body) {
                    return self.err(ErrorKind::Parse, "email\"\" が不正です");
                }
                Ok(Node::new(NodeKind::Str(body), span))
            }
            "semver" => {
                if !is_semver(&body) {
                    return self.err(ErrorKind::Parse, "semver\"\" が不正です");
                }
                Ok(Node::new(NodeKind::Str(body), span))
            }
            "sha256" => {
                if body.len() != 64 || !body.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return self.err(ErrorKind::Parse, "sha256\"\" は 64 桁の十六進です");
                }
                Ok(Node::new(NodeKind::Str(body.to_ascii_lowercase()), span))
            }
            "color" => {
                if !is_color(&body) {
                    return self.err(ErrorKind::Parse, "color\"\" は #rgb か #rrggbb です");
                }
                Ok(Node::new(NodeKind::Str(body.to_ascii_lowercase()), span))
            }
            _ => self.err(ErrorKind::Parse, "未知のタグです"),
        }
    }

    fn parse_env(&mut self) -> Result<Node, Error> {
        if !self.cfg.allow_env {
            return self.err(ErrorKind::Directive, "$env は @allow_env.true が必要です");
        }
        let start = self.tok.start;
        self.bump()?;
        if !self.at_word("env") {
            return self.err(ErrorKind::Parse, "$env が必要です");
        }
        self.bump()?;
        if !self.at(TokKind::LParen) {
            return self.err(ErrorKind::Parse, "'(' が必要です");
        }
        self.bump()?;
        if !matches!(self.tok.kind, TokKind::Str(_)) {
            return self.err(ErrorKind::Parse, "環境変数名は文字列です");
        }
        let name = self.take_str()?;
        self.bump()?;
        let mut default = None;
        if self.at(TokKind::Comma) {
            self.bump()?;
            default = Some(Box::new(self.parse_value_as()?));
        }
        if !self.at(TokKind::RParen) {
            return self.err(ErrorKind::Parse, "')' が必要です");
        }
        self.bump()?;
        Ok(Node::new(
            NodeKind::Env { name, default },
            self.span_from(start),
        ))
    }

    fn parse_anchor(&mut self) -> Result<Node, Error> {
        self.bump()?;
        if !self.is_word() {
            return self.err(ErrorKind::Parse, "アンカー名が必要です");
        }
        let name = self.word().to_string();
        self.bump()?;
        if self.defining.iter().any(|n| n == &name) {
            return self.err(ErrorKind::Parse, "アンカーが循環しています");
        }
        self.defining.push(name.clone());
        let before = self.alias_expansions;
        let depth_before = self.alias_depth_seen;
        self.alias_depth_seen = 0;
        let node = self.parse_atom()?;
        let depth = self.alias_depth_seen.saturating_add(1);
        self.alias_depth_seen = depth_before.max(depth);
        self.defining.pop();
        let added = self.alias_expansions.saturating_sub(before);
        if depth > self.cfg.max_anchor_depth {
            return self.err(ErrorKind::Limit, "アンカー深度が上限を超えています");
        }
        let weight = added.saturating_add(1);
        self.anchors.insert(
            name,
            Anchor {
                node: node.clone(),
                depth,
                weight,
            },
        );
        Ok(node)
    }

    fn parse_alias(&mut self) -> Result<Node, Error> {
        self.bump()?;
        if !self.is_word() {
            return self.err(ErrorKind::Parse, "エイリアス名が必要です");
        }
        let name = self.word().to_string();
        self.bump()?;
        if self.defining.iter().any(|n| n == &name) {
            return self.err(ErrorKind::Parse, "アンカーが循環しています");
        }
        let Some(anchor) = self.anchors.get(&name) else {
            return self.err(ErrorKind::Parse, format!("未知のアンカーです: {name}"));
        };
        if anchor.depth > self.cfg.max_anchor_depth {
            return self.err(ErrorKind::Limit, "アンカー深度が上限を超えています");
        }
        self.alias_depth_seen = self.alias_depth_seen.max(anchor.depth);
        self.alias_expansions = self.alias_expansions.saturating_add(anchor.weight);
        if self.alias_expansions > self.cfg.max_alias_expansions {
            return self.err(ErrorKind::Limit, "エイリアス展開が上限を超えています");
        }
        Ok(anchor.node.clone())
    }

    fn spread_into(&mut self, entries: &mut Vec<(String, Node)>) -> Result<(), Error> {
        for _ in 0..3 {
            if !self.at(TokKind::Dot) {
                return self.err(ErrorKind::Parse, "'...' が必要です");
            }
            self.bump()?;
        }
        let node = self.parse_alias()?;
        let NodeKind::Object(src) = node.kind else {
            return self.err(ErrorKind::Parse, "スプレッドにはオブジェクトが必要です");
        };
        for (k, v) in src {
            self.insert_key(entries, k, v)?;
        }
        Ok(())
    }

    fn apply_patch_block(&mut self, root: &mut Node) -> Result<(), Error> {
        self.bump()?;
        if !self.at(TokKind::LBrace) {
            return self.err(ErrorKind::Parse, "'{' が必要です");
        }
        self.bump()?;
        while !self.at(TokKind::RBrace) {
            if self.at_eof() {
                return self.err(ErrorKind::Parse, "patch が閉じていません");
            }
            if !self.is_word() {
                return self.err(ErrorKind::Parse, "set / del / append が必要です");
            }
            let op = self.word().to_string();
            self.bump()?;
            if !matches!(self.tok.kind, TokKind::Str(_)) {
                return self.err(ErrorKind::Parse, "patch の対象は文字列です");
            }
            let path = self.take_str()?;
            self.bump()?;
            match op.as_str() {
                "del" => patch_del(root, &path)?,
                "set" | "append" => {
                    if !self.at(TokKind::Eq) {
                        return self.err(ErrorKind::Parse, "'=' が必要です");
                    }
                    self.bump()?;
                    let value = self.parse_element(Inherit::default())?;
                    if op == "set" {
                        patch_set(root, &path, value)?;
                    } else {
                        patch_append(root, &path, value)?;
                    }
                }
                _ => return self.err(ErrorKind::Parse, "未知の patch 操作です"),
            }
            if self.at(TokKind::Semi) {
                self.bump()?;
            }
        }
        self.bump()?;
        Ok(())
    }

    fn span_from(&self, start: u32) -> Span {
        Span::new(start, self.tok.start)
    }

    fn need(&self, profile: Profile, what: &str) -> Result<(), Error> {
        if self.cfg.profile.allows(profile) {
            Ok(())
        } else {
            self.err(
                ErrorKind::Directive,
                format!("プロファイル {} では {what} を使えません", self.cfg.profile.label()),
            )
        }
    }

    fn err<T>(&self, kind: ErrorKind, msg: impl Into<String>) -> Result<T, Error> {
        Err(self.error(kind, msg))
    }

    fn error(&self, kind: ErrorKind, msg: impl Into<String>) -> Error {
        Error::at(kind, msg, self.tok.start as usize, self.lx.src)
    }
}

fn is_uuid(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 36 {
        return false;
    }
    for (i, c) in b.iter().enumerate() {
        if matches!(i, 8 | 13 | 18 | 23) {
            if *c != b'-' {
                return false;
            }
        } else if !c.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

fn is_ulid(s: &str) -> bool {
    s.len() == 26
        && s.bytes().all(|c| {
            matches!(c, b'0'..=b'9' | b'A'..=b'H' | b'J'..=b'K' | b'M'..=b'N' | b'P'..=b'T' | b'V'..=b'Z' | b'a'..=b'h' | b'j'..=b'k' | b'm'..=b'n' | b'p'..=b't' | b'v'..=b'z')
        })
}

fn is_email(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !s.bytes().any(|c| c.is_ascii_whitespace())
}

fn is_semver(s: &str) -> bool {
    let core = s.split(['-', '+']).next().unwrap_or("");
    let mut parts = core.split('.');
    let ok = |p: Option<&str>| p.is_some_and(|x| !x.is_empty() && x.bytes().all(|c| c.is_ascii_digit()));
    ok(parts.next()) && ok(parts.next()) && ok(parts.next()) && parts.next().is_none()
}

fn is_color(s: &str) -> bool {
    let Some(hex) = s.strip_prefix('#') else {
        return false;
    };
    (hex.len() == 3 || hex.len() == 6) && hex.bytes().all(|c| c.is_ascii_hexdigit())
}

fn is_short_duration(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() {
        return false;
    }
    let mut i = 0;
    let mut any = false;
    while i < b.len() {
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return false;
        }
        let unit_at = i;
        while i < b.len() && b[i].is_ascii_alphabetic() {
            i += 1;
        }
        if i == unit_at {
            return false;
        }
        let unit = &s[unit_at..i];
        if !matches!(unit, "ns" | "us" | "ms" | "s" | "m" | "h" | "d") {
            return false;
        }
        any = true;
    }
    any
}

fn patch_key(path: &str) -> &str {
    path.strip_prefix('/').unwrap_or(path)
}

fn patch_set(root: &mut Node, path: &str, value: Node) -> Result<(), Error> {
    let key = patch_key(path).to_string();
    let NodeKind::Object(es) = &mut root.kind else {
        return Err(Error::bare(ErrorKind::Parse, "patch の対象はオブジェクトです"));
    };
    if let Some((_, slot)) = es.iter_mut().find(|(k, _)| k == &key) {
        *slot = value;
    } else {
        es.push((key, value));
    }
    Ok(())
}

fn patch_del(root: &mut Node, path: &str) -> Result<(), Error> {
    let key = patch_key(path);
    let NodeKind::Object(es) = &mut root.kind else {
        return Err(Error::bare(ErrorKind::Parse, "patch の対象はオブジェクトです"));
    };
    es.retain(|(k, _)| k != key);
    Ok(())
}

fn patch_append(root: &mut Node, path: &str, value: Node) -> Result<(), Error> {
    let key = patch_key(path).to_string();
    let NodeKind::Object(es) = &mut root.kind else {
        return Err(Error::bare(ErrorKind::Parse, "patch の対象はオブジェクトです"));
    };
    if let Some((_, slot)) = es.iter_mut().find(|(k, _)| k == &key) {
        let NodeKind::Array(xs) = &mut slot.kind else {
            return Err(Error::bare(ErrorKind::Parse, "append の対象は配列です"));
        };
        xs.push(value);
    } else {
        es.push((key, Node::new(NodeKind::Array(vec![value]), Span::new(0, 0))));
    }
    Ok(())
}

fn is_proto(key: &str) -> bool {
    matches!(key, "__proto__" | "constructor" | "prototype")
}

fn parse_size(s: &str) -> Option<usize> {
    let dig_end = s
        .find(|c: char| !c.is_ascii_digit() && c != '_')
        .unwrap_or(s.len());
    if dig_end == 0 {
        return None;
    }
    let digits: String = s[..dig_end].chars().filter(|c| *c != '_').collect();
    let unit = &s[dig_end..];
    let n: u128 = digits.parse().ok()?;
    let mul: u128 = match unit.to_ascii_uppercase().as_str() {
        "" | "B" => 1,
        "KB" | "K" => 1024,
        "MB" | "M" => 1024 * 1024,
        "GB" | "G" => 1024 * 1024 * 1024,
        _ => return None,
    };
    usize::try_from(n.checked_mul(mul)?).ok()
}

fn contains_flashjson_syntax(src: &str) -> bool {
    let b = src.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                if b.get(i + 1) == Some(&b'"') && b.get(i + 2) == Some(&b'"') {
                    i += 3;
                    while i + 2 < b.len()
                        && !(b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"')
                    {
                        i += 1;
                    }
                    i = (i + 3).min(b.len());
                } else {
                    i = skip_quoted(b, i, b'"');
                }
            }
            b'\'' => i = skip_quoted(b, i, b'\''),
            b'r' if matches!(b.get(i + 1), Some(&b'"') | Some(&b'#')) => {
                i = skip_raw(b, i);
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                i += 2;
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(b.len());
            }
            b'@' | b';' | b'$' | b'&' => return true,
            b'?' if b.get(i + 1) == Some(&b'?') => return true,
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let s = i;
                i += 1;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                if &src[s..i] == "as" {
                    return true;
                }
            }
            _ => i += 1,
        }
    }
    false
}

fn skip_quoted(b: &[u8], mut i: usize, quote: u8) -> usize {
    i += 1;
    while i < b.len() {
        if b[i] == b'\\' {
            i = (i + 2).min(b.len());
            continue;
        }
        if b[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    b.len()
}

fn skip_raw(b: &[u8], mut i: usize) -> usize {
    i += 1;
    let mut hashes = 0usize;
    while b.get(i) == Some(&b'#') {
        hashes += 1;
        i += 1;
    }
    if b.get(i) != Some(&b'"') {
        return i;
    }
    i += 1;
    while i < b.len() {
        if b[i] == b'"' {
            let mut ok = true;
            for k in 0..hashes {
                if b.get(i + 1 + k) != Some(&b'#') {
                    ok = false;
                    break;
                }
            }
            if ok {
                return (i + 1 + hashes).min(b.len());
            }
        }
        i += 1;
    }
    b.len()
}
