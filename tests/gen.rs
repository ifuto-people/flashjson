use flashjson::{NodeKind, Runtime};

fn value(src: &str) -> flashjson::Node {
    flashjson::parse(src)
        .unwrap_or_else(|e| panic!("{src}: {e}"))
        .to_value()
}

fn msg(src: &str) -> String {
    match flashjson::parse(src) {
        Err(e) => e.message,
        Ok(_) => panic!("通った: {src}"),
    }
}

fn field_int(src: &str, key: &str) -> i64 {
    let node = value(src);
    let child = node.get(key).unwrap_or_else(|| panic!("{src}: {key} がない"));
    match &child.kind {
        NodeKind::Int(n) => n.to_i64().unwrap_or_else(|| panic!("{src}: 大きすぎる")),
        other => panic!("{src}: {other:?}"),
    }
}

fn int(src: &str) -> i64 {
    match value(src).kind {
        NodeKind::Int(n) => n.to_i64().unwrap_or_else(|| panic!("{src}: 大きすぎる")),
        other => panic!("{src}: {other:?}"),
    }
}

fn text(src: &str) -> String {
    match value(src).kind {
        NodeKind::Str(s) => s,
        other => panic!("{src}: {other:?}"),
    }
}

fn num(src: &str) -> f64 {
    match value(src).kind {
        NodeKind::Dec(d) => d.to_f64(),
        NodeKind::Int(n) => n.to_dec_string().parse().unwrap(),
        other => panic!("{src}: {other:?}"),
    }
}

fn boolean(src: &str) -> bool {
    match value(src).kind {
        NodeKind::Bool(v) => v,
        other => panic!("{src}: {other:?}"),
    }
}

#[test]
fn random_seed_range_and_equals_key() {
    let src = r#"{ "value"= ;random<1, 100, s-7> }"#;
    let a = field_int(src, "value");
    assert_eq!(a, field_int(src, "value"));
    assert!((1..=100).contains(&a));
    assert_eq!(int(";random<1, 100, s-(7)>"), a);
    assert_eq!(int(r#";random<1, 100, s-("seed")>"#), int(r#";random<1, 100, s-("seed")>"#));
    let mut seen = std::collections::HashSet::new();
    for i in 1..=40 {
        let n = int(&format!(";random<1, 1000000, s-{i}>"));
        assert!((1..=1_000_000).contains(&n));
        seen.insert(n);
    }
    assert!(seen.len() > 30);
}

#[test]
fn random_crypt_and_float_and_errors() {
    for _ in 0..30 {
        let n = int(";random<1, 100, crypt>");
        assert!((1..=100).contains(&n));
    }
    let mut varied = std::collections::HashSet::new();
    for _ in 0..20 {
        varied.insert(int(";random<1, 1000000, crypt>"));
    }
    assert!(varied.len() > 1);
    let f = num(";random<0.0, 1.0, s-3>");
    assert_eq!(f, num(";random<0.0, 1.0, s-3>"));
    assert!((0.0..=1.0).contains(&f));
    assert_eq!(int(";random<-10, -1, s-2>"), int(";random<-10, -1, s-2>"));
    assert!((-10..=-1).contains(&int(";random<-10, -1, s-2>")));
    assert!(msg(";random<5, 1>").contains("下限"));
    assert!(msg(";random<1, 100, s-1, crypt>").contains("同時"));
    assert!(msg(";nope<1>").contains("未知の生成"));
    assert!(msg(";random<1, 100, s-([1])>").contains("シード"));
}

#[test]
fn strict_inferred_type_and_override() {
    assert_eq!(int(";random<4, 4, s-1>"), 4);
    assert!(msg(";random<200, 300, s-1> as int8").contains("範囲"));
    let doc = flashjson::parse(
        r#"@canonical.jcs
{"b"= ;random<2, 2, s-1>, "a"= 1 as int32}"#,
    )
    .unwrap();
    assert_eq!(doc.to_json().unwrap(), r#"{"a":1,"b":2}"#);
}

#[test]
fn plain_json_unchanged() {
    let doc = flashjson::parse(r#"{"a":1,"b":";random<1, 2>"}"#).unwrap();
    assert_eq!(doc.to_json().unwrap(), r#"{"a":1,"b":";random<1, 2>"}"#);
    assert!(msg("@compat.json\n{\"a\"= 1}").contains('='));
}

#[test]
fn pick_uuid_ids() {
    let color = text(";pick<red, blue, green, s-3>");
    assert_eq!(color, text(";pick<red, blue, green, s-3>"));
    assert!(matches!(color.as_str(), "red" | "blue" | "green"));
    assert_eq!(text(";choice<\"a\", \"b\", s-9>"), text(";choice<\"a\", \"b\", s-9>"));
    let id = text(";uuid<v4, s-1>");
    assert_eq!(id, text(";uuid<v4, s-1>"));
    assert_eq!(id.len(), 36);
    assert_eq!(&id[14..15], "4");
    assert!(matches!(&id[19..20], "8" | "9" | "a" | "b"));
    let v7 = text(";uuid<v7, s-1>");
    assert_eq!(&v7[14..15], "7");
    let ulid = text(";ulid<s-1>");
    assert_eq!(ulid.len(), 26);
    assert!(ulid.chars().all(|c| "0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(c)));
    let nano = text(";nanoid<8, s-2>");
    assert_eq!(nano, text(";nanoid<8, s-2>"));
    assert_eq!(nano.len(), 8);
    assert_eq!(text(";nanoid<s-4>").len(), 21);
}

#[test]
fn time_text_and_hash() {
    let now = text(";now");
    assert!(now.ends_with('Z'));
    assert_eq!(now.len(), 20);
    assert_eq!(text(";now<date>").len(), 10);
    let ms = int(";now<ms>");
    assert!(ms > 1_700_000_000_000);
    assert_eq!(text(r#";upper<"aBあ">"#), "ABあ");
    assert_eq!(text(r#";lower<"aB">"#), "ab");
    assert_eq!(text(r#";trim<"  a  ">"#), "a");
    assert_eq!(int(r#";len<"あいう">"#), 3);
    assert_eq!(int(";len<[1, 2, 3]>"), 3);
    assert_eq!(text(r#";concat<"a", "b", "c">"#), "abc");
    assert_eq!(text(r#";repeat<"xy", 3>"#), "xyxyxy");
    assert_eq!(text(r#";join<",", ["a", "b"]>"#), "a,b");
    assert_eq!(text(r#";substr<"hello", 1, 4>"#), "ell");
    assert_eq!(text(r#";replace<"a-b-a", "-", "_">"#), "a_b_a");
    assert_eq!(
        text(r#";sha256<"abc">"#),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn numbers_bytes_and_env() {
    assert_eq!(int(";clamp<10, 0, 3>"), 3);
    assert_eq!(int(";abs<-4>"), 4);
    assert_eq!(int(";min<3, 1, 2>"), 1);
    assert_eq!(int(";max<3, 1, 2>"), 3);
    assert_eq!(int(";sum<1, 2, 3>"), 6);
    assert_eq!(int(";sum<[1, 2, 3]>"), 6);
    assert_eq!(int(";pow<2, 10>"), 1024);
    assert_eq!(int(";floor<1.9>"), 1);
    assert_eq!(int(";ceil<-1.2>"), -1);
    let roll = int(";roll<2, 6, s-1>");
    assert_eq!(roll, int(";roll<2, 6, s-1>"));
    assert!((2..=12).contains(&roll));
    let hex = text(";hex<4, s-1>");
    assert_eq!(hex, text(";hex<4, s-1>"));
    assert_eq!(hex.len(), 8);
    assert!(hex.chars().all(|c| c.is_ascii_hexdigit()));
    let b64 = text(";base64<3, s-1>");
    assert_eq!(b64, text(";base64<3, s-1>"));
    assert_eq!(b64.len(), 4);
    match value(";bytes<2, s-1>").kind {
        NodeKind::Array(xs) => {
            assert_eq!(xs.len(), 2);
            for x in xs {
                let NodeKind::Int(n) = x.kind else { panic!("int") };
                let n = n.to_i64().unwrap();
                assert!((0..=255).contains(&n));
            }
        }
        other => panic!("{other:?}"),
    }
    assert!(boolean(";bool<s-1>") == boolean(";bool<s-1>"));
    assert_eq!(text(r#";env<"FlashJson_MISSING_ENV_9f3a", "fallback">"#), "fallback");
    assert!(msg(r#";env<"FlashJson_MISSING_ENV_9f3a">"#).contains("環境変数"));
    if let Ok(root) = std::env::var("SystemRoot") {
        assert_eq!(text(r#";env<"SystemRoot">"#), root);
    }
}

#[test]
fn binparse_cache_skips_volatile() {
    let mut rt = Runtime::new();
    let seeded = "@binparse\n;random<1, 100, s-9>";
    let a = rt.parse(seeded, &Default::default()).unwrap().to_json().unwrap();
    let b = rt.parse(seeded, &Default::default()).unwrap().to_json().unwrap();
    assert_eq!(a, b);
    assert_eq!(rt.cache_hits(), 1);

    let mut rt = Runtime::new();
    let live = "@binparse\n;now<us>";
    let _ = rt.parse(live, &Default::default()).unwrap();
    let _ = rt.parse(live, &Default::default()).unwrap();
    assert_eq!(rt.cache_hits(), 0);
}
