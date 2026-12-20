

use crate::hash::sha256;
use std::sync::{Mutex, OnceLock};

pub struct Drawer {
    inner: Inner,
}

enum Inner {
    Fast,
    Os,
    Local(ChaCha20),
}

impl Drawer {
    pub fn fast() -> Self {
        Self { inner: Inner::Fast }
    }

    pub fn os() -> Self {
        Self { inner: Inner::Os }
    }

    pub fn seed(bytes: &[u8]) -> Self {
        Self {
            inner: Inner::Local(ChaCha20::from_seed(bytes)),
        }
    }

    pub fn u64(&mut self) -> Result<u64, String> {
        let mut buf = [0u8; 8];
        self.fill(&mut buf)?;
        Ok(u64::from_le_bytes(buf))
    }

    pub fn u128(&mut self) -> Result<u128, String> {
        let hi = self.u64()? as u128;
        let lo = self.u64()? as u128;
        Ok((hi << 64) | lo)
    }

    pub fn fill(&mut self, buf: &mut [u8]) -> Result<(), String> {
        match &mut self.inner {
            Inner::Local(rng) => {
                rng.fill(buf);
                Ok(())
            }
            Inner::Fast => {
                let mut guard = fast_rng().lock().unwrap_or_else(|e| e.into_inner());
                guard.fill(buf);
                Ok(())
            }
            Inner::Os => {
                if fill_os(buf) {
                    Ok(())
                } else {
                    Err("OS の乱数を取得できません".into())
                }
            }
        }
    }
}

fn fast_rng() -> &'static Mutex<ChaCha20> {
    static R: OnceLock<Mutex<ChaCha20>> = OnceLock::new();
    R.get_or_init(|| {
        let mut key = [0u8; 32];
        let mut nonce = [0u8; 12];
        if !fill_os(&mut key) {
            key = fallback_key();
        }
        if !fill_os(&mut nonce) {
            let mixed = fallback_key();
            nonce.copy_from_slice(&mixed[..12]);
        }
        Mutex::new(ChaCha20::new(&key, &nonce, 1))
    })
}

fn fallback_key() -> [u8; 32] {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(1);
    let tick = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let addr = &N as *const AtomicU64 as usize;
    let mut raw = Vec::with_capacity(48);
    raw.extend(tick.to_le_bytes());
    raw.extend(n.to_le_bytes());
    raw.extend(addr.to_le_bytes());
    sha256(&raw)
}

struct ChaCha20 {
    state: [u32; 16],
    cache: [u8; 64],
    index: usize,
}

impl ChaCha20 {
    fn from_seed(seed: &[u8]) -> Self {
        let key = sha256(seed);
        Self::new(&key, &[0u8; 12], 1)
    }

    fn new(key: &[u8; 32], nonce: &[u8; 12], counter: u32) -> Self {
        let mut state = [0u32; 16];
        state[0] = 0x6170_7865;
        state[1] = 0x3320_646e;
        state[2] = 0x7962_2d32;
        state[3] = 0x6b20_6574;
        for i in 0..8 {
            state[4 + i] = u32::from_le_bytes(key[i * 4..i * 4 + 4].try_into().unwrap());
        }
        state[12] = counter;
        for i in 0..3 {
            state[13 + i] = u32::from_le_bytes(nonce[i * 4..i * 4 + 4].try_into().unwrap());
        }
        Self {
            state,
            cache: [0; 64],
            index: 64,
        }
    }

    fn fill(&mut self, buf: &mut [u8]) {
        let mut i = 0;
        while i < buf.len() {
            if self.index >= 64 {
                self.cache = block(&self.state);
                self.state[12] = self.state[12].wrapping_add(1);
                self.index = 0;
            }
            let n = (64 - self.index).min(buf.len() - i);
            buf[i..i + n].copy_from_slice(&self.cache[self.index..self.index + n]);
            self.index += n;
            i += n;
        }
    }
}

fn block(state: &[u32; 16]) -> [u8; 64] {
    let mut x = *state;
    for _ in 0..10 {
        qr(&mut x, 0, 4, 8, 12);
        qr(&mut x, 1, 5, 9, 13);
        qr(&mut x, 2, 6, 10, 14);
        qr(&mut x, 3, 7, 11, 15);
        qr(&mut x, 0, 5, 10, 15);
        qr(&mut x, 1, 6, 11, 12);
        qr(&mut x, 2, 7, 8, 13);
        qr(&mut x, 3, 4, 9, 14);
    }
    let mut out = [0u8; 64];
    for i in 0..16 {
        let w = x[i].wrapping_add(state[i]);
        out[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
    }
    out
}

fn qr(x: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    x[a] = x[a].wrapping_add(x[b]);
    x[d] ^= x[a];
    x[d] = x[d].rotate_left(16);
    x[c] = x[c].wrapping_add(x[d]);
    x[b] ^= x[c];
    x[b] = x[b].rotate_left(12);
    x[a] = x[a].wrapping_add(x[b]);
    x[d] ^= x[a];
    x[d] = x[d].rotate_left(8);
    x[c] = x[c].wrapping_add(x[d]);
    x[b] ^= x[c];
    x[b] = x[b].rotate_left(7);
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn fill_os(buf: &mut [u8]) -> bool {
    if buf.is_empty() {
        return true;
    }

    #[link(name = "bcryptprimitives", kind = "raw-dylib")]
    unsafe extern "system" {
        fn ProcessPrng(pb_data: *mut u8, cb_data: usize) -> i32;
    }
    unsafe { ProcessPrng(buf.as_mut_ptr(), buf.len()) != 0 }
}

#[cfg(not(windows))]
fn fill_os(buf: &mut [u8]) -> bool {
    use std::io::Read;
    if buf.is_empty() {
        return true;
    }
    let mut file = match std::fs::File::open("/dev/urandom") {
        Ok(file) => file,
        Err(_) => return false,
    };
    file.read_exact(buf).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chacha20_zero_block() {
        let mut rng = ChaCha20::new(&[0u8; 32], &[0u8; 12], 0);
        let mut out = [0u8; 16];
        rng.fill(&mut out);
        assert_eq!(
            out,
            [
                0x76, 0xb8, 0xe0, 0xad, 0xa0, 0xf1, 0x3d, 0x90, 0x40, 0x5d, 0x6a, 0xe5, 0x53, 0x86,
                0xbd, 0x28,
            ]
        );
    }

    #[test]
    fn os_bytes_change() {
        let mut a = [0u8; 16];
        let mut b = [0u8; 16];
        assert!(fill_os(&mut a));
        assert!(fill_os(&mut b));
        assert_ne!(a, b);
    }
}
