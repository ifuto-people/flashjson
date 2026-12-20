

use crate::ast::*;
use crate::error::{Error, ErrorKind};
use crate::hash::{hex32, sha256};
use crate::jcs::{self, JcsFail};
use crate::num::BigInt;

pub fn to_json(node: &Node, opts: &EmitOpts) -> Result<String, Error> {
    if let Some(text) = crate::ext::try_format("json", node, opts)? {
        return crate::ext::rewrite_out(text);
    }
    let mut out = String::new();
    write_json(&mut out, node, opts)?;
    crate::ext::rewrite_out(out)
}

pub fn to_flashjson(node: &Node, opts: &EmitOpts) -> Result<String, Error> {
    if let Some(text) = crate::ext::try_format("flashjson", node, opts)? {
        return crate::ext::rewrite_out(text);
    }
    let mut out = String::new();
    write_flashjson(&mut out, node, opts)?;
    crate::ext::rewrite_out(out)
}

fn jcs_err(err: JcsFail) -> Error {
    Error::bare(ErrorKind::Limit, err.message())
}

pub fn effective_mask(mods: &Mods, redact: bool) -> LogMask {
    if mods.logmask != LogMask::None {
        return mods.logmask;
    }
    if mods.secret && redact {
        LogMask::Full
    } else {
        LogMask::None
    }
}

pub fn mask_string(s: &str, mask: LogMask) -> String {
    match mask {
        LogMask::None => s.to_string(),
        LogMask::Full => "***".into(),
        LogMask::Partial(n) => {
            let n = n as usize;
            let count = s.chars().count();
            if n >= count {
                return s.to_string();
            }
            let skip = count - n;
            let mut out = "*".repeat(skip);
            out.extend(s.chars().skip(skip));
            out
        }
        LogMask::Hash => hex32(&sha256(s.as_bytes())),
    }
}

fn write_json(out: &mut String, node: &Node, opts: &EmitOpts) -> Result<(), Error> {
    let mask = effective_mask(&node.mods, opts.redact_secrets);
    if mask != LogMask::None {
        let payload = match &node.kind {
            NodeKind::Str(s) => s.clone(),
            _ => {
                let mut raw = String::new();
                write_json_kind(&mut raw, node, opts)?;
                raw
            }
        };
        push_str(out, &mask_string(&payload, mask));
        return Ok(());
    }
    write_json_kind(out, node, opts)?;
    if !opts.canonical {
        if let Some(u) = &node.unit {
            if matches!(
                node.kind,
                NodeKind::Int(_) | NodeKind::Dec(_) | NodeKind::FloatSpecial { .. }
            ) {
                out.push_str(u);
            }
        }
    }
    Ok(())
}

fn write_json_kind(out: &mut String, node: &Node, opts: &EmitOpts) -> Result<(), Error> {
    match &node.kind {
        NodeKind::Null | NodeKind::Unloaded => out.push_str("null"),
        NodeKind::Bool(true) => out.push_str("true"),
        NodeKind::Bool(false) => out.push_str("false"),
        NodeKind::Int(n) => push_int(out, n, opts.canonical)?,
        NodeKind::Dec(d) => push_dec(out, d, opts.canonical)?,
        NodeKind::FloatSpecial { neg, nan } => {
            if opts.canonical {
                return Err(jcs_err(JcsFail::NonFinite));
            }
            if *nan {
                out.push_str("NaN");
            } else if *neg {
                out.push_str("-Infinity");
            } else {
                out.push_str("Infinity");
            }
        }
        NodeKind::Str(s) => push_str(out, s),
        NodeKind::Env { default, .. } => {
            if let Some(def) = default {
                write_json(out, def, opts)?;
            } else {
                out.push_str("null");
            }
        }
        NodeKind::Array(xs) => {
            out.push('[');
            for (i, x) in xs.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json(out, x, opts)?;
            }
            out.push(']');
        }
        NodeKind::Object(es) => write_object(out, es, opts, false)?,
    }
    Ok(())
}

fn write_flashjson(out: &mut String, node: &Node, opts: &EmitOpts) -> Result<(), Error> {
    if let NodeKind::Env { name, default } = &node.kind {
        out.push_str("$env(\"");
        out.push_str(name);
        out.push('"');
        if let Some(def) = default {
            out.push_str(", ");
            write_flashjson(out, def, opts)?;
        }
        out.push(')');
        if let Some(ty) = &node.ty {
            out.push_str(" as ");
            out.push_str(&ty.to_string());
        }
        return Ok(());
    }
    if node.typed_null && matches!(node.kind, NodeKind::Null) {
        out.push_str("null");
        if let Some(ty) = &node.ty {
            out.push('.');
            out.push_str(&ty.to_string());
        }
        if let Some(reason) = &node.null_reason {
            out.push('(');
            out.push_str(reason);
            out.push(')');
        }
        push_mods(out, &node.mods);
        return Ok(());
    }
    let mask = effective_mask(&node.mods, opts.redact_secrets);
    if mask != LogMask::None {
        let payload = match &node.kind {
            NodeKind::Str(s) => s.clone(),
            _ => {
                let mut raw = String::new();
                write_json_kind(&mut raw, node, opts)?;
                raw
            }
        };
        push_str(out, &mask_string(&payload, mask));
    } else {
        match &node.kind {
            NodeKind::Array(xs) => {
                out.push('[');
                for (i, x) in xs.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    write_flashjson(out, x, opts)?;
                }
                out.push(']');
            }
            NodeKind::Object(es) => write_object(out, es, opts, true)?,
            _ => {
                write_json_kind(out, node, opts)?;
                if let Some(u) = &node.unit {
                    out.push_str(u);
                }
            }
        }
    }
    if let Some(ty) = &node.ty {
        out.push_str(" as ");
        out.push_str(&ty.to_string());
    }
    push_mods(out, &node.mods);
    Ok(())
}

fn write_object(
    out: &mut String,
    es: &[(String, Node)],
    opts: &EmitOpts,
    flashjson: bool,
) -> Result<(), Error> {
    out.push('{');
    let mut order: Vec<usize> = (0..es.len()).collect();
    if opts.canonical {
        order.sort_by(|a, b| es[*a].0.encode_utf16().cmp(es[*b].0.encode_utf16()));
    }
    for (n, i) in order.iter().enumerate() {
        if n > 0 {
            if flashjson {
                out.push_str(", ");
            } else {
                out.push(',');
            }
        }
        push_str(out, &es[*i].0);
        out.push(':');
        if flashjson {
            out.push(' ');
            write_flashjson(out, &es[*i].1, opts)?;
        } else {
            write_json(out, &es[*i].1, opts)?;
        }
    }
    out.push('}');
    Ok(())
}

fn push_mods(out: &mut String, mods: &Mods) {
    if mods.immutable {
        out.push_str(", immutable");
    }
    match mods.logmask {
        LogMask::None => {}
        LogMask::Full => out.push_str(", logmask"),
        LogMask::Partial(n) => {
            out.push_str(", logmask.partial<");
            out.push_str(&n.to_string());
            out.push('>');
        }
        LogMask::Hash => out.push_str(", logmask.hash"),
    }
    for t in &mods.transforms {
        match t {
            Transform::Trim => out.push_str(", trim"),
            Transform::Lower => out.push_str(", to_lower"),
            Transform::Upper => out.push_str(", to_upper"),
        }
    }
    if let Some(reason) = &mods.deprecated {
        out.push_str(", deprecated(");
        push_str(out, reason);
        out.push(')');
    }
}

pub fn push_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", u32::from(c)));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn push_int(out: &mut String, n: &BigInt, canonical: bool) -> Result<(), Error> {
    if canonical {
        out.push_str(&jcs::format_int(n).map_err(jcs_err)?);
    } else {
        out.push_str(&n.to_dec_string());
    }
    Ok(())
}

fn push_dec(out: &mut String, d: &crate::num::Decimal, canonical: bool) -> Result<(), Error> {
    if canonical {
        out.push_str(&jcs::format_dec(d).map_err(jcs_err)?);
    } else if d.is_neg_zero() {

        out.push_str("-0.0");
    } else {
        out.push_str(&d.to_plain_string());
    }
    Ok(())
}
