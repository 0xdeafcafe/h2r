//! The x87 steps the tick phases share, exact under the game thread's
//! control word (53-bit precision, round to nearest, all masked).

/// `fld dword; fistp dword`: an `f32` to `i32`, rounded to nearest even.
/// Out of range or NaN is the integer indefinite, `0x80000000`.
pub fn fistp_f32(v: f32) -> i32 {
    let r = v.round_ties_even();
    if (-2_147_483_648.0..2_147_483_648.0).contains(&r) {
        r as i32
    } else {
        i32::MIN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_half_to_even_and_saturates_to_indefinite() {
        assert_eq!(fistp_f32(2.5), 2);
        assert_eq!(fistp_f32(3.5), 4);
        assert_eq!(fistp_f32(-2.5), -2);
        assert_eq!(fistp_f32(89.9), 90);
        assert_eq!(fistp_f32(f32::NAN), i32::MIN);
        assert_eq!(fistp_f32(3.0e9), i32::MIN);
        assert_eq!(fistp_f32(-2_147_483_648.0), i32::MIN);
    }
}
