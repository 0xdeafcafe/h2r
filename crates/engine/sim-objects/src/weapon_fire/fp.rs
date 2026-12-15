//! The x87 runtime calls the weapon's fractional counters make, modelled
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon update callees"): `floor`
//! (`0x321099`, a binary64 on the stack, its answer in `st(0)`) and `_ftol2`
//! (`0x322b0c`, `st(0)` truncated through 64 bits, the low word in `eax`).
//! The game thread's control word keeps the x87 at a 53-bit significand, so
//! its `fld`, `fmul`, `fsub` and `fstp qword` on `f32` operands are `f64`
//! operations in retail's order.

/// `floor` of a finite binary64. Its NaN and infinity path (`0x324995`, the
/// CRT's error handling) is not modelled: a gap that keeps the value.
pub fn floor(x: f64) -> f64 {
    if !x.is_finite() {
        return logging::gap!(x, "floor 0x321099 of {x}: the CRT's NaN and infinity path 0x324995 is not modelled; the value stands");
    }
    x.floor()
}

/// `_ftol2`: toward zero through 64 bits, the low word; a value with no
/// 64-bit integer leaves the integer indefinite, whose low word is zero.
pub fn ftol(x: f64) -> u32 {
    if x.is_finite() && x.abs() < 9.223_372_036_854_775e18 { x as i64 as u32 } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floor_and_ftol_follow_the_runtime() {
        assert_eq!(floor(-0.5), -1.0);
        assert_eq!(floor(2.75), 2.0);
        assert_eq!(ftol(-1.0), 0xffff_ffff);
        assert_eq!(ftol(3.9), 3);
        assert_eq!(ftol(-3.9), 0xffff_fffd);
        assert_eq!(ftol(1.0e30), 0);
        assert_eq!(ftol(f64::NAN), 0);
    }

    #[test]
    fn floor_of_nan_or_infinity_is_a_gap_that_keeps_the_value() {
        if let Some(v) = logging::gap::probe(|| floor(f64::NAN)) {
            assert!(v.is_nan());
        }
        if let Some(v) = logging::gap::probe(|| floor(f64::INFINITY)) {
            assert_eq!(v, f64::INFINITY);
        }
    }
}
