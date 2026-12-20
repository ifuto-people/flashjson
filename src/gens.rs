

use crate::ast::{Node, NodeKind, Span, TypeExpr};
use crate::hash::{hex32, sha256};
use crate::num::{BigInt, Decimal, NumError};
use crate::rng::Drawer;
use std::time::{SystemTime, UNIX_EPOCH};

pub enum GenArg {
    Value(Node),
    Crypt,
    Seed(Node),
}

pub struct Produced {
    pub node: Node,
    pub volatile: bool,
}

pub fn eval(name: &str, args: Vec<GenArg>, span: Span) -> Result<Produced, String> {
    let bag = collect(args)?;
    match name {
        "random" => random(bag, span),
        "pick" | "choice" => pick(bag, span),
        "uuid" => uuid(bag, span),
        "ulid" => ulid(bag, span),
        "nanoid" => nanoid(bag, span),
        "hex" => hex_bytes(bag, span),
        "base64" => base64_bytes(bag, span),
        "bytes" => byte_array(bag, span),
        "bool" | "coin" => coin(bag, span),
        "roll" => roll(bag, span),
        "now" => now(bag, span),
        "upper" => map_one(bag, span, "upper", |s| s.to_uppercase()),
        "lower" => map_one(bag, span, "lower", |s| s.to_lowercase()),
        "trim" => map_one(bag, span, "trim", |s| s.trim().to_string()),
        "len" => len(bag, span),
        "concat" => concat(bag, span),
        "repeat" => repeat(bag, span),
        "join" => join(bag, span),
        "substr" => substr(bag, span),
        "replace" => replace(bag, span),
        "clamp" => clamp(bag, span),
        "abs" => abs(bag, span),
        "min" => min_max(bag, span, "min", true),
        "max" => min_max(bag, span, "max", false),
        "sum" => sum(bag, span),
        "floor" => floor_ceil(bag, span, "floor", true),
        "ceil" => floor_ceil(bag, span, "ceil", false),
        "pow" => pow(bag, span),
        "sha256" => sha(bag, span),
        "env" => env(bag, span),
        _ => Err(format!("未知の生成です: {name}")),
    }
}

struct Bag {
    values: Vec<Node>,
    crypt: bool,
    seed: Option<Vec<u8>>,
}

fn collect(args: Vec<GenArg>) -> Result<Bag, String> {
    let mut values = Vec::new();
    let mut crypt = false;
    let mut seed = None;
    for arg in args {
        match arg {
            GenArg::Value(n) => values.push(n),
            GenArg::Crypt => {
                if crypt {
                    return Err("crypt は一つだけです".into());
                }
                crypt = true;
            }
            GenArg::Seed(n) => {
                if seed.is_some() {
                    return Err("シードは一つだけです".into());
                }
                seed = Some(seed_bytes(&n)?);
            }
        }
    }
    if crypt && seed.is_some() {
        return Err("s- と crypt は同時に指定できません".into());
    }
    Ok(Bag { values, crypt, seed })
}

fn no_rng(bag: &Bag) -> Result<(), String> {
    if bag.crypt || bag.seed.is_some() {
        Err("この生成は s- と crypt を取りません".into())
    } else {
        Ok(())
    }
}

fn expect(bag: &Bag, n: usize, name: &str) -> Result<(), String> {
    if bag.values.len() == n {
        Ok(())
    } else {
        Err(format!("{name} の引数の数が違います"))
    }
}

fn expect_between(bag: &Bag, lo: usize, hi: usize, name: &str) -> Result<(), String> {
    if (lo..=hi).contains(&bag.values.len()) {
        Ok(())
    } else {
        Err(format!("{name} の引数の数が違います"))
    }
}

fn open(bag: &Bag) -> Result<Drawer, String> {
    if bag.crypt {
        Ok(Drawer::os())
    } else if let Some(seed) = &bag.seed {
        Ok(Drawer::seed(seed))
    } else {
        Ok(Drawer::fast())
    }
}

fn fresh(bag: &Bag) -> bool {
    bag.seed.is_none()
}

fn random(bag: Bag, span: Span) -> Result<Produced, String> {
    expect(&bag, 2, "random")?;
    let float = bag
        .values
        .iter()
        .any(|n| matches!(n.kind, NodeKind::Dec(_)));
    if float {
        let a = as_f64(&bag.values[0])?;
        let b = as_f64(&bag.values[1])?;
        if a > b {
            return Err("下限が上限を超えています".into());
        }
        if a == b {
            return Ok(dec_node(dec_from_f64(a)?, span, false));
        }
        let volatile = fresh(&bag);
        let mut rng = open(&bag)?;
        const STEPS: u128 = 1_000_000;
        let k = unbiased(&mut rng, STEPS + 1)?;
        let mut v = a + (b - a) * (k as f64) / (STEPS as f64);
        if !v.is_finite() {
            return Err("範囲を浮動小数にできません".into());
        }
        if v < a {
            v = a;
        }
        if v > b {
            v = b;
        }
        Ok(dec_node(snap_dec(v, a, b)?, span, volatile))
    } else {
        let lo = int_of(&bag.values[0])?;
        let hi = int_of(&bag.values[1])?;
        if lo > hi {
            return Err("下限が上限を超えています".into());
        }
        if lo == hi {
            return Ok(int_node(lo, span, false));
        }
        let volatile = fresh(&bag);
        let mut rng = open(&bag)?;
        let width = hi
            .sub(&lo)
            .and_then(|d| d.add(&BigInt::from_u64(1)))
            .map_err(big_err)?
            .to_u128()
            .ok_or("範囲が広すぎます")?;
        let k = unbiased(&mut rng, width)?;
        let n = lo.add(&BigInt::from_u128(k)).map_err(big_err)?;
        Ok(int_node(n, span, volatile))
    }
}

fn pick(bag: Bag, span: Span) -> Result<Produced, String> {
    if bag.values.is_empty() {
        return Err("pick の引数の数が違います".into());
    }
    let volatile = fresh(&bag) && bag.values.len() > 1;
    let mut rng = open(&bag)?;
    let i = unbiased(&mut rng, bag.values.len() as u128)? as usize;
    let node = bag.values.into_iter().nth(i).expect("index");
    Ok(finish(node, span, volatile))
}

fn uuid(bag: Bag, span: Span) -> Result<Produced, String> {
    expect_between(&bag, 0, 1, "uuid")?;
    let version = if bag.values.is_empty() {
        4
    } else {
        match str_of(&bag.values[0])? {
            "v4" => 4,
            "v7" => 7,
            other => return Err(format!("未知の UUID 版です: {other}")),
        }
    };
    let volatile = version == 7 || fresh(&bag);
    let mut rng = open(&bag)?;
    let mut b = [0u8; 16];
    rng.fill(&mut b)?;
    if version == 7 {
        let ms = unix_millis() & 0x0000_FFFF_FFFF_FFFF;
        let tb = ms.to_be_bytes();
        b[..6].copy_from_slice(&tb[2..8]);
        b[6] = (b[6] & 0x0f) | 0x70;
    } else {
        b[6] = (b[6] & 0x0f) | 0x40;
    }
    b[8] = (b[8] & 0x3f) | 0x80;
    Ok(str_node(fmt_uuid(&b), span, volatile))
}

fn ulid(bag: Bag, span: Span) -> Result<Produced, String> {
    expect(&bag, 0, "ulid")?;
    let mut rng = open(&bag)?;
    let mut rand = [0u8; 10];
    rng.fill(&mut rand)?;
    let ms = unix_millis() & 0x0000_FFFF_FFFF_FFFF;
    let mut bits = [0u8; 16];
    let tb = ms.to_be_bytes();
    bits[..6].copy_from_slice(&tb[2..8]);
    bits[6..].copy_from_slice(&rand);
    Ok(str_node(encode_ulid(&bits), span, true))
}

fn nanoid(bag: Bag, span: Span) -> Result<Produced, String> {
    expect_between(&bag, 0, 1, "nanoid")?;
    let n = if bag.values.is_empty() {
        21
    } else {
        bounded(&bag.values[0], 1, 256)?
    };
    const ALPH: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-";
    let volatile = fresh(&bag);
    let mut rng = open(&bag)?;
    let mut s = String::with_capacity(n as usize);
    for _ in 0..n {
        let i = (rng.u64()? as usize) & 63;
        s.push(ALPH[i] as char);
    }
    Ok(str_node(s, span, volatile))
}

fn hex_bytes(bag: Bag, span: Span) -> Result<Produced, String> {
    expect(&bag, 1, "hex")?;
    let n = bounded(&bag.values[0], 0, 4096)?;
    if n == 0 {
        return Ok(str_node(String::new(), span, false));
    }
    let (buf, volatile) = draw_bytes(&bag, n as usize)?;
    Ok(str_node(hex_encode(&buf), span, volatile))
}

fn base64_bytes(bag: Bag, span: Span) -> Result<Produced, String> {
    expect(&bag, 1, "base64")?;
    let n = bounded(&bag.values[0], 0, 4096)?;
    if n == 0 {
        return Ok(str_node(String::new(), span, false));
    }
    let (buf, volatile) = draw_bytes(&bag, n as usize)?;
    Ok(str_node(b64(&buf), span, volatile))
}

fn byte_array(bag: Bag, span: Span) -> Result<Produced, String> {
    expect(&bag, 1, "bytes")?;
    let n = bounded(&bag.values[0], 0, 4096)?;
    if n == 0 {
        return Ok(finish(Node::new(NodeKind::Array(Vec::new()), span), span, false));
    }
    let (buf, volatile) = draw_bytes(&bag, n as usize)?;
    let items = buf
        .into_iter()
        .map(|b| Node::new(NodeKind::Int(BigInt::from_u64(u64::from(b))), span))
        .collect();
    Ok(finish(Node::new(NodeKind::Array(items), span), span, volatile))
}

fn coin(bag: Bag, span: Span) -> Result<Produced, String> {
    expect(&bag, 0, "bool")?;
    let volatile = fresh(&bag);
    let mut rng = open(&bag)?;
    Ok(bool_node(rng.u64()? & 1 == 1, span, volatile))
}

fn roll(bag: Bag, span: Span) -> Result<Produced, String> {
    expect(&bag, 2, "roll")?;
    let count = bounded(&bag.values[0], 1, 100)?;
    let faces = bounded(&bag.values[1], 2, 10_000)?;
    let volatile = fresh(&bag);
    let mut rng = open(&bag)?;
    let mut sum = 0u64;
    for _ in 0..count {
        sum += unbiased(&mut rng, u128::from(faces))? as u64 + 1;
    }
    Ok(int_node(BigInt::from_u64(sum), span, volatile))
}

fn now(bag: Bag, span: Span) -> Result<Produced, String> {
    no_rng(&bag)?;
    expect_between(&bag, 0, 1, "now")?;
    let fmt = if bag.values.is_empty() {
        "rfc3339"
    } else {
        str_of(&bag.values[0])?
    };
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = dur.as_secs();
    match fmt {
        "rfc3339" => Ok(str_node(rfc3339(secs, None), span, true)),
        "rfc3339ms" => Ok(str_node(rfc3339(secs, Some(dur.subsec_millis())), span, true)),
        "date" => {
            let (y, m, d, _, _, _) = civil_from_unix(secs);
            Ok(str_node(format!("{y:04}-{m:02}-{d:02}"), span, true))
        }
        "s" => Ok(int_node(BigInt::from_u64(secs), span, true)),
        "ms" => Ok(int_node(BigInt::from_u64(unix_millis()), span, true)),
        "us" => Ok(int_node(BigInt::from_u64(unix_micros()), span, true)),
        other => Err(format!("未知の形式です: {other}")),
    }
}

fn map_one(bag: Bag, span: Span, name: &str, f: impl FnOnce(&str) -> String) -> Result<Produced, String> {
    no_rng(&bag)?;
    expect(&bag, 1, name)?;
    let s = f(str_of(&bag.values[0])?);
    if s.len() > 1_000_000 {
        return Err("文字列が長すぎます".into());
    }
    Ok(str_node(s, span, false))
}

fn len(bag: Bag, span: Span) -> Result<Produced, String> {
    no_rng(&bag)?;
    expect(&bag, 1, "len")?;
    let n = match &bag.values[0].kind {
        NodeKind::Str(s) => s.chars().count(),
        NodeKind::Array(xs) => xs.len(),
        NodeKind::Object(xs) => xs.len(),
        _ => return Err("文字列かコンテナが必要です".into()),
    };
    Ok(int_node(BigInt::from_u64(n as u64), span, false))
}

fn concat(bag: Bag, span: Span) -> Result<Produced, String> {
    no_rng(&bag)?;
    if bag.values.is_empty() {
        return Err("concat の引数の数が違います".into());
    }
    let mut out = String::new();
    for v in &bag.values {
        let s = str_of(v)?;
        if out.len().saturating_add(s.len()) > 1_000_000 {
            return Err("文字列が長すぎます".into());
        }
        out.push_str(s);
    }
    Ok(str_node(out, span, false))
}

fn repeat(bag: Bag, span: Span) -> Result<Produced, String> {
    no_rng(&bag)?;
    expect(&bag, 2, "repeat")?;
    let s = str_of(&bag.values[0])?;
    let n = bounded(&bag.values[1], 0, 100_000)?;
    if s.len().saturating_mul(n as usize) > 1_000_000 {
        return Err("文字列が長すぎます".into());
    }
    Ok(str_node(s.repeat(n as usize), span, false))
}

fn join(bag: Bag, span: Span) -> Result<Produced, String> {
    no_rng(&bag)?;
    expect(&bag, 2, "join")?;
    let sep = str_of(&bag.values[0])?;
    let NodeKind::Array(xs) = &bag.values[1].kind else {
        return Err("配列が必要です".into());
    };
    let mut out = String::new();
    for (i, x) in xs.iter().enumerate() {
        if i > 0 {
            if out.len().saturating_add(sep.len()) > 1_000_000 {
                return Err("文字列が長すぎます".into());
            }
            out.push_str(sep);
        }
        let part = str_of(x)?;
        if out.len().saturating_add(part.len()) > 1_000_000 {
            return Err("文字列が長すぎます".into());
        }
        out.push_str(part);
    }
    Ok(str_node(out, span, false))
}

fn substr(bag: Bag, span: Span) -> Result<Produced, String> {
    no_rng(&bag)?;
    expect_between(&bag, 2, 3, "substr")?;
    let chars: Vec<char> = str_of(&bag.values[0])?.chars().collect();
    let start = index_of(&bag.values[1])?;
    let end = if bag.values.len() == 3 {
        index_of(&bag.values[2])?
    } else {
        chars.len()
    };
    if start > chars.len() {
        return Ok(str_node(String::new(), span, false));
    }
    let end = end.min(chars.len());
    if start > end {
        return Err("開始が終了を超えています".into());
    }
    Ok(str_node(chars[start..end].iter().collect(), span, false))
}

fn replace(bag: Bag, span: Span) -> Result<Produced, String> {
    no_rng(&bag)?;
    expect(&bag, 3, "replace")?;
    let from = str_of(&bag.values[1])?;
    if from.is_empty() {
        return Err("空文字では置換できません".into());
    }
    let out = str_of(&bag.values[0])?.replace(from, str_of(&bag.values[2])?);
    if out.len() > 1_000_000 {
        return Err("文字列が長すぎます".into());
    }
    Ok(str_node(out, span, false))
}

fn clamp(bag: Bag, span: Span) -> Result<Produced, String> {
    no_rng(&bag)?;
    expect(&bag, 3, "clamp")?;
    match nums(&bag.values)? {
        Nums::I(xs) => {
            if xs[1] > xs[2] {
                return Err("下限が上限を超えています".into());
            }
            let out = if xs[0] < xs[1] {
                xs[1].clone()
            } else if xs[0] > xs[2] {
                xs[2].clone()
            } else {
                xs[0].clone()
            };
            Ok(int_node(out, span, false))
        }
        Nums::F(xs) => {
            if xs[1] > xs[2] {
                return Err("下限が上限を超えています".into());
            }
            Ok(dec_node(dec_from_f64(xs[0].clamp(xs[1], xs[2]))?, span, false))
        }
    }
}

fn abs(bag: Bag, span: Span) -> Result<Produced, String> {
    no_rng(&bag)?;
    expect(&bag, 1, "abs")?;
    match num_of(&bag.values[0])? {
        Num::I(n) => Ok(int_node(n.abs(), span, false)),
        Num::F(v) => Ok(dec_node(dec_from_f64(v.abs())?, span, false)),
    }
}

fn min_max(bag: Bag, span: Span, name: &str, is_min: bool) -> Result<Produced, String> {
    no_rng(&bag)?;
    if bag.values.is_empty() {
        return Err(format!("{name} の引数の数が違います"));
    }
    match nums(&bag.values)? {
        Nums::I(xs) => {
            let mut best = xs[0].clone();
            for x in xs.iter().skip(1) {
                let take = if is_min { x < &best } else { x > &best };
                if take {
                    best = x.clone();
                }
            }
            Ok(int_node(best, span, false))
        }
        Nums::F(xs) => {
            let mut best = xs[0];
            for x in xs.iter().skip(1) {
                let take = if is_min { *x < best } else { *x > best };
                if take {
                    best = *x;
                }
            }
            Ok(dec_node(dec_from_f64(best)?, span, false))
        }
    }
}

fn sum(bag: Bag, span: Span) -> Result<Produced, String> {
    no_rng(&bag)?;
    if bag.values.is_empty() {
        return Err("sum の引数の数が違います".into());
    }
    if bag.values.len() == 1 {
        if let NodeKind::Array(xs) = &bag.values[0].kind {
            return sum_nodes(xs, span);
        }
    }
    sum_nodes(&bag.values, span)
}

fn sum_nodes(nodes: &[Node], span: Span) -> Result<Produced, String> {
    if nodes.is_empty() {
        return Err("sum の引数の数が違います".into());
    }
    match nums(nodes)? {
        Nums::I(xs) => {
            let mut total = BigInt::from_u64(0);
            for x in xs {
                total = total.add(&x).map_err(big_err)?;
            }
            Ok(int_node(total, span, false))
        }
        Nums::F(xs) => {
            let total: f64 = xs.iter().sum();
            if !total.is_finite() {
                return Err("有限の数が必要です".into());
            }
            Ok(dec_node(dec_from_f64(total)?, span, false))
        }
    }
}

fn floor_ceil(bag: Bag, span: Span, name: &str, floor: bool) -> Result<Produced, String> {
    no_rng(&bag)?;
    expect(&bag, 1, name)?;
    match &bag.values[0].kind {
        NodeKind::Int(n) => Ok(int_node(n.clone(), span, false)),
        NodeKind::Dec(d) => {
            let n = if floor {
                d.floor_int()
            } else {
                d.ceil_int()
            }
            .map_err(big_err)?;
            Ok(int_node(n, span, false))
        }
        _ => Err("数値が必要です".into()),
    }
}

fn pow(bag: Bag, span: Span) -> Result<Produced, String> {
    no_rng(&bag)?;
    expect(&bag, 2, "pow")?;
    let mut base = int_of(&bag.values[0])?;
    let exp = int_of(&bag.values[1])?;
    if exp.is_neg() {
        return Err("指数は 0 以上です".into());
    }
    let mut k = exp.to_u64().ok_or("数が大きすぎます")?;
    if k > 10_000 {
        return Err("指数が大きすぎます".into());
    }
    let mut result = BigInt::from_u64(1);
    while k > 0 {
        if k & 1 == 1 {
            result = result.mul(&base).map_err(big_err)?;
        }
        k >>= 1;
        if k > 0 {
            base = base.mul(&base).map_err(big_err)?;
        }
    }
    Ok(int_node(result, span, false))
}

fn sha(bag: Bag, span: Span) -> Result<Produced, String> {
    no_rng(&bag)?;
    expect(&bag, 1, "sha256")?;
    let dig = sha256(str_of(&bag.values[0])?.as_bytes());
    Ok(str_node(hex32(&dig), span, false))
}

fn env(bag: Bag, span: Span) -> Result<Produced, String> {
    no_rng(&bag)?;
    expect_between(&bag, 1, 2, "env")?;
    let name = str_of(&bag.values[0])?.to_string();
    if name.is_empty() || name.contains('\0') || name.contains('=') {
        return Err("環境変数名が不正です".into());
    }
    let default = if bag.values.len() == 2 {
        Some(str_of(&bag.values[1])?.to_string())
    } else {
        None
    };
    match std::env::var(&name) {
        Ok(v) => Ok(str_node(v, span, true)),
        Err(_) => match default {
            Some(v) => Ok(str_node(v, span, true)),
            None => Err(format!("環境変数 {name} がありません")),
        },
    }
}

fn draw_bytes(bag: &Bag, n: usize) -> Result<(Vec<u8>, bool), String> {
    let volatile = fresh(bag);
    let mut rng = open(bag)?;
    let mut buf = vec![0u8; n];
    rng.fill(&mut buf)?;
    Ok((buf, volatile))
}

fn unbiased(rng: &mut Drawer, span: u128) -> Result<u128, String> {
    if span <= 1 {
        return Ok(0);
    }

    let limit = u128::MAX - (u128::MAX % span);
    loop {
        let x = rng.u128()?;
        if x < limit {
            return Ok(x % span);
        }
    }
}

fn bounded(node: &Node, lo: u64, hi: u64) -> Result<u64, String> {
    let n = int_of(node)?;
    if n.is_neg() {
        return Err("負の数は使えません".into());
    }
    let n = n.to_u64().ok_or("数が大きすぎます")?;
    if n < lo || n > hi {
        Err("数が範囲外です".into())
    } else {
        Ok(n)
    }
}

fn index_of(node: &Node) -> Result<usize, String> {
    let n = int_of(node)?;
    if n.is_neg() {
        return Err("添字が負です".into());
    }
    let n = n.to_u64().ok_or("数が大きすぎます")?;
    usize::try_from(n).map_err(|_| "数が大きすぎます".into())
}

enum Num {
    I(BigInt),
    F(f64),
}

enum Nums {
    I(Vec<BigInt>),
    F(Vec<f64>),
}

fn nums(nodes: &[Node]) -> Result<Nums, String> {
    let mut parsed = Vec::with_capacity(nodes.len());
    for n in nodes {
        parsed.push(num_of(n)?);
    }
    if parsed.iter().any(|n| matches!(n, Num::F(_))) {
        let mut out = Vec::with_capacity(parsed.len());
        for n in &parsed {
            out.push(num_f64(n)?);
        }
        Ok(Nums::F(out))
    } else {
        let mut out = Vec::with_capacity(parsed.len());
        for n in parsed {
            if let Num::I(i) = n {
                out.push(i);
            }
        }
        Ok(Nums::I(out))
    }
}

fn num_of(node: &Node) -> Result<Num, String> {
    match &node.kind {
        NodeKind::Int(n) => Ok(Num::I(n.clone())),
        NodeKind::Dec(d) => {
            if let Some(n) = d.to_int().map_err(big_err)? {
                Ok(Num::I(n))
            } else {
                let v = d.to_f64();
                if v.is_finite() {
                    Ok(Num::F(v))
                } else {
                    Err("有限の数が必要です".into())
                }
            }
        }
        _ => Err("数値が必要です".into()),
    }
}

fn num_f64(n: &Num) -> Result<f64, String> {
    match n {
        Num::F(v) => Ok(*v),
        Num::I(i) => parse_f64(&i.to_dec_string()),
    }
}

fn int_of(node: &Node) -> Result<BigInt, String> {
    match &node.kind {
        NodeKind::Int(n) => Ok(n.clone()),
        NodeKind::Dec(d) => d.to_int().map_err(big_err)?.ok_or("整数が必要です".into()),
        _ => Err("整数が必要です".into()),
    }
}

fn as_f64(node: &Node) -> Result<f64, String> {
    match &node.kind {
        NodeKind::Int(n) => parse_f64(&n.to_dec_string()),
        NodeKind::Dec(d) => {
            let v = d.to_f64();
            if v.is_finite() {
                Ok(v)
            } else {
                Err("範囲を浮動小数にできません".into())
            }
        }
        _ => Err("数値が必要です".into()),
    }
}

fn parse_f64(s: &str) -> Result<f64, String> {
    let v: f64 = s.parse().map_err(|_| "範囲を浮動小数にできません")?;
    if v.is_finite() {
        Ok(v)
    } else {
        Err("範囲を浮動小数にできません".into())
    }
}

fn str_of(node: &Node) -> Result<&str, String> {
    match &node.kind {
        NodeKind::Str(s) => Ok(s),
        _ => Err("文字列が必要です".into()),
    }
}

fn seed_bytes(node: &Node) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    match &node.kind {
        NodeKind::Int(n) => {
            out.extend(b"i:");
            out.extend(n.to_dec_string().as_bytes());
        }
        NodeKind::Dec(d) => {
            out.extend(b"d:");
            out.extend(d.to_plain_string().as_bytes());
        }
        NodeKind::Str(s) => {
            out.extend(b"s:");
            out.extend(s.as_bytes());
        }
        NodeKind::Bool(b) => {
            out.extend(if *b { b"b:1" } else { b"b:0" });
        }
        _ => return Err("シードは数か文字列です".into()),
    }
    Ok(out)
}

fn snap_dec(v: f64, a: f64, b: f64) -> Result<Decimal, String> {
    let dec = dec_from_f64(v)?;
    let got = dec.to_f64();
    if (a..=b).contains(&got) && got.is_finite() {
        Ok(dec)
    } else if (got - a).abs() <= (got - b).abs() {
        dec_from_f64(a)
    } else {
        dec_from_f64(b)
    }
}

fn dec_from_f64(v: f64) -> Result<Decimal, String> {
    if !v.is_finite() {
        return Err("有限の数が必要です".into());
    }
    if v == 0.0 {
        return Ok(Decimal::from_i64(0));
    }
    let neg = v.is_sign_negative();
    let text = format!("{:.8e}", v.abs());
    let (mant, exp) = text.split_once('e').ok_or("数値を作れません")?;
    let exp: i32 = exp.parse().map_err(|_| "数値を作れません")?;
    let (whole, frac) = mant.split_once('.').unwrap_or((mant, ""));
    let frac = frac.trim_end_matches('0');
    let body = if frac.is_empty() {
        whole.to_string()
    } else {
        format!("{whole}.{frac}")
    };
    let mut plain = if exp == 0 {
        body
    } else {
        format!("{body}e{exp}")
    };
    if neg {
        plain.insert(0, '-');
    }
    Decimal::from_plain(&plain).map_err(|_| format!("数値を作れません: {plain}"))
}

fn big_err(_: NumError) -> String {
    "数値が大きすぎます".into()
}

fn finish(mut node: Node, span: Span, volatile: bool) -> Produced {
    node.span = span;
    stamp(&mut node);
    Produced { node, volatile }
}

fn int_node(n: BigInt, span: Span, volatile: bool) -> Produced {
    finish(Node::new(NodeKind::Int(n), span), span, volatile)
}

fn dec_node(d: Decimal, span: Span, volatile: bool) -> Produced {
    finish(Node::new(NodeKind::Dec(d), span), span, volatile)
}

fn str_node(s: String, span: Span, volatile: bool) -> Produced {
    finish(Node::new(NodeKind::Str(s), span), span, volatile)
}

fn bool_node(v: bool, span: Span, volatile: bool) -> Produced {
    finish(Node::new(NodeKind::Bool(v), span), span, volatile)
}

fn stamp(node: &mut Node) {
    if node.ty.is_none() {
        node.ty = inferred(&node.kind);
    }
    match &mut node.kind {
        NodeKind::Array(xs) => {
            for x in xs {
                stamp(x);
            }
        }
        NodeKind::Object(xs) => {
            for (_, v) in xs {
                stamp(v);
            }
        }
        _ => {}
    }
}

fn inferred(kind: &NodeKind) -> Option<TypeExpr> {
    let name = match kind {
        NodeKind::Bool(_) => "bool",
        NodeKind::Int(n) => {
            if n.fits_signed(64) {
                "int64"
            } else {
                "bigint"
            }
        }
        NodeKind::Dec(d) => {
            if d.sig_digits() <= 16 && d.to_f64().is_finite() {
                "f64"
            } else if d.sig_digits() <= 34 {
                "decimal128"
            } else if d.sig_digits() <= 76 {
                "decimal256"
            } else {
                "bigdecimal"
            }
        }
        NodeKind::Str(_) => "str",
        NodeKind::FloatSpecial { .. } => "f64",
        _ => return None,
    };
    Some(TypeExpr::name(name))
}

fn unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

fn unix_micros() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_micros()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

pub(crate) fn civil_from_unix(secs: u64) -> (i32, u32, u32, u32, u32, u32) {
    let days = secs / 86_400;
    let tod = secs % 86_400;
    let hour = (tod / 3600) as u32;
    let min = ((tod % 3600) / 60) as u32;
    let sec = (tod % 60) as u32;
    let z = days as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let d = doy - (153 * mp + 2) / 5 + 1;
    if m <= 2 {
        y += 1;
    }
    (y as i32, m as u32, d as u32, hour, min, sec)
}

fn rfc3339(secs: u64, ms: Option<u32>) -> String {
    let (y, m, d, h, mi, s) = civil_from_unix(secs);
    match ms {
        None => format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z"),
        Some(ms) => format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{ms:03}Z"),
    }
}

fn fmt_uuid(b: &[u8; 16]) -> String {
    let mut s = String::with_capacity(36);
    for (i, byte) in b.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            s.push('-');
        }
        push_hex(&mut s, *byte);
    }
    s
}

fn encode_ulid(bytes: &[u8; 16]) -> String {
    const C: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let mut n = 0u128;
    for b in bytes {
        n = (n << 8) | u128::from(*b);
    }
    let mut out = vec![b'0'; 26];
    for slot in (0..26).rev() {
        out[slot] = C[(n & 31) as usize];
        n >>= 5;
    }
    String::from_utf8(out).unwrap()
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        push_hex(&mut s, *b);
    }
    s
}

fn push_hex(s: &mut String, b: u8) {
    const H: &[u8; 16] = b"0123456789abcdef";
    s.push(H[(b >> 4) as usize] as char);
    s.push(H[(b & 0xf) as usize] as char);
}

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    let mut i = 0;
    while i + 3 <= data.len() {
        let n = (u32::from(data[i]) << 16) | (u32::from(data[i + 1]) << 8) | u32::from(data[i + 2]);
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(T[((n >> 6) & 63) as usize] as char);
        out.push(T[(n & 63) as usize] as char);
        i += 3;
    }
    let rest = data.len() - i;
    if rest == 1 {
        let n = u32::from(data[i]) << 16;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push('=');
        out.push('=');
    } else if rest == 2 {
        let n = (u32::from(data[i]) << 16) | (u32::from(data[i + 1]) << 8);
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(T[((n >> 6) & 63) as usize] as char);
        out.push('=');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_known_instants() {
        assert_eq!(civil_from_unix(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(civil_from_unix(1_700_000_000), (2023, 11, 14, 22, 13, 20));
    }

    #[test]
    fn decimal_from_common_floats() {
        assert_eq!(dec_from_f64(1.5).unwrap().to_plain_string(), "1.5");
        assert_eq!(dec_from_f64(100.0).unwrap().to_plain_string(), "100");
        assert_eq!(dec_from_f64(0.0).unwrap().to_plain_string(), "0");
        let small = dec_from_f64(-0.25).unwrap();
        assert!(small.is_negative());
        assert_eq!(small.to_plain_string(), "-0.25");
    }
}
