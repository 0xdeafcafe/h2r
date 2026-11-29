//! The fields the game-type "engine globals" types share: the encode
//! `0xa4ab0` and the decode `0xa4e20`, reached through slots 14 and 15 of
//! `slayer-engine-globals` (type 0, vtable `0x450fa0`, wrappers `0x9a200`
//! and `0x9a230`) and `oddball-engine-globals` (type 2, the same wrappers),
//! which carry nothing else. The other four (`ctf` `0x999f0`/`0x99e10`,
//! `king` `0x9a3a0`/`0x9a530`, `territories` `0x9a6e0`/`0x9a8d0`,
//! `juggernaut` `0x9aad0`/`0x9ac00`) are not read yet; they are expected to
//! add fields after these, so [`Common`] is their first part.
//!
//! ```text
//!  field  mask bit  body                                                   offsets
//!  f0     0x01      8, 9, 8, 8, 8 bits; then, for each set bit i of w2,    +0, +2, +4, +6, +8; +0xa + 2i
//!                   4 bits (must be 0 to 7 on decode)
//!  f1     0x02      2 bits                                                  +0x1c
//!  f2     0x04      1 bit                                                   +0x1d
//!  f3     0x08      5 bits                                                  +0x1e
//!  f4     0x10      16 bits, less one                                       +0x20
//! ```
//!
//! The decode of f0 is judged: it is bad if `w4` has a bit `w0` lacks, `w8`
//! one `w4` lacks, or `w6` one `w8` lacks, and the 4-bit entries stop at the
//! first one outside 0 to 7; later fields are read either way, and the
//! decode reports whether f0 was good.

use crate::frame::Frame;
use crate::player::FieldRange;
use crate::stream::Stream;

/// Number of fields (`0xa4ae4`: the frame is opened with 5).
pub const FIELDS: u32 = 5;

/// The shared record, by retail offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Common {
    /// +0, 8 bits.
    pub w0: u16,
    /// +2, 9 bits: which of the nine entries are sent.
    pub w2: u16,
    /// +4, 8 bits.
    pub w4: u16,
    /// +6, 8 bits.
    pub w6: u16,
    /// +8, 8 bits.
    pub w8: u16,
    /// +0xa, nine entries of 4 bits; -1 when not sent.
    pub wa: [i16; 9],
    /// +0x1c, 2 bits.
    pub b1c: u8,
    /// +0x1d.
    pub b1d: bool,
    /// +0x1e, 5 bits.
    pub w1e: u16,
    /// +0x20: the field less one, so -1 to 65534.
    pub w20: i16,
}

impl Default for Common {
    fn default() -> Self {
        Self { w0: 0, w2: 0, w4: 0, w6: 0, w8: 0, wa: [0; 9], b1c: 0, b1d: false, w1e: 0, w20: 0 }
    }
}

/// What a decode saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decoded {
    /// The fields present.
    pub mask: u32,
    /// f0 was not present or passed its checks (retail's return value).
    pub good: bool,
}

/// `0xa4e20`: reads one update into `out`, whose untouched fields keep
/// their values.
pub fn decode(out: &mut Common, r: &mut Stream) -> Decoded {
    let mut mask = 0;
    let mut good = true;
    if r.read_bit() {
        out.w0 = r.read_bits(8) as u16;
        out.w2 = r.read_bits(9) as u16;
        out.w4 = r.read_bits(8) as u16;
        out.w6 = r.read_bits(8) as u16;
        out.w8 = r.read_bits(8) as u16;
        good = out.w4 & !out.w0 == 0 && out.w8 & !out.w4 == 0 && out.w6 & !out.w8 == 0;
        if good {
            for i in 0..9 {
                if out.w2 >> i & 1 != 0 {
                    let v = r.read_bits(4) as i16;
                    out.wa[i] = v;
                    if !(0..8).contains(&v) {
                        good = false;
                    }
                } else {
                    out.wa[i] = -1;
                }
                if !good {
                    break;
                }
            }
        }
        mask |= 1;
    }
    if r.read_bit() {
        out.b1c = r.read_bits(2) as u8;
        mask |= 2;
    }
    if r.read_bit() {
        out.b1d = r.read_bit();
        mask |= 4;
    }
    if r.read_bit() {
        out.w1e = r.read_bits(5) as u16;
        mask |= 8;
    }
    if r.read_bit() {
        out.w20 = (r.read_bits(16) as i32 - 1) as i16;
        mask |= 0x10;
    }
    Decoded { mask, good }
}

fn fit(field: &'static str, value: i64, limit: i64) -> Result<u32, FieldRange> {
    if !(0..limit).contains(&value) { Err(FieldRange { field, value, limit }) } else { Ok(value as u32) }
}

/// What an encode wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Encoded {
    pub written: u32,
    pub dropped: u32,
}

/// Writes the shared fields of `requested` that fit; the same contract as
/// [`crate::player::encode`] (`0xa4ab0`, whose frame reserve is `extra + 5`).
pub fn encode(s: &Common, requested: u32, extra: i32, w: &mut Stream) -> Result<Option<Encoded>, FieldRange> {
    let reserve = extra + FIELDS as i32;
    if w.remaining() < reserve {
        return Ok(None);
    }
    let mut f = Frame::new(w, u64::from(requested), reserve);
    if f.begin(0) {
        f.w.write_bits(fit("f0.w0", i64::from(s.w0), 0x100)?, 8);
        f.w.write_bits(fit("f0.w2", i64::from(s.w2), 0x200)?, 9);
        f.w.write_bits(fit("f0.w4", i64::from(s.w4), 0x100)?, 8);
        f.w.write_bits(fit("f0.w6", i64::from(s.w6), 0x100)?, 8);
        f.w.write_bits(fit("f0.w8", i64::from(s.w8), 0x100)?, 8);
        for i in 0..9 {
            if s.w2 >> i & 1 != 0 {
                f.w.write_bits(fit("f0.wa", i64::from(s.wa[i]), 16)?, 4);
            }
        }
    }
    f.end();
    if f.begin(1) {
        f.w.write_bits(fit("f1.b1c", i64::from(s.b1c), 4)?, 2);
    }
    f.end();
    if f.begin(2) {
        f.w.write_bit(s.b1d);
    }
    f.end();
    if f.begin(3) {
        f.w.write_bits(fit("f3.w1e", i64::from(s.w1e), 0x20)?, 5);
    }
    f.end();
    if f.begin(4) {
        f.w.write_bits(fit("f4.w20", i64::from(s.w20) + 1, 0x10000)?, 16);
    }
    f.end();
    Ok(Some(Encoded { written: f.written as u32, dropped: f.dropped as u32 }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Common {
        Common {
            w0: 0xf0,
            w2: 0b1_0000_0101,
            w4: 0x30,
            w6: 0x10,
            w8: 0x30,
            wa: [3, -1, 7, -1, -1, -1, -1, -1, 0],
            b1c: 2,
            b1d: true,
            w1e: 19,
            w20: 1234,
        }
    }

    #[test]
    fn the_shared_fields_round_trip() {
        let s = sample();
        let mut w = Stream::writer(32);
        let e = encode(&s, 0x1f, 0, &mut w).unwrap().unwrap();
        assert_eq!((e.written, e.dropped), (0x1f, 0));
        let mut got = Common::default();
        let d = decode(&mut got, &mut Stream::reader(w.bytes()));
        assert_eq!(d, Decoded { mask: 0x1f, good: true });
        assert_eq!(got, s);
    }

    #[test]
    fn f0_with_a_bit_w4_has_over_w0_is_bad_but_later_fields_are_read() {
        let mut s = sample();
        s.w4 = 0x0f;
        s.w2 = 0;
        let mut w = Stream::writer(32);
        encode(&s, 0x1f, 0, &mut w).unwrap();
        let mut got = Common::default();
        let d = decode(&mut got, &mut Stream::reader(w.bytes()));
        assert!(!d.good);
        assert_eq!(d.mask, 0x1f);
    }

    #[test]
    fn a_value_past_its_width_is_named() {
        let mut s = sample();
        s.w1e = 40;
        let e = encode(&s, 0x08, 0, &mut Stream::writer(32)).unwrap_err();
        assert_eq!(e.field, "f3.w1e");
    }
}
