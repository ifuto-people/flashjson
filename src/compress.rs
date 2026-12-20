

use crate::error::{Error, ErrorKind};

pub fn compress(id: u8, data: &[u8]) -> Result<Vec<u8>, Error> {
    match id {
        0 => Ok(data.to_vec()),
        1 => Ok(zstd_raw(data)),
        2 => Ok(lz4_compress(data)),
        3 => Ok(deflate_compress(data)),
        _ => Err(Error::bare(ErrorKind::Binary, "未知の圧縮 ID です")),
    }
}

pub fn decompress(id: u8, data: &[u8], expect: usize) -> Result<Vec<u8>, Error> {
    let out = match id {
        0 => data.to_vec(),
        1 => zstd_decode(data)?,
        2 => lz4_decompress(data)?,
        3 => inflate(data)?,
        _ => return Err(Error::bare(ErrorKind::Binary, "未知の圧縮 ID です")),
    };
    if out.len() != expect {
        return Err(Error::bare(ErrorKind::Binary, "展開後の長さがヘッダと違います"));
    }
    Ok(out)
}

fn lz4_compress(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(src.len() as u32).to_le_bytes());
    let mut i = 0usize;
    let mut anchor = 0usize;
    while i + 4 <= src.len() {
        let mut best_len = 0usize;
        let mut best_off = 0usize;
        let start = i.saturating_sub(65535);
        let mut j = start;
        while j < i {
            let mut n = 0usize;
            while i + n < src.len() && src[j + n] == src[i + n] && n < 255 + 19 {
                n += 1;
            }
            if n > best_len {
                best_len = n;
                best_off = i - j;
            }
            j += 1;
        }
        if best_len >= 4 {
            emit_lz4_seq(&mut out, &src[anchor..i], best_off, best_len);
            i += best_len;
            anchor = i;
        } else {
            i += 1;
        }
    }
    emit_lz4_last(&mut out, &src[anchor..]);
    out
}

fn emit_lz4_seq(out: &mut Vec<u8>, lit: &[u8], off: usize, mlen: usize) {
    let mut lit_len = lit.len();
    let match_len = mlen - 4;
    let token_lit = lit_len.min(15) as u8;
    let token_mat = match_len.min(15) as u8;
    out.push((token_lit << 4) | token_mat);
    if lit_len >= 15 {
        lit_len -= 15;
        while lit_len >= 255 {
            out.push(255);
            lit_len -= 255;
        }
        out.push(lit_len as u8);
    }
    out.extend_from_slice(lit);
    out.extend_from_slice(&(off as u16).to_le_bytes());
    let mut rest = match_len;
    if rest >= 15 {
        rest -= 15;
        while rest >= 255 {
            out.push(255);
            rest -= 255;
        }
        out.push(rest as u8);
    }
}

fn emit_lz4_last(out: &mut Vec<u8>, lit: &[u8]) {
    let mut lit_len = lit.len();
    out.push((lit_len.min(15) as u8) << 4);
    if lit_len >= 15 {
        lit_len -= 15;
        while lit_len >= 255 {
            out.push(255);
            lit_len -= 255;
        }
        out.push(lit_len as u8);
    }
    out.extend_from_slice(lit);
}

fn lz4_decompress(src: &[u8]) -> Result<Vec<u8>, Error> {
    if src.len() < 4 {
        return Err(bad("LZ4 が短すぎます"));
    }
    let expect = u32::from_le_bytes(src[..4].try_into().unwrap()) as usize;
    let src = &src[4..];
    let mut out = Vec::with_capacity(expect);
    let mut i = 0usize;
    while i < src.len() {
        let token = src[i];
        i += 1;
        let mut lit = (token >> 4) as usize;
        if lit == 15 {
            loop {
                let b = *src.get(i).ok_or_else(|| bad("LZ4 リテラル長が途中です"))?;
                i += 1;
                lit += b as usize;
                if b != 255 {
                    break;
                }
            }
        }
        let lit_bytes = src.get(i..i + lit).ok_or_else(|| bad("LZ4 リテラルが途中です"))?;
        out.extend_from_slice(lit_bytes);
        i += lit;
        if i == src.len() {
            break;
        }
        let off = u16::from_le_bytes(
            src.get(i..i + 2)
                .ok_or_else(|| bad("LZ4 オフセットが途中です"))?
                .try_into()
                .unwrap(),
        ) as usize;
        i += 2;
        if off == 0 || off > out.len() {
            return Err(bad("LZ4 オフセットが不正です"));
        }
        let mut mlen = (token & 0x0F) as usize;
        if mlen == 15 {
            loop {
                let b = *src.get(i).ok_or_else(|| bad("LZ4 一致長が途中です"))?;
                i += 1;
                mlen += b as usize;
                if b != 255 {
                    break;
                }
            }
        }
        mlen += 4;
        for _ in 0..mlen {
            let b = out[out.len() - off];
            out.push(b);
        }
    }
    if out.len() != expect {
        return Err(bad("LZ4 の展開長が違います"));
    }
    Ok(out)
}

fn zstd_raw(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0xFD2F_B528u32.to_le_bytes());

    out.push(0xA0);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    let mut i = 0usize;
    if data.is_empty() {
        out.extend_from_slice(&block_header(true, 0, 0));
        return out;
    }
    while i < data.len() {
        let n = (data.len() - i).min(128 * 1024);
        let last = i + n == data.len();
        out.extend_from_slice(&block_header(last, 0, n));
        out.extend_from_slice(&data[i..i + n]);
        i += n;
    }
    out
}

fn block_header(last: bool, kind: u32, size: usize) -> [u8; 3] {
    let v = (last as u32) | (kind << 1) | ((size as u32) << 3);
    [v as u8, (v >> 8) as u8, (v >> 16) as u8]
}

fn zstd_decode(src: &[u8]) -> Result<Vec<u8>, Error> {
    if src.len() < 6 || u32::from_le_bytes(src[..4].try_into().unwrap()) != 0xFD2F_B528 {
        return Err(bad("zstd マジックが違います"));
    }
    let desc = src[4];
    let single = desc & 0x20 != 0;
    let fcs_flag = desc >> 6;
    let dict = desc & 0x03;
    let mut i = 5usize;
    if !single {
        i += 1;
    }
    i += match dict {
        0 => 0,
        1 => 1,
        2 => 2,
        _ => 4,
    };
    let fcs_len = match (fcs_flag, single) {
        (0, true) => 1,
        (0, false) => 0,
        (1, _) => 2,
        (2, _) => 4,
        _ => 8,
    };
    if i + fcs_len > src.len() {
        return Err(bad("zstd ヘッダが途中です"));
    }
    i += fcs_len;
    let mut out = Vec::new();
    loop {
        if i + 3 > src.len() {
            return Err(bad("zstd ブロックが途中です"));
        }
        let h = u32::from(src[i]) | (u32::from(src[i + 1]) << 8) | (u32::from(src[i + 2]) << 16);
        i += 3;
        let last = h & 1 != 0;
        let kind = (h >> 1) & 3;
        let size = (h >> 3) as usize;
        match kind {
            0 => {
                let chunk = src.get(i..i + size).ok_or_else(|| bad("zstd Raw が途中です"))?;
                out.extend_from_slice(chunk);
                i += size;
            }
            1 => {
                let b = *src.get(i).ok_or_else(|| bad("zstd RLE が途中です"))?;
                i += 1;
                out.extend(std::iter::repeat(b).take(size));
            }
            2 => {
                let chunk = src.get(i..i + size).ok_or_else(|| bad("zstd 圧縮ブロックが途中です"))?;
                out.extend(zstd_literals_only(chunk)?);
                i += size;
            }
            _ => return Err(bad("zstd の予約ブロックです")),
        }
        if last {
            break;
        }
    }
    Ok(out)
}

fn zstd_literals_only(block: &[u8]) -> Result<Vec<u8>, Error> {
    if block.is_empty() {
        return Err(bad("zstd 圧縮ブロックが空です"));
    }
    let kind = block[0] & 3;
    match kind {
        0 | 1 => {
            let size_fmt = (block[0] >> 2) & 3;
            let (hdr, size) = match size_fmt {
                0 | 2 => (1usize, (block[0] >> 3) as usize),
                1 => {
                    if block.len() < 2 {
                        return Err(bad("zstd リテラル長が途中です"));
                    }
                    (2, ((block[0] as usize) >> 4) | ((block[1] as usize) << 4))
                }
                _ => {
                    if block.len() < 3 {
                        return Err(bad("zstd リテラル長が途中です"));
                    }
                    (
                        3,
                        ((block[0] as usize) >> 4) | ((block[1] as usize) << 4) | ((block[2] as usize) << 12),
                    )
                }
            };
            if kind == 0 {
                let lit = block.get(hdr..hdr + size).ok_or_else(|| bad("zstd リテラルが途中です"))?;
                if hdr + size != block.len() {
                    return Err(bad("zstd のシーケンス付きブロックは未対応です"));
                }
                Ok(lit.to_vec())
            } else {
                let b = *block.get(hdr).ok_or_else(|| bad("zstd RLE リテラルが途中です"))?;
                if hdr + 1 != block.len() {
                    return Err(bad("zstd のシーケンス付きブロックは未対応です"));
                }
                Ok(vec![b; size])
            }
        }
        _ => Err(bad("zstd の Huffman リテラルは未対応です")),
    }
}

struct Bits<'a> {
    data: &'a [u8],
    i: usize,
    bit: u32,
    acc: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, i: 0, bit: 0, acc: 0 }
    }
    fn get(&mut self, n: u32) -> Result<u32, Error> {
        while self.bit < n {
            let b = *self.data.get(self.i).ok_or_else(|| bad("deflate が途中です"))?;
            self.i += 1;
            self.acc |= u32::from(b) << self.bit;
            self.bit += 8;
        }
        let v = self.acc & ((1 << n) - 1);
        self.acc >>= n;
        self.bit -= n;
        Ok(v)
    }
    fn align(&mut self) {
        self.acc = 0;
        self.bit = 0;
    }
}

struct Huff {

    map: Vec<(u16, u8, u16)>,
}

impl Huff {
    fn from_lengths(lengths: &[u8]) -> Result<Self, Error> {
        let mut bl_count = [0u16; 16];
        for &l in lengths {
            if l > 15 {
                return Err(bad("deflate の符号長が不正です"));
            }
            if l > 0 {
                bl_count[l as usize] += 1;
            }
        }
        let mut next = [0u16; 16];
        let mut code = 0u16;
        for bits in 1..=15 {
            code = (code + bl_count[bits - 1]) << 1;
            next[bits] = code;
        }
        let mut map = Vec::new();
        for (sym, &len) in lengths.iter().enumerate() {
            if len == 0 {
                continue;
            }
            let c = next[len as usize];
            next[len as usize] += 1;
            map.push((c, len, sym as u16));
        }
        Ok(Self { map })
    }

    fn decode(&self, bits: &mut Bits<'_>) -> Result<u16, Error> {
        let mut code = 0u16;
        for len in 1..=15 {
            code = (code << 1) | bits.get(1)? as u16;
            for &(c, l, sym) in &self.map {
                if l == len && c == code {
                    return Ok(sym);
                }
            }
        }
        Err(bad("deflate の符号が解けません"))
    }
}

fn inflate(src: &[u8]) -> Result<Vec<u8>, Error> {
    let mut bits = Bits::new(src);
    let mut out = Vec::new();
    loop {
        let last = bits.get(1)? == 1;
        let kind = bits.get(2)?;
        match kind {
            0 => {
                bits.align();
                if bits.i + 4 > src.len() {
                    return Err(bad("deflate の非圧縮ブロックが途中です"));
                }
                let len = u16::from_le_bytes(src[bits.i..bits.i + 2].try_into().unwrap()) as usize;
                let nlen = u16::from_le_bytes(src[bits.i + 2..bits.i + 4].try_into().unwrap());
                if (len as u16) ^ nlen != 0xFFFF {
                    return Err(bad("deflate の LEN が不正です"));
                }
                bits.i += 4;
                let chunk = src.get(bits.i..bits.i + len).ok_or_else(|| bad("deflate の非圧縮データが途中です"))?;
                out.extend_from_slice(chunk);
                bits.i += len;
            }
            1 => {
                let (lit, dist) = fixed_trees()?;
                inflate_block(&mut bits, &lit, &dist, &mut out)?;
            }
            2 => {
                let (lit, dist) = dynamic_trees(&mut bits)?;
                inflate_block(&mut bits, &lit, &dist, &mut out)?;
            }
            _ => return Err(bad("deflate のブロック種別が不正です")),
        }
        if last {
            break;
        }
    }
    Ok(out)
}

fn fixed_trees() -> Result<(Huff, Huff), Error> {
    let mut lit = [0u8; 288];
    for i in 0..=143 {
        lit[i] = 8;
    }
    for i in 144..=255 {
        lit[i] = 9;
    }
    for i in 256..=279 {
        lit[i] = 7;
    }
    for i in 280..=287 {
        lit[i] = 8;
    }
    let dist = [5u8; 32];
    Ok((Huff::from_lengths(&lit)?, Huff::from_lengths(&dist)?))
}

fn dynamic_trees(bits: &mut Bits<'_>) -> Result<(Huff, Huff), Error> {
    let hlit = bits.get(5)? as usize + 257;
    let hdist = bits.get(5)? as usize + 1;
    let hclen = bits.get(4)? as usize + 4;
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let mut clen = [0u8; 19];
    for i in 0..hclen {
        clen[ORDER[i]] = bits.get(3)? as u8;
    }
    let ch = Huff::from_lengths(&clen)?;
    let mut lengths = vec![0u8; hlit + hdist];
    let mut i = 0usize;
    while i < lengths.len() {
        let sym = ch.decode(bits)?;
        match sym {
            0..=15 => {
                lengths[i] = sym as u8;
                i += 1;
            }
            16 => {
                if i == 0 {
                    return Err(bad("deflate の繰り返しが不正です"));
                }
                let n = bits.get(2)? as usize + 3;
                let prev = lengths[i - 1];
                for _ in 0..n {
                    if i >= lengths.len() {
                        return Err(bad("deflate の符号長が多すぎます"));
                    }
                    lengths[i] = prev;
                    i += 1;
                }
            }
            17 => {
                let n = bits.get(3)? as usize + 3;
                i = i.checked_add(n).ok_or_else(|| bad("deflate の符号長が多すぎます"))?;
                if i > lengths.len() {
                    return Err(bad("deflate の符号長が多すぎます"));
                }
            }
            18 => {
                let n = bits.get(7)? as usize + 11;
                i = i.checked_add(n).ok_or_else(|| bad("deflate の符号長が多すぎます"))?;
                if i > lengths.len() {
                    return Err(bad("deflate の符号長が多すぎます"));
                }
            }
            _ => return Err(bad("deflate の符号長記号が不正です")),
        }
    }
    Ok((
        Huff::from_lengths(&lengths[..hlit])?,
        Huff::from_lengths(&lengths[hlit..])?,
    ))
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049,
    3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13,
];

fn inflate_block(bits: &mut Bits<'_>, lit: &Huff, dist: &Huff, out: &mut Vec<u8>) -> Result<(), Error> {
    loop {
        let sym = lit.decode(bits)?;
        match sym {
            0..=255 => out.push(sym as u8),
            256 => return Ok(()),
            257..=285 => {
                let idx = (sym - 257) as usize;
                let mut len = LEN_BASE[idx] as usize;
                if LEN_EXTRA[idx] > 0 {
                    len += bits.get(LEN_EXTRA[idx])? as usize;
                }
                let ds = dist.decode(bits)? as usize;
                if ds >= 30 {
                    return Err(bad("deflate の距離符号が不正です"));
                }
                let mut d = DIST_BASE[ds] as usize;
                if DIST_EXTRA[ds] > 0 {
                    d += bits.get(DIST_EXTRA[ds])? as usize;
                }
                if d == 0 || d > out.len() {
                    return Err(bad("deflate の距離が不正です"));
                }
                for _ in 0..len {
                    let b = out[out.len() - d];
                    out.push(b);
                }
            }
            _ => return Err(bad("deflate のリテラル符号が不正です")),
        }
    }
}

fn deflate_compress(src: &[u8]) -> Vec<u8> {

    let mut bits = BitWriter::new();
    bits.put(1, 1);
    bits.put(1, 2);
    let mut i = 0usize;
    while i < src.len() {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        let start = i.saturating_sub(32768);
        let mut j = start;
        while j < i {
            let mut n = 0usize;
            while i + n < src.len() && src[j + n] == src[i + n] && n < 258 {
                n += 1;
            }
            if n > best_len {
                best_len = n;
                best_dist = i - j;
            }
            j += 1;
        }
        if best_len >= 3 {
            write_fixed_len(&mut bits, best_len, best_dist);
            i += best_len;
        } else {
            write_fixed_lit(&mut bits, src[i]);
            i += 1;
        }
    }
    write_fixed_sym(&mut bits, 256);
    bits.finish()
}

struct BitWriter {
    out: Vec<u8>,
    acc: u32,
    bit: u32,
}

impl BitWriter {
    fn new() -> Self {
        Self { out: Vec::new(), acc: 0, bit: 0 }
    }
    fn put(&mut self, val: u32, n: u32) {
        self.acc |= val << self.bit;
        self.bit += n;
        while self.bit >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.bit -= 8;
        }
    }
    fn put_huff(&mut self, code: u16, len: u8) {

        for i in (0..len).rev() {
            self.put(u32::from((code >> i) & 1), 1);
        }
    }
    fn finish(mut self) -> Vec<u8> {
        if self.bit > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }
}

fn fixed_lit_code(sym: u16) -> (u16, u8) {
    if sym <= 143 {
        (0x30 + sym, 8)
    } else if sym <= 255 {
        (0x190 + (sym - 144), 9)
    } else if sym <= 279 {
        (sym - 256, 7)
    } else {
        (0xC0 + (sym - 280), 8)
    }
}

fn write_fixed_sym(bits: &mut BitWriter, sym: u16) {
    let (code, len) = fixed_lit_code(sym);
    bits.put_huff(code, len);
}

fn write_fixed_lit(bits: &mut BitWriter, b: u8) {
    write_fixed_sym(bits, u16::from(b));
}

fn write_fixed_len(bits: &mut BitWriter, len: usize, dist: usize) {
    let mut idx = 28usize;
    for i in 0..29 {
        let base = LEN_BASE[i] as usize;
        let extra = LEN_EXTRA[i];
        let max = base + ((1usize << extra) - 1);
        if len >= base && len <= max {
            idx = i;
            break;
        }
    }
    write_fixed_sym(bits, 257 + idx as u16);
    if LEN_EXTRA[idx] > 0 {
        bits.put((len - LEN_BASE[idx] as usize) as u32, LEN_EXTRA[idx]);
    }
    let mut didx = 29usize;
    for i in 0..30 {
        let base = DIST_BASE[i] as usize;
        let extra = DIST_EXTRA[i];
        let max = base + ((1usize << extra) - 1);
        if dist >= base && dist <= max {
            didx = i;
            break;
        }
    }
    bits.put_huff(didx as u16, 5);
    if DIST_EXTRA[didx] > 0 {
        bits.put((dist - DIST_BASE[didx] as usize) as u32, DIST_EXTRA[didx]);
    }
}

fn bad(msg: &str) -> Error {
    Error::bare(ErrorKind::Binary, msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codecs_roundtrip() {
        let data = b"flashjson flashjson flashjson 12345";
        for id in [1u8, 2, 3] {
            let c = compress(id, data).unwrap();
            let d = decompress(id, &c, data.len()).unwrap();
            assert_eq!(d, data, "codec {id}");
        }
    }
}
