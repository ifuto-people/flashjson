"use strict";

const zlib = require("zlib");

function parse(text) {
  const p = new Parser(text);
  const value = p.value();
  p.skip();
  if (p.i < p.s.length) throw new Error("余分な入力があります");
  return value;
}

class Parser {
  constructor(s) {
    this.s = s;
    this.i = 0;
  }
  skip() {
    for (;;) {
      while (this.i < this.s.length && /\s/.test(this.s[this.i])) this.i++;
      if (this.s.startsWith("//", this.i)) {
        while (this.i < this.s.length && this.s[this.i] !== "\n") this.i++;
        continue;
      }
      if (this.s.startsWith("/*", this.i)) {
        const end = this.s.indexOf("*/", this.i + 2);
        if (end < 0) throw new Error("コメントが閉じていません");
        this.i = end + 2;
        continue;
      }
      if (this.s[this.i] === "@") {
        while (this.i < this.s.length && this.s[this.i] !== "\n") this.i++;
        continue;
      }
      break;
    }
  }
  value() {
    this.skip();
    let v = this.atom();
    this.skip();
    while (this.s.startsWith("??", this.i)) {
      this.i += 2;
      const alt = this.atom();
      if (v === null) v = alt;
      this.skip();
    }
    if (this.s.startsWith("as", this.i) && /\s/.test(this.s[this.i + 2] || " ")) {
      this.i += 2;
      this.skip();
      while (/[A-Za-z0-9_<> ,]/.test(this.s[this.i] || "")) this.i++;
    }
    return v;
  }
  atom() {
    this.skip();
    const c = this.s[this.i];
    if (c === "{") return this.object();
    if (c === "[") return this.array();
    if (c === '"') return this.string();
    if (this.s.startsWith("true", this.i)) { this.i += 4; return true; }
    if (this.s.startsWith("false", this.i)) { this.i += 5; return false; }
    if (this.s.startsWith("null", this.i)) { this.i += 4; return null; }
    const tagged = this.tagged();
    if (tagged !== undefined) return tagged;
    if (c === "-" || c === "+" || (c >= "0" && c <= "9")) return this.number();
    throw new Error("値が読めません: " + this.s.slice(this.i, this.i + 16));
  }
  tagged() {
    const tags = ["sha256", "semver", "email", "ipv6", "ipv4", "color", "ulid", "dur", "hex", "b64", "re", "d", "t", "u"];
    for (const tag of tags) {
      if (this.s.startsWith(tag + "\"", this.i)) {
        this.i += tag.length;
        const body = this.string();
        checkTag(tag, body);
        return body;
      }
    }
    return undefined;
  }
  object() {
    this.i++;
    const out = {};
    this.skip();
    if (this.s[this.i] === "}") { this.i++; return out; }
    for (;;) {
      this.skip();
      const key = this.s[this.i] === '"' ? this.string() : this.ident();
      this.skip();
      if (this.s[this.i] !== ":" && this.s[this.i] !== "=") throw new Error("キーの区切りがありません");
      this.i++;
      out[key] = this.value();
      this.skip();
      if (this.s[this.i] === ",") { this.i++; this.skip(); if (this.s[this.i] === "}") { this.i++; return out; } continue; }
      if (this.s[this.i] === "}") { this.i++; return out; }
      throw new Error("オブジェクトが閉じていません");
    }
  }
  array() {
    this.i++;
    const out = [];
    this.skip();
    if (this.s[this.i] === "]") { this.i++; return out; }
    for (;;) {
      out.push(this.value());
      this.skip();
      if (this.s[this.i] === ",") { this.i++; this.skip(); if (this.s[this.i] === "]") { this.i++; return out; } continue; }
      if (this.s[this.i] === "]") { this.i++; return out; }
      throw new Error("配列が閉じていません");
    }
  }
  string() {
    this.i++;
    let out = "";
    while (this.i < this.s.length) {
      const c = this.s[this.i++];
      if (c === '"') return out;
      if (c === "\\") {
        const e = this.s[this.i++];
        out += ({ n: "\n", t: "\t", r: "\r", '"': '"', "\\": "\\" }[e] ?? e);
      } else out += c;
    }
    throw new Error("文字列が閉じていません");
  }
  ident() {
    const m = /^[A-Za-z_][A-Za-z0-9_]*/.exec(this.s.slice(this.i));
    if (!m) throw new Error("キーがありません");
    this.i += m[0].length;
    return m[0];
  }
  number() {
    const m = /^[+-]?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?/.exec(this.s.slice(this.i));
    if (!m) throw new Error("数値がありません");
    this.i += m[0].length;
    const unit = /^[A-Za-z%/]+/.exec(this.s.slice(this.i));
    const n = Number(m[0]);
    if (unit) {
      this.i += unit[0].length;
      return { value: n, unit: unit[0] };
    }
    return n;
  }
}

function checkTag(tag, body) {
  if (tag === "u" && !/^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$/.test(body)) throw new Error("UUID ではありません");
  if (tag === "ipv4" && !/^\d{1,3}(\.\d{1,3}){3}$/.test(body)) throw new Error("ipv4 が不正です");
  if (tag === "color" && !/^#([0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/.test(body)) throw new Error("color が不正です");
  if (tag === "sha256" && !/^[0-9a-fA-F]{64}$/.test(body)) throw new Error("sha256 が不正です");
}

function toJson(value) {
  if (value && typeof value === "object" && "unit" in value && "value" in value) return String(value.value) + value.unit;
  if (Array.isArray(value)) return "[" + value.map(toJson).join(",") + "]";
  if (value && typeof value === "object") {
    return "{" + Object.keys(value).map((k) => JSON.stringify(k) + ":" + toJson(value[k])).join(",") + "}";
  }
  return JSON.stringify(value);
}

function code6(c) {
  if (c >= 97 && c <= 122) return c - 97;
  if (c >= 48 && c <= 57) return 26 + (c - 48);
  if (c === 95) return 36;
  if (c === 45) return 37;
  if (c === 46) return 38;
  if (c >= 65 && c <= 89) return 39 + (c - 65);
  return -1;
}
function char6(code) {
  if (code <= 25) return 97 + code;
  if (code <= 35) return 48 + (code - 26);
  if (code === 36) return 95;
  if (code === 37) return 45;
  if (code === 38) return 46;
  if (code <= 63) return 65 + (code - 39);
  return -1;
}
function pack6(buf) {
  if (buf.length < 4 || buf.length > 31) return null;
  const codes = [];
  for (const c of buf) {
    const k = code6(c);
    if (k < 0) return null;
    codes.push(k);
  }
  const out = Buffer.alloc((buf.length * 6 + 7) >> 3);
  let bit = 0;
  for (const c of codes) {
    for (let s = 5; s >= 0; s--) {
      if ((c >> s) & 1) out[bit >> 3] |= 1 << (7 - (bit & 7));
      bit++;
    }
  }
  return out;
}
function unpack6(buf, len) {
  const out = Buffer.alloc(len);
  let bit = 0;
  for (let i = 0; i < len; i++) {
    let code = 0;
    for (let k = 0; k < 6; k++) {
      code = (code << 1) | ((buf[bit >> 3] >> (7 - (bit & 7))) & 1);
      bit++;
    }
    const ch = char6(code);
    if (ch < 0) throw new Error("fixstr6");
    out[i] = ch;
  }
  return out.toString("utf8");
}

function encodeJustpack(value) {
  const out = [];
  writeValue(out, value);
  return Buffer.concat(out);
}
function writeValue(out, value) {
  if (value && typeof value === "object" && "unit" in value) value = value.value;
  if (value === null) return out.push(Buffer.from([0xc0]));
  if (value === false) return out.push(Buffer.from([0xc2]));
  if (value === true) return out.push(Buffer.from([0xc3]));
  if (typeof value === "number" && Number.isInteger(value)) return writeInt(out, value);
  if (typeof value === "number") {
    const b = Buffer.alloc(9); b[0] = 0xcb; b.writeDoubleLE(value, 1); return out.push(b);
  }
  if (typeof value === "string") return writeStr(out, value);
  if (Array.isArray(value)) return writeArray(out, value);
  const keys = Object.keys(value);
  out.push(Buffer.from(keys.length < 16 ? [0x80 | keys.length] : [0xdf, keys.length & 255, (keys.length >> 8) & 255, (keys.length >> 16) & 255, (keys.length >> 24) & 255]));
  for (const k of keys) { writeStr(out, k); writeValue(out, value[k]); }
}
function writeInt(out, v) {
  if (v >= 0 && v <= 63) return out.push(Buffer.from([v]));
  if (v >= -32 && v < 0) return out.push(Buffer.from([v & 255]));
  if (v >= -128 && v <= 127) return out.push(Buffer.from([0xd0, v & 255]));
  if (v >= -32768 && v <= 32767) { const b = Buffer.alloc(3); b[0] = 0xd1; b.writeInt16LE(v, 1); return out.push(b); }
  if (v >= -2147483648 && v <= 2147483647) { const b = Buffer.alloc(5); b[0] = 0xd2; b.writeInt32LE(v, 1); return out.push(b); }
  const b = Buffer.alloc(9); b[0] = 0xd3; b.writeBigInt64LE(BigInt(v), 1); out.push(b);
}
function writeStr(out, s) {
  const buf = Buffer.from(s, "utf8");
  const packed = pack6(buf);
  if (packed) { out.push(Buffer.from([0x40 | buf.length])); out.push(packed); return; }
  if (buf.length < 32) out.push(Buffer.from([0xa0 | buf.length]));
  else if (buf.length <= 255) out.push(Buffer.from([0xd9, buf.length]));
  else { const b = Buffer.alloc(5); b[0] = 0xdb; b.writeUInt32LE(buf.length, 1); out.push(b); }
  out.push(buf);
}
function writeArray(out, xs) {
  if (xs.length >= 16 && xs.every((x) => Number.isInteger(x))) {
    const small = xs.every((x, i) => i === 0 || Math.abs(x - xs[i - 1]) < 128);
    if (small) {
      out.push(Buffer.from([0xdd, 4, xs.length & 255, (xs.length >> 8) & 255, (xs.length >> 16) & 255, (xs.length >> 24) & 255]));
      let prev = 0;
      xs.forEach((v, i) => { writeZig(out, i === 0 ? v : v - prev); prev = v; });
      return;
    }
    out.push(Buffer.from([0xdc, 4, xs.length & 255, (xs.length >> 8) & 255, (xs.length >> 16) & 255, (xs.length >> 24) & 255]));
    for (const v of xs) { const b = Buffer.alloc(8); b.writeBigInt64LE(BigInt(v)); out.push(b); }
    return;
  }
  out.push(Buffer.from(xs.length < 16 ? [0x90 | xs.length] : [0xde, xs.length & 255, (xs.length >> 8) & 255, (xs.length >> 16) & 255, (xs.length >> 24) & 255]));
  for (const x of xs) writeValue(out, x);
}
function writeZig(out, n) {
  let z = BigInt(n) < 0n ? ((-BigInt(n)) << 1n) - 1n : BigInt(n) << 1n;
  const bytes = [];
  do {
    let b = Number(z & 0x7fn);
    z >>= 7n;
    if (z) b |= 0x80;
    bytes.push(b);
  } while (z);
  out.push(Buffer.from(bytes));
}

function decodeJustpack(buf) {
  const st = { b: Buffer.from(buf), i: 0 };
  const v = readValue(st);
  if (st.i !== st.b.length) throw new Error("JustPack の末尾に余分なバイトがあります");
  return v;
}
function readValue(st) {
  const tag = st.b[st.i++];
  if (tag <= 0x3f || (tag >= 0x60 && tag <= 0x7f)) return tag;
  if (tag >= 0x40 && tag <= 0x5f) {
    const len = tag & 0x1f;
    const n = (len * 6 + 7) >> 3;
    const s = unpack6(st.b.subarray(st.i, st.i + n), len);
    st.i += n;
    return s;
  }
  if (tag >= 0xe0) return tag - 256;
  if (tag === 0xc0) return null;
  if (tag === 0xc2) return false;
  if (tag === 0xc3) return true;
  if (tag === 0xcb) { const v = st.b.readDoubleLE(st.i); st.i += 8; return v; }
  if (tag === 0xd0) { const v = st.b.readInt8(st.i); st.i += 1; return v; }
  if (tag === 0xd1) { const v = st.b.readInt16LE(st.i); st.i += 2; return v; }
  if (tag === 0xd2) { const v = st.b.readInt32LE(st.i); st.i += 4; return v; }
  if (tag === 0xd3) { const v = Number(st.b.readBigInt64LE(st.i)); st.i += 8; return v; }
  if (tag === 0xcc) { const v = st.b[st.i]; st.i += 1; return v; }
  if (tag >= 0xa0 && tag <= 0xbf) return readStr(st, tag & 0x1f);
  if (tag === 0xd9) { const n = st.b[st.i++]; return readStr(st, n); }
  if (tag === 0xdc || tag === 0xdd) return readTarr(st, tag === 0xdd);
  if (tag >= 0x90 && tag <= 0x9f) return readItems(st, tag & 0x0f);
  if (tag === 0xde) { const n = st.b.readUInt32LE(st.i); st.i += 4; return readItems(st, n); }
  if (tag >= 0x80 && tag <= 0x8f) return readMap(st, tag & 0x0f);
  if (tag === 0xdf) { const n = st.b.readUInt32LE(st.i); st.i += 4; return readMap(st, n); }
  throw new Error("未知の JustPack タグ " + tag.toString(16));
}
function readStr(st, n) { const s = st.b.subarray(st.i, st.i + n).toString("utf8"); st.i += n; return s; }
function readItems(st, n) { const xs = []; for (let i = 0; i < n; i++) xs.push(readValue(st)); return xs; }
function readMap(st, n) { const o = {}; for (let i = 0; i < n; i++) { const k = readValue(st); o[k] = readValue(st); } return o; }
function readTarr(st, delta) {
  const width = st.b[st.i++];
  const n = st.b.readUInt32LE(st.i); st.i += 4;
  const xs = [];
  if (delta) {
    let prev = 0;
    for (let i = 0; i < n; i++) {
      const d = readZig(st);
      prev = i === 0 ? d : prev + d;
      xs.push(prev);
    }
    return xs;
  }
  for (let i = 0; i < n; i++) {
    if (width === 4) { xs.push(Number(st.b.readBigInt64LE(st.i))); st.i += 8; }
    else if (width === 3) { xs.push(st.b.readInt32LE(st.i)); st.i += 4; }
    else if (width === 1) { xs.push(st.b.readInt8(st.i)); st.i += 1; }
    else if (width === 2) { xs.push(st.b.readInt16LE(st.i)); st.i += 2; }
    else if (width === 10) { xs.push(st.b.readDoubleLE(st.i)); st.i += 8; }
    else throw new Error("JP_TARR の幅");
  }
  return xs;
}
function readZig(st) {
  let z = 0n, shift = 0n;
  for (;;) {
    const b = st.b[st.i++];
    z |= BigInt(b & 0x7f) << shift;
    if ((b & 0x80) === 0) break;
    shift += 7n;
  }
  const n = (z >> 1n) ^ (-(z & 1n));
  return Number(n);
}

function zstdRaw(data) {
  const head = Buffer.alloc(9);
  head.writeUInt32LE(0xfd2fb528, 0);
  head[4] = 0xa0;
  head.writeUInt32LE(data.length, 5);
  const blocks = [];
  if (data.length === 0) blocks.push(Buffer.from([1, 0, 0]));
  for (let i = 0; i < data.length; ) {
    const n = Math.min(data.length - i, 128 * 1024);
    const last = i + n === data.length ? 1 : 0;
    const h = last | (n << 3);
    blocks.push(Buffer.from([h & 255, (h >> 8) & 255, (h >> 16) & 255]));
    blocks.push(data.subarray(i, i + n));
    i += n;
  }
  return Buffer.concat([head, ...blocks]);
}
function zstdDecode(buf) {
  if (buf.readUInt32LE(0) !== 0xfd2fb528) throw new Error("zstd");
  let i = 5;
  const desc = buf[4];
  if ((desc & 0x20) === 0) i++;
  const fcs = desc >> 6;
  i += fcs === 0 ? ((desc & 0x20) ? 1 : 0) : fcs === 1 ? 2 : fcs === 2 ? 4 : 8;
  const parts = [];
  for (;;) {
    const h = buf[i] | (buf[i + 1] << 8) | (buf[i + 2] << 16); i += 3;
    const last = h & 1, kind = (h >> 1) & 3, size = h >> 3;
    if (kind === 0) { parts.push(buf.subarray(i, i + size)); i += size; }
    else if (kind === 1) { parts.push(Buffer.alloc(size, buf[i])); i++; }
    else throw new Error("この zstd ブロックは未対応です");
    if (last) break;
  }
  return Buffer.concat(parts);
}

function lz4Compress(src) {
  const out = [Buffer.alloc(4)];
  out[0].writeUInt32LE(src.length, 0);
  let i = 0, anchor = 0;
  while (i + 4 <= src.length) {
    let best = 0, off = 0;
    for (let j = Math.max(0, i - 65535); j < i; j++) {
      let n = 0;
      while (i + n < src.length && src[j + n] === src[i + n] && n < 274) n++;
      if (n > best) { best = n; off = i - j; }
    }
    if (best >= 4) {
      emitLz4(out, src.subarray(anchor, i), off, best);
      i += best; anchor = i;
    } else i++;
  }
  const lit = src.subarray(anchor);
  let litLen = lit.length;
  out.push(Buffer.from([Math.min(litLen, 15) << 4]));
  if (litLen >= 15) { litLen -= 15; while (litLen >= 255) { out.push(Buffer.from([255])); litLen -= 255; } out.push(Buffer.from([litLen])); }
  out.push(lit);
  return Buffer.concat(out);
}
function emitLz4(out, lit, off, mlen) {
  let litLen = lit.length;
  const match = mlen - 4;
  out.push(Buffer.from([(Math.min(litLen, 15) << 4) | Math.min(match, 15)]));
  if (litLen >= 15) { litLen -= 15; while (litLen >= 255) { out.push(Buffer.from([255])); litLen -= 255; } out.push(Buffer.from([litLen])); }
  out.push(lit);
  const ob = Buffer.alloc(2); ob.writeUInt16LE(off); out.push(ob);
  let rest = match;
  if (rest >= 15) { rest -= 15; while (rest >= 255) { out.push(Buffer.from([255])); rest -= 255; } out.push(Buffer.from([rest])); }
}
function lz4Decompress(src) {
  const expect = src.readUInt32LE(0);
  let i = 4;
  const out = [];
  while (i < src.length) {
    const token = src[i++];
    let lit = token >> 4;
    if (lit === 15) { let b; do { b = src[i++]; lit += b; } while (b === 255); }
    for (let k = 0; k < lit; k++) out.push(src[i++]);
    if (i >= src.length) break;
    const off = src[i] | (src[i + 1] << 8); i += 2;
    let mlen = token & 15;
    if (mlen === 15) { let b; do { b = src[i++]; mlen += b; } while (b === 255); }
    mlen += 4;
    for (let k = 0; k < mlen; k++) out.push(out[out.length - off]);
  }
  if (out.length !== expect) throw new Error("LZ4 の展開長");
  return Buffer.from(out);
}

function compress(id, data) {
  if (id === 0) return Buffer.from(data);
  if (id === 1) return zstdRaw(data);
  if (id === 2) return lz4Compress(data);
  if (id === 3) return zlib.deflateRawSync(data);
  throw new Error("未知の圧縮");
}
function decompress(id, data, expect) {
  let out;
  if (id === 0) out = Buffer.from(data);
  else if (id === 1) out = zstdDecode(data);
  else if (id === 2) out = lz4Decompress(data);
  else if (id === 3) out = zlib.inflateRawSync(data);
  else throw new Error("未知の圧縮");
  if (out.length !== expect) throw new Error("展開後の長さがヘッダと違います");
  return out;
}

function encodeJsonbin(value, compression = 0) {
  const payload = encodeJustpack(value);
  const body = compress(compression, payload);
  const head = Buffer.alloc(16);
  head.write("FJSN", 0);
  head[4] = 1;
  head[5] = compression ? 1 : 0;
  head[6] = compression;
  head[7] = 3 | (2 << 4);
  head.writeBigUInt64LE(BigInt(payload.length), 8);
  return Buffer.concat([head, body]);
}
function decodeJsonbin(buf) {
  buf = Buffer.from(buf);
  if (buf.subarray(0, 4).toString() !== "FJSN") throw new Error("FJSN ではありません");
  const id = buf[6];
  const len = Number(buf.readBigUInt64LE(8));
  const payload = decompress(id, buf.subarray(16), len);
  return decodeJustpack(payload);
}

module.exports = { parse, toJson, encodeJustpack, decodeJustpack, encodeJsonbin, decodeJsonbin };
