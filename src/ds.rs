

use crate::error::{Error, ErrorKind};

const ASM: [u8; 4] = [0x1A, 0xCF, 0xFC, 0x1D];
const FLAG_FECF: u8 = 0x01;
const FLAG_RS: u8 = 0x02;
const FLAG_ILV: u8 = 0x20;
const FLAG_TMR: u8 = 0x40;
const ILV: usize = 4;

pub struct Frame {
    pub seq: u16,
    pub payload: Vec<u8>,
}

pub fn encode(seq: u16, payload: &[u8], with_rs: bool) -> Result<Vec<u8>, Error> {
    if payload.len() > 4096 {
        return Err(Error::bare(ErrorKind::Limit, "DS ペイロードが長すぎます"));
    }
    let mut flags = FLAG_FECF;
    if with_rs {
        flags |= FLAG_RS | FLAG_ILV | FLAG_TMR;
    }
    let mut header = Vec::with_capacity(16);
    header.extend_from_slice(&ASM);
    header.push(0x01);
    header.push(flags);
    header.extend_from_slice(&seq.to_le_bytes());
    header.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    header.extend_from_slice(&schema_hash(payload).to_le_bytes());
    let crc = crc16(&header);
    header.extend_from_slice(&crc.to_le_bytes());
    let mut body = payload.to_vec();
    if with_rs {
        body = interleave(&rs_encode_blocks(payload), ILV);
    }
    let mut frame = Vec::new();
    if with_rs {
        frame.extend_from_slice(&header);
        frame.extend_from_slice(&header);
        frame.extend_from_slice(&header);
    } else {
        frame.extend_from_slice(&header);
    }
    frame.extend_from_slice(&body);
    let fecf = crc32c(&frame);
    frame.extend_from_slice(&fecf.to_le_bytes());
    Ok(frame)
}

pub fn decode(bytes: &[u8]) -> Result<Frame, Error> {
    let start = find_asm(bytes).ok_or_else(|| Error::bare(ErrorKind::Binary, "ASM がありません"))?;
    let bytes = &bytes[start..];
    if bytes.len() < 16 + 4 {
        return Err(Error::bare(ErrorKind::Binary, "DS フレームが短すぎます"));
    }
    let tmr = bytes.get(5).copied().unwrap_or(0) & FLAG_TMR != 0
        || (bytes.len() >= 48 && majority_header(bytes).is_some());
    let header_owned;
    let header_len;
    if tmr {
        if bytes.len() < 48 + 4 {
            return Err(Error::bare(ErrorKind::Binary, "DS フレームが短すぎます"));
        }
        header_owned = vote3(&bytes[..16], &bytes[16..32], &bytes[32..48]);
        header_len = 48;
    } else {
        header_owned = bytes[..16].to_vec();
        header_len = 16;
    }
    if crc16(&header_owned[..14]) != u16::from_le_bytes(header_owned[14..16].try_into().unwrap()) {
        return Err(Error::bare(ErrorKind::Binary, "HeaderCRC が一致しません"));
    }
    let flags = header_owned[5];
    let seq = u16::from_le_bytes(header_owned[6..8].try_into().unwrap());
    let plen = u16::from_le_bytes(header_owned[8..10].try_into().unwrap()) as usize;
    if plen > 4096 {
        return Err(Error::bare(ErrorKind::Limit, "DS ペイロードが長すぎます"));
    }
    let raw_body = if flags & FLAG_RS != 0 {
        rs_encoded_len(plen)
    } else {
        plen
    };
    let body_len = if flags & FLAG_ILV != 0 {
        raw_body.div_ceil(ILV) * ILV
    } else {
        raw_body
    };
    let end = header_len + body_len;
    if bytes.len() < end + 4 {
        return Err(Error::bare(ErrorKind::Binary, "DS フレームが途中で終わっています"));
    }
    let mut body = bytes[header_len..end].to_vec();
    if flags & FLAG_ILV != 0 {
        body = deinterleave(&body, ILV, raw_body);
    }
    let payload = if flags & FLAG_RS != 0 {
        rs_decode_blocks(&body, plen)?
    } else {
        body
    };
    let fecf = u32::from_le_bytes(bytes[end..end + 4].try_into().unwrap());
    if flags & FLAG_RS == 0 && crc32c(&bytes[..end]) != fecf {
        return Err(Error::bare(ErrorKind::Binary, "FECF が一致しません"));
    }
    if flags & FLAG_RS != 0 {
        let mut rebuilt = Vec::new();
        if flags & FLAG_TMR != 0 {
            rebuilt.extend_from_slice(&header_owned);
            rebuilt.extend_from_slice(&header_owned);
            rebuilt.extend_from_slice(&header_owned);
        } else {
            rebuilt.extend_from_slice(&header_owned);
        }
        let mut coded = rs_encode_blocks(&payload);
        if flags & FLAG_ILV != 0 {
            coded = interleave(&coded, ILV);
        }
        rebuilt.extend_from_slice(&coded);
        if crc32c(&rebuilt) != fecf && crc32c(&bytes[..end]) != fecf {
            return Err(Error::bare(ErrorKind::Binary, "FECF が一致しません"));
        }
    }
    Ok(Frame { seq, payload })
}

fn majority_header(bytes: &[u8]) -> Option<[u8; 16]> {
    if bytes.len() < 48 {
        return None;
    }
    let voted = vote3(&bytes[..16], &bytes[16..32], &bytes[32..48]);
    if voted[..4] == ASM && crc16(&voted[..14]) == u16::from_le_bytes(voted[14..16].try_into().ok()?) {
        let mut h = [0u8; 16];
        h.copy_from_slice(&voted);
        Some(h)
    } else {
        None
    }
}

fn vote3(a: &[u8], b: &[u8], c: &[u8]) -> Vec<u8> {
    a.iter()
        .zip(b)
        .zip(c)
        .map(|((x, y), z)| {
            if x == y || x == z {
                *x
            } else {
                *y
            }
        })
        .collect()
}

fn interleave(data: &[u8], depth: usize) -> Vec<u8> {
    let rows = data.len().div_ceil(depth);
    let mut padded = data.to_vec();
    padded.resize(rows * depth, 0);
    let mut out = vec![0u8; padded.len()];
    for r in 0..rows {
        for c in 0..depth {
            out[c * rows + r] = padded[r * depth + c];
        }
    }
    out
}

fn deinterleave(data: &[u8], depth: usize, len: usize) -> Vec<u8> {
    let rows = data.len() / depth;
    let mut out = vec![0u8; data.len()];
    for r in 0..rows {
        for c in 0..depth {
            out[r * depth + c] = data[c * rows + r];
        }
    }
    out.truncate(len);
    out
}

fn find_asm(bytes: &[u8]) -> Option<usize> {
    if let Some(at) = bytes.windows(4).position(|w| w == ASM) {
        return Some(at);
    }
    bytes.windows(4).position(|w| hamming(w, &ASM) <= 3)
}

fn hamming(a: &[u8], b: &[u8]) -> u32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x ^ y).count_ones())
        .sum()
}

fn schema_hash(payload: &[u8]) -> u32 {
    let h = crate::hash::sha256(payload);
    u32::from_le_bytes(h[..4].try_into().unwrap())
}

pub fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0xFFFFu16;
    for b in data {
        crc ^= u16::from(*b) << 8;
        for _ in 0..8 {
            if crc & 0x8000 != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

pub fn crc32c(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for b in data {
        crc ^= u32::from(*b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0x82F6_3B78 & mask);
        }
    }
    !crc
}

struct Gf {
    exp: [u8; 512],
    log: [u8; 256],
}

impl Gf {
    fn new() -> Self {
        let mut exp = [0u8; 512];
        let mut log = [0u8; 256];
        let mut x = 1u16;
        for i in 0..255 {
            exp[i] = x as u8;
            log[x as usize] = i as u8;
            x <<= 1;
            if x & 0x100 != 0 {
                x ^= 0x187;
            }
        }
        for i in 255..512 {
            exp[i] = exp[i - 255];
        }
        Self { exp, log }
    }

    fn mul(&self, a: u8, b: u8) -> u8 {
        if a == 0 || b == 0 {
            0
        } else {
            self.exp[self.log[a as usize] as usize + self.log[b as usize] as usize]
        }
    }

    fn div(&self, a: u8, b: u8) -> u8 {
        if a == 0 {
            0
        } else {
            self.exp[(self.log[a as usize] as usize + 255 - self.log[b as usize] as usize) % 255]
        }
    }

    fn pow(&self, a: u8, n: usize) -> u8 {
        if a == 0 {
            0
        } else {
            self.exp[(self.log[a as usize] as usize * n) % 255]
        }
    }
}

fn generator(gf: &Gf) -> Vec<u8> {
    let mut g = vec![1u8];
    for i in 0..32 {
        let root = gf.exp[(112 + i) % 255];
        let mut next = vec![0u8; g.len() + 1];
        for (j, c) in g.iter().enumerate() {
            next[j] ^= gf.mul(*c, root);
            next[j + 1] ^= *c;
        }
        g = next;
    }
    g
}

fn rs_encode_block(gf: &Gf, data: &[u8]) -> Vec<u8> {
    let g = generator(gf);
    let mut buf = data.to_vec();
    buf.resize(data.len() + 32, 0);
    for i in 0..data.len() {
        let coef = buf[i];
        if coef == 0 {
            continue;
        }
        for j in 0..g.len() {
            buf[i + j] ^= gf.mul(g[g.len() - 1 - j], coef);
        }
    }
    let mut out = data.to_vec();
    out.extend_from_slice(&buf[data.len()..]);
    out
}

fn rs_encoded_len(payload: usize) -> usize {
    let blocks = payload.div_ceil(223).max(1);
    let mut n = 0;
    let mut left = payload;
    for _ in 0..blocks {
        let k = left.min(223);
        n += k + 32;
        left -= k;
    }
    n
}

fn rs_encode_blocks(payload: &[u8]) -> Vec<u8> {
    let gf = Gf::new();
    let mut out = Vec::new();
    if payload.is_empty() {
        out.extend(rs_encode_block(&gf, &[]));
        return out;
    }
    for chunk in payload.chunks(223) {
        out.extend(rs_encode_block(&gf, chunk));
    }
    out
}

fn rs_decode_blocks(body: &[u8], plen: usize) -> Result<Vec<u8>, Error> {
    let gf = Gf::new();
    let mut out = Vec::with_capacity(plen);
    let mut i = 0;
    let mut left = plen;
    if plen == 0 {
        let block = body.get(..32).ok_or_else(|| Error::bare(ErrorKind::Binary, "RS ブロックが短い"))?;
        let data = rs_decode_block(&gf, block, 0)?;
        let _ = data;
        return Ok(Vec::new());
    }
    while left > 0 {
        let k = left.min(223);
        let block = body
            .get(i..i + k + 32)
            .ok_or_else(|| Error::bare(ErrorKind::Binary, "RS ブロックが短い"))?;
        out.extend(rs_decode_block(&gf, block, k)?);
        i += k + 32;
        left -= k;
    }
    Ok(out)
}

fn syndromes(gf: &Gf, block: &[u8]) -> [u8; 32] {
    let mut s = [0u8; 32];
    for (i, slot) in s.iter_mut().enumerate() {
        let mut v = 0u8;
        let root = gf.exp[(112 + i) % 255];
        for b in block {
            v = gf.mul(v, root) ^ b;
        }
        *slot = v;
    }
    s
}

fn rs_decode_block(gf: &Gf, block: &[u8], k: usize) -> Result<Vec<u8>, Error> {
    let mut work = block.to_vec();
    let mut synd = syndromes(gf, &work);
    if synd.iter().all(|s| *s == 0) {
        return Ok(work[..k].to_vec());
    }

    let mut c = vec![1u8];
    let mut b = vec![1u8];
    let mut l = 0usize;
    let mut m = 1usize;
    let mut bb = 1u8;
    for n in 0..32 {
        let mut d = synd[n];
        for i in 1..=l {
            if i < c.len() {
                d ^= gf.mul(c[i], synd[n - i]);
            }
        }
        if d == 0 {
            m += 1;
            continue;
        }
        let t = c.clone();
        let coef = gf.div(d, bb);
        if c.len() < b.len() + m {
            c.resize(b.len() + m, 0);
        }
        for i in 0..b.len() {
            c[i + m] ^= gf.mul(coef, b[i]);
        }
        if 2 * l <= n {
            l = n + 1 - l;
            b = t;
            bb = d;
            m = 1;
        } else {
            m += 1;
        }
    }
    if l > 16 {
        return Err(Error::bare(ErrorKind::Binary, "RS で訂正できない誤りです"));
    }

    let n = work.len();
    let mut err_pos = Vec::new();
    for i in 0..n {
        let deg = n - 1 - i;
        let x_inv = gf.exp[(255 - (deg % 255)) % 255];
        let mut y = 0u8;
        let mut p = 1u8;
        for coef in &c {
            y ^= gf.mul(*coef, p);
            p = gf.mul(p, x_inv);
        }
        if y == 0 {
            err_pos.push(i);
        }
    }
    if err_pos.len() != l {
        return Err(Error::bare(ErrorKind::Binary, "RS の誤り位置が合いません"));
    }
    let mut omega = vec![0u8; 32];
    for i in 0..32 {
        for j in 0..c.len() {
            if i + j < 32 {
                omega[i + j] ^= gf.mul(synd[i], c[j]);
            }
        }
    }
    for pos in err_pos {
        let deg = n - 1 - pos;
        let x = gf.exp[deg % 255];
        let x_inv = gf.exp[(255 - (deg % 255)) % 255];
        let mut num = 0u8;
        let mut p = 1u8;
        for coef in &omega {
            num ^= gf.mul(*coef, p);
            p = gf.mul(p, x_inv);
        }
        let mut den = 0u8;
        let mut p = 1u8;
        for (i, coef) in c.iter().enumerate().skip(1) {
            if i % 2 == 1 {
                den ^= gf.mul(*coef, p);
            }
            p = gf.mul(p, x_inv);
        }
        if den == 0 {
            return Err(Error::bare(ErrorKind::Binary, "RS の誤り値が求まりません"));
        }

        let scale = gf.pow(x, 255 - 111);
        let mag = gf.mul(gf.div(num, den), scale);
        work[pos] ^= mag;
    }
    synd = syndromes(gf, &work);
    if synd.iter().any(|s| *s != 0) {
        return Err(Error::bare(ErrorKind::Binary, "RS 訂正後もシンドロームが残っています"));
    }
    Ok(work[..k].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rs_corrects_sixteen_and_rejects_seventeen() {
        let gf = Gf::new();
        let g = generator(&gf);
        eprintln!("g {} last {} alpha1 {}", g.len(), g[g.len()-1], gf.exp[1]);
        let _ = g;
        let data: Vec<u8> = (0..223).map(|i| i as u8).collect();
        let mut block = rs_encode_block(&gf, &data);
        for i in 0..16 {
            block[i * 7] ^= 0xA5;
        }
        let got = rs_decode_block(&gf, &block, 223).expect("16 errors");
        assert_eq!(got, data);
        for i in 0..17 {
            block[i * 5] ^= 0x3C;
        }
        assert!(rs_decode_block(&gf, &block, 223).is_err());
    }

    #[test]
    fn frame_roundtrip_and_crc() {
        let frame = encode(7, b"telemetry", true).unwrap();
        let got = decode(&frame).unwrap();
        assert_eq!(got.seq, 7);
        assert_eq!(got.payload, b"telemetry");
        let mut bad = frame.clone();
        bad[20] ^= 1;
        let repaired = decode(&bad).unwrap();
        assert_eq!(repaired.payload, b"telemetry");
        let mut wrecked = frame.clone();
        for b in wrecked.iter_mut().skip(48).take(40) {
            *b ^= 0xFF;
        }
        assert!(decode(&wrecked).is_err());
    }
}
