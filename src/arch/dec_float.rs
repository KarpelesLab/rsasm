//! DEC FP11 binary formats, PDP-11 MACRO-11 Language Reference §6.4.2.
//! The D format stores a 56-bit significand including the implicit bit.
//! Converting a decimal through an IEEE double loses the last three bits.

/// Form a one-, two- or four-word DEC value, most significant word first.
/// DEC rounds up when the first discarded bit is set. The FPT mode drops
/// all the discarded bits instead.
pub(crate) fn encode(text: &str, words: u32, truncate: bool) -> Option<u64> {
    let sign = text.starts_with('-');
    let text = text.strip_prefix(['-', '+']).unwrap_or(text);
    let (mantissa, exp) = match text.split_once(['E', 'e']) {
        Some((s, e)) => (s, e.parse::<i32>().ok()?),
        None => (text, 0),
    };
    let (whole, fract) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if (whole.is_empty() && fract.is_empty())
        || !whole
            .bytes()
            .chain(fract.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let mut digits = whole.bytes().chain(fract.bytes()).map(|b| b - b'0');
    let Some(zeros) = digits.position(|d| d != 0) else {
        return Some(0);
    };
    let point = whole.len() as i64 + i64::from(exp) - zeros as i64;
    // 2^-128 <= |value| < 2^127. Check the decimal order first to
    // bound the conversion independently of the written exponent.
    if !(-38..=39).contains(&point) {
        return None;
    }
    let mut digits = whole
        .bytes()
        .chain(fract.bytes())
        .skip(zeros)
        .map(|b| b - b'0');
    let mut integer = 0u128;
    for _ in 0..point {
        integer = integer
            .checked_mul(10)?
            .checked_add(u128::from(digits.next().unwrap_or(0)))?;
    }
    // Even at 2^-128 the last rounding threshold is a multiple of
    // 2^-184. Each such number has at most 184 decimal places, so
    // later digits cannot change the first discarded bit.
    let mut fraction: Vec<u8> = std::iter::repeat_n(0, (-point).max(0) as usize)
        .chain(digits)
        .take(184)
        .collect();
    let mut next_bit = || {
        let mut carry = 0;
        for d in fraction.iter_mut().rev() {
            let doubled = 2 * *d + carry;
            *d = doubled % 10;
            carry = doubled / 10;
        }
        u64::from(carry)
    };
    let precision = words * 16 - 8;
    let (exponent, mut bits, needed) = if integer != 0 {
        let len = u128::BITS - integer.leading_zeros();
        let top = integer >> len.saturating_sub(precision + 1);
        (128 + len, top as u64, (precision + 1).saturating_sub(len))
    } else {
        let mut exponent = 128;
        while next_bit() == 0 {
            exponent -= 1;
            if exponent == 0 {
                return None;
            }
        }
        (exponent, 1, precision)
    };
    for _ in 0..needed {
        bits = (bits << 1) | next_bit();
    }
    // Adding the hidden bit supplies the final exponent increment.
    // A carry out of the rounded significand increments it once more.
    let rounded = (bits + u64::from(!truncate)) >> 1;
    let magnitude = (u64::from(exponent - 1) << (precision - 1)) + rounded;
    let sign_bit = 1u64 << (words * 16 - 1);
    (magnitude < sign_bit).then_some(magnitude | if sign { sign_bit } else { 0 })
}
