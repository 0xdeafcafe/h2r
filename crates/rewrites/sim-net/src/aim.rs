//! The aim code (`0xab5e0` encode, `0xab700` decode), which some types'
//! fields carry: two 4-bit strengths, an entity id and an optional 5-bit
//! value.
//!
//! ```text
//!  1 bit     the code is present (a strength is above 0 and the id is set)
//!  4 bits    max(x, 0) * 15       4 bits    max(y, 0) * 15
//!  14 bits   the id ([`crate::tags::write_entity_id`])
//!  1 bit     the value is set     5 bits    the value, if set
//! ```
//!
//! Absent, the code is a single 0 bit and the decode leaves strengths 0 and
//! id and value -1.

use crate::range::low_bits;
use crate::quantize::fistp;
use crate::stream::Stream;
use crate::tags::{read_entity_id, write_entity_id};

/// An id or value that is not set.
pub const NONE: u32 = u32::MAX;

/// `0x45dbf8`: 15.
const SCALE: f32 = 15.0;
/// `0x45dd34`: 1/15.
const INV_15: f32 = f32::from_bits(0x3d88_8889);

/// The aim record, by retail offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aim {
    /// +0.
    pub x: f32,
    /// +4.
    pub y: f32,
    /// +8; [`NONE`] if not set.
    pub id: u32,
    /// +0xc; [`NONE`] if not set.
    pub value: u32,
}

impl Default for Aim {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, id: NONE, value: NONE }
    }
}

/// `0xab5e0`. A value of 32 or more is logged and its low five bits are
/// written, as retail does.
pub fn write(w: &mut Stream, a: &Aim) {
    // Not above zero includes NaN.
    let strength = |v: f32| if v > 0.0 { v } else { 0.0 };
    if !(a.x > 0.0 || a.y > 0.0) || a.id == NONE {
        w.write_bit(false);
        return;
    }
    w.write_bit(true);
    w.write_bits(fistp(strength(a.x) * SCALE) as u32, 4);
    w.write_bits(fistp(strength(a.y) * SCALE) as u32, 4);
    write_entity_id(w, a.id);
    w.write_bit(a.value != NONE);
    if a.value != NONE {
        w.write_bits(low_bits("aim.value", i64::from(a.value), 32), 5);
    }
}

/// A strength of 4 bits: 0 is 0, 15 and up is 1, between `v / 15`.
fn strength(v: u32) -> f32 {
    if v == 0 {
        0.0
    } else if v >= 15 {
        1.0
    } else {
        (((15 - v) as f32 * 0.0) + v as f32) * INV_15
    }
}

/// `0xab700`, after the code's presence bit has been read: reads the
/// body into `out` and returns whether the id was set. (Retail's decode
/// starts with the presence bit; see [`read`].)
fn read_body(out: &mut Aim, r: &mut Stream) -> bool {
    out.x = strength(r.read_bits(4));
    out.y = strength(r.read_bits(4));
    out.id = read_entity_id(r);
    let ok = out.id != NONE;
    if r.read_bit() {
        out.value = r.read_bits(5);
    }
    ok
}

/// `0xab700`: the whole decode. `out` is reset first; the verdict is true
/// when the code is absent or its id is set.
pub fn read(r: &mut Stream) -> (Aim, bool) {
    let mut out = Aim::default();
    if !r.read_bit() {
        return (out, true);
    }
    let ok = read_body(&mut out, r);
    (out, ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_absent_code_is_one_zero_bit() {
        for a in [Aim::default(), Aim { x: 0.5, ..Aim::default() }, Aim { id: 5, ..Aim::default() }] {
            let mut w = Stream::writer(8);
            write(&mut w, &a);
            assert_eq!(w.pos, 1);
            let bytes = w.bytes().to_vec();
            let (got, ok) = read(&mut Stream::reader(&bytes));
            assert!(ok);
            assert_eq!(got, Aim::default());
        }
    }

    #[test]
    fn a_code_is_twenty_three_bits_and_roundtrips() {
        let a = Aim { x: 0.4, y: 1.0, id: 0x3000_0123, value: NONE };
        let mut w = Stream::writer(8);
        write(&mut w, &a);
        assert_eq!(w.pos, 1 + 4 + 4 + 14 + 1);
        let bytes = w.bytes().to_vec();
        let (got, ok) = read(&mut Stream::reader(&bytes));
        assert!(ok);
        assert_eq!((got.id, got.value, got.y), (0x3000_0123, NONE, 1.0));
        assert!((got.x - 0.4).abs() < 0.04);

        let b = Aim { value: 21, ..a };
        let mut w = Stream::writer(8);
        write(&mut w, &b);
        assert_eq!(w.pos, 1 + 4 + 4 + 14 + 1 + 5);
        let bytes = w.bytes().to_vec();
        assert_eq!(read(&mut Stream::reader(&bytes)).0.value, 21);
    }

    #[test]
    fn a_value_past_five_bits_keeps_its_low_bits() {
        let a = Aim { x: 1.0, id: 1, value: 32, ..Aim::default() };
        let mut w = Stream::writer(8);
        write(&mut w, &a);
        let bytes = w.bytes().to_vec();
        assert_eq!(read(&mut Stream::reader(&bytes)).0.value, 0);
    }
}
