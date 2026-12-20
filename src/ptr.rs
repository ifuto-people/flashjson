use crate::ast::{Node, NodeKind};

pub fn walk<'a>(node: &'a Node, ptr: &str) -> Option<&'a Node> {
    if ptr.is_empty() {
        return Some(node);
    }
    if !ptr.starts_with('/') {
        return None;
    }
    let mut cur = node;
    for raw in ptr.split('/').skip(1) {
        let key = unescape(raw)?;
        cur = match &cur.kind {
            NodeKind::Array(_) => {
                let i = array_index(&key)?;
                cur.get_index(i)?
            }
            NodeKind::Object(_) => cur.get(&key)?,
            _ => return None,
        };
    }
    Some(cur)
}

pub fn unescape(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'~' {
            if i + 1 >= b.len() {
                return None;
            }
            match b[i + 1] {
                b'0' => out.push('~'),
                b'1' => out.push('/'),
                _ => return None,
            }
            i += 2;
        } else {
            let ch = s[i..].chars().next()?;
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    Some(out)
}

pub fn array_index(s: &str) -> Option<usize> {
    if s == "0" {
        return Some(0);
    }
    if s.is_empty() || s.starts_with('0') || !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

pub fn split_strings(ptr: &str) -> Option<Vec<String>> {
    if ptr.is_empty() {
        return Some(Vec::new());
    }
    if !ptr.starts_with('/') {
        return None;
    }
    ptr.split('/').skip(1).map(unescape).collect()
}
