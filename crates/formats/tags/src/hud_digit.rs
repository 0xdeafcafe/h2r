//! The digit widget (docs/engine/native-render/ui/native-hud-overlay.md,
//! "Digit widgets"): an `nhdt` bitmap widget whose special type (`+0x60`,
//! `u16`) names one decimal place of its first input (`hud_input1`). The
//! walk draws that digit as sprite `d` of the widget's sequence (sprite 0 is
//! "0", sprite 9 is "9"), so a number is drawn in a sprite sheet's own
//! digits rather than in a font.
//!
//! | Bits of `+0x60` | Meaning |
//! |---|---|
//! | `0x0100` | a digit widget ([`DIGIT`]) |
//! | `0x00ff` | its place: 0 the ones, 1 the tens, up to [`MAX_PLACE`] |
//! | `0x0200` | drawn when the value has nothing at this place or above ([`PAD`]: a leading zero) |
//!
//! Halo 2's own special types are below 8; none has bit `0x0100`.

/// The special type bit of a digit widget.
pub const DIGIT: u16 = 0x0100;
/// The special type bit that draws a leading zero.
pub const PAD: u16 = 0x0200;
/// The highest place a digit widget names (`10^9` is the largest power of
/// ten an `i32` value reaches).
pub const MAX_PLACE: u8 = 9;

/// The special type of the digit widget for `place` (0 the ones).
pub const fn special(place: u8, pad: bool) -> u16 {
    DIGIT | place as u16 | if pad { PAD } else { 0 }
}

/// The place and the leading-zero bit a special type names, `None` when it
/// is not a digit widget's.
pub fn parse(special: u16) -> Option<(u8, bool)> {
    if special & DIGIT == 0 || special & !(DIGIT | PAD | 0x00ff) != 0 {
        return None;
    }
    let place = (special & 0x00ff) as u8;
    (place <= MAX_PLACE).then_some((place, special & PAD != 0))
}

/// The digit at `place` of `value`, truncated towards zero and taken
/// without its sign. `None` when it is not drawn: the value is not finite,
/// or it has nothing at this place or above and `pad` is clear (so 0 draws
/// no digit without `pad`, and 7 draws only its ones).
pub fn digit(value: f32, place: u8, pad: bool) -> Option<u8> {
    if !value.is_finite() || place > MAX_PLACE {
        return None;
    }
    let whole = (value.trunc() as i64).unsigned_abs();
    let rest = whole / 10u64.pow(u32::from(place));
    if rest == 0 && !pad {
        return None;
    }
    Some((rest % 10) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_special_type_round_trips_and_halo_2s_own_are_not_digits() {
        assert_eq!(special(0, false), 0x0100);
        assert_eq!(special(2, true), 0x0302);
        assert_eq!(parse(special(2, true)), Some((2, true)));
        assert_eq!(parse(special(0, false)), Some((0, false)));
        for retail in 0..8 {
            assert_eq!(parse(retail), None, "special type {retail}");
        }
        assert_eq!(parse(DIGIT | 10), None, "past the ninth place");
        assert_eq!(parse(DIGIT | 0x0400), None, "an unknown bit");
    }

    #[test]
    fn each_place_draws_its_digit_and_leading_places_only_with_pad() {
        assert_eq!(digit(107.0, 0, false), Some(7));
        assert_eq!(digit(107.0, 1, false), Some(0), "a zero inside the number");
        assert_eq!(digit(107.0, 2, false), Some(1));
        assert_eq!(digit(107.0, 3, false), None, "past the number");
        assert_eq!(digit(7.0, 2, true), Some(0), "a leading zero");
        assert_eq!(digit(0.0, 0, false), None, "0 without pad draws nothing");
        assert_eq!(digit(0.0, 0, true), Some(0));
    }

    #[test]
    fn a_value_is_truncated_and_unsigned_and_a_nan_draws_nothing() {
        assert_eq!(digit(99.7, 0, false), Some(9));
        assert_eq!(digit(99.7, 1, false), Some(9));
        assert_eq!(digit(-42.9, 0, false), Some(2));
        assert_eq!(digit(-42.9, 1, false), Some(4));
        assert_eq!(digit(f32::NAN, 0, true), None);
        assert_eq!(digit(f32::INFINITY, 0, true), None);
        assert_eq!(digit(3e9, 9, false), Some(3));
    }
}
