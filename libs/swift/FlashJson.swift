import Foundation

public enum FlashJson {
    public static func parse(_ text: String) throws -> Any? {
        var parser = Parser(text)
        let value = try parser.value()
        parser.skip()
        if parser.i < parser.chars.count { throw Err.extra }
        return value
    }

    public static func decodeJsonbin(_ data: Data) throws -> Any? {
        guard data.count >= 16, String(data: data.prefix(4), encoding: .ascii) == "FJSN" else { throw Err.magic }
        let id = data[6]
        let len = data.subdata(in: 8..<16).withUnsafeBytes { $0.load(as: UInt64.self).littleEndian }
        var payload = data.subdata(in: 16..<data.count)
        if id == 1 {
            payload = try zstdDecode(payload)
        } else if id == 2 {
            payload = try lz4Decode(payload)
        } else if id == 3 {
            payload = try inflateRaw(payload)
        } else if id != 0 {
            throw Err.codec
        }
        if payload.count != Int(len) { throw Err.length }
        var i = 0
        return try read(payload, &i)
    }
}

private enum Err: Error { case extra, magic, codec, length, syntax, tag }

private struct Parser {
    let chars: [Character]
    var i = 0
    init(_ text: String) { chars = Array(text) }
    mutating func skip() {
        while i < chars.count {
            while i < chars.count && chars[i].isWhitespace { i += 1 }
            if i + 1 < chars.count && chars[i] == "/" && chars[i + 1] == "/" {
                while i < chars.count && chars[i] != "\n" { i += 1 }
                continue
            }
            if i < chars.count && chars[i] == "@" {
                while i < chars.count && chars[i] != "\n" { i += 1 }
                continue
            }
            break
        }
    }
    mutating func value() throws -> Any? {
        skip()
        var v = try atom()
        skip()
        while i + 1 < chars.count && chars[i] == "?" && chars[i + 1] == "?" {
            i += 2
            let alt = try atom()
            if v == nil { v = alt }
            skip()
        }
        return v
    }
    mutating func atom() throws -> Any? {
        skip()
        let c = chars[i]
        if c == "{" { return try object() }
        if c == "[" { return try array() }
        if c == "\"" { return try string() }
        if starts("true") { i += 4; return true }
        if starts("false") { i += 5; return false }
        if starts("null") { i += 4; return nil }
        return try number()
    }
    func starts(_ s: String) -> Bool {
        let want = Array(s)
        guard i + want.count <= chars.count else { return false }
        return Array(chars[i..<i + want.count]) == want
    }
    mutating func object() throws -> [String: Any?] {
        i += 1
        var out: [String: Any?] = [:]
        skip()
        if chars[i] == "}" { i += 1; return out }
        while true {
            skip()
            let key = try string()
            skip()
            if chars[i] != ":" && chars[i] != "=" { throw Err.syntax }
            i += 1
            out[key] = try value()
            skip()
            if chars[i] == "," { i += 1; skip(); if chars[i] == "}" { i += 1; return out }; continue }
            if chars[i] == "}" { i += 1; return out }
            throw Err.syntax
        }
    }
    mutating func array() throws -> [Any?] {
        i += 1
        var out: [Any?] = []
        skip()
        if chars[i] == "]" { i += 1; return out }
        while true {
            out.append(try value())
            skip()
            if chars[i] == "," { i += 1; skip(); if chars[i] == "]" { i += 1; return out }; continue }
            if chars[i] == "]" { i += 1; return out }
            throw Err.syntax
        }
    }
    mutating func string() throws -> String {
        i += 1
        var out = ""
        while i < chars.count {
            let c = chars[i]; i += 1
            if c == "\"" { return out }
            if c == "\\" {
                let e = chars[i]; i += 1
                out.append(e == "n" ? "\n" : e == "t" ? "\t" : e)
            } else { out.append(c) }
        }
        throw Err.syntax
    }
    mutating func number() throws -> Any {
        var raw = ""
        if chars[i] == "-" || chars[i] == "+" { raw.append(chars[i]); i += 1 }
        while i < chars.count && (chars[i].isNumber || chars[i] == ".") { raw.append(chars[i]); i += 1 }
        if raw.contains(".") { return Double(raw) ?? 0 }
        return Int(raw) ?? 0
    }
}

private func read(_ data: Data, _ i: inout Int) throws -> Any? {
    let tag = data[i]; i += 1
    if tag <= 0x3F || (tag >= 0x60 && tag <= 0x7F) { return Int(tag) }
    if tag >= 0x40 && tag <= 0x5F {
        let len = Int(tag & 0x1F)
        let n = (len * 6 + 7) >> 3
        let s = unpack6(data, i, len)
        i += n
        return s
    }
    if tag >= 0xE0 { return Int(Int8(bitPattern: tag)) }
    if tag == 0xC0 { return nil }
    if tag == 0xC2 { return false }
    if tag == 0xC3 { return true }
    if tag == 0xD2 {
        let v = data.subdata(in: i..<i+4).withUnsafeBytes { Int32(littleEndian: $0.load(as: Int32.self)) }
        i += 4
        return Int(v)
    }
    if tag == 0xD3 {
        let v = data.subdata(in: i..<i+8).withUnsafeBytes { Int64(littleEndian: $0.load(as: Int64.self)) }
        i += 8
        return v
    }
    if tag >= 0xA0 && tag <= 0xBF { return take(data, &i, Int(tag & 0x1F)) }
    if tag == 0xD9 { let n = Int(data[i]); i += 1; return take(data, &i, n) }
    if tag == 0xDC || tag == 0xDD { return try tarr(data, &i, tag == 0xDD) }
    if tag >= 0x90 && tag <= 0x9F { return try items(data, &i, Int(tag & 0x0F)) }
    if tag == 0xDE { let n = Int(u32(data, &i)); return try items(data, &i, n) }
    if tag >= 0x80 && tag <= 0x8F { return try map(data, &i, Int(tag & 0x0F)) }
    if tag == 0xDF { let n = Int(u32(data, &i)); return try map(data, &i, n) }
    throw Err.tag
}

private func take(_ data: Data, _ i: inout Int, _ n: Int) -> String {
    let s = String(data: data.subdata(in: i..<i+n), encoding: .utf8) ?? ""
    i += n
    return s
}
private func u32(_ data: Data, _ i: inout Int) -> UInt32 {
    let v = data.subdata(in: i..<i+4).withUnsafeBytes { UInt32(littleEndian: $0.load(as: UInt32.self)) }
    i += 4
    return v
}
private func items(_ data: Data, _ i: inout Int, _ n: Int) throws -> [Any?] {
    var out: [Any?] = []
    for _ in 0..<n { out.append(try read(data, &i)) }
    return out
}
private func map(_ data: Data, _ i: inout Int, _ n: Int) throws -> [String: Any?] {
    var out: [String: Any?] = [:]
    for _ in 0..<n {
        let key = String(describing: try read(data, &i) ?? "")
        out[key] = try read(data, &i)
    }
    return out
}
private func tarr(_ data: Data, _ i: inout Int, _ delta: Bool) throws -> [Any] {
    let width = data[i]; i += 1
    let n = Int(u32(data, &i))
    var out: [Any] = []
    if delta {
        var prev: Int64 = 0
        for k in 0..<n {
            let d = zig(data, &i)
            prev = k == 0 ? d : prev + d
            out.append(prev)
        }
        return out
    }
    for _ in 0..<n {
        if width == 4 {
            let v = data.subdata(in: i..<i+8).withUnsafeBytes { Int64(littleEndian: $0.load(as: Int64.self)) }
            i += 8
            out.append(v)
        } else if width == 3 {
            let v = data.subdata(in: i..<i+4).withUnsafeBytes { Int32(littleEndian: $0.load(as: Int32.self)) }
            i += 4
            out.append(v)
        } else { throw Err.tag }
    }
    return out
}
private func zig(_ data: Data, _ i: inout Int) -> Int64 {
    var z: UInt64 = 0
    var shift = 0
    while true {
        let b = data[i]; i += 1
        z |= UInt64(b & 0x7F) << shift
        if b & 0x80 == 0 { break }
        shift += 7
    }
    return Int64(z >> 1) ^ -Int64(z & 1)
}
private func unpack6(_ data: Data, _ off: Int, _ len: Int) -> String {
    var chars: [Character] = []
    var bit = 0
    for _ in 0..<len {
        var code = 0
        for _ in 0..<6 {
            code = (code << 1) | Int((data[off + bit / 8] >> (7 - (bit % 8))) & 1)
            bit += 1
        }
        let scalar: UInt8
        if code <= 25 { scalar = UInt8(97 + code) }
        else if code <= 35 { scalar = UInt8(48 + code - 26) }
        else if code == 36 { scalar = 95 }
        else if code == 37 { scalar = 45 }
        else if code == 38 { scalar = 46 }
        else { scalar = UInt8(65 + code - 39) }
        chars.append(Character(UnicodeScalar(scalar)))
    }
    return String(chars)
}

private struct BitReader {
    let data: Data
    var i = 0
    var bit = 0
    var acc = 0
    mutating func get(_ n: Int) throws -> Int {
        while bit < n {
            guard i < data.count else { throw Err.codec }
            acc |= Int(data[i]) << bit
            i += 1
            bit += 8
        }
        let v = acc & ((1 << n) - 1)
        acc >>= n
        bit -= n
        return v
    }
    mutating func align() {
        acc = 0
        bit = 0
    }
}

private struct Huff {
    var map: [(Int, Int, Int)] = []
    static func fromLengths(_ lengths: [UInt8]) throws -> Huff {
        var bl = [Int](repeating: 0, count: 16)
        for l in lengths {
            if l > 15 { throw Err.codec }
            if l > 0 { bl[Int(l)] += 1 }
        }
        var next = [Int](repeating: 0, count: 16)
        var code = 0
        for bits in 1...15 {
            code = (code + bl[bits - 1]) << 1
            next[bits] = code
        }
        var h = Huff()
        for (sym, len) in lengths.enumerated() where len > 0 {
            let c = next[Int(len)]
            next[Int(len)] += 1
            h.map.append((c, Int(len), sym))
        }
        return h
    }
    func decode(_ bits: inout BitReader) throws -> Int {
        var code = 0
        for len in 1...15 {
            code = (code << 1) | (try bits.get(1))
            for (c, l, sym) in map where l == len && c == code { return sym }
        }
        throw Err.codec
    }
}

private let lenBase = [3,4,5,6,7,8,9,10,11,13,15,17,19,23,27,31,35,43,51,59,67,83,99,115,131,163,195,227,258]
private let lenExtra = [0,0,0,0,0,0,0,0,1,1,1,1,2,2,2,2,3,3,3,3,4,4,4,4,5,5,5,5,0]
private let distBase = [1,2,3,4,5,7,9,13,17,25,33,49,65,97,129,193,257,385,513,769,1025,1537,2049,3073,4097,6145,8193,12289,16385,24577]
private let distExtra = [0,0,0,0,1,1,2,2,3,3,4,4,5,5,6,6,7,7,8,8,9,9,10,10,11,11,12,12,13,13]

private func u32le(_ data: Data, _ i: Int) -> UInt32 {
    UInt32(data[i]) | (UInt32(data[i + 1]) << 8) | (UInt32(data[i + 2]) << 16) | (UInt32(data[i + 3]) << 24)
}

private func zstdDecode(_ buf: Data) throws -> Data {
    guard buf.count >= 6, u32le(buf, 0) == 0xFD2FB528 else { throw Err.codec }
    let desc = Int(buf[4])
    var i = 5
    if desc & 0x20 == 0 { i += 1 }
    let dict = desc & 3
    i += dict == 0 ? 0 : dict == 1 ? 1 : dict == 2 ? 2 : 4
    let fcs = desc >> 6
    i += fcs == 0 ? ((desc & 0x20) != 0 ? 1 : 0) : fcs == 1 ? 2 : fcs == 2 ? 4 : 8
    var out = Data()
    while true {
        guard i + 3 <= buf.count else { throw Err.codec }
        let h = Int(buf[i]) | (Int(buf[i + 1]) << 8) | (Int(buf[i + 2]) << 16)
        i += 3
        let last = h & 1
        let kind = (h >> 1) & 3
        let size = h >> 3
        if kind == 0 {
            guard i + size <= buf.count else { throw Err.codec }
            out.append(buf.subdata(in: i..<(i + size)))
            i += size
        } else if kind == 1 {
            guard i < buf.count else { throw Err.codec }
            out.append(Data(repeating: buf[i], count: size))
            i += 1
        } else {
            throw Err.codec
        }
        if last == 1 { break }
    }
    return out
}

private func lz4Decode(_ src: Data) throws -> Data {
    guard src.count >= 4 else { throw Err.codec }
    let expect = Int(u32le(src, 0))
    var i = 4
    var out = Data()
    out.reserveCapacity(expect)
    while i < src.count {
        let token = Int(src[i]); i += 1
        var lit = token >> 4
        if lit == 15 {
            var b = 0
            repeat {
                guard i < src.count else { throw Err.codec }
                b = Int(src[i]); i += 1
                lit += b
            } while b == 255
        }
        guard i + lit <= src.count else { throw Err.codec }
        out.append(src.subdata(in: i..<(i + lit)))
        i += lit
        if i >= src.count { break }
        guard i + 2 <= src.count else { throw Err.codec }
        let off = Int(src[i]) | (Int(src[i + 1]) << 8)
        i += 2
        guard off > 0 && off <= out.count else { throw Err.codec }
        var mlen = token & 15
        if mlen == 15 {
            var b = 0
            repeat {
                guard i < src.count else { throw Err.codec }
                b = Int(src[i]); i += 1
                mlen += b
            } while b == 255
        }
        mlen += 4
        for _ in 0..<mlen { out.append(out[out.count - off]) }
    }
    guard out.count == expect else { throw Err.codec }
    return out
}

private func inflateRaw(_ src: Data) throws -> Data {
    var bits = BitReader(data: src)
    var out = Data()
    while true {
        let last = try bits.get(1) == 1
        let kind = try bits.get(2)
        if kind == 0 {
            bits.align()
            guard bits.i + 4 <= src.count else { throw Err.codec }
            let len = Int(src[bits.i]) | (Int(src[bits.i + 1]) << 8)
            let nlen = Int(src[bits.i + 2]) | (Int(src[bits.i + 3]) << 8)
            if len ^ nlen != 0xFFFF { throw Err.codec }
            bits.i += 4
            guard bits.i + len <= src.count else { throw Err.codec }
            out.append(src.subdata(in: bits.i..<(bits.i + len)))
            bits.i += len
        } else if kind == 1 {
            var litLen = [UInt8](repeating: 8, count: 288)
            for i in 144...255 { litLen[i] = 9 }
            for i in 256...279 { litLen[i] = 7 }
            try inflateBlock(&bits, try Huff.fromLengths(litLen), try Huff.fromLengths([UInt8](repeating: 5, count: 32)), &out)
        } else if kind == 2 {
            let (lit, dist) = try dynamicTrees(&bits)
            try inflateBlock(&bits, lit, dist, &out)
        } else {
            throw Err.codec
        }
        if last { break }
    }
    return out
}

private func dynamicTrees(_ bits: inout BitReader) throws -> (Huff, Huff) {
    let hlit = try bits.get(5) + 257
    let hdist = try bits.get(5) + 1
    let hclen = try bits.get(4) + 4
    let order = [16,17,18,0,8,7,9,6,10,5,11,4,12,3,13,2,14,1,15]
    var clen = [UInt8](repeating: 0, count: 19)
    for i in 0..<hclen { clen[order[i]] = UInt8(try bits.get(3)) }
    let ch = try Huff.fromLengths(clen)
    var lengths = [UInt8](repeating: 0, count: hlit + hdist)
    var i = 0
    while i < lengths.count {
        let sym = try ch.decode(&bits)
        if sym <= 15 {
            lengths[i] = UInt8(sym)
            i += 1
        } else if sym == 16 {
            guard i > 0 else { throw Err.codec }
            let n = try bits.get(2) + 3
            let prev = lengths[i - 1]
            for _ in 0..<n {
                guard i < lengths.count else { throw Err.codec }
                lengths[i] = prev
                i += 1
            }
        } else if sym == 17 || sym == 18 {
            let n = sym == 17 ? try bits.get(3) + 3 : try bits.get(7) + 11
            i += n
            if i > lengths.count { throw Err.codec }
        } else {
            throw Err.codec
        }
    }
    return (try Huff.fromLengths(Array(lengths[..<hlit])), try Huff.fromLengths(Array(lengths[hlit...])))
}

private func inflateBlock(_ bits: inout BitReader, _ lit: Huff, _ dist: Huff, _ out: inout Data) throws {
    while true {
        let sym = try lit.decode(&bits)
        if sym < 256 {
            out.append(UInt8(sym))
        } else if sym == 256 {
            return
        } else if sym >= 257 && sym <= 285 {
            let idx = sym - 257
            var len = lenBase[idx]
            if lenExtra[idx] > 0 { len += try bits.get(lenExtra[idx]) }
            let ds = try dist.decode(&bits)
            guard ds < 30 else { throw Err.codec }
            var d = distBase[ds]
            if distExtra[ds] > 0 { d += try bits.get(distExtra[ds]) }
            guard d > 0 && d <= out.count else { throw Err.codec }
            for _ in 0..<len { out.append(out[out.count - d]) }
        } else {
            throw Err.codec
        }
    }
}
