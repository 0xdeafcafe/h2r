//! The fields of the four game-type globals that add to the shared ones
//! ([`crate::globals`], fields 0 to 4): `ctf` (type 1, encode `0x999f0`,
//! decode `0x99e10`), `king` (type 3, `0x9a3a0`, `0x9a530`), `territories`
//! (type 4, `0x9a6e0`, `0x9a8d0`) and `juggernaut` (type 5, `0x9aad0`,
//! `0x9ac00`). Each encode runs the shared encode (`0xa4ab0`) on the low
//! five bits of the mask with its own field count added to the caller's
//! extra, then its own frame of fields from 5 up, with the frame reserve
//! `extra + count`; it fails if the packet cannot hold the presence bits of
//! its own fields, after the shared fields are already in. Each decode runs
//! the shared decode (`0xa4e20`), then reads its own fields; it is good
//! when the shared decode was and its own checks pass, and returns whether
//! it is good and the mask is not zero ([`Decoded::ok`]).
//!
//! ```text
//!  type          fields  mask bits   body                                               offsets
//!  ctf           6       5 to 10     f5   4 bits, value + 1; decode checks 0 to 7 or -1  +0x24 (i32)
//!                                    f6   16 bits                                       +0x28
//!                                    f7   9 x (bit, 8 bits)   absent = 0xffff           +0x2c (u16)
//!                                    f8   9 x (bit, 9 bits)   absent = 0xffff           +0x3e (u16)
//!                                    f9   9 x (bit, 4 bits)   absent = 0                +0x50 (u8)
//!                                    f10  9 x 5 bits, value + 1                         +0x5c (i32)
//!  king          2       5, 6        f5   4 bits, value + 1                             +0x24 (i16)
//!                                    f6   16 bits                                       +0x26 (u16)
//!  territories   17      5 to 21     f5   8 x 5 bits, value + 1                         +0x24 (i32)
//!                                    f6+k (k < 16): 4 bits, value + 1; 6 bits           +0x44 + k (i8), +0x54 + k (u8)
//!  juggernaut    1       5           f5   16 bits                                       +0x24 (u16)
//! ```
//!
//! The "bit" in an array body is the entry's own presence bit, written
//! inline (retail writes it even when the stream is full: the position
//! moves). A value past its width is a [`FieldRange`] (retail asserts at
//! `0xb66f0` and writes it masked). Only ctf's f5 is judged on decode.

use crate::frame::Frame;
use crate::globals::{self, Common, Decoded, Encoded, fit};
use crate::player::FieldRange;
use crate::stream::Stream;

/// First own field: the shared codec has 0 to 4.
const FIRST: u32 = globals::FIELDS;

type Enc = Result<Option<Encoded>, FieldRange>;

/// The shared encode, then `count` own fields (`mask` is their bits).
fn encode_with(
    shared: &Common,
    requested: u32,
    extra: i32,
    w: &mut Stream,
    count: u32,
    mask: u32,
    body: impl FnOnce(&mut Frame<'_>) -> Result<(), FieldRange>,
) -> Enc {
    let reserve = extra + count as i32;
    let Some(base) = globals::encode(shared, requested & 0x1f, reserve, w)? else {
        return Ok(None);
    };
    if w.remaining() < reserve {
        return Ok(None);
    }
    let mut f = Frame::new(w, u64::from(requested & mask), reserve);
    body(&mut f)?;
    Ok(Some(Encoded { written: base.written | f.written as u32, dropped: base.dropped | f.dropped as u32 }))
}

/// The shared decode, into `common`.
fn decode_start(common: &mut Common, r: &mut Stream) -> (u32, bool) {
    let d = globals::decode(common, r);
    (d.mask, d.good)
}

impl Decoded {
    /// Retail's return value for these four and the first two: good and
    /// something present.
    pub fn ok(&self) -> bool {
        self.good && self.mask != 0
    }
}

/// Writes `value` in `bits` bits after checking it is under `limit`.
fn put(f: &mut Frame<'_>, field: &'static str, value: i64, limit: i64, bits: u32) -> Result<(), FieldRange> {
    let v = fit(field, value, limit)?;
    f.w.write_bits(v, bits);
    Ok(())
}

/// A presence bit and, if set, a body.
fn read_opt(r: &mut Stream, bits: u32) -> Option<u32> {
    r.read_bit().then(|| r.read_bits(bits))
}

// ---- ctf ------------------------------------------------------------

/// Type 1, `ctf-engine-globals`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ctf {
    pub common: Common,
    /// +0x24, 4 bits less one: -1 to 14 (a team).
    pub a24: i32,
    /// +0x28, 16 bits.
    pub a28: u32,
    /// +0x2c, nine of 8 bits; 0xffff is absent.
    pub a2c: [u16; 9],
    /// +0x3e, nine of 9 bits; 0xffff is absent.
    pub a3e: [u16; 9],
    /// +0x50, nine of 4 bits; 0 is absent.
    pub a50: [u8; 9],
    /// +0x5c, nine of 5 bits less one.
    pub a5c: [i32; 9],
}

impl Ctf {
    pub const FIELDS: u32 = 6;
    const MASK: u32 = 0x7e0;
}

/// `0x999f0`.
pub fn encode_ctf(s: &Ctf, requested: u32, extra: i32, w: &mut Stream) -> Enc {
    encode_with(&s.common, requested, extra, w, Ctf::FIELDS, Ctf::MASK, |f| {
        if f.begin(FIRST) {
            put(f, "ctf.f5", i64::from(s.a24) + 1, 0x10, 4)?;
        }
        f.end();
        if f.begin(FIRST + 1) {
            put(f, "ctf.f6", i64::from(s.a28), 0x10000, 16)?;
        }
        f.end();
        if f.begin(FIRST + 2) {
            for &v in &s.a2c {
                f.w.write_bit(v != 0xffff);
                if v != 0xffff {
                    put(f, "ctf.f7", i64::from(v), 0x100, 8)?;
                }
            }
        }
        f.end();
        if f.begin(FIRST + 3) {
            for &v in &s.a3e {
                f.w.write_bit(v != 0xffff);
                if v != 0xffff {
                    put(f, "ctf.f8", i64::from(v), 0x200, 9)?;
                }
            }
        }
        f.end();
        if f.begin(FIRST + 4) {
            for &v in &s.a50 {
                f.w.write_bit(v != 0);
                if v != 0 {
                    put(f, "ctf.f9", i64::from(v), 0x10, 4)?;
                }
            }
        }
        f.end();
        if f.begin(FIRST + 5) {
            for &v in &s.a5c {
                put(f, "ctf.f10", i64::from(v) + 1, 0x20, 5)?;
            }
        }
        f.end();
        Ok(())
    })
}

/// `0x99e10`. The one judged field is f5: present and not -1, it must be 0
/// to 7.
pub fn decode_ctf(out: &mut Ctf, r: &mut Stream) -> Decoded {
    let (mut mask, mut good) = decode_start(&mut out.common, r);
    if r.read_bit() {
        out.a24 = r.read_bits(4) as i32 - 1;
        if out.a24 != -1 {
            good = good && (0..8).contains(&out.a24);
        }
        mask |= 0x20;
    }
    if r.read_bit() {
        out.a28 = r.read_bits(16);
        mask |= 0x40;
    }
    if r.read_bit() {
        for e in &mut out.a2c {
            *e = read_opt(r, 8).map_or(0xffff, |v| v as u16);
        }
        mask |= 0x80;
    }
    if r.read_bit() {
        for e in &mut out.a3e {
            *e = read_opt(r, 9).map_or(0xffff, |v| v as u16);
        }
        mask |= 0x100;
    }
    if r.read_bit() {
        for e in &mut out.a50 {
            *e = read_opt(r, 4).map_or(0, |v| v as u8);
        }
        mask |= 0x200;
    }
    if r.read_bit() {
        for e in &mut out.a5c {
            *e = r.read_bits(5) as i32 - 1;
        }
        mask |= 0x400;
    }
    Decoded { mask, good }
}

// ---- king -----------------------------------------------------------

/// Type 3, `king-engine-globals`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct King {
    pub common: Common,
    /// +0x24, 4 bits less one.
    pub a24: i16,
    /// +0x26, 16 bits.
    pub a26: u16,
}

impl King {
    pub const FIELDS: u32 = 2;
    const MASK: u32 = 0x60;
}

/// `0x9a3a0`.
pub fn encode_king(s: &King, requested: u32, extra: i32, w: &mut Stream) -> Enc {
    encode_with(&s.common, requested, extra, w, King::FIELDS, King::MASK, |f| {
        if f.begin(FIRST) {
            put(f, "king.f5", i64::from(s.a24) + 1, 0x10, 4)?;
        }
        f.end();
        if f.begin(FIRST + 1) {
            f.w.write_bits(u32::from(s.a26), 16);
        }
        f.end();
        Ok(())
    })
}

/// `0x9a530`.
pub fn decode_king(out: &mut King, r: &mut Stream) -> Decoded {
    let (mut mask, good) = decode_start(&mut out.common, r);
    if r.read_bit() {
        out.a24 = (r.read_bits(4) as i32 - 1) as i16;
        mask |= 0x20;
    }
    if r.read_bit() {
        out.a26 = r.read_bits(16) as u16;
        mask |= 0x40;
    }
    Decoded { mask, good }
}

// ---- territories ----------------------------------------------------

/// Type 4, `territories-engine-globals`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Territories {
    pub common: Common,
    /// +0x24, eight of 5 bits less one.
    pub a24: [i32; 8],
    /// +0x44, sixteen of 4 bits less one.
    pub a44: [i8; 16],
    /// +0x54, sixteen of 6 bits.
    pub a54: [u8; 16],
}

impl Territories {
    pub const FIELDS: u32 = 17;
    const MASK: u32 = 0x3f_ffe0;
}

/// `0x9a6e0`.
pub fn encode_territories(s: &Territories, requested: u32, extra: i32, w: &mut Stream) -> Enc {
    encode_with(&s.common, requested, extra, w, Territories::FIELDS, Territories::MASK, |f| {
        if f.begin(FIRST) {
            for &v in &s.a24 {
                put(f, "territories.f5", i64::from(v) + 1, 0x20, 5)?;
            }
        }
        f.end();
        for k in 0..16 {
            if f.begin(FIRST + 1 + k as u32) {
                put(f, "territories.a44", i64::from(s.a44[k]) + 1, 0x10, 4)?;
                put(f, "territories.a54", i64::from(s.a54[k]), 0x40, 6)?;
            }
            f.end();
        }
        Ok(())
    })
}

/// `0x9a8d0`.
pub fn decode_territories(out: &mut Territories, r: &mut Stream) -> Decoded {
    let (mut mask, good) = decode_start(&mut out.common, r);
    if r.read_bit() {
        for e in &mut out.a24 {
            *e = r.read_bits(5) as i32 - 1;
        }
        mask |= 0x20;
    }
    for k in 0..16 {
        if r.read_bit() {
            out.a44[k] = (r.read_bits(4) as u8).wrapping_sub(1) as i8;
            out.a54[k] = r.read_bits(6) as u8;
            mask |= 1 << (FIRST + 1 + k as u32);
        }
    }
    Decoded { mask, good }
}

// ---- juggernaut -----------------------------------------------------

/// Type 5, `juggernaut-engine-globals`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Juggernaut {
    pub common: Common,
    /// +0x24, 16 bits.
    pub a24: u16,
}

impl Juggernaut {
    pub const FIELDS: u32 = 1;
    const MASK: u32 = 0x20;
}

/// `0x9aad0`.
pub fn encode_juggernaut(s: &Juggernaut, requested: u32, extra: i32, w: &mut Stream) -> Enc {
    encode_with(&s.common, requested, extra, w, Juggernaut::FIELDS, Juggernaut::MASK, |f| {
        if f.begin(FIRST) {
            f.w.write_bits(u32::from(s.a24), 16);
        }
        f.end();
        Ok(())
    })
}

/// `0x9ac00`.
pub fn decode_juggernaut(out: &mut Juggernaut, r: &mut Stream) -> Decoded {
    let (mut mask, good) = decode_start(&mut out.common, r);
    if r.read_bit() {
        out.a24 = r.read_bits(16) as u16;
        mask |= 0x20;
    }
    Decoded { mask, good }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Skips the shared part of an update that asked for none of it: five
    /// zero presence bits.
    fn own(w: &Stream) -> Stream {
        let mut r = Stream::reader(w.bytes());
        for _ in 0..5 {
            assert!(!r.read_bit());
        }
        r
    }

    fn ctf() -> Ctf {
        Ctf {
            a24: 3,
            a28: 0xbeef,
            a2c: [1, 0xffff, 255, 0xffff, 0, 7, 0xffff, 0xffff, 9],
            a3e: [0xffff, 511, 0xffff, 2, 0xffff, 0xffff, 0xffff, 0xffff, 300],
            a50: [0, 15, 0, 0, 3, 0, 0, 0, 1],
            a5c: [-1, 0, 1, 2, 30, -1, -1, 5, 6],
            ..Ctf::default()
        }
    }

    #[test]
    fn ctf_writes_its_fields_in_order_after_the_shared_presence_bits() {
        let s = ctf();
        let mut w = Stream::writer(128);
        let e = encode_ctf(&s, 0x7e0, 0, &mut w).unwrap().unwrap();
        assert_eq!((e.written, e.dropped), (0x7e0, 0));
        let mut r = own(&w);
        assert!(r.read_bit() && r.read_bits(4) == 4); // f5: 3 + 1
        assert!(r.read_bit() && r.read_bits(16) == 0xbeef); // f6
        assert!(r.read_bit()); // f7
        for &v in &s.a2c {
            if r.read_bit() {
                assert_eq!(r.read_bits(8), u32::from(v));
            } else {
                assert_eq!(v, 0xffff);
            }
        }
        assert!(r.read_bit()); // f8
        for &v in &s.a3e {
            if r.read_bit() {
                assert_eq!(r.read_bits(9), u32::from(v));
            } else {
                assert_eq!(v, 0xffff);
            }
        }
        assert!(r.read_bit()); // f9
        for &v in &s.a50 {
            assert_eq!(r.read_bit(), v != 0);
            if v != 0 {
                assert_eq!(r.read_bits(4), u32::from(v));
            }
        }
        assert!(r.read_bit()); // f10
        for &v in &s.a5c {
            assert_eq!(r.read_bits(5) as i32 - 1, v);
        }
    }

    #[test]
    fn ctf_round_trips_and_a_team_of_8_is_bad() {
        let mut s = ctf();
        let mut w = Stream::writer(128);
        encode_ctf(&s, 0x7ff, 0, &mut w).unwrap();
        let mut got = Ctf::default();
        let d = decode_ctf(&mut got, &mut Stream::reader(w.bytes()));
        assert_eq!(d.mask, 0x7ff);
        assert!(d.ok());
        assert_eq!(got, Ctf { common: got.common, ..s });
        s.a24 = 9;
        let mut w = Stream::writer(128);
        encode_ctf(&s, 0x20, 0, &mut w).unwrap();
        let d = decode_ctf(&mut Ctf::default(), &mut Stream::reader(w.bytes()));
        assert!(!d.good && !d.ok());
        s.a24 = -1;
        let mut w = Stream::writer(128);
        encode_ctf(&s, 0x20, 0, &mut w).unwrap();
        assert!(decode_ctf(&mut Ctf::default(), &mut Stream::reader(w.bytes())).ok());
    }

    #[test]
    fn a_tight_packet_takes_a_late_ctf_field_back_but_keeps_the_early_ones() {
        let s = ctf();
        // 5 shared presence bits, then f5 (5) and f6 (17) fit; f7 (1 + 9 + 8 * 1 + ...) does not.
        let mut w = Stream::writer(8);
        let e = encode_ctf(&s, 0x7e0, 0, &mut w).unwrap().unwrap();
        assert_eq!(e.written & 0x60, 0x60);
        assert_ne!(e.dropped, 0);
        assert_eq!(e.written | e.dropped, 0x7e0);
        // too tight even for the presence bits: nothing of its own, false
        let mut w = Stream::writer(1);
        assert_eq!(encode_ctf(&s, 0x7e0, 0, &mut w).unwrap(), None);
    }

    #[test]
    fn ctf_names_a_value_past_its_width() {
        let mut s = ctf();
        s.a2c[0] = 256;
        let e = encode_ctf(&s, 0x80, 0, &mut Stream::writer(64)).unwrap_err();
        assert_eq!(e.field, "ctf.f7");
    }

    #[test]
    fn king_is_a_signed_4_bit_and_a_16_bit() {
        let s = King { a24: -1, a26: 0xabcd, ..King::default() };
        let mut w = Stream::writer(16);
        let e = encode_king(&s, 0x60, 0, &mut w).unwrap().unwrap();
        assert_eq!(e.written, 0x60);
        let mut r = own(&w);
        assert!(r.read_bit() && r.read_bits(4) == 0);
        assert!(r.read_bit() && r.read_bits(16) == 0xabcd);
        let mut got = King::default();
        let d = decode_king(&mut got, &mut Stream::reader(w.bytes()));
        assert_eq!((d.mask, d.ok(), got.a24, got.a26), (0x60, true, -1, 0xabcd));
    }

    #[test]
    fn territories_has_eight_owners_then_sixteen_pairs_each_behind_a_bit() {
        let mut s = Territories::default();
        s.a24 = [-1, 0, 1, 2, 3, 4, 5, 30];
        s.a44[0] = 2;
        s.a54[0] = 63;
        s.a44[15] = -1;
        s.a54[15] = 1;
        // f5 and pairs 0 and 15 (mask bits 5, 6 and 21)
        let want = 0x20 | 1 << 6 | 1 << 21;
        let mut w = Stream::writer(64);
        let e = encode_territories(&s, want, 0, &mut w).unwrap().unwrap();
        assert_eq!(e.written, want);
        let mut r = own(&w);
        assert!(r.read_bit());
        for &v in &s.a24 {
            assert_eq!(r.read_bits(5) as i32 - 1, v);
        }
        assert!(r.read_bit() && r.read_bits(4) == 3 && r.read_bits(6) == 63);
        for _ in 1..15 {
            assert!(!r.read_bit());
        }
        assert!(r.read_bit() && r.read_bits(4) == 0 && r.read_bits(6) == 1);
        let mut got = Territories::default();
        let d = decode_territories(&mut got, &mut Stream::reader(w.bytes()));
        assert_eq!(d.mask, want);
        assert_eq!(got.a24, s.a24);
        assert_eq!((got.a44[0], got.a54[0], got.a44[15], got.a54[15]), (2, 63, -1, 1));
        assert_eq!(got.a44[7], 0);
    }

    #[test]
    fn juggernaut_is_one_16_bit_field_and_nothing_present_is_not_ok() {
        let s = Juggernaut { a24: 0x1234, ..Juggernaut::default() };
        let mut w = Stream::writer(8);
        assert_eq!(encode_juggernaut(&s, 0x20, 0, &mut w).unwrap().unwrap().written, 0x20);
        let mut r = own(&w);
        assert!(r.read_bit() && r.read_bits(16) == 0x1234);
        let mut got = Juggernaut::default();
        let d = decode_juggernaut(&mut got, &mut Stream::reader(w.bytes()));
        assert!(d.ok() && got.a24 == 0x1234);
        let d = decode_juggernaut(&mut got, &mut Stream::reader(&[0, 0, 0, 0]));
        assert!(d.good && !d.ok());
    }

    #[test]
    fn the_shared_bits_requested_go_through_the_shared_codec() {
        let s = King { common: Common { b1d: true, ..Common::default() }, ..King::default() };
        let mut w = Stream::writer(16);
        let e = encode_king(&s, 0x04 | 0x20, 0, &mut w).unwrap().unwrap();
        assert_eq!(e.written, 0x24);
        let mut r = Stream::reader(w.bytes());
        assert_eq!((r.read_bit(), r.read_bit(), r.read_bit(), r.read_bit()), (false, false, true, true));
        assert_eq!((r.read_bit(), r.read_bit(), r.read_bit()), (false, false, true));
    }
}
