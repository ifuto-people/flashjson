#[test]
fn dump_golden_jsonbin() {
    let doc = flashjson::from_str("{\"a\":1,\"name\":\"flashjson_id\",\"xs\":[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19]}").unwrap();
    let bytes = flashjson::to_jsonbin_with(&doc, 0).unwrap();
    std::fs::write("target/golden.jsonbin", bytes).unwrap();
    let deflated = flashjson::to_jsonbin_with(&doc, 3).unwrap();
    std::fs::write("target/golden.deflate.jsonbin", deflated).unwrap();
    let zstd = flashjson::to_jsonbin_with(&doc, 1).unwrap();
    std::fs::write("target/golden.zstd.jsonbin", zstd).unwrap();
    let lz4 = flashjson::to_jsonbin_with(&doc, 2).unwrap();
    std::fs::write("target/golden.lz4.jsonbin", lz4).unwrap();
}
