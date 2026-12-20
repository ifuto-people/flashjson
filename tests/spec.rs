use flashjson::{parse_with, Document, ParseOptions, Runtime};

fn doc(src: &str) -> Document {
    flashjson::from_str(src).unwrap_or_else(|e| panic!("{src}\n{e:?}"))
}

fn err_of(src: &str) -> String {
    match flashjson::from_str(src) {
        Ok(_) => panic!("通ってしまった: {src}"),
        Err(e) => e.to_string(),
    }
}

fn with_name(src: &str, filename: &str) -> Result<Document, flashjson::Error> {
    parse_with(
        src,
        &ParseOptions {
            filename: Some(filename.into()),
            base_dir: None,
        },
    )
}

#[test]
fn plain_json_and_exact_integer() {
    let d = doc(r#"{"a":1,"b":[true,null,"as"]}"#);
    assert!(!d.is_binary());
    assert_eq!(d.to_json().unwrap(), r#"{"a":1,"b":[true,null,"as"]}"#);
    let n = doc("9007199254740993");
    assert_eq!(n.to_value().as_int_string().as_deref(), Some("9007199254740993"));
    assert!(n.to_value().as_f64().is_none());
}

#[test]
fn strict_requires_as_and_extension() {
    assert_eq!(doc("1").to_json().unwrap(), "1");
    assert!(err_of("@strict\n1").contains("厳格"));
    let plain = with_name("1", "a.json").unwrap();
    assert_eq!(plain.pointer("").unwrap().as_i64(), Some(1));
    let ok = with_name("1 as int32", "a.json").unwrap();
    assert_eq!(ok.pointer("").unwrap().as_i64(), Some(1));
}

#[test]
fn comments_trailing_and_compat() {
    let d = doc("@no-as-any\n@allow_comments\n{\"a\": 1} // x\n");
    assert_eq!(d.pointer("/a").unwrap().as_i64(), Some(1));
    let d = doc("@no-as-any\n@trailing_comma.true\n{\"a\": 1,}\n");
    assert_eq!(d.pointer("/a").unwrap().as_i64(), Some(1));
    assert!(err_of("@compat.json\n1_000").contains("字句") || err_of("@compat.json\n1_000").contains("数値"));
    assert!(err_of("@compat.json\n{\"a\":1} // z\n").contains("コメント"));
}

#[test]
fn brc_and_comma_modifier() {
    let d = doc("@strict\n{\n@brc.as.int32\n\"a\": 1, \"b\": 2\n}\n");
    assert_eq!(d.pointer("/a").unwrap().as_i64(), Some(1));
    assert_eq!(d.pointer("/b").unwrap().as_i64(), Some(2));
    let d = doc("[14 as int8, immutable, 20 as int8]\n");
    assert_eq!(d.pointer("/0").unwrap().as_i64(), Some(14));
    assert_eq!(d.pointer("/1").unwrap().as_i64(), Some(20));
    assert!(d.to_flashjson().unwrap().contains("immutable"));
    assert!(d.to_value().get_index(0).unwrap().mods.immutable);
    assert!(!d.to_value().get_index(1).unwrap().mods.immutable);
}

#[test]
fn literals_and_null() {
    assert_eq!(doc("@strict\n0xFF as int32").to_value().as_i64(), Some(255));
    assert_eq!(doc("@strict\n0b1010 as int32").to_value().as_i64(), Some(10));
    assert_eq!(doc("@strict\n0o10 as int32").to_value().as_i64(), Some(8));
    assert_eq!(
        doc("@strict\nr\"C:\\Users\\name\" as str").to_value().as_str(),
        Some(r"C:\Users\name")
    );
    let d = doc("@strict\nnull.int32\n");
    assert!(d.to_value().is_null());
    assert!(err_of("@strict\nnull as int32").contains("型"));
    let glued = err_of("127as int8");
    assert!(glued.contains("空白") || glued.contains("連結") || glued.contains("単位"), "{glued}");
    assert!(err_of("@strict\n127 asint128").contains("離して"));
}

#[test]
fn security_and_duplicates() {
    assert_eq!(doc(r#"{"__proto__": 1}"#).pointer("/__proto__").unwrap().as_i64(), Some(1));
    assert!(err_of("@ban_proto_keys.true\n{\"__proto__\": 1}").contains("プロトタイプ"));
    assert!(err_of(r#"{"a":1,"a":2}"#).contains("重複"));
    assert!(err_of("@nope\n1").contains("未知の宣言"));
    assert!(err_of("@strict\n1 as notatype").contains("未知の型"));
}

#[test]
fn profiles_and_refinements() {
    let d = doc("@profile.core\n@strict\n{\"a\": 25 as int32 and range<0, 120>}\n");
    assert_eq!(d.pointer("/a").unwrap().as_i64(), Some(25));
    assert!(err_of("@profile.core\n@strict\n1.5 as bf16").contains("プロファイル"));
    assert!(doc("@profile.ml\n@strict\n0.0012 as bf16").to_json().unwrap().contains("0.0012"));
    let masked = doc("@profile.sec\n@strict\n{\"p\": \"abcdef\" as str, logmask.partial<2>}\n");
    assert_eq!(masked.to_json().unwrap(), r#"{"p":"****ef"}"#);
    assert!(err_of("@profile.core\n@strict\n{\"p\": \"a\" as str, logmask}").contains("プロファイル"));
}

#[test]
fn uninhabited_types() {
    for src in [
        "10 as int8 and range<200, 300>",
        "1 as range<(10, 5)>",
        "1 as range<(5, 5)>",
        "\"a\" as str and int32",
        "1 as never",
        "4 as multiple_of<0>",
        "1 as fixed<4, 8>",
        "1 as bitint<0>",
        "1 as int8 and const<200>",
        "1 as int8 and enum<200, 300>",
        "[] as fixed_array<never, 2>",
    ] {
        let msg = err_of(&format!("@strict\n{src}\n"));
        assert!(msg.contains("矛盾") || msg.contains("値を持てない"), "{src} => {msg}");
    }
    assert!(doc("@strict\n5 as range<[5, 5]>").to_value().as_i64() == Some(5));
    assert!(doc("@strict\n[] as array<never>").to_json().unwrap() == "[]");
    assert!(doc("@strict\nnull as never?").to_value().is_null());
}

#[test]
fn numbers_text_and_structures() {
    assert_eq!(doc("@strict\n0.1 as decimal64").to_json().unwrap(), "0.1");
    assert_eq!(doc("@strict\n19.99 as decimal128").to_json().unwrap(), "19.99");
    assert!(doc("@strict\n12.75 as fixed<16, 4>").to_json().unwrap().starts_with("12.75"));
    assert!(err_of("@strict\n1.2300000000000000000001 as f32").contains("細かい"));
    assert_eq!(doc("@strict\n1.5 as f16").to_json().unwrap(), "1.5");
    assert_eq!(doc("@strict\n3.14159 as f64").to_json().unwrap(), "3.14159");
    assert_eq!(doc("@strict\n448.0 as fp8_e4m3<sat>").to_value().as_f64(), Some(448.0));
    let m = doc("@strict\n[[1, 2], [3, 4]] as matrix<int32, 2, 2>");
    assert_eq!(m.pointer("/1/0").unwrap().as_i64(), Some(3));
    assert_eq!(doc("@strict\n\"1.2.3\" as semver").to_value().as_str(), Some("1.2.3"));
    assert!(doc("@strict\n\"GB82WEST12345698765432\" as iban").to_value().as_str().is_some());
    assert!(doc("@strict\n\"9780306406157\" as isbn").to_value().as_str().is_some());
    let g = doc("@strict\n\"\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}\" as grapheme");
    assert!(g.to_value().as_str().is_some());
    let secret = doc("@strict\n{\"p\": \"secret-value\" as secret}");
    assert_eq!(secret.to_json().unwrap(), r#"{"p":"***"}"#);
}

#[test]
fn overflow_assert_depth_pointer() {
    assert_eq!(doc("@overflow.wrap\n@strict\n128 as int8").to_value().as_i64(), Some(-128));
    assert_eq!(doc("@overflow.clamp\n@strict\n200 as int8").to_value().as_i64(), Some(127));
    assert!(doc("@overflow.promote\n@strict\n200 as int8").to_flashjson().unwrap().contains("int16"));
    let d = doc("@strict\n{\n@assert(end >= start)\n\"start\": 1 as int32, \"end\": 3 as int32\n}\n");
    assert_eq!(d.pointer("/end").unwrap().as_i64(), Some(3));
    assert!(err_of("@strict\n{\n@assert(end >= start)\n\"start\": 5 as int32, \"end\": 1 as int32\n}\n").contains("表明"));
    let d = doc(r#"{"a":{"b":[10,20]}}"#);
    assert_eq!(d.pointer("/a/b/1").unwrap().as_i64(), Some(20));
    assert!(d.pointer("/a/b/01").is_none());
    let mut deep = String::new();
    for _ in 0..70 {
        deep.push('[');
    }
    deep.push('1');
    for _ in 0..70 {
        deep.push(']');
    }
    assert!(err_of(&deep).contains("max_depth"));
}

#[test]
fn canonical_sorts_keys() {
    let d = doc("@no-as-any\n@canonical.jcs\n{\"b\":1,\"a\":2}\n");
    assert_eq!(d.to_json().unwrap(), r#"{"a":2,"b":1}"#);
}

#[test]
fn canonical_jcs_numbers() {
    let src = concat!(
        "@no-as-any\n@canonical.jcs\n",
        r#"{"numbers":[333333333.33333329,1E30,4.50,2e-3,0.000000000000000000000000001],"string":"\u20ac$\u000F\u000aA'\u0042\u0022\u005c\\\"\/","literals":[null,true,false]}"#,
        "\n",
    );
    let got = doc(src).to_json().unwrap();
    let expect = "{\"literals\":[null,true,false],\"numbers\":[333333333.3333333,1e+30,4.5,0.002,1e-27],\"string\":\"€$\\u000f\\nA'B\\\"\\\\\\\\\\\"/\"}";
    assert_eq!(got, expect);
    assert_eq!(
        doc("@no-as-any\n@canonical.jcs\n9007199254740993\n").to_json().unwrap(),
        "9007199254740992"
    );
    assert_eq!(
        doc("@no-as-any\n@canonical.jcs\n-0.0\n").to_json().unwrap(),
        "0"
    );
    let nan = doc("@no-as-any\n@allow_nan\n@canonical.jcs\nNaN\n").to_json();
    assert!(nan.unwrap_err().to_string().contains("NaN"));
    let huge = doc("@no-as-any\n@canonical.jcs\n1e309\n").to_json();
    assert!(huge.unwrap_err().to_string().contains("binary64"));
}

#[test]
fn binparse_cache_and_index() {
    let src = "@binparse\n@strict\n{\"n\": 9007199254740993 as int64}\n";
    let mut rt = Runtime::new();
    let a = rt.parse(src, &ParseOptions::default()).unwrap();
    assert!(a.is_binary());
    assert_eq!(rt.cache_misses(), 1);
    let b = rt.parse(src, &ParseOptions::default()).unwrap();
    assert_eq!(rt.cache_hits(), 1);
    assert_eq!(
        b.pointer("/n").unwrap().as_int_string().as_deref(),
        Some("9007199254740993")
    );
    let small = "@binparse\n@strict\n{\"a\": 1 as int32, \"b\": 2 as int32}\n";
    let s = rt.parse(small, &ParseOptions::default()).unwrap();
    assert_eq!(s.binary_stats().unwrap().indexed_objects, 0);
    assert_eq!(s.pointer("/b").unwrap().as_i64(), Some(2));
    let mut big = String::from("@binparse\n@strict\n{\n");
    for i in 0..20 {
        big.push_str(&format!("\"k{i:02}\": {i} as int32"));
        if i != 19 {
            big.push(',');
        }
        big.push('\n');
    }
    big.push_str("}\n");
    let mut wide = rt.parse(&big, &ParseOptions::default()).unwrap();
    assert_eq!(wide.binary_stats().unwrap().indexed_objects, 1);
    assert_eq!(wide.pointer("/k19").unwrap().as_i64(), Some(19));
    assert!(wide.try_set_pointer("/k00", flashjson::from_str("0").unwrap().to_value()).is_err());
}

#[test]
fn import_hash_and_skip_cache() {
    let dir = std::env::temp_dir().join(format!("flashjson-import-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let body = b"@type Id = int32\n";
    let path = dir.join("types.json");
    std::fs::write(&path, body).unwrap();
    let hex = flashjson::hex32(&flashjson::sha256(body));
    let src = format!("@import.\"types.json\" sha256:{hex}\n1 as Id\n");
    let opt = ParseOptions {
        filename: Some(dir.join("main.json").display().to_string()),
        base_dir: Some(dir.clone()),
    };
    let d = parse_with(&src, &opt).unwrap();
    assert_eq!(d.to_value().as_i64(), Some(1));
    std::fs::write(&path, b"@type Id = int8\n").unwrap();
    let bad = match parse_with(&src, &opt) {
        Ok(_) => panic!("改ざんした import が通った"),
        Err(e) => e,
    };
    assert!(bad.to_string().contains("sha256"), "{bad}");
    std::fs::write(&path, body).unwrap();
    let cached = format!("@binparse\n{src}");
    let mut rt = Runtime::new();
    rt.parse(&cached, &opt).unwrap();
    rt.parse(&cached, &opt).unwrap();
    assert_eq!(rt.cache_hits(), 0);
    assert_eq!(rt.cache_misses(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}
