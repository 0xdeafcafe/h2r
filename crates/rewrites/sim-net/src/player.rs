//! The fields of entity type 6, `game-engine-player` (its vtable at
//! `0x4514e8`: type `0x9ac70`, name `0x9ac80`, encode slot 14 `0x9b240`,
//! decode slot 15 `0x9b710`, apply slot 16 `0x9b8e0`). An earlier read
//! took these for type 7, `game-engine-statborg` (vtable `0x4516a8`, codec
//! in [`crate::statborg`]). It is the smallest of the types' codecs and shows
//! the frame all of them share: eleven fields, each a presence bit in
//! the stream and then a body, written only if the update's mask asks for
//! it and the packet has room for it and for the presence bits of the
//! fields after it.
//!
//! ```text
//!  field  mask bit  body
//!  f0     0x001     16 bits (+4), then 12 raw bytes (+8)
//!  f1     0x002     a float (+0x14) in 16 bits, 0 to 2
//!  f2     0x004     3 bits (+0)
//!  f3     0x008     1 bit (+0x18)
//!  f4     0x010     a flag (+0x26); if set 3 x 16 bits (+0x28..); then 3 x 16 bits (+0x2e..) and 7 bits (+0x34)
//!  f5     0x020     7 bits, less one (+0x1a)
//!  f6     0x040     5 bits, less one (+0x1c)
//!  f7     0x080     10 bits (+0x20)
//!  f8..10 0x100..   1 bit each (+0x22, +0x23, +0x24)
//! ```
//!
//! The offsets are those of retail's record; the fields keep their offsets
//! as names until the apply side (`0x9b8e0` and the caller) names them.

use crate::stream::Stream;

/// `0x45dc50`: 1/65535 in 32 bits.
const DECODE_STEP: f32 = f32::from_bits(0x3780_0080);
/// `0x45dc0c`: the top of the float's range.
const DECODE_TOP: f32 = 2.0;
/// `0x45df7c`: the encode's scale, 65535 / 2.
const ENCODE_SCALE: f32 = 32767.5;

/// Number of fields, and so of presence bits (`0x9b298`).
pub const FIELDS: u32 = 11;

/// The record, by retail offset.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlayerFields {
    /// +0, 3 bits.
    pub b0: u8,
    /// +4, 16 bits.
    pub d4: u32,
    /// +8, 12 raw bytes.
    pub raw8: [u8; 12],
    /// +0x14.
    pub f14: f32,
    /// +0x18.
    pub b18: bool,
    /// +0x1a: the field less one, so -1 to 126.
    pub w1a: i16,
    /// +0x1c: the field less one, so -1 to 30.
    pub d1c: i32,
    /// +0x20, 10 bits.
    pub w20: u16,
    pub b22: bool,
    pub b23: bool,
    pub b24: bool,
    /// +0x26: whether `w28..w2c` are sent.
    pub b26: bool,
    pub w28: u16,
    pub w2a: u16,
    pub w2c: u16,
    pub w2e: u16,
    pub w30: u16,
    pub w32: u16,
    /// +0x34, 7 bits.
    pub w34: u16,
}

/// A value that does not fit its field. Retail logs it (`0xb66f0`) and
/// writes the low bits anyway; the layer refuses to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldRange {
    pub field: &'static str,
    pub value: i64,
    pub limit: i64,
}

/// `0x9b710`: reads one update into `out`, whose untouched fields keep their
/// values; returns the mask of fields present (retail writes it through an
/// out pointer and returns whether it is not zero).
pub fn decode(out: &mut PlayerFields, r: &mut Stream) -> u32 {
    let mut mask = 0;
    if r.read_bit() {
        out.d4 = r.read_bits(16);
        r.read_raw(96, &mut out.raw8);
        mask |= 1;
    }
    if r.read_bit() {
        let v = r.read_bits(16) as i32;
        out.f14 = if v == 0 {
            0.0
        } else if v >= 0xffff {
            DECODE_TOP
        } else {
            (((0xffff - v) as f32 * 0.0) + v as f32 * DECODE_TOP) * DECODE_STEP
        };
        mask |= 2;
    }
    if r.read_bit() {
        out.b0 = r.read_bits(3) as u8;
        mask |= 4;
    }
    if r.read_bit() {
        out.b18 = r.read_bit();
        mask |= 8;
    }
    if r.read_bit() {
        out.b26 = r.read_bit();
        // Retail zeroes +0x26..+0x36 first; the three words sent only when
        // the flag is set read as zero otherwise.
        out.w28 = 0;
        out.w2a = 0;
        out.w2c = 0;
        if out.b26 {
            out.w28 = r.read_bits(16) as u16;
            out.w2a = r.read_bits(16) as u16;
            out.w2c = r.read_bits(16) as u16;
        }
        out.w2e = r.read_bits(16) as u16;
        out.w30 = r.read_bits(16) as u16;
        out.w32 = r.read_bits(16) as u16;
        out.w34 = r.read_bits(7) as u16;
        mask |= 0x10;
    }
    if r.read_bit() {
        out.w1a = (r.read_bits(7) as i32 - 1) as i16;
        mask |= 0x20;
    }
    if r.read_bit() {
        out.d1c = r.read_bits(5) as i32 - 1;
        mask |= 0x40;
    }
    if r.read_bit() {
        out.w20 = r.read_bits(10) as u16;
        mask |= 0x80;
    }
    if r.read_bit() {
        out.b22 = r.read_bit();
        mask |= 0x100;
    }
    if r.read_bit() {
        out.b23 = r.read_bit();
        mask |= 0x200;
    }
    if r.read_bit() {
        out.b24 = r.read_bit();
        mask |= 0x400;
    }
    mask
}

/// The state retail's field frame keeps while it writes one update
/// (`0xb56e0` begins a field, `0xb5760` ends it).
struct Frame<'a> {
    w: &'a mut Stream,
    requested: u32,
    written: u32,
    dropped: u32,
    /// Bits the fields after this one still need for their presence bits,
    /// plus the caller's extra; falls by one per field.
    reserve: i32,
    field: u32,
}

impl Frame<'_> {
    /// `0xb56e0`: opens field `field`; true if it is requested (the
    /// presence bit is then written, as 1).
    fn begin(&mut self, field: u32) -> bool {
        self.field = field;
        self.w.push_marker();
        let bit = 1 << field;
        if self.requested & bit == 0 {
            return false;
        }
        self.w.write_bit(true);
        self.written |= bit;
        true
    }

    /// `0xb5760`: closes the field. It stays if the packet still has room
    /// for the presence bits to come; else it is taken back out, leaving a
    /// zero presence bit.
    fn end(&mut self) {
        let bit = 1 << self.field;
        if self.written & bit != 0 {
            if self.w.remaining() >= self.reserve {
                self.w.pop_marker();
            } else {
                self.dropped |= bit;
                self.written &= !bit;
                self.w.rollback();
            }
        } else {
            self.w.pop_marker();
        }
        if self.written & bit == 0 {
            self.w.pos += 1;
        }
        self.reserve -= 1;
    }
}

fn fit(field: &'static str, value: i64, limit: i64) -> Result<u32, FieldRange> {
    if !(0..limit).contains(&value) { Err(FieldRange { field, value, limit }) } else { Ok(value as u32) }
}

/// What an encode wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Encoded {
    /// The fields that went in.
    pub written: u32,
    /// The requested fields that did not fit and were taken back.
    pub dropped: u32,
}

/// `0x9b240`: writes the fields of `requested` that fit. `extra` is the
/// caller's reserve (the eighth argument): bits the update must leave free.
/// `None` if the packet cannot hold even the presence bits plus `extra`
/// (retail returns false and writes nothing).
pub fn encode(s: &PlayerFields, requested: u32, extra: i32, w: &mut Stream) -> Result<Option<Encoded>, FieldRange> {
    let reserve = extra + FIELDS as i32;
    if w.remaining() < reserve {
        return Ok(None);
    }
    let mut f = Frame { w, requested, written: 0, dropped: 0, reserve, field: 0 };

    if f.begin(0) {
        let v = fit("f0.d4", i64::from(s.d4), 1 << 16)?;
        f.w.write_bits(v, 16);
        f.w.write_raw(&s.raw8, 96);
    }
    f.end();
    if f.begin(1) {
        // fistp rounds to nearest even.
        let v = (s.f14 * ENCODE_SCALE).round_ties_even() as i32;
        f.w.write_bits(v as u32, 16);
    }
    f.end();
    if f.begin(2) {
        let v = fit("f2.b0", i64::from(s.b0 as i8), 8)?;
        f.w.write_bits(v, 3);
    }
    f.end();
    if f.begin(3) {
        f.w.write_bit(s.b18);
    }
    f.end();
    if f.begin(4) {
        f.w.write_bit(s.b26);
        if s.b26 {
            f.w.write_bits(fit("f4.w28", i64::from(s.w28), 1 << 16)?, 16);
            f.w.write_bits(fit("f4.w2a", i64::from(s.w2a), 1 << 16)?, 16);
            f.w.write_bits(fit("f4.w2c", i64::from(s.w2c), 1 << 16)?, 16);
        }
        f.w.write_bits(fit("f4.w2e", i64::from(s.w2e), 1 << 16)?, 16);
        f.w.write_bits(fit("f4.w30", i64::from(s.w30), 1 << 16)?, 16);
        f.w.write_bits(fit("f4.w32", i64::from(s.w32), 1 << 16)?, 16);
        f.w.write_bits(fit("f4.w34", i64::from(s.w34), 0x80)?, 7);
    }
    f.end();
    if f.begin(5) {
        f.w.write_bits(fit("f5.w1a", i64::from(s.w1a) + 1, 0x80)?, 7);
    }
    f.end();
    if f.begin(6) {
        f.w.write_bits(fit("f6.d1c", i64::from(s.d1c) + 1, 0x20)?, 5);
    }
    f.end();
    if f.begin(7) {
        f.w.write_bits(fit("f7.w20", i64::from(s.w20), 0x400)?, 10);
    }
    f.end();
    for (field, bit) in [(8, s.b22), (9, s.b23), (10, s.b24)] {
        if f.begin(field) {
            f.w.write_bit(bit);
        }
        f.end();
    }
    Ok(Some(Encoded { written: f.written, dropped: f.dropped }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> PlayerFields {
        PlayerFields {
            b0: 5,
            d4: 0x1234,
            raw8: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12],
            f14: 1.0,
            b18: true,
            w1a: 40,
            d1c: 17,
            w20: 700,
            b22: true,
            b23: false,
            b24: true,
            b26: true,
            w28: 11,
            w2a: 22,
            w2c: 33,
            w2e: 44,
            w30: 55,
            w32: 66,
            w34: 99,
        }
    }

    #[test]
    fn what_is_written_is_read_back() {
        let s = sample();
        let mut w = Stream::writer(64);
        let done = encode(&s, 0x7ff, 0, &mut w).unwrap().unwrap();
        assert_eq!(done, Encoded { written: 0x7ff, dropped: 0 });
        let mut got = PlayerFields::default();
        let mask = decode(&mut got, &mut Stream::reader(w.bytes()));
        assert_eq!(mask, 0x7ff);
        assert!((got.f14 - 1.0).abs() < 1e-4);
        assert_eq!(PlayerFields { f14: 1.0, ..got }, s);
    }

    #[test]
    fn only_the_requested_fields_are_sent() {
        let mut w = Stream::writer(64);
        let done = encode(&sample(), 0x28, 0, &mut w).unwrap().unwrap();
        assert_eq!(done.written, 0x28);
        let mut got = PlayerFields::default();
        assert_eq!(decode(&mut got, &mut Stream::reader(w.bytes())), 0x28);
        assert_eq!((got.b18, got.w1a), (true, 40));
        // 11 presence bits and the bodies of f3 (1) and f5 (7).
        assert_eq!(w.pos, 11 + 1 + 7);
    }

    #[test]
    fn a_field_that_leaves_no_room_for_the_rest_is_taken_back() {
        // 12 bytes: f0 needs 1 + 16 + 96 bits and does not fit with the other presence bits.
        let mut w = Stream::writer(12);
        let done = encode(&sample(), 0x009, 0, &mut w).unwrap().unwrap();
        assert_eq!(done, Encoded { written: 0x008, dropped: 0x001 });
        assert_eq!(w.pos, 11 + 1);
    }

    #[test]
    fn a_packet_without_room_for_the_presence_bits_writes_nothing() {
        let mut w = Stream::writer(1);
        assert_eq!(encode(&sample(), 0x7ff, 0, &mut w).unwrap(), None);
        assert_eq!(w.pos, 0);
    }

    #[test]
    fn a_value_past_its_width_is_refused() {
        let mut s = sample();
        s.w20 = 1024;
        let err = encode(&s, 0x80, 0, &mut Stream::writer(64)).unwrap_err();
        assert_eq!(err, FieldRange { field: "f7.w20", value: 1024, limit: 0x400 });
    }
}
