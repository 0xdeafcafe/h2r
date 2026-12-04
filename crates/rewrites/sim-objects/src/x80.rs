//! The 80-bit x87 register format at a typed guest call's edge: what a
//! callee that takes or returns `st(0)` (the CRT's `pow` `372d48`) is
//! handed and answers (docs/rewrites/sim-objects/object-update.md, "Typed guest
//! callouts"). `fld qword` and `fld dword` widen exactly; `fstp dword`
//! rounds to nearest even.

/// `v` widened to the 80-bit format (`fld qword`), exactly.
pub fn f80_from_f64(v: f64) -> [u8; 10] {
    let bits = v.to_bits();
    let sign = ((bits >> 63) as u16) << 15;
    let exp = ((bits >> 52) & 0x7ff) as u16;
    let frac = bits & 0xf_ffff_ffff_ffff;
    let (e, sig) = match exp {
        0 if frac == 0 => (0, 0),
        // A denormal: normalise it.
        0 => {
            let shift = frac.leading_zeros() - 11;
            (0x3c01 - shift as u16, frac << (11 + shift))
        }
        0x7ff => (0x7fff, 1 << 63 | frac << 11),
        e => (e + 0x3fff - 0x3ff, 1 << 63 | frac << 11),
    };
    let mut out = [0u8; 10];
    out[..8].copy_from_slice(&sig.to_le_bytes());
    out[8..].copy_from_slice(&(sign | e).to_le_bytes());
    out
}

/// `fstp dword`: `v` rounded to binary32, nearest even, overflow to
/// infinity, denormal results rounded at their own width.
pub fn f32_from_f80(v: [u8; 10]) -> f32 {
    let sig = u64::from_le_bytes(v[..8].try_into().expect("eight bytes"));
    let se = u16::from_le_bytes([v[8], v[9]]);
    let sign = u32::from(se >> 15) << 31;
    let exp = i32::from(se & 0x7fff);
    if exp == 0x7fff {
        // Infinity, or a NaN made quiet by its top fraction bit.
        let frac = (sig << 1) >> 41;
        return f32::from_bits(sign | 0x7f80_0000 | frac as u32 | if sig << 1 != 0 { 0x40_0000 } else { 0 });
    }
    if sig == 0 {
        return f32::from_bits(sign);
    }
    // Unnormalised (a pseudo-denormal or a zero exponent): value is
    // `sig * 2^(exp - 16383 - 63)`, with exponent 1 for exponent 0.
    let mut e = if exp == 0 { 1 } else { exp } - 0x3fff;
    let mut sig = sig;
    let lead = sig.leading_zeros();
    sig <<= lead;
    e -= lead as i32;
    // Now `sig` has bit 63 set and the value is `sig / 2^63 * 2^e`.
    let target = e + 127;
    let drop = if target >= 1 { 40 } else { 40 + (1 - target) };
    if drop > 64 {
        return f32::from_bits(sign);
    }
    let drop = drop as u32;
    let half = 1u64 << 63;
    let (mut m, rest) = if drop == 64 { (0u64, sig) } else { (sig >> drop, sig << (64 - drop)) };
    if rest > half || (rest == half && m & 1 == 1) {
        m += 1;
    }
    if target >= 1 {
        // `m` holds 24 bits (or 25 after a carry).
        let mut t = target;
        if m >> 24 != 0 {
            m >>= 1;
            t += 1;
        }
        if t >= 0xff {
            return f32::from_bits(sign | 0x7f80_0000);
        }
        f32::from_bits(sign | (t as u32) << 23 | (m as u32 & 0x7f_ffff))
    } else {
        // A denormal; a carry into bit 23 makes it the smallest normal.
        f32::from_bits(sign | m as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doubles_widen_exactly() {
        for v in [0.0, -0.0, 1.0, -2.5, 1e300, 5e-324, 1.0 / 3.0, f64::INFINITY] {
            let w = f80_from_f64(v);
            let sig = u64::from_le_bytes(w[..8].try_into().unwrap());
            let se = u16::from_le_bytes([w[8], w[9]]);
            if v == 0.0 {
                assert_eq!(sig, 0);
            } else if v.is_finite() {
                let e = i32::from(se & 0x7fff) - 0x3fff;
                // Two steps: `2^(e - 63)` alone underflows for the smallest denormal.
                let half = (e - 63) / 2;
                let back = (sig as f64) * 2f64.powi(half) * 2f64.powi(e - 63 - half);
                assert_eq!(back.copysign(if se >> 15 == 1 { -1.0 } else { 1.0 }), v);
            }
        }
        assert_eq!(f80_from_f64(1.0), guest_layout::entry::f80_from_f32(1.0));
        assert_eq!(f80_from_f64(-2.5), guest_layout::entry::f80_from_f32(-2.5));
    }

    #[test]
    fn rounding_to_binary32_matches_the_cast() {
        use guest_layout::entry::f80_from_f32;
        for v in [0.0f32, -0.0, 1.0, -2.5, 3.4e38, 1e-40, f32::from_bits(1), f32::MAX, 0.1] {
            assert_eq!(f32_from_f80(f80_from_f32(v)).to_bits(), v.to_bits(), "{v}");
        }
        // Doubles go through the 80-bit form and back: the cast's answer.
        for v in [0.1f64, 1.0 / 3.0, 2.0f64.powi(-130) * 1.3, 1e39, -7.7e-46, 16777217.0, 0.999_999_940_395_355_2] {
            assert_eq!(f32_from_f80(f80_from_f64(v)).to_bits(), (v as f32).to_bits(), "{v}");
        }
    }
}
