import Foundation

let parsed = try FlashJson.parse("{\"a\":1,\"name\":\"flashjson_id\"}") as! [String: Any]
precondition(parsed["a"] as? Int == 1)
let root = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
let golden = try Data(contentsOf: root.appendingPathComponent("target/golden.jsonbin"))
let decoded = try FlashJson.decodeJsonbin(golden) as! [String: Any]
precondition(decoded["a"] as? Int == 1)
precondition(decoded["name"] as? String == "flashjson_id")
precondition((decoded["xs"] as? [Any])?.count == 20)
let deflated = try FlashJson.decodeJsonbin(Data(contentsOf: root.appendingPathComponent("target/golden.deflate.jsonbin"))) as! [String: Any]
precondition(deflated["name"] as? String == "flashjson_id")
for name in ["target/golden.zstd.jsonbin", "target/golden.lz4.jsonbin"] {
    let packed = try FlashJson.decodeJsonbin(Data(contentsOf: root.appendingPathComponent(name))) as! [String: Any]
    precondition(packed["name"] as? String == "flashjson_id")
}
print("swift ok")
