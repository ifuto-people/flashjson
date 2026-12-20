const fs = require("fs");
const fj = require("./flashjson");

const v = fj.parse('{"a":1,"b":[true,null],"u": 3000ms}');
if (v.a !== 1 || v.u.unit !== "ms") throw new Error("parse");
const packed = fj.encodeJsonbin(fj.parse('{"name":"flashjson_id"}'), 0);
const back = fj.decodeJsonbin(packed);
if (back.name !== "flashjson_id") throw new Error("jsonbin");
const ids = Array.from({ length: 20 }, (_, i) => i);
const tarr = fj.decodeJustpack(fj.encodeJustpack(ids));
if (tarr.join() !== ids.join()) throw new Error("tarr");

const golden = fs.readFileSync("target/golden.jsonbin");
const decoded = fj.decodeJsonbin(golden);
if (decoded.a !== 1 || decoded.name !== "flashjson_id" || decoded.xs.length !== 20) {
  throw new Error("rust golden: " + JSON.stringify(decoded));
}
const deflated = fj.decodeJsonbin(fs.readFileSync("target/golden.deflate.jsonbin"));
if (deflated.name !== "flashjson_id") throw new Error("deflate golden");
for (const name of ["target/golden.zstd.jsonbin", "target/golden.lz4.jsonbin"]) {
  const decoded = fj.decodeJsonbin(fs.readFileSync(name));
  if (decoded.name !== "flashjson_id") throw new Error(name);
}
console.log("javascript ok");
