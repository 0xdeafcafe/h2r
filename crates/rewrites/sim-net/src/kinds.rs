//! The object-derived types that add little or nothing to the shared object
//! fields ([`crate::object`], mask bits 0 to 9):
//!
//! ```text
//!  type (vtable)                   encode     decode    adds
//!  generic 0x452030, vehicle       0xa3cd0    0xa0960   nothing
//!    0x4520f0, turret 0x452788
//!  item 0x451f68                   0xa04f0    0xa0520   f10 (0x400): a bit, +0x90
//!                                  (core 0xa0540, 0xa0640)
//!  projectile 0x452210             0xa1250    0xa1350   the item's f10, inline
//!  weapon 0x452568                 0xa2470    0xa26d0   the item's, then f11 to f13
//! ```
//!
//! The generic family passes the caller's reserve to the object codec as it
//! is and masks the request to ten bits; its slot 33 (`0x9bed0`) is false, so
//! the position snaps only if the caller says so. The item, projectile and
//! weapon slot 33 (`0x24dc40`) is true: the position always snaps. The item
//! adds one field to the object's reserve, and the weapon three more.
//!
//! Weapon fields (mask bits 11 to 13, on a frame of their own):
//!
//! ```text
//!  f11  0x800   4 bits of the byte                                             +0x94
//!  f12  0x1000  5 bits of the word + 1                                         +0x96
//!  f13  0x2000  8 bits of a word, 11 bits of a word, a float times 126 in 7 bits  +0x98, +0x9a, +0x9c
//! ```
//!
//! The weapon's decode judges the word of f12: -1, or 0 to 8.

use crate::frame::Frame;
use crate::object::{self, Object, Refusal};
use crate::player::Encoded;
use std::sync::atomic::{AtomicU32, Ordering};
use crate::quantize::fistp;
use crate::space::Space;
use crate::stream::Stream;
use crate::unit::small_float;

/// Fields the item adds to the object's.
pub const ITEM_FIELDS: u32 = 1;
/// Fields the weapon adds to the item's.
pub const WEAPON_FIELDS: u32 = 3;
/// `0x45e268`: 126.
const SCALE: f32 = 126.0;
/// `0x45e264`: 1/126.
const INV_126: f32 = f32::from_bits(0x3c02_0821);

/// `0xa3cd0`: the object's fields of `requested`'s low ten bits (generic,
/// vehicle and turret). `snap` is the caller's flag.
pub fn encode_generic(
    o: &Object,
    requested: u32,
    extra: i32,
    snap: bool,
    space: &Space<'_>,
    w: &mut Stream,
) -> Result<Option<Encoded>, Refusal> {
    object::encode(o, requested & 0x3ff, extra, snap, space, w)
}

/// `0xa0960`: the object's fields; good if they were and the stream did not
/// overrun.
pub fn decode_generic(out: &mut Object, space: &Space<'_>, r: &mut Stream) -> object::Decoded {
    object::decode(out, space, r)
}

/// The item's record: the object's, and a flag byte at `+0x90`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Item {
    pub object: Object,
    /// +0x90; written as a bit, read as 0 or 1.
    pub b90: u8,
}

/// `0xa0540` (wrapper `0xa04f0`; the projectile's `0xa1250` is the same code
/// inline): the object's fields with the position always snapped, then f10.
/// `None` if the packet cannot hold the presence bits of either part.
pub fn encode_item(
    it: &Item,
    requested: u32,
    extra: i32,
    space: &Space<'_>,
    w: &mut Stream,
) -> Result<Option<Encoded>, Refusal> {
    let reserve = extra + ITEM_FIELDS as i32;
    let Some(base) = object::encode(&it.object, requested & 0x3ff, reserve, true, space, w)? else {
        return Ok(None);
    };
    if w.remaining() < reserve {
        return Ok(None);
    }
    let mut f = Frame::new(w, u64::from(requested & 0x400), reserve);
    if f.begin(10) {
        f.w.write_bit(it.b90 != 0);
    }
    f.end();
    Ok(Some(Encoded { written: base.written | f.written as u32, dropped: base.dropped | f.dropped as u32 }))
}

/// `0xa0640` (wrapper `0xa0520`; the projectile's `0xa1350`): reads one
/// update into `out`.
pub fn decode_item(out: &mut Item, space: &Space<'_>, r: &mut Stream) -> object::Decoded {
    let base = object::decode(&mut out.object, space, r);
    let mut mask = base.mask;
    if r.read_bit() {
        out.b90 = u8::from(r.read_bit());
        mask |= 0x400;
    }
    object::Decoded { mask, good: base.good && !r.overrun() }
}

/// The weapon's record: the item's, and four values.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Weapon {
    pub item: Item,
    /// +0x94, 0 to 15.
    pub b94: u8,
    /// +0x96, -1 to 30.
    pub w96: i16,
    /// +0x98, 0 to 255.
    pub w98: i16,
    /// +0x9a, 0 to 2047.
    pub w9a: i16,
    /// +0x9c, 0 to 1.
    pub f9c: f32,
}

/// Weapon fields already logged (one bit per slot of [`low_bits`]).
static LOGGED: AtomicU32 = AtomicU32::new(0);

/// `0xb66f0` then `0x195720`: a value at or past `limit` (or negative, as
/// retail compares unsigned) is logged and its low bits are written as they
/// are. The log is once per field; retail logs each time.
fn low_bits(slot: u32, field: &'static str, value: i64, limit: i64) -> u32 {
    if !(0..limit).contains(&value) && LOGGED.fetch_or(1 << slot, Ordering::Relaxed) & (1 << slot) == 0 {
        eprintln!("sim-net: weapon {field} is {value}, past its {limit}: the low bits go out");
    }
    value as u32
}

/// `0xa2470`: the item's fields (reserve `extra + 3`), then f11 to f13 of
/// bits 11 to 13. `None` if the packet cannot hold the presence bits of
/// either part.
pub fn encode_weapon(
    wp: &Weapon,
    requested: u32,
    extra: i32,
    space: &Space<'_>,
    w: &mut Stream,
) -> Result<Option<Encoded>, Refusal> {
    let reserve = extra + WEAPON_FIELDS as i32;
    let Some(base) = encode_item(&wp.item, requested & 0x7ff, reserve, space, w)? else {
        return Ok(None);
    };
    if w.remaining() < reserve {
        return Ok(None);
    }
    let mut f = Frame::new(w, u64::from(requested & 0x3800), reserve);
    if f.begin(11) {
        f.w.write_bits(low_bits(0, "f11.b94", i64::from(wp.b94), 16), 4);
    }
    f.end();
    if f.begin(12) {
        f.w.write_bits(low_bits(1, "f12.w96", i64::from(wp.w96) + 1, 32), 5);
    }
    f.end();
    if f.begin(13) {
        f.w.write_bits(low_bits(2, "f13.w98", i64::from(wp.w98), 0x100), 8);
        f.w.write_bits(low_bits(3, "f13.w9a", i64::from(wp.w9a), 0x800), 11);
        f.w.write_bits(fistp(wp.f9c * SCALE) as u32, 7);
    }
    f.end();
    Ok(Some(Encoded { written: base.written | f.written as u32, dropped: base.dropped | f.dropped as u32 }))
}

/// `0xa26d0`: reads one update into `out`.
pub fn decode_weapon(out: &mut Weapon, space: &Space<'_>, r: &mut Stream) -> object::Decoded {
    let base = decode_item(&mut out.item, space, r);
    let mut mask = base.mask;
    let mut ok = base.good;
    if r.read_bit() {
        out.b94 = r.read_bits(4) as u8;
        mask |= 0x800;
    }
    if r.read_bit() {
        out.w96 = (r.read_bits(5) as i32 - 1) as i16;
        mask |= 0x1000;
        if out.w96 != -1 {
            ok = ok && (0..9).contains(&out.w96);
        }
    }
    if r.read_bit() {
        out.w98 = r.read_bits(8) as i16;
        out.w9a = r.read_bits(11) as i16;
        out.f9c = small_float(r.read_bits(7), 126, INV_126);
        mask |= 0x2000;
    }
    object::Decoded { mask, good: ok && !r.overrun() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space::Bsp;

    const NODES: [[u8; 8]; 1] = [[0, 0, 0xff, 0xff, 0xff, 5, 0, 0x80]];
    const PLANES: [[f32; 4]; 1] = [[1.0, 0.0, 0.0, -0.001]];

    fn space() -> Space<'static> {
        Space { bounds: [[-200.0, 300.0], [-150.0, 250.0], [-40.0, 60.0]], bsp: Bsp { nodes: &NODES, planes: &PLANES } }
    }

    fn object() -> Object {
        Object { forward: [0.0, 1.0, 0.0], up: [0.0, 0.0, 1.0], position: [10.0, 20.0, 5.0], ..Object::default() }
    }

    #[test]
    fn the_item_adds_one_bit_after_the_object() {
        let it = Item { object: object(), b90: 7 };
        let mut a = Stream::writer(64);
        let base = object::encode(&it.object, 0x3, 1, true, &space(), &mut a).unwrap().unwrap();
        let mut b = Stream::writer(64);
        let done = encode_item(&it, 0x403, 0, &space(), &mut b).unwrap().unwrap();
        assert_eq!(done.written, base.written | 0x400);
        assert_eq!(b.pos, a.pos + 2, "a presence bit and the flag");
        assert_eq!(b.bytes()[..a.pos as usize / 8], a.bytes()[..a.pos as usize / 8]);
    }

    #[test]
    fn the_item_roundtrips() {
        let it = Item { object: object(), b90: 1 };
        let mut w = Stream::writer(64);
        let done = encode_item(&it, 0x403, 3, &space(), &mut w).unwrap().unwrap();
        let mut got = Item::default();
        let bytes = w.bytes().to_vec();
        let mut r = Stream::reader(&bytes);
        let d = decode_item(&mut got, &space(), &mut r);
        assert!(d.good);
        assert_eq!(d.mask, done.written);
        assert_eq!(got.b90, 1);
        assert_eq!(r.pos, w.pos);
    }

    #[test]
    fn the_weapon_roundtrips_and_judges_f12() {
        let wp = Weapon { item: Item { object: object(), b90: 0 }, b94: 9, w96: 4, w98: 200, w9a: 1500, f9c: 0.5 };
        let mut w = Stream::writer(64);
        let done = encode_weapon(&wp, 0x3803, 0, &space(), &mut w).unwrap().unwrap();
        assert_eq!(done.written, 0x3803);
        let bytes = w.bytes().to_vec();
        let mut got = Weapon::default();
        let mut r = Stream::reader(&bytes);
        let d = decode_weapon(&mut got, &space(), &mut r);
        assert!(d.good && d.mask == 0x3803);
        assert_eq!((got.b94, got.w96, got.w98, got.w9a), (9, 4, 200, 1500));
        assert!((got.f9c - 0.5).abs() < 0.01);

        // A word of 9 and up is read but not good.
        let high = Weapon { w96: 9, ..wp };
        let mut w = Stream::writer(64);
        encode_weapon(&high, 0x3803, 0, &space(), &mut w).unwrap();
        let bytes = w.bytes().to_vec();
        let d = decode_weapon(&mut Weapon::default(), &space(), &mut Stream::reader(&bytes));
        assert!(!d.good);
    }

    #[test]
    fn a_weapon_value_past_its_width_is_refused() {
        let wp = Weapon { b94: 16, ..Weapon::default() };
        let mut w = Stream::writer(64);
        assert!(encode_weapon(&wp, 0x800, 0, &space(), &mut w).is_err());
    }

    #[test]
    fn the_generic_family_masks_to_ten_bits() {
        let mut w = Stream::writer(64);
        let done = encode_generic(&object(), 0xffff_0003, 0, true, &space(), &mut w).unwrap().unwrap();
        assert_eq!(done.written, 0x3);
    }
}
