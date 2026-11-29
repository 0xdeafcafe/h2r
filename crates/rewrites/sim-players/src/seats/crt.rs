//! The CRT's `_CIfmod` (`0x00373b6a`, through the dispatcher `0x003733cc`)
//! on two binary32 operands the caller loaded onto the x87 stack, for the
//! callers that store the result back as a binary32.
//!
//! The dispatcher classifies the operands with `fxam` (`0x00327dcb`): the
//! class of each is its status bits `C3 | C0 << 1 | C1 << 2 | C2 << 3`
//! through the 16-byte table at `0x00462754`, which maps a normal number to
//! 0, a zero (or denormal) to 1, a NaN (or unsupported, or empty) to 2 and an
//! infinity to 3. A binary32 widens to a normal extended value even when it
//! is a binary32 denormal, so a denormal here is normal. The jump table at
//! `0x004800bc`, indexed `class(divisor) + 4 * class(dividend)`, reads:
//!
//! | dividend \ divisor | normal | zero | NaN | infinity |
//! |---|---|---|---|---|
//! | normal   | `fprem` loop `0x373b74` | `0x327f0a` | `0x327ea3` | `0x327f0a` |
//! | zero     | `0x327e68` | `0x327f0a` | `0x327ea3` | `0x327f0a` |
//! | NaN      | `0x327ea1` | `0x327ea1` | `0x327ecb` | `0x327ea1` |
//! | infinity | `0x327f0a` | `0x327f0a` | `0x327ea3` | `0x327f0a` |
//!
//! - `0x373b74`: `fprem` repeated until C2 clears, the exact remainder with
//!   the dividend's sign.
//! - `0x327e68`: both operands popped, `fldz`: a zero dividend over a normal
//!   divisor is `+0` whatever its sign.
//! - `0x327f0a`: both popped, the real indefinite loaded from `0x462738`
//!   (`0xffc00000` as a binary32), the error class set to a domain error.
//! - `0x327ea1`, `0x327ea3`, `0x327ecb`: the operands added (`faddp`), a NaN
//!   operand's quiet sum. The x87 picks the QNaN of a QNaN and an SNaN, and
//!   of two NaNs of one kind the larger significand.
//!
//! The error class reaches `_87except` (`0x3293f0`), which with the masked
//! invalid operation leaves the value as it is (`function_eval::fmod_one`
//! relies on the same reading).

/// The lifted entry [`fmod`] is the Rust form of.
pub const ENTRY: u32 = 0x0037_3b6a;

/// The real indefinite as a binary32.
pub const INDEFINITE: u32 = 0xffc0_0000;

const QUIET: u32 = 0x0040_0000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Class {
    Normal,
    Zero,
    Nan,
    Infinity,
}

fn class(bits: u32) -> Class {
    let exponent = (bits >> 23) & 0xff;
    let fraction = bits & 0x007f_ffff;
    match (exponent, fraction) {
        (0xff, 0) => Class::Infinity,
        (0xff, _) => Class::Nan,
        (0, 0) => Class::Zero,
        // A binary32 denormal is a normal extended value once loaded.
        _ => Class::Normal,
    }
}

fn is_quiet(nan: u32) -> bool {
    nan & QUIET != 0
}

/// `faddp` of a NaN and anything: the NaN, quieted. Two NaNs: a QNaN over an
/// SNaN, otherwise the larger significand (the dividend's on a tie).
fn nan_sum(x: u32, y: u32) -> u32 {
    let (nx, ny) = (class(x) == Class::Nan, class(y) == Class::Nan);
    let pick = match (nx, ny) {
        (true, false) => x,
        (false, true) => y,
        _ => match (is_quiet(x), is_quiet(y)) {
            (true, false) => x,
            (false, true) => y,
            _ => {
                if (y & 0x007f_ffff) > (x & 0x007f_ffff) {
                    y
                } else {
                    x
                }
            }
        },
    };
    pick | QUIET
}

/// `_CIfmod(dividend, divisor)` on binary32 bit patterns: the binary32 the
/// result narrows to.
pub fn fmod(dividend: u32, divisor: u32) -> u32 {
    use Class::{Infinity, Nan, Normal, Zero};
    match (class(dividend), class(divisor)) {
        (Nan, _) | (_, Nan) => nan_sum(dividend, divisor),
        (Normal, Normal) => (f32::from_bits(dividend) % f32::from_bits(divisor)).to_bits(),
        (Zero, Normal) => 0,
        (Normal | Zero | Infinity, _) => INDEFINITE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(x: f32, y: f32) -> u32 {
        fmod(x.to_bits(), y.to_bits())
    }

    #[test]
    fn a_remainder_keeps_the_dividends_sign() {
        assert_eq!(f(5.5, 2.0), 1.5f32.to_bits());
        assert_eq!(f(-5.5, 2.0), (-1.5f32).to_bits());
        assert_eq!(f(5.5, -2.0), 1.5f32.to_bits());
        assert_eq!(f(-4.0, 2.0), (-0.0f32).to_bits());
        assert_eq!(f(1.0, 4.0), 1.0f32.to_bits());
        assert_eq!(f(f32::MAX, 0.375), (f32::MAX % 0.375).to_bits());
    }

    #[test]
    fn a_denormal_is_a_normal_extended_value() {
        let tiny = f32::from_bits(1);
        assert_eq!(f(tiny, 1.0), tiny.to_bits());
        assert_eq!(f(1.0, tiny), 0);
    }

    #[test]
    fn a_zero_dividend_is_positive_zero_and_a_zero_divisor_is_the_indefinite() {
        assert_eq!(f(0.0, 3.0), 0);
        assert_eq!(f(-0.0, 3.0), 0);
        assert_eq!(f(3.0, 0.0), INDEFINITE);
        assert_eq!(f(0.0, 0.0), INDEFINITE);
        assert_eq!(f(3.0, -0.0), INDEFINITE);
    }

    #[test]
    fn infinities_are_the_indefinite() {
        assert_eq!(f(f32::INFINITY, 3.0), INDEFINITE);
        assert_eq!(f(f32::NEG_INFINITY, 3.0), INDEFINITE);
        assert_eq!(f(3.0, f32::INFINITY), INDEFINITE);
        assert_eq!(f(f32::INFINITY, f32::INFINITY), INDEFINITE);
        assert_eq!(f(0.0, f32::INFINITY), INDEFINITE);
    }

    #[test]
    fn a_nan_comes_out_quiet() {
        assert_eq!(fmod(0x7f80_0001, 0x3f80_0000), 0x7fc0_0001);
        assert_eq!(fmod(0x3f80_0000, 0xff80_0002), 0xffc0_0002);
        assert_eq!(fmod(0x7fc0_0005, 0x3f80_0000), 0x7fc0_0005);
        assert_eq!(fmod(0x7f80_0001, 0), 0x7fc0_0001);
        assert_eq!(fmod(f32::INFINITY.to_bits(), 0x7f80_0003), 0x7fc0_0003);
    }

    #[test]
    fn two_nans_take_the_quiet_one_then_the_larger_significand() {
        // An SNaN with the larger significand loses to a QNaN.
        assert_eq!(fmod(0x7fc0_0001, 0x7f80_7fff), 0x7fc0_0001);
        assert_eq!(fmod(0x7f80_7fff, 0x7fc0_0001), 0x7fc0_0001);
        assert_eq!(fmod(0x7fc0_0001, 0x7fc0_0009), 0x7fc0_0009);
        assert_eq!(fmod(0x7fc0_0009, 0x7fc0_0001), 0x7fc0_0009);
        assert_eq!(fmod(0x7f80_0002, 0x7f80_0007), 0x7fc0_0007);
    }
}
