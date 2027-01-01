//! Decimal floating-point data constructors. Parse directly at the target
//! precision. In particular an x87 real has 64 significand bits, eleven
//! more than a Rust f64, and binary16 can double-round through f32.

use std::cmp::Ordering;

#[derive(Clone, Copy)]
pub(crate) enum Format {
    Mini,
    Quad,
    Half,
    BFloat16,
    Single,
    Double,
    Extended,
}

impl Format {
    pub(crate) fn width(self) -> usize {
        match self {
            Self::Mini => 1,
            Self::Half | Self::BFloat16 => 2,
            Self::Quad => 16,
            Self::Single => 4,
            Self::Double => 8,
            Self::Extended => 10,
        }
    }

    pub(crate) fn parse(self, value: &str) -> Option<u128> {
        let negative = value.starts_with('-');
        let value = value.strip_prefix(['+', '-']).unwrap_or(value);
        let sign = u128::from(negative) << (self.width() * 8 - 1);
        if value.starts_with(['+', '-']) {
            return None;
        }
        let magnitude = match self {
            Self::Single => u128::from(value.parse::<f32>().ok()?.to_bits()),
            Self::Double => u128::from(value.parse::<f64>().ok()?.to_bits()),
            Self::Mini => convert(value, 4, 4, false)?,
            Self::Quad => convert(value, 15, 113, false)?,
            Self::Half => convert(value, 5, 11, false)?,
            Self::BFloat16 => convert(value, 8, 8, false)?,
            Self::Extended => convert(value, 15, 64, true)?,
        };
        Some(magnitude | sign)
    }
}

/// An unsigned integer used only for exact conversion of the less common
/// formats. Limbs are little endian, with no high zero limbs.
struct Integer(Vec<u32>);

impl Integer {
    fn bits(&self) -> i32 {
        32 * self.0.len() as i32 - self.0.last().unwrap().leading_zeros() as i32
    }

    fn mul_add(&mut self, factor: u32, add: u32) {
        let mut carry = u64::from(add);
        for limb in &mut self.0 {
            let x = u64::from(*limb) * u64::from(factor) + carry;
            *limb = x as u32;
            carry = x >> 32;
        }
        if carry != 0 {
            self.0.push(carry as u32);
        }
    }

    fn shift(&mut self, bits: i32) {
        let words = (bits / 32) as usize;
        if words != 0 {
            let n = self.0.len();
            self.0.resize(n + words, 0);
            self.0.copy_within(..n, words);
            self.0[..words].fill(0);
        }
        self.mul_add(1 << (bits % 32), 0);
    }

    fn cmp(&self, other: &Self) -> Ordering {
        self.0
            .len()
            .cmp(&other.0.len())
            .then_with(|| self.0.iter().rev().cmp(other.0.iter().rev()))
    }

    fn subtract(&mut self, other: &Self) {
        let mut borrow = 0i64;
        for (i, limb) in self.0.iter_mut().enumerate() {
            let diff = i64::from(*limb) - i64::from(other.0.get(i).copied().unwrap_or(0)) - borrow;
            *limb = diff as u32;
            borrow = i64::from(diff < 0);
        }
        debug_assert_eq!(borrow, 0);
        while self.0.last() == Some(&0) {
            self.0.pop();
        }
    }
}

/// Return significant digits, their scale in powers of ten, and whether
/// any nonzero digits were discarded. Every rounding boundary for these
/// formats is a multiple of 2^-16495 with at most 114 significant binary
/// digits. Its exact decimal expansion needs fewer than 12000 significant
/// digits, so anything further can only break an exact tie.
fn decimal(s: &str) -> Option<(Vec<u8>, i64, bool)> {
    let (mantissa, mut exponent) = match s.split_once(['e', 'E']) {
        Some((value, power)) => {
            let digits = power.strip_prefix(['+', '-']).unwrap_or(power);
            if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let n = digits
                .bytes()
                .fold(0i64, |n, c| n.min(1 << 34) * 10 + i64::from(c - b'0'));
            (value, if power.starts_with('-') { -n } else { n })
        }
        None => (s, 0),
    };
    let mut digits = Vec::new();
    let mut point = false;
    let mut seen = false;
    let mut sticky = false;
    for c in mantissa.bytes() {
        if c == b'.' && !point {
            point = true;
            continue;
        }
        if !c.is_ascii_digit() {
            return None;
        }
        seen = true;
        exponent -= i64::from(point);
        if digits.is_empty() && c == b'0' {
            continue;
        }
        if digits.len() == 12000 {
            sticky |= c != b'0';
            exponent += 1;
        } else {
            digits.push(c - b'0');
        }
    }
    seen.then_some((digits, exponent, sticky))
}

/// Round a decimal to nearest with ties to even. The explicit integer bit
/// is present only in x87 extended precision.
fn convert(value: &str, ebits: u32, precision: i32, explicit: bool) -> Option<u128> {
    let bias = (1i32 << (ebits - 1)) - 1;
    let leading = 1u128 << (precision - 1);
    let stored = precision - i32::from(!explicit);
    let infinity = (((1u128 << ebits) - 1) << stored) | if explicit { leading } else { 0 };
    if value.eq_ignore_ascii_case("inf") || value.eq_ignore_ascii_case("infinity") {
        return Some(infinity);
    }
    if value.eq_ignore_ascii_case("nan") {
        return Some(infinity | (leading >> 1));
    }
    let (digits, power, sticky) = decimal(value)?;
    let order = power + digits.len() as i64;
    if digits.is_empty() || order < -5000 {
        return Some(0);
    }
    if order > 5000 {
        return Some(infinity);
    }
    // value = (num / den) * 2^power. Build powers of five in chunks of
    // 13 digits, since 5^13 still fits in a limb.
    let mut num = Integer(Vec::new());
    for part in digits.chunks(9) {
        let group = part.iter().fold(0u32, |n, &d| n * 10 + u32::from(d));
        num.mul_add(10u32.pow(part.len() as u32), group);
    }
    let mut den = Integer(vec![1]);
    let scale = if power >= 0 { &mut num } else { &mut den };
    let mut remaining = power.unsigned_abs() as u32;
    while remaining > 0 {
        let n = remaining.min(13);
        scale.mul_add(5u32.pow(n), 0);
        remaining -= n;
    }
    // Bring num/den into [1, 2). Subnormal values have fewer significant
    // bits, so round once at the exponent of the smallest normal.
    let shift = num.bits() - den.bits();
    if shift < 0 {
        num.shift(-shift);
    } else {
        den.shift(shift);
    }
    let mut exponent = shift + power as i32;
    if num.cmp(&den).is_lt() {
        num.mul_add(2, 0);
        exponent -= 1;
    }
    let bits = precision - (1 - bias - exponent).max(0);
    if bits < 0 {
        return Some(0);
    }
    let mut significand = 0u128;
    for _ in 0..bits {
        significand <<= 1;
        if !num.cmp(&den).is_lt() {
            num.subtract(&den);
            significand |= 1;
        }
        num.mul_add(2, 0);
    }
    let cmp = num.cmp(&den);
    if cmp.is_gt() || (cmp.is_eq() && (sticky || significand & 1 != 0)) {
        significand += 1;
    }
    if significand < leading {
        return Some(significand);
    }
    if significand == leading << 1 {
        significand >>= 1;
        exponent += 1;
    }
    if exponent > bias {
        return Some(infinity);
    }
    let biased = (exponent + bias).max(1) as u128;
    let fraction = if explicit {
        significand
    } else {
        significand - leading
    };
    Some((biased << stored) | fraction)
}

#[cfg(test)]
mod tests {
    use super::Format;

    #[test]
    fn long_exponents_and_extra_digits_are_bounded() {
        assert_eq!(Format::Extended.parse("1e-9999999999999999"), Some(0));
        assert_eq!(Format::Half.parse("-1e9999999999999999"), Some(0xfc00));
        let tie = format!("1.00048828125{}", "0".repeat(13000));
        assert_eq!(Format::Half.parse(&tie), Some(0x3c00));
        assert_eq!(Format::Half.parse(&format!("{tie}1")), Some(0x3c01));
    }
}
