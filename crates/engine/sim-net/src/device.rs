//! The device (type 16, vtable `0x452848`) and the breakable surface group
//! (type 8, vtable `0x4517a8`).
//!
//! ```text
//!  device   encode 0xa41b0   decode 0xa4320   object fields (reserve extra + 2), then
//!    f10  0x400  a float times 16383 in 14 bits                      +0x90
//!    f11  0x800  a float times 16383 in 14 bits                      +0x94
//!  breakable surface group   encode 0x9cef0   decode 0x9cfa0   one field
//!    f0   0x1    32 raw bits                                         +0
//! ```
//!
//! The device's slot 33 (`0x9bed0`) is false: the position snaps only if the
//! caller says. Its decode is good when the object part was and the stream
//! did not overrun; the group's decode is always good.

use crate::frame::Frame;
use crate::object::{self, Object, Refusal};
use crate::player::Encoded;
use crate::quantize::fistp;
use crate::space::Space;
use crate::stream::Stream;
use crate::unit::small_float;

/// Fields the device adds to the object's.
pub const DEVICE_FIELDS: u32 = 2;
/// `0x45e338`: 16383.
const SCALE: f32 = f32::from_bits(0x467f_fc00);
/// `0x45e334`: 1/16383.
const INV_SCALE: f32 = f32::from_bits(0x3880_0200);
/// The top of a 14-bit value, 3FFFh.
const TOP: u32 = 0x3fff;

/// The device's record: the object's, and two fractions.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Device {
    pub object: Object,
    /// +0x90, 0 to 1.
    pub f90: f32,
    /// +0x94, 0 to 1.
    pub f94: f32,
}

/// `0xa41b0`: the object's fields of the low ten bits (reserve `extra + 2`,
/// snap only if `snap`), then f10 and f11. `None` if the packet cannot hold
/// the presence bits of either part.
pub fn encode_device(
    d: &Device,
    requested: u32,
    extra: i32,
    snap: bool,
    space: &Space<'_>,
    w: &mut Stream,
) -> Result<Option<Encoded>, Refusal> {
    let reserve = extra + DEVICE_FIELDS as i32;
    let Some(base) = object::encode(&d.object, requested & 0x3ff, reserve, snap, space, w)? else {
        return Ok(None);
    };
    if w.remaining() < reserve {
        return Ok(None);
    }
    let mut f = Frame::new(w, u64::from(requested & 0xc00), reserve);
    if f.begin(10) {
        f.w.write_bits(fistp(d.f90 * SCALE) as u32, 14);
    }
    f.end();
    if f.begin(11) {
        f.w.write_bits(fistp(d.f94 * SCALE) as u32, 14);
    }
    f.end();
    Ok(Some(Encoded { written: base.written | f.written as u32, dropped: base.dropped | f.dropped as u32 }))
}

/// `0xa4320`: reads one update into `out`.
pub fn decode_device(out: &mut Device, space: &Space<'_>, r: &mut Stream) -> object::Decoded {
    let base = object::decode(&mut out.object, space, r);
    let mut mask = base.mask;
    if r.read_bit() {
        out.f90 = small_float(r.read_bits(14), TOP, INV_SCALE);
        mask |= 0x400;
    }
    if r.read_bit() {
        out.f94 = small_float(r.read_bits(14), TOP, INV_SCALE);
        mask |= 0x800;
    }
    object::Decoded { mask, good: base.good && !r.overrun() }
}

/// The breakable surface group's record: 32 raw bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Breakable {
    pub bits: u32,
}

/// `0x9cef0`: field 0 of `requested`, 32 raw bits. `None` if the packet
/// cannot hold its presence bit plus `extra`.
pub fn encode_breakable(b: &Breakable, requested: u32, extra: i32, w: &mut Stream) -> Option<Encoded> {
    let reserve = extra + 1;
    if w.remaining() < reserve {
        return None;
    }
    let mut f = Frame::new(w, u64::from(requested), reserve);
    if f.begin(0) {
        f.w.write_raw(&b.bits.to_le_bytes(), 32);
    }
    f.end();
    Some(Encoded { written: f.written as u32, dropped: f.dropped as u32 })
}

/// `0x9cfa0`: reads one update into `out`; the mask it returns is 1 or 0.
/// It does not judge the stream.
pub fn decode_breakable(out: &mut Breakable, r: &mut Stream) -> u32 {
    if !r.read_bit() {
        return 0;
    }
    let mut raw = out.bits.to_le_bytes();
    r.read_raw(32, &mut raw);
    out.bits = u32::from_le_bytes(raw);
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_breakable_update_round_trips() {
        let b = Breakable { bits: 0xdead_beef };
        let mut w = Stream::writer(8);
        let done = encode_breakable(&b, 1, 0, &mut w).unwrap();
        assert_eq!((done.written, done.dropped), (1, 0));
        assert_eq!(w.pos, 33);
        let mut r = Stream::reader(w.bytes());
        let mut out = Breakable::default();
        assert_eq!(decode_breakable(&mut out, &mut r), 1);
        assert_eq!(out, b);
    }

    #[test]
    fn a_breakable_update_without_room_is_refused() {
        let mut w = Stream::writer(1);
        assert_eq!(encode_breakable(&Breakable::default(), 1, 8, &mut w), None);
        assert_eq!(w.pos, 0);
    }

    #[test]
    fn the_device_fraction_has_retails_ends() {
        assert_eq!(small_float(0, TOP, INV_SCALE), 0.0);
        assert_eq!(small_float(TOP, TOP, INV_SCALE), 1.0);
        assert_eq!(small_float(1, TOP, INV_SCALE), INV_SCALE);
    }
}
