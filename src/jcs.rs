

use std::cmp::Ordering;

use crate::num::{BigInt, Decimal};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JcsFail {
    NonFinite,
    OutOfRange,
    Internal,
}

impl JcsFail {
    pub fn message(self) -> &'static str {
        match self {
            Self::NonFinite => "JCS では NaN と Infinity は書けません",
            Self::OutOfRange => "JCS では有限の binary64 に収まらない数値です",
            Self::Internal => "JCS の数値を確定できません",
        }
    }
}

pub fn format_int(n: &BigInt) -> Result<String, JcsFail> {
    if n.is_zero() {
        return Ok("0".into());
    }
    let f = apply_sign(round_int_to_f64(&n.abs()), n.is_neg());
    finish(f)
}

pub fn format_dec(d: &Decimal) -> Result<String, JcsFail> {
    if d.is_zero() {
        return Ok("0".into());
    }
    let f = apply_sign(round_dec_to_f64(d), d.is_negative());
    finish(f)
}

fn apply_sign(f: f64, neg: bool) -> f64 {
    if neg { -f } else { f }
}

fn finish(f: f64) -> Result<String, JcsFail> {
    if f.is_nan() {
        return Err(JcsFail::NonFinite);
    }
    if f.is_infinite() {
        return Err(JcsFail::OutOfRange);
    }
    format_f64(f)
}

fn format_f64(f: f64) -> Result<String, JcsFail> {
    if f == 0.0 {
        return Ok("0".into());
    }
    let neg = f.is_sign_negative();
    let body = format_positive(f.abs())?;
    if neg {
        Ok(format!("-{body}"))
    } else {
        Ok(body)
    }
}

fn format_positive(f: f64) -> Result<String, JcsFail> {
    let (mant, exp2, pow2) = decode(f);
    let even = mant % 2 == 0;
    let mant = u128::from(mant);
    let (low, high) = if pow2 {
        (mant * 4 - 1, mant * 4 + 2)
    } else {
        (mant * 4 - 2, mant * 4 + 2)
    };
    let base = exp2 - 2;
    let value = Dyad {
        mant: mant * 4,
        exp2: base,
    };
    let low = Dyad { mant: low, exp2: base };
    let high = Dyad { mant: high, exp2: base };
    let fl = floor_log10(value);
    let mut cache = Pow5::default();
    for k in 1u32..=17 {
        let e0 = fl - k as i32 + 1;
        for e in [e0 - 1, e0, e0 + 1] {
            if let Some(s) = best_s(k, e, value, low, high, even, &mut cache)? {
                return Ok(render(s, k, e));
            }
        }
    }
    Err(JcsFail::Internal)
}

#[derive(Clone, Copy)]
struct Dyad {
    mant: u128,
    exp2: i32,
}

fn decode(f: f64) -> (u64, i32, bool) {
    let bits = f.to_bits();
    let exp = ((bits >> 52) & 0x7ff) as i32;
    let frac = bits & ((1 << 52) - 1);
    if exp == 0 {
        (frac, -1074, false)
    } else {
        ((1u64 << 52) | frac, exp - 1023 - 52, frac == 0)
    }
}

fn best_s(
    k: u32,
    e: i32,
    value: Dyad,
    low: Dyad,
    high: Dyad,
    even: bool,
    cache: &mut Pow5,
) -> Result<Option<u64>, JcsFail> {
    let Some((s_min, s_max)) = s_bounds(e, low, high, even, cache)? else {
        return Ok(None);
    };
    let lo_dig = pow10_u(k - 1);
    let hi_dig = pow10_u(k) - 1;
    let s_min = s_min.max(lo_dig);
    let s_max = s_max.min(hi_dig);
    if s_min > s_max {
        return Ok(None);
    }
    let ideal = nearest_ints(value, e, cache)?;
    let mut pick: Option<u64> = None;
    for s in ideal {
        if !(s_min..=s_max).contains(&s) || s % 10 == 0 {
            continue;
        }
        pick = Some(match pick {
            None => s,
            Some(prev) => closer(value, e, prev, s, cache)?,
        });
    }
    if pick.is_some() {
        return Ok(pick);
    }

    let span = s_max - s_min;
    if span > 32 {
        return Ok(None);
    }
    let mut best: Option<u64> = None;
    let mut s = s_min;
    loop {
        if s % 10 != 0 {
            best = Some(match best {
                None => s,
                Some(prev) => closer(value, e, prev, s, cache)?,
            });
        }
        if s == s_max {
            break;
        }
        s += 1;
    }
    Ok(best)
}

fn closer(value: Dyad, e: i32, a: u64, b: u64, cache: &mut Pow5) -> Result<u64, JcsFail> {
    if a == b {
        return Ok(a);
    }
    let (lo, hi) = if a < b { (a, b) } else { (b, a) };
    match cmp_twice(value, e, lo, hi, cache)? {
        Ordering::Less => Ok(lo),
        Ordering::Greater => Ok(hi),
        Ordering::Equal => Ok(if lo % 2 == 0 { lo } else { hi }),
    }
}

fn cmp_twice(value: Dyad, e: i32, lo: u64, hi: u64, cache: &mut Pow5) -> Result<Ordering, JcsFail> {
    let sum = lo + hi;

    let doubled = Dyad {
        mant: value.mant * 2,
        exp2: value.exp2,
    };
    Ok(cmp_s(sum, e, doubled, cache)?.reverse())
}

fn nearest_ints(value: Dyad, e: i32, cache: &mut Pow5) -> Result<[u64; 2], JcsFail> {

    let (q, rem_cmp) = div_round_info(value, e, cache)?;
    let up = q.saturating_add(1);
    let s = match rem_cmp {
        Ordering::Less => q,
        Ordering::Greater => up,
        Ordering::Equal => {
            if q % 2 == 0 {
                q
            } else {
                up
            }
        }
    };
    let other = if rem_cmp == Ordering::Equal {
        if s == q { up } else { q }
    } else {
        s
    };
    Ok([s, other])
}

fn div_round_info(value: Dyad, e: i32, cache: &mut Pow5) -> Result<(u64, Ordering), JcsFail> {

    let (num, den) = scaled_ratio(value.mant, value.exp2, e, cache)?;
    let (q, r) = num.div_rem(&den).map_err(|_| JcsFail::Internal)?;
    let Some(q) = q.to_u64() else {
        return Ok((u64::MAX, Ordering::Greater));
    };
    if r.is_zero() {
        return Ok((q, Ordering::Less));
    }
    let twice = r.shl(1);
    Ok((q, twice.cmp(&den)))
}

fn scaled_ratio(mant: u128, exp2: i32, e: i32, cache: &mut Pow5) -> Result<(BigInt, BigInt), JcsFail> {

    let bm = BigInt::from_u128(mant);
    if e >= 0 {
        let pow5 = cache.get(e as u32)?;
        let shift = exp2 - e;
        if shift >= 0 {
            Ok((bm.shl(shift as u32), pow5))
        } else {
            Ok((bm, pow5.shl((-shift) as u32)))
        }
    } else {

        let p = (-e) as u32;
        let pow5 = cache.get(p)?;
        let shift = exp2 + (-e);
        let base = bm.mul(&pow5).map_err(|_| JcsFail::Internal)?;
        if shift >= 0 {
            Ok((base.shl(shift as u32), BigInt::from_u64(1)))
        } else {
            Ok((base, BigInt::from_u64(1).shl((-shift) as u32)))
        }
    }
}

fn s_bounds(
    e: i32,
    low: Dyad,
    high: Dyad,
    even: bool,
    cache: &mut Pow5,
) -> Result<Option<(u64, u64)>, JcsFail> {
    let limit = pow10_u(18);
    let Some(s_min) = first_inside(e, low, even, limit, cache)? else {
        return Ok(None);
    };
    let Some(s_max) = last_inside(e, high, even, limit, cache)? else {
        return Ok(None);
    };
    if s_min > s_max {
        Ok(None)
    } else {
        Ok(Some((s_min, s_max)))
    }
}

fn first_inside(
    e: i32,
    low: Dyad,
    incl: bool,
    limit: u64,
    cache: &mut Pow5,
) -> Result<Option<u64>, JcsFail> {
    if !past_low(limit, e, low, incl, cache)? {
        return Ok(None);
    }
    let mut lo = 0u64;
    let mut hi = limit;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if past_low(mid, e, low, incl, cache)? {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    Ok(Some(lo))
}

fn last_inside(
    e: i32,
    high: Dyad,
    incl: bool,
    limit: u64,
    cache: &mut Pow5,
) -> Result<Option<u64>, JcsFail> {
    if !under_high(0, e, high, incl, cache)? {
        return Ok(None);
    }
    if under_high(limit, e, high, incl, cache)? {
        return Ok(Some(limit));
    }
    let mut lo = 0u64;
    let mut hi = limit;
    while lo < hi {
        let mid = lo + (hi - lo + 1) / 2;
        if under_high(mid, e, high, incl, cache)? {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    Ok(Some(lo))
}

fn past_low(s: u64, e: i32, low: Dyad, incl: bool, cache: &mut Pow5) -> Result<bool, JcsFail> {
    Ok(match cmp_s(s, e, low, cache)? {
        Ordering::Greater => true,
        Ordering::Equal => incl,
        Ordering::Less => false,
    })
}

fn under_high(s: u64, e: i32, high: Dyad, incl: bool, cache: &mut Pow5) -> Result<bool, JcsFail> {
    Ok(match cmp_s(s, e, high, cache)? {
        Ordering::Less => true,
        Ordering::Equal => incl,
        Ordering::Greater => false,
    })
}

fn cmp_s(s: u64, e: i32, bound: Dyad, cache: &mut Pow5) -> Result<Ordering, JcsFail> {
    if s == 0 {
        return Ok(if bound.mant == 0 {
            Ordering::Equal
        } else {
            Ordering::Less
        });
    }
    let left_shift_query = if e >= 0 { bound.exp2 - e } else { bound.exp2 - e };
    let pow = if e >= 0 {
        cache.get(e as u32)?
    } else {
        cache.get((-e) as u32)?
    };
    let sm = BigInt::from_u64(s);
    let bm = BigInt::from_u128(bound.mant);

    if e >= 0 {
        let left = sm.mul(&pow).map_err(|_| JcsFail::Internal)?;
        Ok(cmp_shifted(&left, &bm, left_shift_query))
    } else {
        let right = bm.mul(&pow).map_err(|_| JcsFail::Internal)?;

        Ok(cmp_shifted(&sm, &right, bound.exp2 - e))
    }
}

fn cmp_shifted(left: &BigInt, right: &BigInt, shift: i32) -> Ordering {
    if shift >= 0 {
        cmp_shl(left, right, shift as u32)
    } else {
        cmp_shl(right, left, (-shift) as u32).reverse()
    }
}

fn cmp_shl(a: &BigInt, b: &BigInt, shift: u32) -> Ordering {
    if b.is_zero() {
        return if a.is_zero() {
            Ordering::Equal
        } else {
            Ordering::Greater
        };
    }
    if a.is_zero() {
        return Ordering::Less;
    }
    let bbits = b.bit_len().saturating_add(shift);
    let abits = a.bit_len();
    match abits.cmp(&bbits) {
        Ordering::Less => Ordering::Less,
        Ordering::Greater => Ordering::Greater,
        Ordering::Equal => a.cmp(&b.shl(shift)),
    }
}

fn render(s: u64, k: u32, e: i32) -> String {
    let n = e + k as i32;
    let digits = s.to_string();
    let mut out = String::new();
    if (k as i32) <= n && n <= 21 {
        out.push_str(&digits);
        for _ in 0..(n - k as i32) {
            out.push('0');
        }
    } else if 0 < n && n <= 21 {
        let n = n as usize;
        out.push_str(&digits[..n]);
        out.push('.');
        out.push_str(&digits[n..]);
    } else if -6 < n && n <= 0 {
        out.push_str("0.");
        for _ in 0..(-n) {
            out.push('0');
        }
        out.push_str(&digits);
    } else if k == 1 {
        out.push_str(&digits);
        push_exp(&mut out, n - 1);
    } else {
        out.push(digits.as_bytes()[0] as char);
        out.push('.');
        out.push_str(&digits[1..]);
        push_exp(&mut out, n - 1);
    }
    out
}

fn push_exp(out: &mut String, exp: i32) {
    out.push('e');
    if exp >= 0 {
        out.push('+');
    }
    out.push_str(&exp.to_string());
}

fn floor_log10(v: Dyad) -> i32 {
    let mut lo = -400i32;
    let mut hi = 400i32;
    let mut cache = Pow5::default();
    while lo < hi {
        let mid = lo + (hi - lo + 1) / 2;
        if pow10_le(mid, v, &mut cache) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

fn pow10_le(t: i32, v: Dyad, cache: &mut Pow5) -> bool {

    cmp_s(1, t, v, cache).map(|o| o != Ordering::Greater).unwrap_or(false)
}

fn pow10_u(k: u32) -> u64 {
    10u64.pow(k)
}

#[derive(Default)]
struct Pow5 {
    items: Vec<(u32, BigInt)>,
}

impl Pow5 {
    fn get(&mut self, k: u32) -> Result<BigInt, JcsFail> {
        if let Some((_, v)) = self.items.iter().find(|(n, _)| *n == k) {
            return Ok(v.clone());
        }
        let v = BigInt::pow5(k).map_err(|_| JcsFail::OutOfRange)?;
        self.items.push((k, v.clone()));
        Ok(v)
    }
}

fn round_dec_to_f64(d: &Decimal) -> f64 {
    let mag = d.coefficient().decimal_digits() as i64 + i64::from(d.exponent()) - 1;
    if mag > 309 {
        return f64::INFINITY;
    }
    if mag < -350 {
        return 0.0;
    }
    if d.exponent() >= 0 {
        return match d.coefficient().mul_pow10(d.exponent() as u32) {
            Ok(n) => round_int_to_f64(&n),
            Err(_) => f64::INFINITY,
        };
    }
    round_frac(d.coefficient(), (-d.exponent()) as u32)
}

fn round_frac(coef: &BigInt, mut p: u32) -> f64 {
    let mut coef = coef.clone();
    let tens = coef.trailing_zeros10().min(p);
    if tens > 0 {
        coef = coef.div_pow10(tens);
        p -= tens;
    }
    if p == 0 {
        return round_int_to_f64(&coef);
    }
    let z2 = coef.trailing_zeros2().min(p);
    if z2 > 0 {
        coef = coef.shr_exact(z2);
    }
    let p2 = p - z2;
    if coef.decimal_digits() > 4_000 || p > 4_000 {
        return round_frac_short(&coef, p, p2);
    }
    let Ok(pow5) = BigInt::pow5(p) else {
        return f64::INFINITY;
    };
    let den = if p2 == 0 {
        pow5
    } else {
        pow5.shl(p2)
    };
    let Some(f) = f64_from_ratio(&coef, &den) else {
        return f64::INFINITY;
    };
    f
}

fn round_frac_short(coef: &BigInt, p: u32, p2: u32) -> f64 {
    let digits = coef.decimal_digits();
    if digits <= 40 {
        let Ok(pow5) = BigInt::pow5(p) else {
            return f64::INFINITY;
        };
        let den = if p2 == 0 { pow5 } else { pow5.shl(p2) };
        return f64_from_ratio(coef, &den).unwrap_or(f64::INFINITY);
    }
    let drop = digits - 40;
    let Ok(scale) = BigInt::pow10(drop) else {
        return f64::INFINITY;
    };
    let Ok((high, low)) = coef.div_rem(&scale) else {
        return f64::INFINITY;
    };
    let sticky = !low.is_zero();

    let exp = -(p as i64) + drop as i64;
    let mut f = if exp >= 0 {
        match high.mul_pow10(exp as u32) {
            Ok(n) => round_int_to_f64(&n),
            Err(_) => return f64::INFINITY,
        }
    } else {
        round_frac(&high, (-exp) as u32)
    };
    if sticky && f.is_finite() {
        let up = next_up_pos(f);
        if up != f {
            let bumped = high.add_u64(1).ok();
            if let Some(bumped) = bumped {
                let f2 = if exp >= 0 {
                    bumped
                        .mul_pow10(exp as u32)
                        .map(|n| round_int_to_f64(&n))
                        .unwrap_or(f64::INFINITY)
                } else {
                    round_frac(&bumped, (-exp) as u32)
                };
                if f2 == f {

                } else if f2.is_finite() {

                    f = if ties_truncated(&high, exp) { f2 } else { f };
                }
            }
        }
    }
    f
}

fn ties_truncated(high: &BigInt, exp: i64) -> bool {

    let f = if exp >= 0 {
        let Ok(n) = high.mul_pow10(exp as u32) else {
            return false;
        };
        round_int_to_f64(&n)
    } else {
        round_frac(high, (-exp) as u32)
    };
    if !f.is_finite() || f == 0.0 {
        return false;
    }
    let (mant, _, _) = decode(f);
    mant % 2 == 0 && next_up_pos(f).to_bits() - f.to_bits() == 1
}

fn next_up_pos(f: f64) -> f64 {
    if !f.is_finite() {
        return f;
    }
    if f == 0.0 {
        return f64::from_bits(1);
    }
    f64::from_bits(f.to_bits() + 1)
}

fn f64_from_ratio(num: &BigInt, den: &BigInt) -> Option<f64> {
    let e = floor_log2_ratio(num, den)?;
    if e >= 1024 {
        return Some(f64::INFINITY);
    }
    if e < -1022 {
        return Some(subnormal_ratio(num, den));
    }
    let target = e - 52;
    let q = round_ratio_at(num, den, target)?;
    Some(pack_normal(&q, e))
}

fn floor_log2_ratio(num: &BigInt, den: &BigInt) -> Option<i32> {
    let mut lo = -1200i32;
    let mut hi = 1100i32;
    while lo < hi {
        let mid = lo + (hi - lo + 1) / 2;
        if ratio_ge_pow2(num, den, mid) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    Some(lo)
}

fn ratio_ge_pow2(num: &BigInt, den: &BigInt, e: i32) -> bool {

    if e >= 0 {
        match den.shl(e as u32).cmp(num) {
            Ordering::Greater => false,
            _ => true,
        }
    } else {
        match den.cmp(&num.shl((-e) as u32)) {
            Ordering::Greater => false,
            _ => true,
        }
    }
}

fn round_ratio_at(num: &BigInt, den: &BigInt, target_exp: i32) -> Option<BigInt> {

    let (n, d) = if target_exp >= 0 {
        (num.clone(), den.shl(target_exp as u32))
    } else {
        (num.shl((-target_exp) as u32), den.clone())
    };
    Some(round_div(&n, &d).ok()?)
}

fn round_div(num: &BigInt, den: &BigInt) -> Result<BigInt, ()> {
    let (q, r) = num.div_rem(den).map_err(|_| ())?;
    if r.is_zero() {
        return Ok(q);
    }
    match r.shl(1).cmp(den) {
        Ordering::Less => Ok(q),
        Ordering::Greater => q.add_u64(1).map_err(|_| ()),
        Ordering::Equal => {
            if q.rem_u64(2) == 0 {
                Ok(q)
            } else {
                q.add_u64(1).map_err(|_| ())
            }
        }
    }
}

fn pack_normal(q: &BigInt, e_floor: i32) -> f64 {
    if q.is_zero() {
        return 0.0;
    }
    let bits = q.bit_len();
    if bits >= 54 {
        let unbiased = e_floor + 1;
        if unbiased >= 1024 {
            return f64::INFINITY;
        }
        let exp_field = (unbiased as u64) + 1023;
        return f64::from_bits(exp_field << 52);
    }
    if bits < 53 {
        let unbiased = e_floor - (53 - bits as i32);
        if unbiased < -1022 {
            return subnormal_sig(q, unbiased);
        }
        if unbiased > 1023 {
            return f64::INFINITY;
        }
        let mant = q.to_u64().unwrap_or(0) << (53 - bits);
        let frac = mant & ((1u64 << 52) - 1);
        let exp_field = (i64::from(unbiased) + 1023) as u64;
        return f64::from_bits((exp_field << 52) | frac);
    }
    let unbiased = e_floor;
    if unbiased > 1023 {
        return f64::INFINITY;
    }
    if unbiased < -1022 {
        return subnormal_sig(q, unbiased);
    }
    let frac = q.to_u64().unwrap_or(0) & ((1u64 << 52) - 1);
    let exp_field = (i64::from(unbiased) + 1023) as u64;
    f64::from_bits((exp_field << 52) | frac)
}

fn subnormal_sig(q: &BigInt, unbiased: i32) -> f64 {

    let shift = unbiased + 1074;
    let mant = if shift >= 0 {
        let width = q.bit_len() as i32;
        let keep = shift + width;
        if keep <= 0 {
            return 0.0;
        }
        if keep >= 64 {
            return f64::from_bits(1 << 52);
        }
        q.to_u64().unwrap_or(0) << shift
    } else {
        q.shr_exact((-shift) as u32).to_u64().unwrap_or(0)
    };
    if mant >= 1 << 52 {
        f64::from_bits(1 << 52)
    } else {
        f64::from_bits(mant)
    }
}

fn subnormal_ratio(num: &BigInt, den: &BigInt) -> f64 {

    let target = -1074;
    let Some(q) = round_ratio_at(num, den, target) else {
        return 0.0;
    };
    let Some(m) = q.to_u64() else {
        return f64::from_bits(1 << 52);
    };
    if m >= 1 << 52 {
        f64::from_bits(1 << 52)
    } else {
        f64::from_bits(m)
    }
}

fn round_int_to_f64(n: &BigInt) -> f64 {
    if n.is_zero() {
        return 0.0;
    }
    let bits = n.bit_len();
    if bits >= 1025 {
        return f64::INFINITY;
    }
    if bits <= 53 {
        return n.to_u64().unwrap_or(0) as f64;
    }
    let shift = bits - 53;
    let mut q = n.shr_exact(shift);
    let dropped = n.masked_low_bits(shift);
    let half = BigInt::from_u64(1).shl(shift - 1);
    let round_up = match dropped.cmp(&half) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => q.rem_u64(2) == 1,
    };
    if round_up {
        q = match q.add_u64(1) {
            Ok(v) => v,
            Err(_) => return f64::INFINITY,
        };
    }
    let q_bits = q.bit_len();
    let (mant, unbiased) = if q_bits >= 54 {
        (0u64, shift + 53)
    } else {
        let mant = q.to_u64().unwrap_or(0) & ((1u64 << 52) - 1);
        (mant, shift + 52)
    };
    if unbiased >= 1024 {
        return f64::INFINITY;
    }
    let exp_field = (unbiased as u64) + 1023;
    f64::from_bits((exp_field << 52) | mant)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_bits(bits: u64, expect: &str) {
        let f = f64::from_bits(bits);
        let got = format_f64(f).unwrap();
        assert_eq!(got, expect, "{bits:016x}");
        if f != 0.0 {
            let back: f64 = got.parse().unwrap();
            assert_eq!(back.to_bits(), f.to_bits(), "{got}");
        }
    }

    #[test]
    fn rfc8785_appendix_b() {
        let samples: &[(u64, &str)] = &[
            (0x0000_0000_0000_0000, "0"),
            (0x8000_0000_0000_0000, "0"),
            (0x0000_0000_0000_0001, "5e-324"),
            (0x8000_0000_0000_0001, "-5e-324"),
            (0x7fef_ffff_ffff_ffff, "1.7976931348623157e+308"),
            (0xffef_ffff_ffff_ffff, "-1.7976931348623157e+308"),
            (0x4340_0000_0000_0000, "9007199254740992"),
            (0xc340_0000_0000_0000, "-9007199254740992"),
            (0x4430_0000_0000_0000, "295147905179352830000"),
            (0x44b5_2d02_c7e1_4af5, "9.999999999999997e+22"),
            (0x44b5_2d02_c7e1_4af6, "1e+23"),
            (0x44b5_2d02_c7e1_4af7, "1.0000000000000001e+23"),
            (0x444b_1ae4_d6e2_ef4e, "999999999999999700000"),
            (0x444b_1ae4_d6e2_ef4f, "999999999999999900000"),
            (0x444b_1ae4_d6e2_ef50, "1e+21"),
            (0x3eb0_c6f7_a0b5_ed8c, "9.999999999999997e-7"),
            (0x3eb0_c6f7_a0b5_ed8d, "0.000001"),
            (0x41b3_de43_5555_5553, "333333333.3333332"),
            (0x41b3_de43_5555_5554, "333333333.33333325"),
            (0x41b3_de43_5555_5555, "333333333.3333333"),
            (0x41b3_de43_5555_5556, "333333333.3333334"),
            (0x41b3_de43_5555_5557, "333333333.33333343"),
            (0xbecb_f647_612f_3696, "-0.0000033333333333333333"),
            (0x4314_3ff3_c1cb_0959, "1424953923781206.2"),
        ];
        for (bits, expect) in samples {
            check_bits(*bits, expect);
        }
    }

    #[test]
    fn rounds_exact_decimal_to_binary64() {
        let samples = [
            "333333333.33333329",
            "1e30",
            "4.50",
            "2e-3",
            "0.1",
            "0.3",
            "1424953923781206.25",
            "9007199254740993",
            "5e-324",
            "1e-323",
        ];
        for s in samples {
            let rust: f64 = s.parse().unwrap();
            let dec = crate::num::Decimal::from_plain(s).unwrap();
            let got = apply_sign(round_dec_to_f64(&dec), dec.is_negative() || s.starts_with('-'));
            assert_eq!(got.to_bits(), rust.to_bits(), "{s}");
        }
    }

    #[test]
    fn random_patterns_roundtrip() {
        let mut x = 0x1234_5678_9abc_defu64;
        let mut seen = 0;
        while seen < 200 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
            let f = f64::from_bits(x);
            if !f.is_finite() {
                continue;
            }
            seen += 1;
            let s = format_f64(f).unwrap();
            let back: f64 = s.parse().unwrap();
            assert_eq!(back.to_bits(), f.to_bits(), "{s} from {x:016x}");
        }
    }
}
