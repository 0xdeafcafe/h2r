//! The fields every object type shares: the encode `0xa69a0` and the decode
//! `0xa6d50`, which the unit codec ([`crate::unit`]) and the item, weapon,
//! vehicle, projectile and generic ones run first and add their own after.
//!
//! ```text
//!  field  mask bit  body                                                             offsets
//!  f0     0x001     1 bit                                                            +0x4d
//!  f1     0x002     the position on the world grid, 3 x 16 bits ([`Space`])           +0 .. +0xb
//!  f2     0x004     up and the roll of forward about it ([`vector`])                  +0x18, +0xc
//!  f3     0x008     a float times 12.7 in 7 bits (0 to 10)                            +0x24
//!  f4     0x010     a vector and its length, 0.03 to 350 in 10 bits                   +0x28
//!  f5     0x020     a vector and its length, 0.03 to 30 in 8 bits                     +0x34
//!  f6     0x040     (a float + 1) * 127 in 8 bits (-1 to 1), then 1 bit               +0x40, +0x44
//!  f7     0x080     a float times 254/3 in 8 bits (0 to 3), then 1 bit                +0x48, +0x4c
//!  f8     0x100     4 bits, then 16 x 3 bits                                          +0x50, +0x51 ..
//!  f9     0x200     5 bits n; if n > 0, two n-bit words                               +0x61, +0x62, +0x64
//! ```
//!
//! The encode takes the caller's flag (retail's first and last arguments, a
//! byte each, are or-ed) that has the position snapped into the map
//! ([`Space::write_position`]). The decode judges what it read: a position
//! with a non-finite coordinate, up and forward that are not unit and
//! perpendicular to 1e-3, a non-finite float in f3, f4, f5, f6 or f7, a
//! 4-bit count past 16 in f8 or an n past 16 in f9 make it report not good
//! (retail's return value); every field present is read either way. Its
//! f2 for a code whose face number is past the table is judged not good,
//! as retail, which reads the words after the table as a plane, would
//! fail the unit check.

use crate::frame::Frame;
use crate::player::{Encoded, FieldRange, fit};
use crate::quantize::{BadFace, fistp};
use crate::space::Space;
use crate::stream::Stream;
use crate::vector;

/// Number of fields, and so of presence bits (`0xa69a4`: the reserve is the
/// caller's extra plus 10).
pub const FIELDS: u32 = 10;
/// Bits of each axis of the position.
pub const POSITION_BITS: u32 = 16;

/// `0x3cf5c28f`: 0.03.
const MIN_LENGTH: f32 = f32::from_bits(0x3cf5_c28f);
/// `0x43af0000`: 350.
const MAX_VELOCITY: f32 = f32::from_bits(0x43af_0000);
/// `0x41f00000`: 30.
const MAX_ANGULAR: f32 = f32::from_bits(0x41f0_0000);
/// `0x45e330`: 12.7.
const F24_SCALE: f32 = f32::from_bits(0x414b_3333);
/// `0x45e32c`: 254 / 3.
const F48_SCALE: f32 = f32::from_bits(0x42a9_5555);
/// `0x45e304`: 1/254.
const INV_254: f32 = f32::from_bits(0x3b81_0204);
/// `0x44ac38`: 1/127.
const INV_127: f32 = f32::from_bits(0x3c01_0204);
/// `0x45dc70`: the unit and perpendicular tolerance.
const TOLERANCE: f32 = f32::from_bits(0x3a83_126f);

/// The shared record, by retail offset.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Object {
    /// +0.
    pub position: [f32; 3],
    /// +0xc.
    pub forward: [f32; 3],
    /// +0x18.
    pub up: [f32; 3],
    /// +0x24, 0 to 10.
    pub f24: f32,
    /// +0x28.
    pub velocity: [f32; 3],
    /// +0x34.
    pub angular: [f32; 3],
    /// +0x40, -1 to 1.
    pub f40: f32,
    pub b44: bool,
    /// +0x48, 0 to 3.
    pub f48: f32,
    pub b4c: bool,
    pub b4d: bool,
    /// +0x50, 4 bits.
    pub b50: u8,
    /// +0x51, sixteen of 3 bits.
    pub w51: [u8; 16],
    /// +0x61, 5 bits.
    pub b61: u8,
    /// +0x62, `b61` bits.
    pub w62: u16,
    /// +0x64, `b61` bits.
    pub w64: u16,
}

/// Why an encode refused: a value past its width (retail logs and writes
/// the low bits; the layer refuses), or an up vector with no face.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Range(FieldRange),
    NoFace(&'static str),
}

impl From<FieldRange> for Refusal {
    fn from(r: FieldRange) -> Self {
        Self::Range(r)
    }
}

/// `0xa69a0`: writes the fields of `requested` that fit. `extra` is the
/// caller's reserve (`ecx`); `snap` is the position flag. `None` if the
/// packet cannot hold the presence bits plus `extra` (retail returns false
/// and writes nothing).
pub fn encode(
    o: &Object,
    requested: u32,
    extra: i32,
    snap: bool,
    space: &Space<'_>,
    w: &mut Stream,
) -> Result<Option<Encoded>, Refusal> {
    let reserve = extra + FIELDS as i32;
    if w.remaining() < reserve {
        return Ok(None);
    }
    let mut f = Frame::new(w, u64::from(requested), reserve);
    write_fields(&mut f, o, snap, space)?;
    Ok(Some(Encoded { written: f.written as u32, dropped: f.dropped as u32 }))
}

/// The ten fields, on a frame the caller opened: the unit codec runs its
/// own after them on the same frame.
pub(crate) fn write_fields(f: &mut Frame<'_>, o: &Object, snap: bool, space: &Space<'_>) -> Result<(), Refusal> {
    if f.begin(0) {
        f.w.write_bit(o.b4d);
    }
    f.end();
    if f.begin(1) {
        space.write_position(f.w, o.position, POSITION_BITS, snap);
    }
    f.end();
    if f.begin(2) {
        vector::write_orientation(f.w, o.up, o.forward).map_err(|_| Refusal::NoFace("f2.up"))?;
    }
    f.end();
    if f.begin(3) {
        f.w.write_bits(fistp(o.f24 * F24_SCALE) as u32, 7);
    }
    f.end();
    if f.begin(4) {
        vector::write_magnitude_vector(f.w, o.velocity, MIN_LENGTH, MAX_VELOCITY, 10)
            .map_err(|_| Refusal::NoFace("f4.velocity"))?;
    }
    f.end();
    if f.begin(5) {
        vector::write_magnitude_vector(f.w, o.angular, MIN_LENGTH, MAX_ANGULAR, 8)
            .map_err(|_| Refusal::NoFace("f5.angular"))?;
    }
    f.end();
    if f.begin(6) {
        f.w.write_bits(fistp((o.f40 + 1.0) * 127.0) as u32, 8);
        f.w.write_bit(o.b44);
    }
    f.end();
    if f.begin(7) {
        f.w.write_bits(fistp(o.f48 * F48_SCALE) as u32, 8);
        f.w.write_bit(o.b4c);
    }
    f.end();
    if f.begin(8) {
        f.w.write_bits(fit("f8.b50", i64::from(o.b50), 16)?, 4);
        for v in o.w51 {
            f.w.write_bits(fit("f8.w51", i64::from(v), 8)?, 3);
        }
    }
    f.end();
    if f.begin(9) {
        f.w.write_bits(fit("f9.b61", i64::from(o.b61), 32)?, 5);
        if o.b61 > 0 {
            let n = u32::from(o.b61);
            f.w.write_bits(fit("f9.w62", i64::from(o.w62), 1 << n)?, n);
            f.w.write_bits(fit("f9.w64", i64::from(o.w64), 1 << n)?, n);
        }
    }
    f.end();
    Ok(())
}

/// What a decode saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decoded {
    /// The fields present.
    pub mask: u32,
    /// Retail's return value: every judged value passed and the stream did
    /// not overrun.
    pub good: bool,
}

fn finite3(v: [f32; 3]) -> bool {
    v.iter().all(|c| c.is_finite())
}

/// `0xa0190`: `|x*x + y*y + z*z - 1|` is finite and under the tolerance.
fn is_unit(v: [f32; 3]) -> bool {
    let d = (v[0] * v[0] + v[1] * v[1]) + v[2] * v[2] - 1.0;
    d.is_finite() && TOLERANCE > d.abs()
}

/// `0xa74c0`: both unit and perpendicular.
fn orthonormal(forward: [f32; 3], up: [f32; 3]) -> bool {
    if !is_unit(forward) || !is_unit(up) {
        return false;
    }
    let dot = (up[2] * forward[2] + up[1] * forward[1]) + forward[0] * up[0];
    // `0xa0200` with 0: finite and under the tolerance.
    let d = dot - 0.0;
    d.is_finite() && TOLERANCE > d.abs()
}

/// `0xa6d50`: reads one update into `out`, whose untouched fields keep
/// their values. The position is read on `space`'s grid.
pub fn decode(out: &mut Object, space: &Space<'_>, r: &mut Stream) -> Decoded {
    let mut mask = 0;
    let mut ok = true;
    read_fields(out, space, r, &mut mask, &mut ok);
    Decoded { mask, good: ok && !r.overrun() }
}

/// The ten fields; the unit codec reads its own after them.
pub(crate) fn read_fields(out: &mut Object, space: &Space<'_>, r: &mut Stream, mask: &mut u32, ok: &mut bool) {
    if r.read_bit() {
        out.b4d = r.read_bit();
        *mask |= 1;
    }
    if r.read_bit() {
        out.position = space.read_position(r, POSITION_BITS);
        *mask |= 2;
        *ok = finite3(out.position);
    }
    if r.read_bit() {
        match vector::read_orientation(r) {
            Ok((up, forward)) => {
                out.up = up;
                out.forward = forward;
                if *ok {
                    *ok = orthonormal(out.forward, out.up);
                }
            }
            Err(BadFace(_)) => *ok = false,
        }
        *mask |= 4;
    }
    if r.read_bit() {
        let v = r.read_bits(7) as i32;
        out.f24 = if v == 0 {
            0.0
        } else if v >= 127 {
            10.0
        } else {
            (((127 - v) as f32 * 0.0) + v as f32 * 10.0) * INV_127
        };
        *mask |= 8;
        *ok &= out.f24.is_finite();
    }
    if r.read_bit() {
        match vector::read_magnitude_vector(r, MIN_LENGTH, MAX_VELOCITY, 10) {
            Ok(v) => {
                out.velocity = v;
                if *ok {
                    *ok = finite3(v);
                }
            }
            Err(_) => *ok = false,
        }
        *mask |= 0x10;
    }
    if r.read_bit() {
        match vector::read_magnitude_vector(r, MIN_LENGTH, MAX_ANGULAR, 8) {
            Ok(v) => {
                out.angular = v;
                if *ok {
                    *ok = finite3(v);
                }
            }
            Err(_) => *ok = false,
        }
        *mask |= 0x20;
    }
    if r.read_bit() {
        let v = r.read_bits(8) as i32;
        out.f40 = if v == 0 {
            -1.0
        } else if v >= 254 {
            1.0
        } else {
            (v as f32 - (254 - v) as f32) * INV_254
        };
        out.b44 = r.read_bit();
        *mask |= 0x40;
        *ok &= out.f40.is_finite();
    }
    if r.read_bit() {
        let v = r.read_bits(8) as i32;
        out.f48 = if v == 0 {
            0.0
        } else if v >= 254 {
            3.0
        } else {
            (((254 - v) as f32 * 0.0) + v as f32 * 3.0) * INV_254
        };
        out.b4c = r.read_bit();
        *mask |= 0x80;
        *ok &= out.f48.is_finite();
    }
    if r.read_bit() {
        out.b50 = r.read_bits(4) as u8;
        *ok &= out.b50 <= 16;
        for v in &mut out.w51 {
            *v = r.read_bits(3) as u8;
            *ok &= *v < 12;
        }
        *mask |= 0x100;
    }
    if r.read_bit() {
        out.b61 = r.read_bits(5) as u8;
        *ok &= out.b61 <= 16;
        if out.b61 > 0 {
            out.w62 = r.read_bits(u32::from(out.b61)) as u16;
            out.w64 = r.read_bits(u32::from(out.b61)) as u16;
        }
        *mask |= 0x200;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space::Bsp;

    fn one_leaf() -> (Vec<[u8; 8]>, Vec<[f32; 4]>) {
        // Both children are leaf 1: the whole world is inside.
        (vec![[0, 0, 1, 0, 0x80, 1, 0, 0x80]], vec![[0.0, 0.0, 1.0, 0.0]])
    }

    fn space<'a>(n: &'a [[u8; 8]], p: &'a [[f32; 4]]) -> Space<'a> {
        Space { bounds: [[-100.0, 100.0], [-100.0, 100.0], [-50.0, 50.0]], bsp: Bsp { nodes: n, planes: p } }
    }

    fn sample() -> Object {
        let up = crate::quantize::normalize([0.2, 0.1, 0.9]);
        let (forward, _) = vector::basis(up);
        Object {
            position: [12.5, -33.25, 4.0],
            forward,
            up,
            f24: 5.0,
            velocity: [0.0, 12.0, 5.0],
            angular: [0.5, 0.0, 0.0],
            f40: 0.5,
            b44: true,
            f48: 1.5,
            b4c: false,
            b4d: true,
            b50: 9,
            w51: [0, 1, 2, 3, 4, 5, 6, 7, 7, 6, 5, 4, 3, 2, 1, 0],
            b61: 6,
            w62: 0x2a,
            w64: 0x15,
        }
    }

    #[test]
    fn what_is_written_is_read_back() {
        let (n, p) = one_leaf();
        let s = space(&n, &p);
        let o = sample();
        let mut w = Stream::writer(128);
        let done = encode(&o, 0x3ff, 0, true, &s, &mut w).unwrap().unwrap();
        assert_eq!(done, Encoded { written: 0x3ff, dropped: 0 });
        let mut got = Object::default();
        let d = decode(&mut got, &s, &mut Stream::reader(w.bytes()));
        assert_eq!(d, Decoded { mask: 0x3ff, good: true });
        assert!(got.b4d && got.b44 && !got.b4c);
        for i in 0..3 {
            assert!((got.position[i] - o.position[i]).abs() < 0.01, "{:?}", got.position);
        }
        assert!(quantize_close(got.up, o.up) && quantize_close(got.forward, o.forward));
        assert!((got.f24 - 5.0).abs() < 0.05);
        assert!((got.f40 - 0.5).abs() < 0.01 && (got.f48 - 1.5).abs() < 0.02);
        assert_eq!((got.b50, got.w51, got.b61, got.w62, got.w64), (9, o.w51, 6, 0x2a, 0x15));
        let len = |v: [f32; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        assert!((len(got.velocity) / 13.0 - 1.0).abs() < 0.01);
        assert!((len(got.angular) / 0.5 - 1.0).abs() < 0.03);
    }

    fn quantize_close(a: [f32; 3], b: [f32; 3]) -> bool {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2] > 0.995
    }

    #[test]
    fn the_widths_are_the_disassemblys() {
        let (n, p) = one_leaf();
        let s = space(&n, &p);
        let o = sample();
        let width = |mask: u32| {
            let mut w = Stream::writer(128);
            encode(&o, mask, 0, false, &s, &mut w).unwrap().unwrap();
            w.pos - FIELDS as i32
        };
        assert_eq!(width(0x001), 1);
        assert_eq!(width(0x002), 48);
        assert_eq!(width(0x004), 1 + 17 + 8);
        assert_eq!(width(0x008), 7);
        assert_eq!(width(0x010), 1 + 17 + 10);
        assert_eq!(width(0x020), 1 + 17 + 8);
        assert_eq!(width(0x040), 9);
        assert_eq!(width(0x080), 9);
        assert_eq!(width(0x100), 4 + 16 * 3);
        assert_eq!(width(0x200), 5 + 2 * 6);
    }

    #[test]
    fn a_field_that_leaves_no_room_for_the_rest_is_taken_back() {
        let (n, p) = one_leaf();
        let s = space(&n, &p);
        // 10 bytes: f1 (48 bits) and the presence bits fit, with f8's 52 on top they do not.
        let mut w = Stream::writer(10);
        let done = encode(&sample(), 0x102, 0, false, &s, &mut w).unwrap().unwrap();
        assert_eq!(done, Encoded { written: 0x002, dropped: 0x100 });
        assert_eq!(w.pos, 10 + 48);
    }

    #[test]
    fn a_packet_without_room_for_the_presence_bits_writes_nothing() {
        let (n, p) = one_leaf();
        let s = space(&n, &p);
        let mut w = Stream::writer(1);
        assert_eq!(encode(&sample(), 0x3ff, 0, false, &s, &mut w).unwrap(), None);
        assert_eq!(w.pos, 0);
        // The caller's extra counts: 10 + 5 bits do not fit in 1 byte.
        let mut w = Stream::writer(2);
        assert_eq!(encode(&sample(), 1, 7, false, &s, &mut w).unwrap(), None);
    }

    #[test]
    fn a_value_past_its_width_is_refused() {
        let (n, p) = one_leaf();
        let s = space(&n, &p);
        let mut o = sample();
        o.w51[3] = 8;
        let err = encode(&o, 0x100, 0, false, &s, &mut Stream::writer(64)).unwrap_err();
        assert_eq!(err, Refusal::Range(FieldRange { field: "f8.w51", value: 8, limit: 8 }));
        let mut o = sample();
        o.up = [f32::NAN; 3];
        let err = encode(&o, 0x4, 0, false, &s, &mut Stream::writer(64)).unwrap_err();
        assert_eq!(err, Refusal::NoFace("f2.up"));
    }

    #[test]
    fn the_decode_judges_what_it_read() {
        let (n, p) = one_leaf();
        let s = space(&n, &p);
        let mut w = Stream::writer(64);
        let mut o = sample();
        o.b61 = 20; // 5 bits hold it; the decode allows 16.
        o.w62 = 3;
        o.w64 = 4;
        encode(&o, 0x200, 0, false, &s, &mut w).unwrap();
        let mut got = Object::default();
        assert_eq!(decode(&mut got, &s, &mut Stream::reader(w.bytes())), Decoded { mask: 0x200, good: false });
        assert_eq!((got.b61, got.w62, got.w64), (20, 3, 4));
        // Forward equal to up still rolls to a valid orientation (the roll is of a perpendicular).
        let mut o = sample();
        o.forward = o.up;
        let mut w = Stream::writer(64);
        encode(&o, 0x4, 0, false, &s, &mut w).unwrap();
        let d = decode(&mut Object::default(), &s, &mut Stream::reader(w.bytes()));
        assert!(d.good, "{d:?}");
        // A cut-short packet is not good.
        let mut w = Stream::writer(64);
        encode(&sample(), 0x3ff, 0, false, &s, &mut w).unwrap();
        let d = decode(&mut Object::default(), &s, &mut Stream::reader(&w.bytes()[..8]));
        assert!(!d.good);
    }

    #[test]
    fn the_scalar_ends_read_back_as_themselves() {
        let (n, p) = one_leaf();
        let s = space(&n, &p);
        for (f24, f40, f48) in [(0.0, -1.0, 0.0), (10.0, 1.0, 3.0), (20.0, 5.0, 9.0)] {
            let o = Object { f24, f40, f48, ..sample() };
            let mut w = Stream::writer(64);
            encode(&o, 0x0c8, 0, false, &s, &mut w).unwrap();
            let mut got = Object::default();
            decode(&mut got, &s, &mut Stream::reader(w.bytes()));
            // Past the top the bits wrap (retail writes the low bits); the ends are exact.
            if f24 <= 10.0 {
                assert_eq!((got.f24, got.f40, got.f48), (f24, f40, f48));
            }
        }
    }
}
