use flashjson::{from_str, NodeKind};

fn err(src: &str) -> String {
    match from_str(src) {
        Err(e) => e.message,
        Ok(_) => panic!("通った: {src}"),
    }
}

#[test]
fn units_tags_null_and_ranges() {
    let d = from_str("@no-as-any\n{\"t\": 3000ms, \"m\": 16GiB, \"c\": 36.5C}").unwrap();
    assert_eq!(d.pointer("/t").unwrap().as_i64(), Some(3000));
    assert_eq!(d.pointer("/t").unwrap().unit.as_deref(), Some("ms"));
    assert!(err("12foo").contains("単位") || err("12foo").contains("連結"));
    assert!(err("12as").contains("単位") || err("12as").contains("連結"));
    let d = from_str("@no-as-any\nd\"123.45\"").unwrap();
    assert_eq!(d.to_value().as_f64(), Some(123.45));
    assert!(from_str("@no-as-any\nt\"2026-12-19T12:54:31+09:00\"").is_ok());
    assert!(err("@no-as-any\nhex\"abc\"").contains("hex"));
    let d = from_str("@strict\nnull.str(redacted)").unwrap();
    assert_eq!(d.to_value().null_reason.as_deref(), Some("redacted"));
    let d = from_str("@no-as-any\n0..=100 step 10").unwrap();
    match d.to_value().kind {
        NodeKind::Array(xs) => {
            assert_eq!(xs.len(), 11);
            assert_eq!(xs[0].as_i64(), Some(0));
            assert_eq!(xs[10].as_i64(), Some(100));
        }
        other => panic!("{other:?}"),
    }
    assert!(err("@no-as-any\n@max_range_elems.8\n0..=100 step 10").contains("max_range_elems"));
    assert!(err("@no-as-any\n0..=1000000000").contains("max_range_elems"));
}

#[test]
fn anchors_env_patch_and_security_defaults() {
    let src = r#"@no-as-any
{
  "base": &cpu { "mem": 16 },
  "gpu": { ...*cpu, "gpus": 4 }
}"#;
    let d = from_str(src).unwrap();
    assert_eq!(d.pointer("/gpu/mem").unwrap().as_i64(), Some(16));
    assert_eq!(d.pointer("/gpu/gpus").unwrap().as_i64(), Some(4));
    assert!(err("@no-as-any\n{\"a\": &x *x}").contains("循環") || err("@no-as-any\n{\"a\": &x *x}").contains("アンカー"));
    assert!(err("$env(\"API_KEY\")").contains("allow_env"));
    let d = from_str("@allow_env.true\n@no-as-any\n$env(\"PORT\", 8080)").unwrap();
    match &d.to_value().kind {
        NodeKind::Env { name, default } => {
            assert_eq!(name, "PORT");
            assert_eq!(default.as_ref().unwrap().as_i64(), Some(8080));
        }
        other => panic!("{other:?}"),
    }
    let d = from_str("@diff\n@no-as-any\n{\"timeout\": 1, \"tags\": [\"a\"]}\npatch { set \"timeout\" = 5; del \"old\"; append \"tags\" = \"prod\"; }").unwrap();
    assert_eq!(d.pointer("/timeout").unwrap().as_i64(), Some(5));
    assert_eq!(d.pointer("/tags/1").unwrap().as_str(), Some("prod"));
    let d = from_str("{\"note\": \"\u{202E}abc\"}").unwrap();
    assert_eq!(d.pointer("/note").unwrap().as_str(), Some("\u{202E}abc"));
    assert!(err("{\"\u{202E}k\": 1}").contains("双方向"));
    let d = from_str("@no-as-any\n/// timeout\n{\"ms\": 1}").unwrap();
    assert_eq!(d.pointer("/ms").unwrap().doc.as_deref(), Some("timeout"));
}

#[test]
fn added_types_and_jsonbin() {
    assert!(from_str("@strict\n0.4 as probability").is_ok());
    assert!(err("@strict\n1.4 as probability").contains("範囲"));
    assert!(from_str("@strict\n35.6 as lat").is_ok());
    assert!(err("@strict\n120 as lat").contains("範囲"));
    let doc = from_str("{\"a\":1,\"b\":[true,null]}").unwrap();
    let bytes = flashjson::to_jsonbin(&doc).unwrap();
    assert_eq!(&bytes[..4], b"FJSN");
    let back = flashjson::parse_bytes(&bytes, &Default::default()).unwrap();
    assert_eq!(back.to_json().unwrap(), doc.to_json().unwrap());
    let frame = flashjson::ds_encode(3, b"abc", true).unwrap();
    let (seq, payload) = flashjson::ds_decode(&frame).unwrap();
    assert_eq!(seq, 3);
    assert_eq!(payload, b"abc");
    let packed = flashjson::to_jsonbin_with(&doc, 3).unwrap();
    assert_eq!(packed[6], 3);
    let back = flashjson::parse_bytes(&packed, &Default::default()).unwrap();
    assert_eq!(back.to_json().unwrap(), doc.to_json().unwrap());
}

#[test]
fn units_json_and_added_syntax() {
    let d = from_str("@no-as-any\n3000ms").unwrap();
    assert_eq!(d.to_json().unwrap(), "3000ms");
    assert_eq!(d.to_flashjson().unwrap(), "3000ms");
    let d = from_str("@no-as-any\nnull ?? 7").unwrap();
    assert_eq!(d.to_value().as_i64(), Some(7));
    let d = from_str("@no-as-any\nu\"550e8400-e29b-41d4-a716-446655440000\"").unwrap();
    assert_eq!(d.to_value().as_str(), Some("550e8400-e29b-41d4-a716-446655440000"));
    assert!(err("@no-as-any\nu\"not-a-uuid\"").contains("UUID"));
    let d = from_str("@no-as-any\nipv4\"127.0.0.1\"").unwrap();
    assert_eq!(d.to_value().as_str(), Some("127.0.0.1"));
    let d = from_str("@no-as-any\ncolor\"#AbC\"").unwrap();
    assert_eq!(d.to_value().as_str(), Some("#abc"));
    let d = from_str("@compress.none\n@no-as-any\n{\"name\": \"flashjson_id\"}").unwrap();
    let bytes = flashjson::to_jsonbin(&d).unwrap();
    assert_eq!(bytes[6], 0);
    let back = flashjson::parse_bytes(&bytes, &Default::default()).unwrap();
    assert_eq!(back.pointer("/name").unwrap().as_str(), Some("flashjson_id"));
    let ids: Vec<i64> = (0..20).collect();
    let src = format!("@no-as-any\n{:?}", ids);
    let d = from_str(&src).unwrap();
    let bytes = flashjson::to_jsonbin_with(&d, 0).unwrap();
    let back = flashjson::parse_bytes(&bytes, &Default::default()).unwrap();
    assert_eq!(back.to_json().unwrap(), d.to_json().unwrap());
}
