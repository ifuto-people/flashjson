use crate::ast::UnicodeNorm;

pub fn normalize(s: &str, mode: UnicodeNorm) -> String {
    if mode == UnicodeNorm::Off || s.is_ascii() {
        return s.to_string();
    }
    match mode {
        UnicodeNorm::Off => s.to_string(),
        UnicodeNorm::Nfd => decompose(s, false),
        UnicodeNorm::Nfc => compose(&decompose(s, false)),
        UnicodeNorm::Nfkc => compose(&decompose(s, true)),
    }
}

fn decompose(s: &str, compat: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if compat {
            if let Some(folded) = fold_compat(ch) {
                out.push(folded);
                continue;
            }
        }
        if let Some((l, v, t)) = hangul_indices(ch) {
            out.push(char::from_u32(0x1100 + l).unwrap());
            out.push(char::from_u32(0x1161 + v).unwrap());
            if t > 0 {
                out.push(char::from_u32(0x11A7 + t).unwrap());
            }
            continue;
        }
        if let Some((base, mark)) = kana_decompose(ch) {
            out.push(base);
            out.push(mark);
            continue;
        }
        out.push(ch);
    }
    out
}

fn compose(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if i + 1 < chars.len() {
            if let Some(h) = compose_hangul_seq(&chars[i..]) {
                out.push(h.0);
                i += h.1;
                continue;
            }
            if let Some(c) = compose_kana(chars[i], chars[i + 1]) {
                out.push(c);
                i += 2;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn fold_compat(ch: char) -> Option<char> {
    let u = ch as u32;
    if (0xFF01..=0xFF5E).contains(&u) {
        return char::from_u32(u - 0xFEE0);
    }
    if u == 0x3000 {
        return Some(' ');
    }
    None
}

const L_COUNT: u32 = 19;
const V_COUNT: u32 = 21;
const T_COUNT: u32 = 28;
const N_COUNT: u32 = V_COUNT * T_COUNT;
const S_BASE: u32 = 0xAC00;
const S_COUNT: u32 = L_COUNT * N_COUNT;

fn hangul_indices(ch: char) -> Option<(u32, u32, u32)> {
    let u = ch as u32;
    if !(S_BASE..S_BASE + S_COUNT).contains(&u) {
        return None;
    }
    let s = u - S_BASE;
    let l = s / N_COUNT;
    let v = (s % N_COUNT) / T_COUNT;
    let t = s % T_COUNT;
    Some((l, v, t))
}

fn compose_hangul_seq(chars: &[char]) -> Option<(char, usize)> {
    let l = chars.first().copied()? as u32;
    if !(0x1100..0x1100 + L_COUNT).contains(&l) {

        let u = l;
        if (S_BASE..S_BASE + S_COUNT).contains(&u) {
            if chars.len() > 1 {
                let t = chars[1] as u32;
                if (0x11A8..0x11C3).contains(&t) {
                    let s = u - S_BASE;
                    if s % T_COUNT == 0 {
                        let composed = S_BASE + s + (t - 0x11A7);
                        return char::from_u32(composed).map(|c| (c, 2));
                    }
                }
            }
        }
        return None;
    }
    if chars.len() < 2 {
        return None;
    }
    let v = chars[1] as u32;
    if !(0x1161..0x1161 + V_COUNT).contains(&v) {
        return None;
    }
    let mut t = 0u32;
    let mut used = 2;
    if chars.len() > 2 {
        let tc = chars[2] as u32;
        if (0x11A7..0x11A7 + T_COUNT).contains(&tc) && tc != 0x11A7 {
            t = tc - 0x11A7;
            used = 3;
        }
    }
    let s = (l - 0x1100) * N_COUNT + (v - 0x1161) * T_COUNT + t;
    char::from_u32(S_BASE + s).map(|c| (c, used))
}

fn kana_decompose(ch: char) -> Option<(char, char)> {
    let u = ch as u32;

    for (base, mark, composed) in KANA {
        if *composed == ch {
            return Some((*base, *mark));
        }
    }
    let _ = u;
    None
}

fn compose_kana(base: char, mark: char) -> Option<char> {
    KANA.iter()
        .find(|(b, m, _)| *b == base && *m == mark)
        .map(|(_, _, c)| *c)
}

const DAKU: char = '\u{3099}';
const HAN: char = '\u{309A}';

const KANA: &[(char, char, char)] = &[
    ('か', DAKU, 'が'),
    ('き', DAKU, 'ぎ'),
    ('く', DAKU, 'ぐ'),
    ('け', DAKU, 'げ'),
    ('こ', DAKU, 'ご'),
    ('さ', DAKU, 'ざ'),
    ('し', DAKU, 'じ'),
    ('す', DAKU, 'ず'),
    ('せ', DAKU, 'ぜ'),
    ('そ', DAKU, 'ぞ'),
    ('た', DAKU, 'だ'),
    ('ち', DAKU, 'ぢ'),
    ('つ', DAKU, 'づ'),
    ('て', DAKU, 'で'),
    ('と', DAKU, 'ど'),
    ('は', DAKU, 'ば'),
    ('ひ', DAKU, 'び'),
    ('ふ', DAKU, 'ぶ'),
    ('へ', DAKU, 'べ'),
    ('ほ', DAKU, 'ぼ'),
    ('は', HAN, 'ぱ'),
    ('ひ', HAN, 'ぴ'),
    ('ふ', HAN, 'ぷ'),
    ('へ', HAN, 'ぺ'),
    ('ほ', HAN, 'ぽ'),
    ('う', DAKU, 'ゔ'),
    ('カ', DAKU, 'ガ'),
    ('キ', DAKU, 'ギ'),
    ('ク', DAKU, 'グ'),
    ('ケ', DAKU, 'ゲ'),
    ('コ', DAKU, 'ゴ'),
    ('サ', DAKU, 'ザ'),
    ('シ', DAKU, 'ジ'),
    ('ス', DAKU, 'ズ'),
    ('セ', DAKU, 'ゼ'),
    ('ソ', DAKU, 'ゾ'),
    ('タ', DAKU, 'ダ'),
    ('チ', DAKU, 'ヂ'),
    ('ツ', DAKU, 'ヅ'),
    ('テ', DAKU, 'デ'),
    ('ト', DAKU, 'ド'),
    ('ハ', DAKU, 'バ'),
    ('ヒ', DAKU, 'ビ'),
    ('フ', DAKU, 'ブ'),
    ('ヘ', DAKU, 'ベ'),
    ('ホ', DAKU, 'ボ'),
    ('ハ', HAN, 'パ'),
    ('ヒ', HAN, 'ピ'),
    ('フ', HAN, 'プ'),
    ('ヘ', HAN, 'ペ'),
    ('ホ', HAN, 'ポ'),
    ('ウ', DAKU, 'ヴ'),
];
