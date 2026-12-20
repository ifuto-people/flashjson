import pathlib
import flashjson

v = flashjson.parse('{"a":1,"b":[true,null]}')
assert v["a"] == 1
assert flashjson.decode_jsonbin(flashjson.encode_jsonbin({"name": "flashjson_id"}))["name"] == "flashjson_id"
root = pathlib.Path(__file__).resolve().parents[2]
golden = (root / "target" / "golden.jsonbin").read_bytes()
decoded = flashjson.decode_jsonbin(golden)
assert decoded["a"] == 1 and decoded["name"] == "flashjson_id" and len(decoded["xs"]) == 20
deflated = flashjson.decode_jsonbin((root / "target" / "golden.deflate.jsonbin").read_bytes())
assert deflated["name"] == "flashjson_id"
for name in ("golden.zstd.jsonbin", "golden.lz4.jsonbin"):
    packed = flashjson.decode_jsonbin((root / "target" / name).read_bytes())
    assert packed["name"] == "flashjson_id"
for cid in (1, 2, 3):
    packed = flashjson.encode_jsonbin({"k": "flashjson_id", "n": 3}, cid)
    assert flashjson.decode_jsonbin(packed)["k"] == "flashjson_id"
print("python ok")
