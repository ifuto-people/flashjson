

use std::cmp::Ordering;

const MAX_DIGITS: u32 = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NumError;

#[derive(Clone, Debug, Eq)]
pub struct BigInt {
    neg: bool,
    limbs: Vec<u64>,
}

impl PartialEq for BigInt {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl PartialOrd for BigInt {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for BigInt {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.is_zero(), other.is_zero()) {
            (true, true) => return Ordering::Equal,
            _ => {}
        }
        match (self.neg, other.neg) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => cmp_mag(&self.limbs, &other.limbs),
            (true, true) => cmp_mag(&other.limbs, &self.limbs),
        }
    }
}

impl std::fmt::Display for BigInt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_dec_string())
    }
}

impl BigInt {
    pub fn zero() -> Self {
        Self {
            neg: false,
            limbs: Vec::new(),
        }
    }

    pub fn from_u64(n: u64) -> Self {
        if n == 0 {
            Self::zero()
        } else {
            Self {
                neg: false,
                limbs: vec![n],
            }
        }
    }

    pub fn from_i64(n: i64) -> Self {
        if n == i64::MIN {
            return Self::from_u64(1).shl(63).neg();
        }
        if n < 0 {
            Self::from_u64((-n) as u64).neg()
        } else {
            Self::from_u64(n as u64)
        }
    }

    pub fn from_u128(n: u128) -> Self {
        if n == 0 {
            Self::zero()
        } else if n <= u64::MAX as u128 {
            Self::from_u64(n as u64)
        } else {
            Self {
                neg: false,
                limbs: vec![n as u64, (n >> 64) as u64],
            }
        }
    }

    pub fn from_dec_str(s: &str) -> Result<Self, NumError> {
        if s.is_empty() || s.len() > MAX_DIGITS as usize {
            return Err(NumError);
        }
        let mut n = Self::zero();
        for c in s.bytes() {
            if !c.is_ascii_digit() {
                return Err(NumError);
            }
            n = n.mul_u64(10)?.add_u64(u64::from(c - b'0'))?;
        }
        Ok(n)
    }

    pub fn from_radix(s: &str, radix: u32) -> Result<Self, NumError> {
        if s.is_empty() || !(2..=16).contains(&radix) {
            return Err(NumError);
        }
        let mut n = Self::zero();
        for c in s.bytes() {
            let d = match c {
                b'0'..=b'9' => u32::from(c - b'0'),
                b'a'..=b'f' => u32::from(c - b'a') + 10,
                b'A'..=b'F' => u32::from(c - b'A') + 10,
                _ => return Err(NumError),
            };
            if d >= radix {
                return Err(NumError);
            }
            n = n.mul_u64(u64::from(radix))?.add_u64(u64::from(d))?;
        }
        Ok(n)
    }

    pub fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    pub fn is_neg(&self) -> bool {
        self.neg && !self.is_zero()
    }

    pub fn neg(&self) -> Self {
        if self.is_zero() {
            Self::zero()
        } else {
            Self {
                neg: !self.neg,
                limbs: self.limbs.clone(),
            }
        }
    }

    pub fn abs(&self) -> Self {
        Self {
            neg: false,
            limbs: self.limbs.clone(),
        }
    }

    pub fn bit_len(&self) -> u32 {
        let Some(&last) = self.limbs.last() else {
            return 0;
        };
        (self.limbs.len() as u32 - 1) * 64 + (64 - last.leading_zeros())
    }

    pub fn is_power_of_two(&self) -> bool {
        if self.is_zero() {
            return false;
        }
        let mut saw = false;
        for &limb in &self.limbs {
            if limb == 0 {
                continue;
            }
            if saw || limb & limb.wrapping_sub(1) != 0 {
                return false;
            }
            saw = true;
        }
        saw
    }

    pub fn fits_unsigned(&self, bits: u32) -> bool {
        if bits == 0 {
            return self.is_zero();
        }
        if self.is_neg() {
            return false;
        }
        self.bit_len() <= bits
    }

    pub fn fits_signed(&self, bits: u32) -> bool {
        if bits == 0 {
            return false;
        }
        if self.is_zero() {
            return true;
        }
        if !self.neg {
            return self.bit_len() < bits;
        }
        let mag = self.bit_len();
        mag < bits || (mag == bits && self.is_power_of_two())
    }

    pub fn to_i64(&self) -> Option<i64> {
        if !self.fits_signed(64) {
            return None;
        }
        if self.is_zero() {
            return Some(0);
        }
        if self.limbs.len() == 1 && !self.neg && self.limbs[0] <= i64::MAX as u64 {
            return Some(self.limbs[0] as i64);
        }
        if self.neg && self.bit_len() == 64 && self.is_power_of_two() {
            return Some(i64::MIN);
        }
        if self.neg && self.limbs.len() == 1 {
            return Some(-(self.limbs[0] as i64));
        }
        None
    }

    pub fn to_u64(&self) -> Option<u64> {
        if self.neg || self.limbs.len() > 1 {
            return None;
        }
        self.limbs.first().copied().or(Some(0))
    }

    pub fn to_i128(&self) -> Option<i128> {
        if !self.fits_signed(128) {
            return None;
        }
        let u = self.abs().to_u128()?;
        if self.neg {
            if u == 1u128 << 127 {
                Some(i128::MIN)
            } else {
                Some(-(u as i128))
            }
        } else {
            Some(u as i128)
        }
    }

    pub fn to_u128(&self) -> Option<u128> {
        if self.neg {
            return None;
        }
        match self.limbs.as_slice() {
            [] => Some(0),
            [a] => Some(*a as u128),
            [a, b] => Some((*a as u128) | ((*b as u128) << 64)),
            _ => None,
        }
    }

    pub fn decimal_digits(&self) -> u32 {
        if self.is_zero() {
            return 1;
        }
        if self.limbs.len() <= 256 {
            return self.to_dec_string().trim_start_matches('-').len() as u32;
        }
        let bits = u128::from(self.bit_len().saturating_sub(1));
        (bits * 30103 / 100000) as u32 + 1
    }

    pub fn to_dec_string(&self) -> String {
        if self.is_zero() {
            return "0".into();
        }
        let mut n = self.abs();
        let mut bytes = Vec::new();
        while !n.is_zero() {
            let (q, r) = n.div_rem_u64(10);
            bytes.push(b'0' + r as u8);
            n = q;
        }
        if self.neg {
            bytes.push(b'-');
        }
        bytes.reverse();
        String::from_utf8(bytes).unwrap()
    }

    pub fn add(&self, other: &Self) -> Result<Self, NumError> {
        let out = if self.neg == other.neg {
            Self {
                neg: self.neg,
                limbs: add_mag(&self.limbs, &other.limbs),
            }
        } else if cmp_mag(&self.limbs, &other.limbs) != Ordering::Less {
            Self {
                neg: self.neg,
                limbs: sub_mag(&self.limbs, &other.limbs),
            }
        } else {
            Self {
                neg: other.neg,
                limbs: sub_mag(&other.limbs, &self.limbs),
            }
        };
        out.checked()
    }

    pub fn sub(&self, other: &Self) -> Result<Self, NumError> {
        self.add(&other.neg())
    }

    pub fn mul(&self, other: &Self) -> Result<Self, NumError> {
        if self.is_zero() || other.is_zero() {
            return Ok(Self::zero());
        }
        Self {
            neg: self.neg ^ other.neg,
            limbs: mul_mag(&self.limbs, &other.limbs)?,
        }
        .checked()
    }

    pub fn mul_u64(&self, m: u64) -> Result<Self, NumError> {
        if m == 0 || self.is_zero() {
            return Ok(Self::zero());
        }
        let mut limbs = Vec::with_capacity(self.limbs.len() + 1);
        let mut carry = 0u128;
        for &limb in &self.limbs {
            let t = limb as u128 * m as u128 + carry;
            limbs.push(t as u64);
            carry = t >> 64;
        }
        if carry != 0 {
            limbs.push(carry as u64);
        }
        Self {
            neg: self.neg,
            limbs,
        }
        .checked()
    }

    pub fn add_u64(&self, m: u64) -> Result<Self, NumError> {
        self.add(&Self::from_u64(m))
    }

    pub fn div_rem_u64(&self, d: u64) -> (Self, u64) {
        assert!(d != 0);
        if self.is_zero() {
            return (Self::zero(), 0);
        }
        let mut rem = 0u128;
        let mut out = vec![0u64; self.limbs.len()];
        for i in (0..self.limbs.len()).rev() {
            rem = (rem << 64) | self.limbs[i] as u128;
            out[i] = (rem / d as u128) as u64;
            rem %= d as u128;
        }
        let q = Self {
            neg: false,
            limbs: out,
        }
        .normalized();
        (q, rem as u64)
    }

    pub fn rem_u64(&self, d: u64) -> u64 {
        self.abs().div_rem_u64(d).1
    }

    pub fn rem_mag(&self, other: &Self) -> Result<Self, NumError> {
        if other.is_zero() {
            return Err(NumError);
        }
        let a = self.abs();
        let d = other.abs();
        if a.cmp(&d) == Ordering::Less {
            return Ok(a);
        }
        if let (Some(av), Some(dv)) = (a.to_u128(), d.to_u128()) {
            return Ok(Self::from_u128(av % dv));
        }
        let mut r = Self::zero();
        let bits = a.bit_len();
        for i in (0..bits).rev() {
            r = r.shl(1);
            if a.bit(i) {
                r = r.add_u64(1)?;
            }
            if r.cmp(&d) != Ordering::Less {
                r = r.sub(&d)?;
            }
        }
        Ok(r)
    }

    pub fn shl(&self, bits: u32) -> Self {
        if self.is_zero() || bits == 0 {
            return self.clone();
        }
        let limb_shift = (bits / 64) as usize;
        let bit_shift = bits % 64;
        let mut limbs = vec![0u64; limb_shift];
        let mut carry = 0u64;
        for &limb in &self.limbs {
            if bit_shift == 0 {
                limbs.push(limb);
            } else {
                limbs.push((limb << bit_shift) | carry);
                carry = limb >> (64 - bit_shift);
            }
        }
        if carry != 0 {
            limbs.push(carry);
        }
        Self {
            neg: self.neg,
            limbs,
        }
        .normalized()
    }

    pub fn shr_exact(&self, bits: u32) -> Self {
        if bits == 0 || self.is_zero() {
            return self.clone();
        }
        let limb_shift = (bits / 64) as usize;
        let bit_shift = bits % 64;
        if limb_shift >= self.limbs.len() {
            return Self::zero();
        }
        let mut limbs = Vec::new();
        if bit_shift == 0 {
            limbs.extend_from_slice(&self.limbs[limb_shift..]);
        } else {
            for i in limb_shift..self.limbs.len() {
                let mut v = self.limbs[i] >> bit_shift;
                if i + 1 < self.limbs.len() {
                    v |= self.limbs[i + 1] << (64 - bit_shift);
                }
                limbs.push(v);
            }
        }
        Self {
            neg: false,
            limbs,
        }
        .normalized()
    }

    pub fn trailing_zeros2(&self) -> u32 {
        if self.is_zero() {
            return 0;
        }
        let mut z = 0u32;
        for &limb in &self.limbs {
            if limb == 0 {
                z += 64;
            } else {
                z += limb.trailing_zeros();
                break;
            }
        }
        z
    }

    pub fn trailing_zeros10(&self) -> u32 {
        if self.is_zero() {
            return u32::MAX;
        }
        let mut n = self.abs();
        let mut z = 0u32;
        while n.rem_u64(10) == 0 {
            n = n.div_rem_u64(10).0;
            z += 1;
            if z > MAX_DIGITS {
                break;
            }
        }
        z
    }

    pub fn divisible_pow10(&self, k: u32) -> bool {
        k == 0 || self.is_zero() || self.trailing_zeros10() >= k
    }

    pub fn mul_pow10(&self, k: u32) -> Result<Self, NumError> {
        if k == 0 || self.is_zero() {
            return Ok(self.clone());
        }
        if self.decimal_digits().saturating_add(k) > MAX_DIGITS {
            return Err(NumError);
        }
        let p = Self::pow10(k)?;
        self.mul(&p)
    }

    pub fn div_pow10(&self, k: u32) -> Self {
        let mut n = self.abs();
        for _ in 0..k {
            n = n.div_rem_u64(10).0;
        }
        if self.neg {
            n.neg()
        } else {
            n
        }
    }

    pub fn pow10(k: u32) -> Result<Self, NumError> {
        if k > MAX_DIGITS {
            return Err(NumError);
        }
        let mut result = Self::from_u64(1);
        let mut base = Self::from_u64(10);
        let mut e = k;
        while e > 0 {
            if e & 1 == 1 {
                result = result.mul(&base)?;
            }
            e >>= 1;
            if e > 0 {
                base = base.mul(&base)?;
            }
        }
        Ok(result)
    }

    pub fn pow5(k: u32) -> Result<Self, NumError> {
        if k > 200_000 {
            return Err(NumError);
        }
        let mut result = Self::from_u64(1);
        let mut base = Self::from_u64(5);
        let mut e = k;
        while e > 0 {
            if e & 1 == 1 {
                result = result.mul(&base)?;
            }
            e >>= 1;
            if e > 0 {
                base = base.mul(&base)?;
            }
        }
        Ok(result)
    }

    pub fn trailing_zeros5(&self) -> u32 {
        if self.is_zero() {
            return 0;
        }
        let mut n = self.abs();
        let mut z = 0u32;
        while n.rem_u64(5) == 0 {
            n = n.div_rem_u64(5).0;
            z += 1;
            if z > MAX_DIGITS {
                break;
            }
        }
        z
    }

    pub fn div_pow5(&self, k: u32) -> Self {
        let mut n = self.abs();
        for _ in 0..k {
            n = n.div_rem_u64(5).0;
        }
        n
    }

    pub fn masked_low_bits(&self, bits: u32) -> Self {
        if bits == 0 || self.is_zero() {
            return Self::zero();
        }
        let nlimbs = ((bits + 63) / 64) as usize;
        let mut limbs: Vec<u64> = self.limbs.iter().copied().take(nlimbs).collect();
        if limbs.len() == nlimbs {
            let rem = bits % 64;
            if rem != 0 {
                let last = limbs.len() - 1;
                limbs[last] &= (1u64 << rem) - 1;
            }
        }
        Self {
            neg: false,
            limbs,
        }
        .normalized()
    }

    pub fn mod_pow2(&self, bits: u32) -> Result<Self, NumError> {
        if bits == 0 {
            return Ok(Self::zero());
        }
        if !self.neg {
            return Ok(self.masked_low_bits(bits));
        }
        let low = self.masked_low_bits(bits);
        if low.is_zero() {
            return Ok(Self::zero());
        }
        Self::from_u64(1).shl(bits).sub(&low)
    }

    pub fn wrap_width(&self, bits: u32, signed: bool) -> Result<Self, NumError> {
        if bits == 0 || bits > 65535 {
            return Err(NumError);
        }
        let r = self.mod_pow2(bits)?;
        if !signed {
            return Ok(r);
        }
        if bits == 1 {
            return Ok(if r.is_zero() {
                Self::zero()
            } else {
                Self::from_i64(-1)
            });
        }
        let half = Self::from_u64(1).shl(bits - 1);
        if r.cmp(&half) == Ordering::Less {
            Ok(r)
        } else {
            Ok(r.sub(&Self::from_u64(1).shl(bits))?)
        }
    }

    pub fn clamp_width(&self, bits: u32, signed: bool) -> Result<Self, NumError> {
        if bits == 0 || bits > 65535 {
            return Err(NumError);
        }
        if !signed {
            if self.is_neg() {
                return Ok(Self::zero());
            }
            let max = Self::from_u64(1).shl(bits).sub(&Self::from_u64(1))?;
            if self.cmp(&max) == Ordering::Greater {
                Ok(max)
            } else {
                Ok(self.clone())
            }
        } else {
            let max = Self::from_u64(1).shl(bits - 1).sub(&Self::from_u64(1))?;
            let min = Self::from_u64(1).shl(bits - 1).neg();
            if self.cmp(&min) == Ordering::Less {
                Ok(min)
            } else if self.cmp(&max) == Ordering::Greater {
                Ok(max)
            } else {
                Ok(self.clone())
            }
        }
    }

    pub fn div_rem(&self, other: &Self) -> Result<(Self, Self), NumError> {
        if other.is_zero() {
            return Err(NumError);
        }
        let a = self.abs();
        let d = other.abs();
        if a.cmp(&d) == Ordering::Less {
            return Ok((Self::zero(), a));
        }
        if let (Some(av), Some(dv)) = (a.to_u128(), d.to_u128()) {
            return Ok((Self::from_u128(av / dv), Self::from_u128(av % dv)));
        }
        let mut q = Self::zero();
        let mut r = Self::zero();
        let bits = a.bit_len();
        for i in (0..bits).rev() {
            r = r.shl(1);
            if a.bit(i) {
                r = r.add_u64(1)?;
            }
            q = q.shl(1);
            if r.cmp(&d) != Ordering::Less {
                r = r.sub(&d)?;
                q = q.add_u64(1)?;
            }
        }
        Ok((q, r))
    }

    fn bit(&self, i: u32) -> bool {
        let idx = (i / 64) as usize;
        if idx >= self.limbs.len() {
            return false;
        }
        (self.limbs[idx] >> (i % 64)) & 1 == 1
    }

    fn normalized(mut self) -> Self {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
        if self.limbs.is_empty() {
            self.neg = false;
        }
        self
    }

    fn checked(self) -> Result<Self, NumError> {
        let n = self.normalized();
        if n.limbs.len() > 20_000 {
            Err(NumError)
        } else {
            Ok(n)
        }
    }
}

fn cmp_mag(a: &[u64], b: &[u64]) -> Ordering {
    let a = trim(a);
    let b = trim(b);
    match a.len().cmp(&b.len()) {
        Ordering::Equal => {}
        o => return o,
    }
    for i in (0..a.len()).rev() {
        match a[i].cmp(&b[i]) {
            Ordering::Equal => {}
            o => return o,
        }
    }
    Ordering::Equal
}

fn trim(a: &[u64]) -> &[u64] {
    let mut end = a.len();
    while end > 0 && a[end - 1] == 0 {
        end -= 1;
    }
    &a[..end]
}

fn add_mag(a: &[u64], b: &[u64]) -> Vec<u64> {
    let n = a.len().max(b.len());
    let mut out = Vec::with_capacity(n + 1);
    let mut carry = 0u128;
    for i in 0..n {
        let av = u128::from(*a.get(i).unwrap_or(&0));
        let bv = u128::from(*b.get(i).unwrap_or(&0));
        let t = av + bv + carry;
        out.push(t as u64);
        carry = t >> 64;
    }
    if carry != 0 {
        out.push(carry as u64);
    }
    out
}

fn sub_mag(a: &[u64], b: &[u64]) -> Vec<u64> {
    let mut out = Vec::with_capacity(a.len());
    let mut borrow = 0i128;
    for i in 0..a.len() {
        let av = a[i] as i128;
        let bv = *b.get(i).unwrap_or(&0) as i128;
        let mut t = av - bv - borrow;
        if t < 0 {
            t += 1i128 << 64;
            borrow = 1;
        } else {
            borrow = 0;
        }
        out.push(t as u64);
    }
    while out.last() == Some(&0) {
        out.pop();
    }
    out
}

fn mul_mag(a: &[u64], b: &[u64]) -> Result<Vec<u64>, NumError> {
    if a.is_empty() || b.is_empty() {
        return Ok(Vec::new());
    }
    if a.len() + b.len() > 20_000 {
        return Err(NumError);
    }
    let mut out = vec![0u64; a.len() + b.len()];
    for (i, &av) in a.iter().enumerate() {
        let mut carry = 0u128;
        for (j, &bv) in b.iter().enumerate() {
            let t = u128::from(out[i + j]) + u128::from(av) * u128::from(bv) + carry;
            out[i + j] = t as u64;
            carry = t >> 64;
        }
        out[i + b.len()] = carry as u64;
    }
    while out.last() == Some(&0) {
        out.pop();
    }
    Ok(out)
}

#[derive(Clone, Debug, Eq)]
pub struct Decimal {
    neg: bool,
    coef: BigInt,
    exp: i32,
}

impl PartialEq for Decimal {
    fn eq(&self, other: &Self) -> bool {
        self.cmp_num(other) == Ordering::Equal
    }
}

impl PartialOrd for Decimal {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp_num(other))
    }
}

impl Decimal {
    pub fn zero() -> Self {
        Self {
            neg: false,
            coef: BigInt::zero(),
            exp: 0,
        }
    }

    pub fn from_parts(neg: bool, digits: &str, exp: i32) -> Result<Self, NumError> {
        let coef = BigInt::from_dec_str(digits)?;
        if coef.is_zero() {
            return Ok(Self {
                neg,
                coef,
                exp: 0,
            });
        }
        Ok(Self { neg, coef, exp })
    }

    pub fn from_plain(src: &str) -> Result<Self, NumError> {
        let neg = src.starts_with('-');
        let src = src.strip_prefix(['+', '-']).unwrap_or(src);
        if src.is_empty() {
            return Err(NumError);
        }
        let (body, exp_extra) = if let Some((m, e)) = src.split_once(['e', 'E']) {
            let exp: i32 = e.parse().map_err(|_| NumError)?;
            (m, exp)
        } else {
            (src, 0)
        };
        if body.is_empty() || body.starts_with('.') || body.ends_with('.') {
            return Err(NumError);
        }
        let (digits, exp) = if let Some((a, b)) = body.split_once('.') {
            if a.is_empty() || b.is_empty() || !a.bytes().all(|c| c.is_ascii_digit()) || !b.bytes().all(|c| c.is_ascii_digit())
            {
                return Err(NumError);
            }
            let exp = exp_extra.checked_sub(b.len() as i32).ok_or(NumError)?;
            (format!("{a}{b}"), exp)
        } else if body.bytes().all(|c| c.is_ascii_digit()) {
            (body.to_string(), exp_extra)
        } else {
            return Err(NumError);
        };
        Self::from_parts(neg, &digits, exp)
    }

    pub fn from_i64(n: i64) -> Self {
        if n < 0 {
            Self {
                neg: true,
                coef: BigInt::from_i64(n).abs(),
                exp: 0,
            }
        } else {
            Self {
                neg: false,
                coef: BigInt::from_i64(n),
                exp: 0,
            }
        }
    }

    pub fn from_bigint(n: &BigInt) -> Self {
        Self {
            neg: n.is_neg(),
            coef: n.abs(),
            exp: 0,
        }
    }

    pub fn from_coef_exp(coef: &BigInt, exp: i32) -> Self {
        if coef.is_zero() {
            Self {
                neg: coef.is_neg(),
                coef: BigInt::zero(),
                exp: 0,
            }
        } else {
            Self {
                neg: coef.is_neg(),
                coef: coef.abs(),
                exp,
            }
        }
    }

    pub fn is_zero(&self) -> bool {
        self.coef.is_zero()
    }

    pub fn is_neg_zero(&self) -> bool {
        self.neg && self.coef.is_zero()
    }

    pub fn is_negative(&self) -> bool {
        self.neg && !self.coef.is_zero()
    }

    pub fn with_neg(mut self, neg: bool) -> Self {
        self.neg = neg;
        self
    }

    pub fn exponent(&self) -> i32 {
        self.exp
    }

    pub fn coefficient(&self) -> &BigInt {
        &self.coef
    }

    pub fn cleared_neg_zero(mut self) -> Self {
        if self.coef.is_zero() {
            self.neg = false;
        }
        self
    }

    pub fn sig_digits(&self) -> u32 {
        if self.coef.is_zero() {
            return 1;
        }
        let d = self.coef.decimal_digits();
        let tz = self.coef.trailing_zeros10().min(d.saturating_sub(1));
        d - tz
    }

    pub fn coef_digits(&self) -> u32 {
        if self.coef.is_zero() {
            1
        } else {
            self.coef.decimal_digits()
        }
    }

    pub fn log10_floor(&self) -> Option<i64> {
        if self.coef.is_zero() {
            None
        } else {
            Some(i64::from(self.exp) + i64::from(self.coef.decimal_digits()) - 1)
        }
    }

    pub fn is_integer(&self) -> bool {
        if self.coef.is_zero() || self.exp >= 0 {
            return true;
        }
        self.coef.divisible_pow10((-self.exp) as u32)
    }

    pub fn to_int(&self) -> Result<Option<BigInt>, NumError> {
        if !self.is_integer() {
            return Ok(None);
        }
        let v = if self.exp > 0 {
            let digits = self.coef.decimal_digits().saturating_add(self.exp as u32);
            if digits > MAX_DIGITS {
                return Err(NumError);
            }
            self.coef.mul_pow10(self.exp as u32)?
        } else if self.exp < 0 {
            self.coef.div_pow10((-self.exp) as u32)
        } else {
            self.coef.clone()
        };
        Ok(Some(if self.neg { v.neg() } else { v }))
    }

    pub fn cmp_num(&self, other: &Self) -> Ordering {
        match (self.is_zero(), other.is_zero()) {
            (true, true) => return Ordering::Equal,
            (true, false) => return if other.is_negative() { Ordering::Greater } else { Ordering::Less },
            (false, true) => return if self.is_negative() { Ordering::Less } else { Ordering::Greater },
            _ => {}
        }
        match (self.is_negative(), other.is_negative()) {
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            _ => {}
        }
        let mag = self.cmp_abs(other);
        if self.is_negative() { mag.reverse() } else { mag }
    }

    pub fn cmp_abs(&self, other: &Self) -> Ordering {
        if self.is_zero() && other.is_zero() {
            return Ordering::Equal;
        }
        if self.is_zero() {
            return Ordering::Less;
        }
        if other.is_zero() {
            return Ordering::Greater;
        }
        let oa = self.log10_floor().unwrap();
        let ob = other.log10_floor().unwrap();
        if oa > ob.saturating_add(1) {
            return Ordering::Greater;
        }
        if ob > oa.saturating_add(1) {
            return Ordering::Less;
        }
        let (sa, sb) = match scale_pair(self, other) {
            Some(v) => v,
            None => return oa.cmp(&ob),
        };
        sa.cmp(&sb)
    }

    pub fn floor_int(&self) -> Result<BigInt, NumError> {
        if let Some(v) = self.to_int()? {
            return Ok(v);
        }
        let mag = if self.exp < 0 {
            self.coef.div_pow10((-self.exp) as u32)
        } else {
            self.coef.mul_pow10(self.exp as u32)?
        };
        if self.neg {
            Ok(mag.neg().sub(&BigInt::from_u64(1))?)
        } else {
            Ok(mag)
        }
    }

    pub fn ceil_int(&self) -> Result<BigInt, NumError> {
        let flipped = Self {
            neg: !self.neg && !self.coef.is_zero(),
            coef: self.coef.clone(),
            exp: self.exp,
        };
        Ok(flipped.floor_int()?.neg())
    }

    pub fn to_f64(&self) -> f64 {
        if self.is_zero() {
            return if self.neg { -0.0 } else { 0.0 };
        }
        let ord = self.log10_floor().unwrap_or(0);
        if ord > 308 {
            return if self.neg { f64::NEG_INFINITY } else { f64::INFINITY };
        }
        if ord < -324 {
            return if self.neg { -0.0 } else { 0.0 };
        }
        let s = self.to_scientific(17);
        let v: f64 = s.parse().unwrap_or(f64::NAN);
        if self.neg { -v.abs() } else { v.abs() }
    }

    pub fn to_scientific(&self, sig: usize) -> String {
        if self.is_zero() {
            return "0".into();
        }
        let digits = self.coef.to_dec_string();
        let exp = i64::from(self.exp) + digits.len() as i64 - 1;
        let mut body: String = digits.chars().take(sig.max(1)).collect();
        if body.len() > 1 {
            body.insert(1, '.');
        }
        format!("{body}e{exp}")
    }

    pub fn to_plain_string(&self) -> String {
        if self.is_zero() {
            return if self.neg { "-0".into() } else { "0".into() };
        }
        let mut digits = self.coef.to_dec_string().into_bytes();
        let mut exp = self.exp;
        while digits.last() == Some(&b'0') && digits.len() > 1 {
            digits.pop();
            exp += 1;
        }
        let digs = digits.len() as i32;
        let sci = exp + digs - 1;
        let mut out = String::new();
        if self.neg {
            out.push('-');
        }
        if (-6..21).contains(&sci) {
            if exp >= 0 {
                out.push_str(std::str::from_utf8(&digits).unwrap());
                for _ in 0..exp {
                    out.push('0');
                }
            } else {
                let point = digs + exp;
                if point > 0 {
                    out.push_str(std::str::from_utf8(&digits[..point as usize]).unwrap());
                    out.push('.');
                    out.push_str(std::str::from_utf8(&digits[point as usize..]).unwrap());
                } else {
                    out.push_str("0.");
                    for _ in 0..-point {
                        out.push('0');
                    }
                    out.push_str(std::str::from_utf8(&digits).unwrap());
                }
            }
        } else {
            out.push(digits[0] as char);
            if digits.len() > 1 {
                out.push('.');
                out.push_str(std::str::from_utf8(&digits[1..]).unwrap());
            }
            out.push('e');
            out.push_str(&sci.to_string());
        }
        out
    }

    pub fn fits_binary(&self, mant_bits: u32, emin: i32, emax: i32) -> bool {
        if self.coef.is_zero() {
            return true;
        }
        if self.exp.abs() > 100_000 {
            return false;
        }
        let mut num = self.coef.clone();
        let mut exp2: i32;
        if self.exp >= 0 {
            num = match num.mul(&match BigInt::pow5(self.exp as u32) {
                Ok(p) => p,
                Err(_) => return false,
            }) {
                Ok(n) => n,
                Err(_) => return false,
            };
            exp2 = self.exp;
        } else {
            let e = (-self.exp) as u32;
            let mut fives = e;
            let z5 = num.trailing_zeros5().min(fives);
            if z5 > 0 {
                num = num.div_pow5(z5);
                fives -= z5;
            }
            if fives > 0 {
                return false;
            }
            exp2 = self.exp;
        }
        let tz = num.trailing_zeros2();
        num = num.shr_exact(tz);
        exp2 += tz as i32;
        let bitlen = num.bit_len();
        if bitlen == 0 {
            return true;
        }
        if bitlen > mant_bits.saturating_add(1) {
            return false;
        }
        let top = exp2 + bitlen as i32 - 1;
        if top > emax {
            return false;
        }
        if top < emin {
            let shift = emin - top;
            if shift > mant_bits as i32 {
                return false;
            }
            let available = mant_bits + 1 - shift as u32;
            if bitlen > available {
                return false;
            }
        }
        true
    }
}

fn scale_pair(a: &Decimal, b: &Decimal) -> Option<(BigInt, BigInt)> {
    let exp = a.exp.min(b.exp);
    let da = a.exp - exp;
    let db = b.exp - exp;
    if da > 100_000 || db > 100_000 {
        return None;
    }
    let sa = a.coef.mul_pow10(da as u32).ok()?;
    let sb = b.coef.mul_pow10(db as u32).ok()?;
    Some((sa, sb))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn int8_bounds() {
        let min = BigInt::from_i64(-128);
        let max = BigInt::from_i64(127);
        assert!(min.fits_signed(8));
        assert!(max.fits_signed(8));
        assert!(!BigInt::from_i64(128).fits_signed(8));
        assert!(!BigInt::from_i64(-129).fits_signed(8));
        assert!(BigInt::from_i64(255).fits_unsigned(8));
        assert!(!BigInt::from_i64(256).fits_unsigned(8));
        assert!(!BigInt::from_i64(-1).fits_unsigned(8));
    }

    #[test]
    fn wrap_and_clamp() {
        let v = BigInt::from_i64(128).wrap_width(8, true).unwrap();
        assert_eq!(v, BigInt::from_i64(-128));
        let v = BigInt::from_i64(-129).wrap_width(8, true).unwrap();
        assert_eq!(v, BigInt::from_i64(127));
        let v = BigInt::from_i64(-1).wrap_width(8, false).unwrap();
        assert_eq!(v, BigInt::from_i64(255));
        let v = BigInt::from_i64(200).clamp_width(8, true).unwrap();
        assert_eq!(v, BigInt::from_i64(127));
    }

    #[test]
    fn decimal_exact_int_and_tenth() {
        let d = Decimal::from_parts(false, "150", -2).unwrap();
        assert!(!d.is_integer());
        assert_eq!(d.to_plain_string(), "1.5");
        let d = Decimal::from_parts(false, "100", -2).unwrap();
        assert!(d.is_integer());
        assert_eq!(d.to_int().unwrap().unwrap(), BigInt::from_i64(1));
        let tenth = Decimal::from_parts(false, "1", -1).unwrap();
        assert!(!tenth.fits_binary(52, -1022, 1023));
        let half = Decimal::from_parts(false, "5", -1).unwrap();
        assert!(half.fits_binary(10, -14, 15));
    }

    #[test]
    fn big_hex_roundtrip() {
        let n = BigInt::from_radix("deadbeef", 16).unwrap();
        assert_eq!(n.to_dec_string(), "3735928559");
    }
}
