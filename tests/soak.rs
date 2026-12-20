

use flashjson::{from_str, Document, Node, NodeKind, ParseOptions, Runtime};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len() as u64) as usize]
    }
}

fn push_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn gen_string(rng: &mut Rng, empty_ok: bool) -> String {
    let alphabet = [
        'a', 'Z', '0', ' ', '"', '\\', '\n', '\u{000f}', 'あ', 'é', '★', '\u{10000}',
    ];
    let n = rng.below(if empty_ok { 8 } else { 7 }) + if empty_ok { 0 } else { 1 };
    (0..n).map(|_| *rng.pick(&alphabet)).collect()
}

fn gen_number(rng: &mut Rng) -> String {
    let edges = [
        "0",
        "-0",
        "0.0",
        "-0.0",
        "1",
        "-1",
        "1.0",
        "4.50",
        "0.1",
        "0.3",
        "2e-3",
        "1E30",
        "1e-7",
        "5e-324",
        "9007199254740993",
        "-9007199254740992",
        "1424953923781206.25",
        "333333333.33333329",
    ];
    match rng.below(5) {
        0 => rng.pick(&edges).to_string(),
        1 => {
            let n = rng.below(20_000) as i64 - 10_000;
            n.to_string()
        }
        2 => {
            let whole = rng.below(1_000);
            let frac = rng.below(1_000);
            format!("{whole}.{frac:03}")
        }
        3 => {
            let sign = if rng.below(2) == 0 { "" } else { "-" };
            let mant = rng.below(9) + 1;
            let exp = rng.below(41) as i32 - 20;
            format!("{sign}{mant}e{exp}")
        }
        _ => {
            let digits = rng.below(12) + 1;
            let mut s = String::new();
            if rng.below(2) == 0 {
                s.push('-');
            }
            s.push(char::from(b'1' + rng.below(9) as u8));
            for _ in 1..digits {
                s.push(char::from(b'0' + rng.below(10) as u8));
            }
            s
        }
    }
}

fn gen_value(rng: &mut Rng, depth: u32) -> String {
    let scalar_only = depth >= 4;
    let kind = if scalar_only {
        rng.below(4)
    } else {
        rng.below(6)
    };
    match kind {
        0 => "null".into(),
        1 => {
            if rng.below(2) == 0 {
                "true".into()
            } else {
                "false".into()
            }
        }
        2 => gen_number(rng),
        3 => {
            let mut s = String::new();
            push_string(&mut s, &gen_string(rng, true));
            s
        }
        4 => {
            let n = rng.below(5);
            let mut s = String::from('[');
            for i in 0..n {
                if i > 0 {
                    s.push(',');
                }
                s.push_str(&gen_value(rng, depth + 1));
            }
            s.push(']');
            s
        }
        _ => {
            let n = rng.below(5);
            let mut s = String::from('{');
            let mut keys = Vec::new();
            for i in 0..n {
                let mut key = gen_string(rng, false);
                while keys.iter().any(|k| k == &key) {
                    key.push('#');
                }
                keys.push(key.clone());
                if i > 0 {
                    s.push(',');
                }
                push_string(&mut s, &key);
                s.push(':');
                s.push_str(&gen_value(rng, depth + 1));
            }
            s.push('}');
            s
        }
    }
}

fn num_f64(n: &Node) -> f64 {
    match &n.kind {
        NodeKind::Int(i) => i.to_dec_string().parse().unwrap(),
        NodeKind::Dec(d) => d.to_plain_string().parse().unwrap(),
        _ => panic!("数値ではない"),
    }
}

fn bits_norm(f: f64) -> u64 {
    if f == 0.0 { 0 } else { f.to_bits() }
}

fn overflows(n: &Node) -> bool {
    match &n.kind {
        NodeKind::Int(i) => !i.to_dec_string().parse::<f64>().unwrap().is_finite(),
        NodeKind::Dec(d) => !d.to_plain_string().parse::<f64>().unwrap().is_finite(),
        NodeKind::Array(xs) => xs.iter().any(overflows),
        NodeKind::Object(es) => es.iter().any(|(_, v)| overflows(v)),
        _ => false,
    }
}

fn same_shape(a: &Node, b: &Node, src: &str) {
    match (&a.kind, &b.kind) {
        (NodeKind::Null, NodeKind::Null) | (NodeKind::Unloaded, NodeKind::Unloaded) => {}
        (NodeKind::Bool(x), NodeKind::Bool(y)) => assert_eq!(x, y, "{src}"),
        (NodeKind::Str(x), NodeKind::Str(y)) => assert_eq!(x, y, "{src}"),
        (NodeKind::Int(_) | NodeKind::Dec(_), NodeKind::Int(_) | NodeKind::Dec(_)) => {
            let fa = num_f64(a);
            let fb = num_f64(b);
            assert!(fa.is_finite() && fb.is_finite(), "{src}");
            assert_eq!(bits_norm(fa), bits_norm(fb), "{src}\n{fa} vs {fb}");
        }
        (NodeKind::Array(x), NodeKind::Array(y)) => {
            assert_eq!(x.len(), y.len(), "{src}");
            for (i, j) in x.iter().zip(y) {
                same_shape(i, j, src);
            }
        }
        (NodeKind::Object(x), NodeKind::Object(y)) => {
            assert_eq!(x.len(), y.len(), "{src}");
            for (k, v) in x {
                let other = y.iter().find(|(kk, _)| kk == k).unwrap_or_else(|| panic!("{src}"));
                same_shape(v, &other.1, src);
            }
        }
        _ => panic!("形が違う: {src}"),
    }
}

fn assert_utf16_keys(n: &Node, src: &str) {
    match &n.kind {
        NodeKind::Object(es) => {
            for w in es.windows(2) {
                assert!(
                    w[0].0.encode_utf16().cmp(w[1].0.encode_utf16()) != std::cmp::Ordering::Greater,
                    "{src}"
                );
            }
            for (_, c) in es {
                assert_utf16_keys(c, src);
            }
        }
        NodeKind::Array(xs) => {
            for c in xs {
                assert_utf16_keys(c, src);
            }
        }
        _ => {}
    }
}

fn assert_compact(s: &str) {
    let b = s.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    let mut esc = false;
    while i < b.len() {
        let c = b[i];
        if in_str {
            if esc {
                esc = false;
            } else if c == b'\\' {
                esc = true;
            } else if c == b'"' {
                in_str = false;
            }
        } else {
            assert!(!c.is_ascii_whitespace(), "{s}");
            if c == b'"' {
                in_str = true;
            }
        }
        i += 1;
    }
}

fn must_err(src: &str) -> String {
    match from_str(src) {
        Ok(_) => panic!("通ってしまった: {src}"),
        Err(e) => e.to_string(),
    }
}

fn emit_stable(doc: &Document, src: &str) -> String {
    let once = doc.to_json().unwrap_or_else(|e| panic!("{src}\n{e}"));
    let twice = from_str(&once)
        .unwrap_or_else(|e| panic!("{src}\n{once}\n{e}"))
        .to_json()
        .unwrap();
    assert_eq!(once, twice, "{src}");
    once
}

#[test]
fn generated_json_canonical_and_binparse() {
    let mut rng = Rng(0x5A17_u64);
    let mut finite = 0u32;
    let mut rejected = 0u32;
    let mut bin_hits = 0u64;
    let mut rt = Runtime::new();

    for _ in 0..120 {
        let json = gen_value(&mut rng, 0);
        let doc = from_str(&json).unwrap_or_else(|e| panic!("{json}\n{e}"));
        let plain = emit_stable(&doc, &json);
        let again = from_str(&plain).unwrap();
        same_shape(&doc.to_value(), &again.to_value(), &json);

        let canon_src = format!("@no-as-any\n@canonical.jcs\n{plain}");
        if overflows(&doc.to_value()) {
            let err = from_str(&canon_src).unwrap().to_json().unwrap_err();
            assert!(err.to_string().contains("binary64"), "{json}\n{err}");
            rejected += 1;
            continue;
        }
        let cdoc = from_str(&canon_src).unwrap_or_else(|e| panic!("{canon_src}\n{e}"));
        let cout = cdoc.to_json().unwrap_or_else(|e| panic!("{json}\n{e}"));
        assert_compact(&cout);
        let cdoc2 = from_str(&format!("@no-as-any\n@canonical.jcs\n{cout}")).unwrap();
        assert_eq!(cdoc2.to_json().unwrap(), cout, "{json}");
        let rounded = from_str(&cout).unwrap();
        same_shape(&doc.to_value(), &rounded.to_value(), &json);
        assert_utf16_keys(&rounded.to_value(), &cout);
        finite += 1;

        if finite % 2 == 0 {
            let src = format!("@binparse\n@no-as-any\n{plain}");
            let a = rt.parse(&src, &ParseOptions::default()).unwrap();
            assert!(a.is_binary());
            assert_eq!(a.to_json().unwrap(), plain, "{json}");
            let b = rt.parse(&src, &ParseOptions::default()).unwrap();
            assert_eq!(a.to_json().unwrap(), b.to_json().unwrap());
            bin_hits = rt.cache_hits();
        }
    }

    assert!(finite >= 100, "finite={finite}");
    assert!(bin_hits >= 1, "hits={bin_hits}");
    for huge in ["1e309", "-1e309", "1e4000"] {
        let err = from_str(&format!("@no-as-any\n@canonical.jcs\n{huge}\n"))
            .unwrap()
            .to_json()
            .unwrap_err();
        assert!(err.to_string().contains("binary64"), "{huge}\n{err}");
        rejected += 1;
    }

    let mut obj = String::from("@no-as-any\n@canonical.jcs\n{");
    let keys = ["\u{FFFF}", "\u{10000}", "b", "a", "é", "あ"];
    for (i, k) in keys.iter().enumerate() {
        if i > 0 {
            obj.push(',');
        }
        push_string(&mut obj, k);
        obj.push(':');
        obj.push_str(&i.to_string());
    }
    obj.push('}');
    let sorted = from_str(&obj).unwrap().to_json().unwrap();
    let parsed = from_str(&sorted).unwrap().to_value();
    let NodeKind::Object(es) = &parsed.kind else {
        panic!("{sorted}");
    };
    let got: Vec<&str> = es.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(got, vec!["a", "b", "é", "あ", "\u{10000}", "\u{FFFF}"], "{sorted}");

    let dup = must_err(r#"{"a":1,"a":2}"#);
    assert!(dup.contains("重複"), "{dup}");
    let proto = from_str(r#"{"__proto__":1}"#).unwrap();
    assert_eq!(proto.pointer("/__proto__").unwrap().as_i64(), Some(1));
    let banned = must_err("@ban_proto_keys.true\n{\"__proto__\":1}");
    assert!(banned.contains("プロトタイプ"), "{banned}");

    let mut deep = String::new();
    for _ in 0..70 {
        deep.push('[');
    }
    deep.push('1');
    for _ in 0..70 {
        deep.push(']');
    }
    assert!(must_err(&deep).contains("max_depth"));

    let typed = from_str("@strict\n{\"n\": 25 as int32 and range<0, 100>, \"s\": \"hello\" as str}\n").unwrap();
    assert_eq!(typed.pointer("/n").unwrap().as_i64(), Some(25));
    assert!(must_err("@strict\n300 as int8\n").contains("範囲"));

    eprintln!("soak finite={finite} rejected={rejected} bin_hits={bin_hits}");
}
