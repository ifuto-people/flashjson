

use crate::ast::{Node, NodeKind};
use crate::error::{Error, ErrorKind};
use crate::num::{BigInt, Decimal};

pub fn encode(node: &Node) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    write_node(&mut out, node)?;
    Ok(out)
}

pub fn decode(bytes: &[u8]) -> Result<Node, Error> {
    let mut i = 0;
    let node = read_node(bytes, &mut i)?;
    if i != bytes.len() {
        return Err(Error::bare(ErrorKind::Binary, "JustPack の末尾に余分なバイトがあります"));
    }
    Ok(node)
}

fn write_node(out: &mut Vec<u8>, node: &Node) -> Result<(), Error> {
    match &node.kind {
        NodeKind::Null | NodeKind::Unloaded => out.push(0xC0),
        NodeKind::Bool(false) => out.push(0xC2),
        NodeKind::Bool(true) => out.push(0xC3),
        NodeKind::Int(n) => write_int(out, n)?,
        NodeKind::Dec(d) => {
            out.push(0xCB);
            out.extend_from_slice(&d.to_f64().to_le_bytes());
        }
        NodeKind::FloatSpecial { nan: true, .. } => {
            out.push(0xCB);
            out.extend_from_slice(&f64::NAN.to_le_bytes());
        }
        NodeKind::FloatSpecial { neg, .. } => {
            out.push(0xCB);
            let v = if *neg { f64::NEG_INFINITY } else { f64::INFINITY };
            out.extend_from_slice(&v.to_le_bytes());
        }
        NodeKind::Str(s) => write_str(out, s),
        NodeKind::Env { default, .. } => {
            if let Some(def) = default {
                write_node(out, def)?;
            } else {
                out.push(0xC0);
            }
        }
        NodeKind::Array(xs) => write_array(out, xs)?,
        NodeKind::Object(es) => write_map(out, es)?,
    }
    Ok(())
}

fn write_int(out: &mut Vec<u8>, n: &BigInt) -> Result<(), Error> {
    if let Some(v) = n.to_i64() {
        if (0..=63).contains(&v) {
            out.push(v as u8);
        } else if (-32..0).contains(&v) {
            out.push(v as u8);
        } else if let Ok(x) = i8::try_from(v) {
            out.push(0xD0);
            out.push(x as u8);
        } else if let Ok(x) = i16::try_from(v) {
            out.push(0xD1);
            out.extend_from_slice(&x.to_le_bytes());
        } else if let Ok(x) = i32::try_from(v) {
            out.push(0xD2);
            out.extend_from_slice(&x.to_le_bytes());
        } else {
            out.push(0xD3);
            out.extend_from_slice(&v.to_le_bytes());
        }
        return Ok(());
    }
    if let Some(v) = n.to_u64() {
        if v <= u64::from(u8::MAX) {
            out.push(0xCC);
            out.push(v as u8);
        } else if v <= u64::from(u16::MAX) {
            out.push(0xCD);
            out.extend_from_slice(&(v as u16).to_le_bytes());
        } else if v <= u64::from(u32::MAX) {
            out.push(0xCE);
            out.extend_from_slice(&(v as u32).to_le_bytes());
        } else {
            out.push(0xCF);
            out.extend_from_slice(&v.to_le_bytes());
        }
        return Ok(());
    }
    Err(Error::bare(ErrorKind::Binary, "JustPack に収まらない整数です"))
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    if let Some(packed) = pack6(b) {
        out.push(0x40 | b.len() as u8);
        copy_bytes(out, &packed);
        return;
    }
    if b.len() < 32 {
        out.push(0xA0 | b.len() as u8);
    } else if b.len() <= 255 {
        out.push(0xD9);
        out.push(b.len() as u8);
    } else {
        out.push(0xDB);
        out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    }
    copy_bytes(out, b);
}

fn copy_bytes(out: &mut Vec<u8>, src: &[u8]) {

    let mut i = 0;
    while i + 16 <= src.len() {
        out.extend_from_slice(&src[i..i + 16]);
        i += 16;
    }
    out.extend_from_slice(&src[i..]);
}

fn code6(c: u8) -> Option<u8> {
    Some(match c {
        b'a'..=b'z' => c - b'a',
        b'0'..=b'9' => 26 + (c - b'0'),
        b'_' => 36,
        b'-' => 37,
        b'.' => 38,
        b'A'..=b'Y' => 39 + (c - b'A'),
        _ => return None,
    })
}

fn char6(code: u8) -> Option<u8> {
    Some(match code {
        0..=25 => b'a' + code,
        26..=35 => b'0' + (code - 26),
        36 => b'_',
        37 => b'-',
        38 => b'.',
        39..=63 => b'A' + (code - 39),
        _ => return None,
    })
}

fn pack6(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() < 4 || bytes.len() > 31 {
        return None;
    }
    let mut codes = [0u8; 31];
    for (i, chunk) in bytes.chunks(4).enumerate() {
        for (j, &c) in chunk.iter().enumerate() {
            codes[i * 4 + j] = code6(c)?;
        }
    }
    let codes = &codes[..bytes.len()];
    let mut out = vec![0u8; (bytes.len() * 6 + 7) >> 3];
    let mut bit = 0usize;
    for &c in codes {
        for shift in (0..6).rev() {
            if (c >> shift) & 1 == 1 {
                out[bit / 8] |= 1 << (7 - (bit % 8));
            }
            bit += 1;
        }
    }
    Some(out)
}

fn unpack6(bytes: &[u8], len: usize) -> Result<String, Error> {
    let need = (len * 6 + 7) >> 3;
    if bytes.len() < need {
        return Err(eof());
    }
    let mut out = Vec::with_capacity(len);
    let mut bit = 0usize;
    for _ in 0..len {
        let mut code = 0u8;
        for _ in 0..6 {
            let byte = bytes[bit / 8];
            let on = (byte >> (7 - (bit % 8))) & 1;
            code = (code << 1) | on;
            bit += 1;
        }
        out.push(char6(code).ok_or_else(|| Error::bare(ErrorKind::Binary, "fixstr6 の符号が不正です"))?);
    }
    String::from_utf8(out).map_err(|_| Error::bare(ErrorKind::Binary, "文字列が UTF-8 ではありません"))
}

fn write_array(out: &mut Vec<u8>, xs: &[Node]) -> Result<(), Error> {
    if xs.len() >= 16 {
        if let Some(ints) = homogeneous_ints(xs) {
            if deltas_small(&ints) {
                write_tarr_d(out, &ints);
            } else {
                write_tarr(out, &ints)?;
            }
            return Ok(());
        }
        if let Some(floats) = homogeneous_f64(xs) {
            out.push(0xDC);
            out.push(10);
            out.extend_from_slice(&(floats.len() as u32).to_le_bytes());
            for v in floats {
                out.extend_from_slice(&v.to_le_bytes());
            }
            return Ok(());
        }
    }
    if xs.len() < 16 {
        out.push(0x90 | xs.len() as u8);
    } else {
        out.push(0xDE);
        out.extend_from_slice(&(xs.len() as u32).to_le_bytes());
    }
    for x in xs {
        write_node(out, x)?;
    }
    Ok(())
}

fn homogeneous_ints(xs: &[Node]) -> Option<Vec<i64>> {
    let mut out = Vec::with_capacity(xs.len());
    for x in xs {
        if x.unit.is_some() {
            return None;
        }
        match &x.kind {
            NodeKind::Int(n) => out.push(n.to_i64()?),
            _ => return None,
        }
    }
    Some(out)
}

fn homogeneous_f64(xs: &[Node]) -> Option<Vec<f64>> {
    let mut out = Vec::with_capacity(xs.len());
    for x in xs {
        if x.unit.is_some() {
            return None;
        }
        match &x.kind {
            NodeKind::Dec(d) => out.push(d.to_f64()),
            NodeKind::Int(n) => out.push(n.to_i64()? as f64),
            _ => return None,
        }
    }
    Some(out)
}

fn deltas_small(xs: &[i64]) -> bool {
    xs.windows(2).all(|w| w[1].abs_diff(w[0]) < 128)
}

fn write_tarr(out: &mut Vec<u8>, xs: &[i64]) -> Result<(), Error> {
    let (width, _) = int_width(xs);
    out.push(0xDC);
    out.push(width);
    out.extend_from_slice(&(xs.len() as u32).to_le_bytes());
    for &v in xs {
        match width {
            1 => out.push(v as i8 as u8),
            2 => out.extend_from_slice(&(v as i16).to_le_bytes()),
            3 => out.extend_from_slice(&(v as i32).to_le_bytes()),
            4 => out.extend_from_slice(&v.to_le_bytes()),
            _ => return Err(Error::bare(ErrorKind::Binary, "JP_TARR の幅が不正です")),
        }
    }
    Ok(())
}

fn int_width(xs: &[i64]) -> (u8, ()) {
    if xs.iter().all(|v| i8::try_from(*v).is_ok()) {
        (1, ())
    } else if xs.iter().all(|v| i16::try_from(*v).is_ok()) {
        (2, ())
    } else if xs.iter().all(|v| i32::try_from(*v).is_ok()) {
        (3, ())
    } else {
        (4, ())
    }
}

fn write_tarr_d(out: &mut Vec<u8>, xs: &[i64]) {
    out.push(0xDD);
    out.push(4);
    out.extend_from_slice(&(xs.len() as u32).to_le_bytes());
    let mut prev = 0i64;
    for (i, &v) in xs.iter().enumerate() {
        let delta = if i == 0 { v } else { v - prev };
        write_zigzag(out, delta);
        prev = v;
    }
}

fn write_zigzag(out: &mut Vec<u8>, n: i64) {
    let mut z = ((n << 1) ^ (n >> 63)) as u64;
    loop {
        let mut b = (z & 0x7F) as u8;
        z >>= 7;
        if z != 0 {
            b |= 0x80;
        }
        out.push(b);
        if z == 0 {
            break;
        }
    }
}

fn write_map(out: &mut Vec<u8>, es: &[(String, Node)]) -> Result<(), Error> {
    if es.len() < 16 {
        out.push(0x80 | es.len() as u8);
    } else {
        out.push(0xDF);
        out.extend_from_slice(&(es.len() as u32).to_le_bytes());
    }
    for (k, v) in es {
        write_str(out, k);
        write_node(out, v)?;
    }
    Ok(())
}

fn read_node(bytes: &[u8], i: &mut usize) -> Result<Node, Error> {
    let tag = *bytes.get(*i).ok_or_else(eof)?;
    *i += 1;
    let span = crate::ast::Span::new(0, 0);
    let kind = match tag {
        0x00..=0x3F | 0x60..=0x7F => NodeKind::Int(BigInt::from_u64(u64::from(tag))),
        0x40..=0x5F => {
            let len = usize::from(tag & 0x1F);
            let n = (len * 6 + 7) >> 3;
            let raw = take(bytes, i, n)?;
            NodeKind::Str(unpack6(raw, len)?)
        }
        0xDC => NodeKind::Array(read_tarr(bytes, i, false)?),
        0xDD => NodeKind::Array(read_tarr(bytes, i, true)?),
        0xC0 => NodeKind::Null,
        0xC2 => NodeKind::Bool(false),
        0xC3 => NodeKind::Bool(true),
        0xCB => {
            let raw = take(bytes, i, 8)?;
            let v = f64::from_le_bytes(raw.try_into().unwrap());
            if v.is_nan() {
                NodeKind::FloatSpecial { neg: false, nan: true }
            } else if v.is_infinite() {
                NodeKind::FloatSpecial {
                    neg: v.is_sign_negative(),
                    nan: false,
                }
            } else {
                let text = format!("{v}");
                NodeKind::Dec(Decimal::from_plain(&text).unwrap_or_else(|_| Decimal::from_i64(0)))
            }
        }
        0xCC => NodeKind::Int(BigInt::from_u64(u64::from(take(bytes, i, 1)?[0]))),
        0xCD => NodeKind::Int(BigInt::from_u64(u64::from(u16::from_le_bytes(take(bytes, i, 2)?.try_into().unwrap())))),
        0xCE => NodeKind::Int(BigInt::from_u64(u64::from(u32::from_le_bytes(take(bytes, i, 4)?.try_into().unwrap())))),
        0xCF => NodeKind::Int(BigInt::from_u64(u64::from_le_bytes(take(bytes, i, 8)?.try_into().unwrap()))),
        0xD0 => NodeKind::Int(BigInt::from_i64(i64::from(take(bytes, i, 1)?[0] as i8))),
        0xD1 => NodeKind::Int(BigInt::from_i64(i64::from(i16::from_le_bytes(take(bytes, i, 2)?.try_into().unwrap())))),
        0xD2 => NodeKind::Int(BigInt::from_i64(i64::from(i32::from_le_bytes(take(bytes, i, 4)?.try_into().unwrap())))),
        0xD3 => NodeKind::Int(BigInt::from_i64(i64::from_le_bytes(take(bytes, i, 8)?.try_into().unwrap()))),
        0xA0..=0xBF => NodeKind::Str(read_str(bytes, i, usize::from(tag & 0x1F))?),
        0xD9 => {
            let n = usize::from(take(bytes, i, 1)?[0]);
            NodeKind::Str(read_str(bytes, i, n)?)
        }
        0xDB => {
            let n = u32::from_le_bytes(take(bytes, i, 4)?.try_into().unwrap()) as usize;
            NodeKind::Str(read_str(bytes, i, n)?)
        }
        0x90..=0x9F => NodeKind::Array(read_items(bytes, i, usize::from(tag & 0x0F))?),
        0xDE => {
            let n = u32::from_le_bytes(take(bytes, i, 4)?.try_into().unwrap()) as usize;
            NodeKind::Array(read_items(bytes, i, n)?)
        }
        0x80..=0x8F => NodeKind::Object(read_map(bytes, i, usize::from(tag & 0x0F))?),
        0xDF => {
            let n = u32::from_le_bytes(take(bytes, i, 4)?.try_into().unwrap()) as usize;
            NodeKind::Object(read_map(bytes, i, n)?)
        }
        0xE0..=0xFF => NodeKind::Int(BigInt::from_i64(i64::from(tag as i8))),
        _ => return Err(Error::bare(ErrorKind::Binary, format!("未知の JustPack タグです: {tag:#04x}"))),
    };
    Ok(Node::new(kind, span))
}

fn read_tarr(bytes: &[u8], i: &mut usize, delta: bool) -> Result<Vec<Node>, Error> {
    let width = take(bytes, i, 1)?[0];
    let n = u32::from_le_bytes(take(bytes, i, 4)?.try_into().unwrap()) as usize;
    if n > 1_000_000 {
        return Err(Error::bare(ErrorKind::Limit, "JP_TARR が長すぎます"));
    }
    let span = crate::ast::Span::new(0, 0);
    let mut xs = Vec::with_capacity(n.min(1024));
    if delta {
        let mut prev = 0i64;
        for k in 0..n {
            let d = read_zigzag(bytes, i)?;
            let v = if k == 0 { d } else { prev.checked_add(d).ok_or_else(|| Error::bare(ErrorKind::Binary, "JP_TARR_D が溢れました"))? };
            prev = v;
            xs.push(Node::new(NodeKind::Int(BigInt::from_i64(v)), span));
        }
        let _ = width;
        return Ok(xs);
    }
    for _ in 0..n {
        let kind = match width {
            1 => NodeKind::Int(BigInt::from_i64(i64::from(take(bytes, i, 1)?[0] as i8))),
            2 => NodeKind::Int(BigInt::from_i64(i64::from(i16::from_le_bytes(take(bytes, i, 2)?.try_into().unwrap())))),
            3 => NodeKind::Int(BigInt::from_i64(i64::from(i32::from_le_bytes(take(bytes, i, 4)?.try_into().unwrap())))),
            4 => NodeKind::Int(BigInt::from_i64(i64::from_le_bytes(take(bytes, i, 8)?.try_into().unwrap()))),
            10 => {
                let v = f64::from_le_bytes(take(bytes, i, 8)?.try_into().unwrap());
                let text = format!("{v}");
                NodeKind::Dec(Decimal::from_plain(&text).unwrap_or_else(|_| Decimal::from_i64(0)))
            }
            _ => return Err(Error::bare(ErrorKind::Binary, "JP_TARR の幅が不正です")),
        };
        xs.push(Node::new(kind, span));
    }
    Ok(xs)
}

fn read_zigzag(bytes: &[u8], i: &mut usize) -> Result<i64, Error> {
    let mut z = 0u64;
    let mut shift = 0;
    loop {
        let b = take(bytes, i, 1)?[0];
        z |= u64::from(b & 0x7F) << shift;
        if b & 0x80 == 0 {
            break;
        }
        shift += 7;
        if shift > 63 {
            return Err(Error::bare(ErrorKind::Binary, "varint が長すぎます"));
        }
    }
    Ok(((z >> 1) as i64) ^ (-((z & 1) as i64)))
}

fn read_items(bytes: &[u8], i: &mut usize, n: usize) -> Result<Vec<Node>, Error> {
    let mut xs = Vec::with_capacity(n.min(1024));
    for _ in 0..n {
        xs.push(read_node(bytes, i)?);
    }
    Ok(xs)
}

fn read_map(bytes: &[u8], i: &mut usize, n: usize) -> Result<Vec<(String, Node)>, Error> {
    let mut es = Vec::with_capacity(n.min(1024));
    for _ in 0..n {
        let key = match read_node(bytes, i)?.kind {
            NodeKind::Str(s) => s,
            _ => return Err(Error::bare(ErrorKind::Binary, "マップのキーは文字列です")),
        };
        es.push((key, read_node(bytes, i)?));
    }
    Ok(es)
}

fn read_str(bytes: &[u8], i: &mut usize, n: usize) -> Result<String, Error> {
    let raw = take(bytes, i, n)?;
    String::from_utf8(raw.to_vec()).map_err(|_| Error::bare(ErrorKind::Binary, "文字列が UTF-8 ではありません"))
}

fn take<'a>(bytes: &'a [u8], i: &mut usize, n: usize) -> Result<&'a [u8], Error> {
    let end = i.checked_add(n).ok_or_else(eof)?;
    let slice = bytes.get(*i..end).ok_or_else(eof)?;
    *i = end;
    Ok(slice)
}

fn eof() -> Error {
    Error::bare(ErrorKind::Binary, "JustPack が途中で終わっています")
}
