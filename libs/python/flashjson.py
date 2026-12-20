from __future__ import annotations

import json
import re
import struct
import zlib

TAGS = ("sha256", "semver", "email", "ipv6", "ipv4", "color", "ulid", "dur", "hex", "b64", "re", "d", "t", "u")

def parse(text: str):
    p = _Parser(text)
    value = p.value()
    p.skip()
    if p.i < len(p.s):
        raise ValueError("余分な入力があります")
    return value

class _Parser:
    def __init__(self, s: str):
        self.s = s
        self.i = 0

    def skip(self):
        while True:
            while self.i < len(self.s) and self.s[self.i].isspace():
                self.i += 1
            if self.s.startswith("//", self.i):
                while self.i < len(self.s) and self.s[self.i] != "\n":
                    self.i += 1
                continue
            if self.s.startswith("/*", self.i):
                end = self.s.find("*/", self.i + 2)
                if end < 0:
                    raise ValueError("コメントが閉じていません")
                self.i = end + 2
                continue
            if self.i < len(self.s) and self.s[self.i] == "@":
                while self.i < len(self.s) and self.s[self.i] != "\n":
                    self.i += 1
                continue
            break

    def value(self):
        self.skip()
        v = self.atom()
        self.skip()
        while self.s.startswith("??", self.i):
            self.i += 2
            alt = self.atom()
            if v is None:
                v = alt
            self.skip()
        if self.s.startswith("as", self.i):
            self.i += 2
            self.skip()
            while self.i < len(self.s) and (self.s[self.i].isalnum() or self.s[self.i] in "_<> ,"):
                self.i += 1
        return v

    def atom(self):
        self.skip()
        c = self.s[self.i]
        if c == "{":
            return self.object()
        if c == "[":
            return self.array()
        if c == '"':
            return self.string()
        if self.s.startswith("true", self.i):
            self.i += 4
            return True
        if self.s.startswith("false", self.i):
            self.i += 5
            return False
        if self.s.startswith("null", self.i):
            self.i += 4
            return None
        tagged = self.tagged()
        if tagged is not None:
            return tagged
        if c in "-+" or c.isdigit():
            return self.number()
        raise ValueError("値が読めません")

    def tagged(self):
        for tag in TAGS:
            if self.s.startswith(tag + '"', self.i):
                self.i += len(tag)
                body = self.string()
                _check_tag(tag, body)
                return body
        return None

    def object(self):
        self.i += 1
        out = {}
        self.skip()
        if self.s[self.i] == "}":
            self.i += 1
            return out
        while True:
            self.skip()
            key = self.string() if self.s[self.i] == '"' else self.ident()
            self.skip()
            if self.s[self.i] not in ":=":
                raise ValueError("キーの区切りがありません")
            self.i += 1
            out[key] = self.value()
            self.skip()
            if self.s[self.i] == ",":
                self.i += 1
                self.skip()
                if self.s[self.i] == "}":
                    self.i += 1
                    return out
                continue
            if self.s[self.i] == "}":
                self.i += 1
                return out
            raise ValueError("オブジェクトが閉じていません")

    def array(self):
        self.i += 1
        out = []
        self.skip()
        if self.s[self.i] == "]":
            self.i += 1
            return out
        while True:
            out.append(self.value())
            self.skip()
            if self.s[self.i] == ",":
                self.i += 1
                self.skip()
                if self.s[self.i] == "]":
                    self.i += 1
                    return out
                continue
            if self.s[self.i] == "]":
                self.i += 1
                return out
            raise ValueError("配列が閉じていません")

    def string(self):
        self.i += 1
        out = []
        while self.i < len(self.s):
            c = self.s[self.i]
            self.i += 1
            if c == '"':
                return "".join(out)
            if c == "\\":
                e = self.s[self.i]
                self.i += 1
                out.append({"n": "\n", "t": "\t", "r": "\r"}.get(e, e))
            else:
                out.append(c)
        raise ValueError("文字列が閉じていません")

    def ident(self):
        m = re.match(r"[A-Za-z_][A-Za-z0-9_]*", self.s[self.i :])
        if not m:
            raise ValueError("キーがありません")
        self.i += len(m.group(0))
        return m.group(0)

    def number(self):
        m = re.match(r"[+-]?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?", self.s[self.i :])
        if not m:
            raise ValueError("数値がありません")
        self.i += len(m.group(0))
        raw = m.group(0)
        n = float(raw) if any(c in raw for c in ".eE") else int(raw)
        u = re.match(r"[A-Za-z%/]+", self.s[self.i :])
        if u:
            self.i += len(u.group(0))
            return {"value": n, "unit": u.group(0)}
        return n

def _check_tag(tag, body):
    if tag == "u" and not re.fullmatch(r"[0-9a-fA-F-]{36}", body):
        raise ValueError("UUID ではありません")
    if tag == "color" and not re.fullmatch(r"#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6})", body):
        raise ValueError("color が不正です")
    if tag == "sha256" and not re.fullmatch(r"[0-9a-fA-F]{64}", body):
        raise ValueError("sha256 が不正です")

def to_json(value) -> str:
    if isinstance(value, dict) and "unit" in value and "value" in value:
        return f"{value['value']}{value['unit']}"
    if isinstance(value, list):
        return "[" + ",".join(to_json(v) for v in value) + "]"
    if isinstance(value, dict):
        return "{" + ",".join(json.dumps(k) + ":" + to_json(v) for k, v in value.items()) + "}"
    return json.dumps(value)

def _code6(c: int):
    if 97 <= c <= 122:
        return c - 97
    if 48 <= c <= 57:
        return 26 + (c - 48)
    if c == 95:
        return 36
    if c == 45:
        return 37
    if c == 46:
        return 38
    if 65 <= c <= 89:
        return 39 + (c - 65)
    return None

def _char6(code: int):
    if code <= 25:
        return 97 + code
    if code <= 35:
        return 48 + (code - 26)
    return {36: 95, 37: 45, 38: 46}.get(code, 65 + (code - 39) if code <= 63 else None)

def _pack6(buf: bytes):
    if not 4 <= len(buf) <= 31:
        return None
    codes = []
    for c in buf:
        k = _code6(c)
        if k is None:
            return None
        codes.append(k)
    out = bytearray((len(buf) * 6 + 7) >> 3)
    bit = 0
    for c in codes:
        for s in range(5, -1, -1):
            if (c >> s) & 1:
                out[bit // 8] |= 1 << (7 - (bit % 8))
            bit += 1
    return bytes(out)

def _unpack6(buf: bytes, length: int) -> str:
    out = bytearray(length)
    bit = 0
    for i in range(length):
        code = 0
        for _ in range(6):
            code = (code << 1) | ((buf[bit // 8] >> (7 - (bit % 8))) & 1)
            bit += 1
        ch = _char6(code)
        if ch is None:
            raise ValueError("fixstr6")
        out[i] = ch
    return out.decode()

def encode_justpack(value) -> bytes:
    out = bytearray()
    _write(out, value)
    return bytes(out)

def _write(out: bytearray, value):
    if isinstance(value, dict) and "unit" in value and "value" in value:
        value = value["value"]
    if value is None:
        out.append(0xC0)
    elif value is False:
        out.append(0xC2)
    elif value is True:
        out.append(0xC3)
    elif isinstance(value, int) and not isinstance(value, bool):
        _write_int(out, value)
    elif isinstance(value, float):
        out.append(0xCB)
        out.extend(struct.pack("<d", value))
    elif isinstance(value, str):
        _write_str(out, value)
    elif isinstance(value, list):
        _write_array(out, value)
    elif isinstance(value, dict):
        keys = list(value)
        if len(keys) < 16:
            out.append(0x80 | len(keys))
        else:
            out.append(0xDF)
            out.extend(struct.pack("<I", len(keys)))
        for k in keys:
            _write_str(out, k)
            _write(out, value[k])
    else:
        raise ValueError("JustPack にできない値です")

def _write_int(out, v):
    if 0 <= v <= 63:
        out.append(v)
    elif -32 <= v < 0:
        out.append(v & 0xFF)
    elif -128 <= v <= 127:
        out.extend((0xD0, v & 0xFF))
    elif -32768 <= v <= 32767:
        out.append(0xD1)
        out.extend(struct.pack("<h", v))
    elif -2147483648 <= v <= 2147483647:
        out.append(0xD2)
        out.extend(struct.pack("<i", v))
    else:
        out.append(0xD3)
        out.extend(struct.pack("<q", v))

def _write_str(out, s):
    buf = s.encode()
    packed = _pack6(buf)
    if packed is not None:
        out.append(0x40 | len(buf))
        out.extend(packed)
        return
    if len(buf) < 32:
        out.append(0xA0 | len(buf))
    elif len(buf) <= 255:
        out.extend((0xD9, len(buf)))
    else:
        out.append(0xDB)
        out.extend(struct.pack("<I", len(buf)))
    out.extend(buf)

def _write_array(out, xs):
    if len(xs) >= 16 and all(isinstance(x, int) and not isinstance(x, bool) for x in xs):
        small = all(abs(xs[i] - xs[i - 1]) < 128 for i in range(1, len(xs)))
        out.append(0xDD if small else 0xDC)
        out.append(4)
        out.extend(struct.pack("<I", len(xs)))
        if small:
            prev = 0
            for i, v in enumerate(xs):
                _write_zig(out, v if i == 0 else v - prev)
                prev = v
        else:
            for v in xs:
                out.extend(struct.pack("<q", v))
        return
    if len(xs) < 16:
        out.append(0x90 | len(xs))
    else:
        out.append(0xDE)
        out.extend(struct.pack("<I", len(xs)))
    for x in xs:
        _write(out, x)

def _write_zig(out, n):
    z = (n << 1) ^ (n >> 63) if n >= 0 else (((-n) << 1) - 1)
    if n < 0:
        z = ((-n) << 1) - 1
    else:
        z = n << 1
    while True:
        b = z & 0x7F
        z >>= 7
        if z:
            b |= 0x80
        out.append(b)
        if not z:
            break

def decode_justpack(buf: bytes):
    st = {"b": buf, "i": 0}
    v = _read(st)
    if st["i"] != len(buf):
        raise ValueError("JustPack の末尾に余分なバイトがあります")
    return v

def _read(st):
    b = st["b"]
    tag = b[st["i"]]
    st["i"] += 1
    if tag <= 0x3F or 0x60 <= tag <= 0x7F:
        return tag
    if 0x40 <= tag <= 0x5F:
        length = tag & 0x1F
        n = (length * 6 + 7) >> 3
        s = _unpack6(b[st["i"] : st["i"] + n], length)
        st["i"] += n
        return s
    if tag >= 0xE0:
        return tag - 256
    if tag == 0xC0:
        return None
    if tag == 0xC2:
        return False
    if tag == 0xC3:
        return True
    if tag == 0xCB:
        v = struct.unpack_from("<d", b, st["i"])[0]
        st["i"] += 8
        return v
    if tag == 0xD2:
        v = struct.unpack_from("<i", b, st["i"])[0]
        st["i"] += 4
        return v
    if tag == 0xD3:
        v = struct.unpack_from("<q", b, st["i"])[0]
        st["i"] += 8
        return v
    if 0xA0 <= tag <= 0xBF:
        return _read_str(st, tag & 0x1F)
    if tag == 0xD9:
        n = b[st["i"]]
        st["i"] += 1
        return _read_str(st, n)
    if tag in (0xDC, 0xDD):
        return _read_tarr(st, tag == 0xDD)
    if 0x90 <= tag <= 0x9F:
        return [_read(st) for _ in range(tag & 0x0F)]
    if tag == 0xDE:
        n = struct.unpack_from("<I", b, st["i"])[0]
        st["i"] += 4
        return [_read(st) for _ in range(n)]
    if 0x80 <= tag <= 0x8F:
        return _read_map(st, tag & 0x0F)
    if tag == 0xDF:
        n = struct.unpack_from("<I", b, st["i"])[0]
        st["i"] += 4
        return _read_map(st, n)
    raise ValueError(f"未知の JustPack タグ {tag:#x}")

def _read_str(st, n):
    s = st["b"][st["i"] : st["i"] + n].decode()
    st["i"] += n
    return s

def _read_map(st, n):
    out = {}
    for _ in range(n):
        k = _read(st)
        out[k] = _read(st)
    return out

def _read_tarr(st, delta):
    width = st["b"][st["i"]]
    st["i"] += 1
    n = struct.unpack_from("<I", st["b"], st["i"])[0]
    st["i"] += 4
    xs = []
    if delta:
        prev = 0
        for i in range(n):
            d = _read_zig(st)
            prev = d if i == 0 else prev + d
            xs.append(prev)
        return xs
    fmt = {1: "<b", 2: "<h", 3: "<i", 4: "<q", 10: "<d"}[width]
    size = struct.calcsize(fmt)
    for _ in range(n):
        xs.append(struct.unpack_from(fmt, st["b"], st["i"])[0])
        st["i"] += size
    return xs

def _read_zig(st):
    z = 0
    shift = 0
    while True:
        b = st["b"][st["i"]]
        st["i"] += 1
        z |= (b & 0x7F) << shift
        if b & 0x80 == 0:
            break
        shift += 7
    return (z >> 1) ^ -(z & 1)

def _zstd_raw(data: bytes) -> bytes:
    head = struct.pack("<I", 0xFD2FB528) + bytes([0xA0]) + struct.pack("<I", len(data))
    if not data:
        return head + bytes([1, 0, 0])
    out = bytearray(head)
    i = 0
    while i < len(data):
        n = min(len(data) - i, 128 * 1024)
        last = 1 if i + n == len(data) else 0
        h = last | (n << 3)
        out.extend((h & 255, (h >> 8) & 255, (h >> 16) & 255))
        out.extend(data[i : i + n])
        i += n
    return bytes(out)

def _zstd_decode(buf: bytes) -> bytes:
    if struct.unpack_from("<I", buf, 0)[0] != 0xFD2FB528:
        raise ValueError("zstd")
    desc = buf[4]
    i = 5
    if desc & 0x20 == 0:
        i += 1
    fcs = desc >> 6
    i += (1 if desc & 0x20 else 0) if fcs == 0 else (2 if fcs == 1 else 4 if fcs == 2 else 8)
    parts = []
    while True:
        h = buf[i] | (buf[i + 1] << 8) | (buf[i + 2] << 16)
        i += 3
        last, kind, size = h & 1, (h >> 1) & 3, h >> 3
        if kind == 0:
            parts.append(buf[i : i + size])
            i += size
        elif kind == 1:
            parts.append(bytes([buf[i]]) * size)
            i += 1
        else:
            raise ValueError("この zstd ブロックは未対応です")
        if last:
            break
    return b"".join(parts)

def _lz4_compress(src: bytes) -> bytes:
    out = bytearray(struct.pack("<I", len(src)))
    i = 0
    anchor = 0
    while i + 4 <= len(src):
        best = 0
        off = 0
        for j in range(max(0, i - 65535), i):
            n = 0
            while i + n < len(src) and src[j + n] == src[i + n] and n < 274:
                n += 1
            if n > best:
                best, off = n, i - j
        if best >= 4:
            _emit_lz4(out, src[anchor:i], off, best)
            i += best
            anchor = i
        else:
            i += 1
    lit = src[anchor:]
    lit_len = len(lit)
    out.append(min(lit_len, 15) << 4)
    if lit_len >= 15:
        lit_len -= 15
        while lit_len >= 255:
            out.append(255)
            lit_len -= 255
        out.append(lit_len)
    out.extend(lit)
    return bytes(out)

def _emit_lz4(out, lit, off, mlen):
    lit_len = len(lit)
    match = mlen - 4
    out.append((min(lit_len, 15) << 4) | min(match, 15))
    if lit_len >= 15:
        lit_len -= 15
        while lit_len >= 255:
            out.append(255)
            lit_len -= 255
        out.append(lit_len)
    out.extend(lit)
    out.extend(struct.pack("<H", off))
    rest = match
    if rest >= 15:
        rest -= 15
        while rest >= 255:
            out.append(255)
            rest -= 255
        out.append(rest)

def _lz4_decompress(src: bytes) -> bytes:
    expect = struct.unpack_from("<I", src, 0)[0]
    i = 4
    out = bytearray()
    while i < len(src):
        token = src[i]
        i += 1
        lit = token >> 4
        if lit == 15:
            while True:
                b = src[i]
                i += 1
                lit += b
                if b != 255:
                    break
        out.extend(src[i : i + lit])
        i += lit
        if i >= len(src):
            break
        off = struct.unpack_from("<H", src, i)[0]
        i += 2
        mlen = token & 15
        if mlen == 15:
            while True:
                b = src[i]
                i += 1
                mlen += b
                if b != 255:
                    break
        mlen += 4
        for _ in range(mlen):
            out.append(out[-off])
    if len(out) != expect:
        raise ValueError("LZ4 の展開長")
    return bytes(out)

def _compress(cid, data: bytes) -> bytes:
    if cid == 0:
        return data
    if cid == 1:
        return _zstd_raw(data)
    if cid == 2:
        return _lz4_compress(data)
    if cid == 3:
        c = zlib.compressobj(wbits=-15)
        return c.compress(data) + c.flush()
    raise ValueError("未知の圧縮")

def _decompress(cid, data: bytes, expect: int) -> bytes:
    if cid == 0:
        out = data
    elif cid == 1:
        out = _zstd_decode(data)
    elif cid == 2:
        out = _lz4_decompress(data)
    elif cid == 3:
        out = zlib.decompress(data, wbits=-15)
    else:
        raise ValueError("未知の圧縮")
    if len(out) != expect:
        raise ValueError("展開後の長さがヘッダと違います")
    return out

def encode_jsonbin(value, compression: int = 0) -> bytes:
    payload = encode_justpack(value)
    body = _compress(compression, payload)
    head = bytearray(b"FJSN")
    head += bytes([1, 1 if compression else 0, compression, 3 | (2 << 4)])
    head += struct.pack("<Q", len(payload))
    return bytes(head) + body

def decode_jsonbin(buf: bytes):
    if buf[:4] != b"FJSN":
        raise ValueError("FJSN ではありません")
    cid = buf[6]
    length = struct.unpack_from("<Q", buf, 8)[0]
    return decode_justpack(_decompress(cid, buf[16:], length))
