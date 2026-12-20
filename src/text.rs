

use crate::data::{iban_length, is_iso3166_alpha2, is_iso4217};
use crate::re::Regex;

pub fn check_string(kind: &str, s: &str) -> Result<(), &'static str> {
    let ok = match kind {
        "char" => s.chars().count() == 1,
        "ascii_char" => s.len() == 1 && is_ascii_visible(s),
        "grapheme" => grapheme_count(s) == 1,
        "string" | "str" => true,
        "nonempty_string" => !s.is_empty(),
        "ascii" => is_ascii_visible(s),
        "cstring" => !s.chars().any(|c| c == '\0'),
        "printable_string" => is_printable_asn(s),
        "ia5_string" => s.bytes().all(|b| (1..128).contains(&b)),
        "numeric_string" => !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit() || b == b' '),
        "regex" => Regex::compile(s).is_ok(),
        "semver" => is_semver(s),
        "calver" => is_calver(s),
        "slug" => is_slug(s),
        "oid" => is_oid(s),
        "json_pointer" => is_json_pointer(s),
        "json_path" => is_json_path(s),
        "bcp47" => is_bcp47(s),
        "iso3166_1" => is_iso3166_alpha2(s),
        "iso4217" => is_iso4217(s),
        "e164" => is_e164(s),
        "iban" => is_iban(s),
        "isbn" => is_isbn(s),
        "issn" => is_issn(s),
        "hex" => is_hex_even(s),
        "base64" => decode_base64(s, false).is_some(),
        "base64url" => decode_base64(s, true).is_some(),
        "base32" => decode_base32(s).is_some(),
        "base58" => decode_base58(s).is_some(),
        "bcd" => is_bcd(s),
        "sha256" | "blake3" => is_hex_len(s, 64),
        "sha512" => is_hex_len(s, 128),
        "uuid" => uuid_version(s, None),
        "uuid_v4" => uuid_version(s, Some(4)),
        "uuid_v6" => uuid_version(s, Some(6)),
        "uuid_v7" => uuid_version(s, Some(7)),
        "ulid" => is_ulid(s),
        "nanoid" => is_nanoid(s),
        "ksuid" => is_ksuid(s),
        "objectid" => is_hex_len(s, 24),
        "pg_lsn" => is_pg_lsn(s),
        "ipv4" => is_ipv4(s),
        "ipv6" => is_ipv6(s),
        "ip" => is_ipv4(s) || is_ipv6(s),
        "cidr" => is_cidr(s),
        "inet" => is_inet(s),
        "mac_addr" => is_mac(s, 6),
        "mac_addr8" => is_mac(s, 8),
        "url" | "uri" => is_url(s),
        "urn" => {
            let t = s.strip_prefix("urn:").or_else(|| s.strip_prefix("URN:"));
            t.is_some_and(|r| !r.is_empty() && !r.chars().any(char::is_whitespace))
        }
        "domain" => is_domain(s),
        "email" => is_email(s),
        "jwt" => is_jwt(s),
        "mime" => is_mime(s),
        "unix_path" => is_unix_path(s),
        "win_path" => is_win_path(s),
        "filepath" => is_unix_path(s) || is_win_path(s),
        "date" => is_date(s),
        "time" | "time32" | "time64" => is_time(s),
        "rfc3339" | "rfc3339_nano" | "datetime" => is_rfc3339(s),
        "duration" => is_duration(s),
        "interval_ym" => is_interval_ym(s),
        "interval_ds" => is_interval_ds(s),
        "iso8601_interval" => is_iso_interval(s),
        "iso8601_repeat" => is_iso_repeat(s),
        "timezone" => is_timezone(s),
        "cron" => is_cron(s),
        "geohash" => is_geohash(s),
        "wkt" => is_wkt(s),
        "color_hex" => is_color_hex(s),
        "rational" => is_rational(s),
        _ => return Err("未知の文字列型です"),
    };
    if ok {
        Ok(())
    } else {
        Err("文字列が型の形式に合いません")
    }
}

pub fn known_string_type(kind: &str) -> bool {
    matches!(
        kind,
        "char" | "ascii_char" | "grapheme" | "string" | "str" | "nonempty_string" | "ascii"
            | "cstring" | "printable_string" | "ia5_string" | "numeric_string" | "regex"
            | "semver" | "calver" | "slug" | "oid" | "json_pointer" | "json_path" | "bcp47"
            | "iso3166_1" | "iso4217" | "e164" | "iban" | "isbn" | "issn" | "hex" | "base64"
            | "base64url" | "base32" | "base58" | "bcd" | "sha256" | "sha512" | "blake3"
            | "uuid" | "uuid_v4" | "uuid_v6" | "uuid_v7" | "ulid" | "nanoid" | "ksuid"
            | "objectid" | "pg_lsn" | "ipv4" | "ipv6" | "ip" | "cidr" | "inet" | "mac_addr"
            | "mac_addr8" | "url" | "uri" | "urn" | "domain" | "email" | "jwt" | "mime"
            | "unix_path" | "win_path" | "filepath" | "date" | "time" | "time32" | "time64"
            | "rfc3339" | "rfc3339_nano" | "datetime" | "duration" | "interval_ym"
            | "interval_ds" | "iso8601_interval" | "iso8601_repeat" | "timezone" | "cron"
            | "geohash" | "wkt" | "color_hex" | "rational"
    )
}

pub fn string_profile_core(kind: &str) -> bool {
    matches!(kind, "string" | "str")
}

fn is_ascii_visible(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| (0x20..0x7f).contains(&b))
}

fn grapheme_count(s: &str) -> usize {
    let cs: Vec<char> = s.chars().collect();
    if cs.is_empty() {
        return 0;
    }
    let mut n = 0usize;
    let mut i = 0usize;
    while i < cs.len() {
        n += 1;
        i += 1;
        while i < cs.len() && grapheme_extend(cs[i - 1], cs[i]) {
            i += 1;
        }
    }
    n
}

fn grapheme_extend(prev: char, cur: char) -> bool {
    if prev == '\u{200D}' || cur == '\u{200D}' {
        return true;
    }
    if matches!(cur, '\u{FE0E}' | '\u{FE0F}' | '\u{3099}' | '\u{309A}') {
        return true;
    }
    if ('\u{1F3FB}'..='\u{1F3FF}').contains(&cur) {
        return true;
    }
    if ('\u{0300}'..='\u{036F}').contains(&cur)
        || ('\u{1AB0}'..='\u{1AFF}').contains(&cur)
        || ('\u{1DC0}'..='\u{1DFF}').contains(&cur)
        || ('\u{20D0}'..='\u{20FF}').contains(&cur)
    {
        return true;
    }
    is_regional(prev) && is_regional(cur)
}

fn is_regional(c: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
}

fn is_printable_asn(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| {
            matches!(
                c,
                'A'..='Z'
                    | 'a'..='z'
                    | '0'..='9'
                    | ' '
                    | '\''
                    | '('
                    | ')'
                    | '+'
                    | ','
                    | '-'
                    | '.'
                    | '/'
                    | ':'
                    | '='
                    | '?'
            )
        })
}

fn is_semver(s: &str) -> bool {
    let (core, rest) = match s.split_once('-') {
        Some((c, r)) => (c, Some(r)),
        None => match s.split_once('+') {
            Some((c, _)) => (c, None),
            None => (s, None),
        },
    };
    let core = core.split('+').next().unwrap_or(core);
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 || !parts.iter().all(|p| is_num_ident(p)) {
        return false;
    }
    if let Some(rest) = rest {
        let pre = rest.split('+').next().unwrap_or(rest);
        if pre.is_empty() || !pre.split('.').all(is_semver_id) {
            return false;
        }
    }
    if let Some((_, build)) = s.split_once('+') {
        if build.is_empty() || !build.split('.').all(is_semver_id) {
            return false;
        }
    }
    true
}

fn is_num_ident(s: &str) -> bool {
    !s.is_empty()
        && s.bytes().all(|b| b.is_ascii_digit())
        && !(s.len() > 1 && s.starts_with('0'))
}

fn is_semver_id(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn is_calver(s: &str) -> bool {
    let p: Vec<&str> = s.split('.').collect();
    if p.len() < 3 || p.len() > 4 {
        return false;
    }
    let Ok(y) = p[0].parse::<i32>() else {
        return false;
    };
    if !(1000..=9999).contains(&y) {
        return false;
    }
    let Ok(month) = p[1].parse::<u32>() else {
        return false;
    };
    let Ok(day) = p[2].parse::<u32>() else {
        return false;
    };
    (1..=12).contains(&month) && day >= 1 && day <= days_in_month(y, month)
}

fn is_slug(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && !s.ends_with('-')
        && !s.contains("--")
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_oid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    if parts.len() < 2 {
        return false;
    }
    let arcs: Vec<u128> = match parts.iter().map(|p| p.parse().ok()).collect() {
        Some(v) => v,
        None => return false,
    };
    if parts.iter().any(|p| p.len() > 1 && p.starts_with('0')) {
        return false;
    }
    if arcs[0] > 2 {
        return false;
    }
    if arcs[0] < 2 && arcs[1] > 39 {
        return false;
    }
    true
}

fn is_json_pointer(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    if !s.starts_with('/') {
        return false;
    }
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'~' {
            if i + 1 >= b.len() || (b[i + 1] != b'0' && b[i + 1] != b'1') {
                return false;
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    true
}

fn is_json_path(s: &str) -> bool {
    if !s.starts_with('$') {
        return false;
    }
    let b = s.as_bytes();
    let mut i = 1;
    while i < b.len() {
        match b[i] {
            b'.' => {
                i += 1;
                if i < b.len() && b[i] == b'.' {
                    i += 1;
                }
                if i >= b.len() || !(b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'*' || b[i] == b'[') {
                    if b.get(i) == Some(&b'[') {
                        continue;
                    }
                    return false;
                }
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'*') {
                    i += 1;
                }
            }
            b'[' => {
                i += 1;
                let start = i;
                while i < b.len() && b[i] != b']' {
                    i += 1;
                }
                if i >= b.len() || start == i {
                    return false;
                }
                let inner = &s[start..i];
                let ok = inner == "*"
                    || inner.bytes().all(|c| c.is_ascii_digit())
                    || (inner.starts_with('\'') && inner.ends_with('\'') && inner.len() >= 2)
                    || (inner.starts_with('"') && inner.ends_with('"') && inner.len() >= 2);
                if !ok {
                    return false;
                }
                i += 1;
            }
            _ => return false,
        }
    }
    true
}

fn is_bcp47(s: &str) -> bool {
    if s.is_empty() || s.len() > 32 || s.starts_with('-') || s.ends_with('-') {
        return false;
    }
    let parts: Vec<&str> = s.split('-').collect();
    if parts.is_empty() || !(2..=8).contains(&parts[0].len()) {
        return false;
    }
    parts.iter().all(|p| !p.is_empty() && p.len() <= 8 && p.chars().all(|c| c.is_ascii_alphanumeric()))
}

fn is_e164(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3
        && b.len() <= 16
        && b[0] == b'+'
        && b[1] != b'0'
        && b[1..].iter().all(|c| c.is_ascii_digit())
}

fn is_iban(s: &str) -> bool {
    let compact: String = s.chars().filter(|c| *c != ' ').collect();
    let up = compact.to_ascii_uppercase();
    if up.len() < 5 || !up.chars().all(|c| c.is_ascii_alphanumeric()) {
        return false;
    }
    let cc = &up[..2];
    let Some(len) = iban_length(cc) else {
        return false;
    };
    if up.len() != len {
        return false;
    }
    let rearranged = format!("{}{}", &up[4..], &up[..4]);
    let mut rem = 0u32;
    for c in rearranged.chars() {
        let digits = if c.is_ascii_digit() {
            vec![c as u8 - b'0']
        } else if c.is_ascii_uppercase() {
            let v = (c as u8 - b'A') as u32 + 10;
            vec![(v / 10) as u8, (v % 10) as u8]
        } else {
            return false;
        };
        for d in digits {
            rem = (rem * 10 + u32::from(d)) % 97;
        }
    }
    rem == 1
}

fn is_isbn(s: &str) -> bool {
    let raw: String = s.chars().filter(|c| *c != '-' && *c != ' ').collect();
    match raw.len() {
        10 => isbn10(&raw),
        13 => isbn13(&raw),
        _ => false,
    }
}

fn isbn10(s: &str) -> bool {
    let b = s.as_bytes();
    if !b[..9].iter().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let mut sum = 0u32;
    for (i, c) in b.iter().enumerate() {
        let d = if i == 9 && (*c == b'X' || *c == b'x') {
            10
        } else if c.is_ascii_digit() {
            u32::from(c - b'0')
        } else {
            return false;
        };
        sum += d * (10 - i as u32);
    }
    sum % 11 == 0
}

fn isbn13(s: &str) -> bool {
    if !s.bytes().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let mut sum = 0u32;
    for (i, c) in s.bytes().enumerate() {
        let d = u32::from(c - b'0');
        sum += d * if i % 2 == 0 { 1 } else { 3 };
    }
    sum % 10 == 0
}

fn is_issn(s: &str) -> bool {
    let raw: String = s.chars().filter(|c| *c != '-').collect();
    if raw.len() != 8 {
        return false;
    }
    let b = raw.as_bytes();
    if !b[..7].iter().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let mut sum = 0u32;
    for (i, c) in b.iter().enumerate() {
        let d = if i == 7 && (*c == b'X' || *c == b'x') {
            10
        } else if c.is_ascii_digit() {
            u32::from(c - b'0')
        } else {
            return false;
        };
        sum += d * (8 - i as u32);
    }
    sum % 11 == 0
}

fn is_hex_even(s: &str) -> bool {
    !s.is_empty() && s.len() % 2 == 0 && s.bytes().all(|c| c.is_ascii_hexdigit())
}

fn is_hex_len(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|c| c.is_ascii_hexdigit())
}

fn decode_base64(s: &str, url: bool) -> Option<Vec<u8>> {
    let filtered: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if filtered.is_empty() {
        return Some(Vec::new());
    }
    let mut vals = Vec::new();
    for c in filtered.chars() {
        if c == '=' {
            vals.push(None);
            continue;
        }
        vals.push(Some(b64_val(c, url)?));
    }
    if vals.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::new();
    for chunk in vals.chunks(4) {
        let (a, b) = (chunk[0]?, chunk[1]?);
        out.push((a << 2) | (b >> 4));
        if let Some(c) = chunk[2] {
            out.push((b << 4) | (c >> 2));
            if let Some(d) = chunk[3] {
                out.push((c << 6) | d);
            } else if chunk[3].is_some() {
                return None;
            }
        } else if chunk[2].is_some() || chunk[3].is_some() {
            return None;
        }
    }
    Some(out)
}

fn b64_val(c: char, url: bool) -> Option<u8> {
    Some(match c {
        'A'..='Z' => c as u8 - b'A',
        'a'..='z' => c as u8 - b'a' + 26,
        '0'..='9' => c as u8 - b'0' + 52,
        '+' if !url => 62,
        '/' if !url => 63,
        '-' if url => 62,
        '_' if url => 63,
        _ => return None,
    })
}

fn decode_base32(s: &str) -> Option<Vec<u8>> {
    let filtered: String = s.chars().filter(|c| !c.is_whitespace() && *c != '=').collect();
    if filtered.is_empty() {
        return Some(Vec::new());
    }
    let mut buf = 0u32;
    let mut bits = 0;
    let mut out = Vec::new();
    for c in filtered.chars() {
        let v = match c.to_ascii_uppercase() {
            'A'..='Z' => c.to_ascii_uppercase() as u8 - b'A',
            '2'..='7' => c as u8 - b'2' + 26,
            _ => return None,
        };
        buf = (buf << 5) | u32::from(v);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn decode_base58(s: &str) -> Option<Vec<u8>> {
    const A: &[u8] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    if s.is_empty() {
        return Some(Vec::new());
    }
    let mut digits = vec![0u8];
    for c in s.chars() {
        let v = A.iter().position(|&x| x == c as u8)? as u32;
        let mut carry = v;
        for d in digits.iter_mut().rev() {
            carry += u32::from(*d) * 58;
            *d = (carry & 0xff) as u8;
            carry >>= 8;
        }
        while carry > 0 {
            digits.insert(0, (carry & 0xff) as u8);
            carry >>= 8;
        }
    }
    Some(digits)
}

fn is_bcd(s: &str) -> bool {
    let t = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
    !t.is_empty()
        && t.len() % 2 == 0
        && t.chars().all(|c| c.is_ascii_hexdigit())
        && t.chars().all(|c| {
            let d = c.to_digit(16).unwrap();
            d <= 9
        })
}

fn uuid_version(s: &str, version: Option<u8>) -> bool {
    let raw: String = s.chars().filter(|c| *c != '-').collect();
    if raw.len() != 32 || !raw.bytes().all(|c| c.is_ascii_hexdigit()) {
        return false;
    }
    if s.len() == 36 {
        let b = s.as_bytes();
        if b[8] != b'-' || b[13] != b'-' || b[18] != b'-' || b[23] != b'-' {
            return false;
        }
    } else if s.len() != 32 {
        return false;
    }
    let ver = raw.as_bytes()[12].to_ascii_lowercase();
    if let Some(v) = version {
        if ver != b'0' + v {
            return false;
        }
        let variant = raw.as_bytes()[16].to_ascii_lowercase();
        if !matches!(variant, b'8' | b'9' | b'a' | b'b') {
            return false;
        }
    }
    true
}

fn is_ulid(s: &str) -> bool {
    s.len() == 26
        && s.chars()
            .all(|c| "0123456789ABCDEFGHJKMNPQRSTVWXYZabcdefghjkmnpqrstvwxyz".contains(c))
}

fn is_nanoid(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn is_ksuid(s: &str) -> bool {
    s.len() == 27 && s.chars().all(|c| c.is_ascii_alphanumeric())
}

fn is_pg_lsn(s: &str) -> bool {
    let Some((a, b)) = s.split_once('/') else {
        return false;
    };
    (1..=8).contains(&a.len())
        && (1..=8).contains(&b.len())
        && a.bytes().all(|c| c.is_ascii_hexdigit())
        && b.bytes().all(|c| c.is_ascii_hexdigit())
}

pub fn is_ipv4(s: &str) -> bool {
    let p: Vec<&str> = s.split('.').collect();
    if p.len() != 4 {
        return false;
    }
    p.iter().all(|x| {
        if x.is_empty() || (x.len() > 1 && x.starts_with('0')) {
            return false;
        }
        x.bytes().all(|c| c.is_ascii_digit()) && x.parse::<u8>().is_ok()
    })
}

pub fn is_ipv6(s: &str) -> bool {
    if s.is_empty() || s.matches("::").count() > 1 {
        return false;
    }
    let (head, tail) = if let Some((h, t)) = s.split_once("::") {
        (h, Some(t))
    } else {
        (s, None)
    };
    let mut groups = 0usize;
    let parse_side = |side: &str, allow_empty: bool| -> Option<usize> {
        if side.is_empty() {
            return if allow_empty { Some(0) } else { None };
        }
        let parts: Vec<&str> = side.split(':').collect();
        if parts.iter().any(|p| p.is_empty()) {
            return None;
        }
        let mut n = 0usize;
        for (i, p) in parts.iter().enumerate() {
            if p.contains('.') {
                if i != parts.len() - 1 || !is_ipv4(p) {
                    return None;
                }
                n += 2;
            } else if p.len() > 4 || !p.bytes().all(|c| c.is_ascii_hexdigit()) {
                return None;
            } else {
                n += 1;
            }
        }
        Some(n)
    };
    let Some(head_n) = parse_side(head, tail.is_some()) else {
        return false;
    };
    groups += head_n;
    if let Some(t) = tail {
        let Some(tail_n) = parse_side(t, true) else {
            return false;
        };
        groups += tail_n;
        groups <= 7
    } else {
        groups == 8
    }
}

fn is_cidr(s: &str) -> bool {
    let Some((ip, pref)) = s.split_once('/') else {
        return false;
    };
    let Ok(n) = pref.parse::<u8>() else {
        return false;
    };
    if is_ipv4(ip) {
        n <= 32
    } else {
        is_ipv6(ip) && n <= 128
    }
}

fn is_inet(s: &str) -> bool {
    is_cidr(s) || is_ipv4(s) || is_ipv6(s)
}

fn is_mac(s: &str, octets: usize) -> bool {
    let sep = if s.contains(':') {
        ':'
    } else if s.contains('-') {
        '-'
    } else {
        return false;
    };
    let p: Vec<&str> = s.split(sep).collect();
    p.len() == octets && p.iter().all(|x| x.len() == 2 && x.bytes().all(|c| c.is_ascii_hexdigit()))
}

fn is_url(s: &str) -> bool {
    let Some((scheme, rest)) = s.split_once(':') else {
        return false;
    };
    !scheme.is_empty()
        && scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
        && !rest.is_empty()
        && !s.chars().any(char::is_whitespace)
}

fn is_domain(s: &str) -> bool {
    if s.is_empty() || s.len() > 253 || s.starts_with('.') || s.ends_with('.') {
        return false;
    }
    s.split('.').all(|label| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
    })
}

fn is_email(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && local.len() <= 64
        && local.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-'))
        && !local.starts_with('.')
        && !local.ends_with('.')
        && is_domain(domain)
}

fn is_jwt(s: &str) -> bool {
    let p: Vec<&str> = s.split('.').collect();
    p.len() == 3
        && p.iter().all(|x| !x.is_empty() && decode_base64(x, true).is_some())
}

fn is_mime(s: &str) -> bool {
    let main = s.split(';').next().unwrap_or(s).trim();
    let Some((a, b)) = main.split_once('/') else {
        return false;
    };
    !a.is_empty()
        && !b.is_empty()
        && a.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-' | '_'))
        && b.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-' | '_'))
}

fn is_unix_path(s: &str) -> bool {
    !s.is_empty() && !s.contains('\0') && !s.contains('\\')
}

fn is_win_path(s: &str) -> bool {
    if s.is_empty() || s.contains('\0') {
        return false;
    }
    if s.chars().any(|c| matches!(c, '<' | '>' | '"' | '|' | '?' | '*')) {
        return false;
    }
    true
}

pub fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let Ok(y) = s[0..4].parse::<i32>() else { return false };
    let Ok(m) = s[5..7].parse::<u32>() else { return false };
    let Ok(d) = s[8..10].parse::<u32>() else { return false };
    (1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)
}

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if y % 400 == 0 || (y % 4 == 0 && y % 100 != 0) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

pub fn is_time(s: &str) -> bool {
    let s = s.strip_suffix('Z').unwrap_or(s);
    let (hms, frac) = match s.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (s, None),
    };
    let p: Vec<&str> = hms.split(':').collect();
    if p.len() != 3 {
        return false;
    }
    let Ok(h) = p[0].parse::<u32>() else { return false };
    let Ok(m) = p[1].parse::<u32>() else { return false };
    let Ok(sec) = p[2].parse::<u32>() else { return false };
    if h > 23 || m > 59 || sec > 60 {
        return false;
    }
    frac.is_none_or(|f| !f.is_empty() && f.len() <= 9 && f.bytes().all(|c| c.is_ascii_digit()))
}

pub fn is_rfc3339(s: &str) -> bool {
    let Some((date, rest)) = s.split_once('T').or_else(|| s.split_once('t')) else {
        return false;
    };
    if !is_date(date) {
        return false;
    }
    let (time, off) = if let Some(t) = rest.strip_suffix('Z').or_else(|| rest.strip_suffix('z')) {
        (t, true)
    } else if let Some(idx) = rest.rfind(['+', '-']) {
        let (t, z) = rest.split_at(idx);
        if z.len() != 6 || z.as_bytes()[3] != b':' {
            return false;
        }
        let Ok(h) = z[1..3].parse::<u32>() else { return false };
        let Ok(m) = z[4..6].parse::<u32>() else { return false };
        if h > 23 || m > 59 {
            return false;
        }
        (t, true)
    } else {
        (rest, false)
    };
    off && is_time(time)
}

fn is_duration(s: &str) -> bool {
    is_iso_duration(s) || is_simple_duration(s)
}

fn is_simple_duration(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    let b = s.as_bytes();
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
        let unit = if b[i..].starts_with(b"ns") {
            i += 2;
            true
        } else if b[i..].starts_with(b"us") || b[i..].starts_with(b"ms") {
            i += 2;
            true
        } else if i < b.len() && matches!(b[i], b's' | b'm' | b'h' | b'd') {
            i += 1;
            true
        } else {
            false
        };
        if !unit {
            return false;
        }
        any = true;
    }
    any
}

fn is_iso_duration(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('P') else {
        return false;
    };
    if rest.is_empty() {
        return false;
    }
    if let Some(w) = rest.strip_suffix('W') {
        return !w.is_empty() && w.bytes().all(|c| c.is_ascii_digit()) && !rest.contains('T');
    }
    let (date, time) = match rest.split_once('T') {
        Some((d, t)) => (d, Some(t)),
        None => (rest, None),
    };
    let date_ok = scan_designators(date, b"YMD");
    let time_ok = time.is_none_or(|t| scan_designators(t, b"HMS"));
    date_ok && time_ok && (!date.is_empty() || time.is_some_and(|t| !t.is_empty()))
}

fn scan_designators(s: &str, order: &[u8]) -> bool {
    if s.is_empty() {
        return true;
    }
    let b = s.as_bytes();
    let mut i = 0;
    let mut oi = 0;
    while i < b.len() {
        let start = i;
        while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.' || b[i] == b',') {
            i += 1;
        }
        if i == start || i >= b.len() {
            return false;
        }
        let mark = b[i];
        i += 1;
        let Some(pos) = order.iter().skip(oi).position(|d| *d == mark) else {
            return false;
        };
        oi += pos + 1;
    }
    true
}

fn is_interval_ym(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('P') else {
        return false;
    };
    !rest.is_empty() && !rest.contains('T') && !rest.contains('D') && !rest.contains('W') && scan_designators(rest, b"YM")
}

fn is_interval_ds(s: &str) -> bool {
    is_iso_duration(s) && (s.contains('D') || s.contains('T')) && !s.contains('Y')
}

fn is_iso_interval(s: &str) -> bool {
    let Some((a, b)) = s.split_once('/') else {
        return false;
    };
    (is_rfc3339(a) || is_date(a) || is_iso_duration(a))
        && (is_rfc3339(b) || is_date(b) || is_iso_duration(b))
}

fn is_iso_repeat(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('R') else {
        return false;
    };
    let Some((n, interval)) = rest.split_once('/') else {
        return false;
    };
    (n.is_empty() || n.bytes().all(|c| c.is_ascii_digit())) && is_iso_interval(interval)
}

fn is_timezone(s: &str) -> bool {
    matches!(s, "UTC" | "GMT" | "UT" | "Z")
        || {
            let p: Vec<&str> = s.split('/').collect();
            (2..=3).contains(&p.len())
                && p.iter().all(|x| {
                    !x.is_empty()
                        && x.len() <= 32
                        && x.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-'))
                })
        }
}

fn is_cron(s: &str) -> bool {
    let f: Vec<&str> = s.split_whitespace().collect();
    if f.len() != 5 && f.len() != 6 {
        return false;
    }
    let ranges: &[(u32, u32)] = if f.len() == 6 {
        &[(0, 59), (0, 59), (0, 23), (1, 31), (1, 12), (0, 7)]
    } else {
        &[(0, 59), (0, 23), (1, 31), (1, 12), (0, 7)]
    };
    f.iter().zip(ranges).all(|(field, (lo, hi))| cron_field(field, *lo, *hi))
}

fn cron_field(field: &str, lo: u32, hi: u32) -> bool {
    field.split(',').all(|part| {
        let (range, step) = match part.split_once('/') {
            Some((r, st)) => {
                let Ok(st) = st.parse::<u32>() else { return false };
                if st == 0 {
                    return false;
                }
                (r, Some(st))
            }
            None => (part, None),
        };
        let _ = step;
        if range == "*" {
            return true;
        }
        if let Some((a, b)) = range.split_once('-') {
            let Ok(a) = a.parse::<u32>() else { return false };
            let Ok(b) = b.parse::<u32>() else { return false };
            return a >= lo && b <= hi && a <= b;
        }
        range.parse::<u32>().ok().is_some_and(|n| n >= lo && n <= hi)
    })
}

fn is_geohash(s: &str) -> bool {
    (1..=12).contains(&s.len())
        && s.chars()
            .all(|c| "0123456789bcdefghjkmnpqrstuvwxyz".contains(c))
}

fn is_wkt(s: &str) -> bool {
    let t = s.trim();
    let up = t.to_ascii_uppercase();
    const KINDS: &[&str] = &[
        "POINT",
        "LINESTRING",
        "POLYGON",
        "MULTIPOINT",
        "MULTILINESTRING",
        "MULTIPOLYGON",
        "GEOMETRYCOLLECTION",
    ];
    let Some(kind) = KINDS.iter().find(|k| up.starts_with(*k)) else {
        return false;
    };
    let rest = t[kind.len()..].trim();
    if rest.eq_ignore_ascii_case("EMPTY") {
        return true;
    }
    rest.starts_with('(') && rest.ends_with(')') && balanced(rest)
}

fn balanced(s: &str) -> bool {
    let mut n = 0i32;
    for c in s.chars() {
        if c == '(' {
            n += 1;
        } else if c == ')' {
            n -= 1;
            if n < 0 {
                return false;
            }
        }
    }
    n == 0
}

fn is_color_hex(s: &str) -> bool {
    let Some(h) = s.strip_prefix('#') else {
        return false;
    };
    matches!(h.len(), 3 | 4 | 6 | 8) && h.bytes().all(|c| c.is_ascii_hexdigit())
}

fn is_rational(s: &str) -> bool {
    let (a, b) = match s.split_once('/') {
        Some(v) => v,
        None => return is_int_token(s),
    };
    is_int_token(a) && is_int_token(b) && b != "0" && b != "-0" && b != "+0"
}

fn is_int_token(s: &str) -> bool {
    let s = s.strip_prefix('+').unwrap_or(s);
    let s = s.strip_prefix('-').unwrap_or(s);
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
}
