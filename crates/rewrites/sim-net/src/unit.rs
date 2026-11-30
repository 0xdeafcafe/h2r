//! The fields of the unit type (the vtable `0x451b18`: encode `0x9dfc0` at
//! slot 14, decode `0x9e520` at slot 15): the shared object fields
//! ([`crate::object`], bits 0 to 9) and fourteen of its own on a second
//! frame, mask bits 10 to 23.
//!
//! ```text
//!  field  mask bit  body                                                                offsets
//!  f10    0x400     two optional 4-bit values: a bit "is it set", then the value         +0x90, +0x92
//!  f11    0x800     a bit "has an id"; the id as 10 + 4 bits ([`crate::tags::write_entity_id`]),
//!                   then 5 bits                                                         +0x94, +0x98
//!  f12    0x1000    a unit vector, 17 bits ([`crate::quantize`])                         +0x9c
//!  f13    0x2000    5, 3 and 3 bits, each the value + 1                                  +0xa8, +0xaa, +0xab
//!  f14-17 0x4000..  per slot i: a 9-bit code of the id ([`IdList`]), 4 bits of the word + 1   +0xac, +0xb0 (+ 0x10 i)
//!  f18-21 0x40000.. per slot i: 8 bits, 11 bits, a float times 126 in 7 bits             +0xb2, +0xb4, +0xb8 (+ 0x10 i)
//!  f22    0x400000  16 raw bits                                                          +0xec
//!  f23    0x800000  a bit, then two floats times 62 in 6 bits                            +0xee, +0xf0, +0xf4
//! ```
//!
//! The stream interleaves the slots: f14, f18, f15, f19, f16, f20, f17,
//! f21. The encode takes the caller's flag for the position snap (retail's
//! other flag, from the type's slot 33 `0x9bed0`, is false) and, from
//! the entity manager, a gate for f11's id: when the manager is given and
//! `0x99640` says the id's row may not be sent yet ([`row_allows`]), the
//! field is skipped, a zero presence bit and not marked dropped.
//!
//! The decode judges what it read, as the object's does: f10 not both set;
//! f11's value 0 to 31 with an id, -1 without; f12 unit to 1e-3; f13's two
//! 3-bit values not equal unless -1; f14-17's word -1 or 0 to 8; f22's bytes
//! not negative; and the stream not overrun. It reports the verdict.

use crate::frame::Frame;
use crate::object::{self, Object, Refusal};
use crate::player::{Encoded, fit};
use crate::quantize::{self, fistp};
use crate::space::Space;
use crate::stream::Stream;
use crate::tags::{IdWire, read_entity_id, write_id};

/// Number of the unit's own fields (`0x9dfc0` adds 14 to the caller's extra).
pub const FIELDS: u32 = 14;
/// The first of them.
pub const FIRST_FIELD: u32 = 10;
/// An id, a value or a word that is not set.
pub const NONE: u32 = u32::MAX;

/// `0x45e268`: 126.
const SLOT_SCALE: f32 = 126.0;
/// `0x45e264`: 1/126.
const INV_126: f32 = f32::from_bits(0x3c02_0821);
/// `0x45e340`: 62.
const TAIL_SCALE: f32 = 62.0;
/// `0x45e33c`: 1/62.
const INV_62: f32 = f32::from_bits(0x3c84_2108);

/// The sorted list of ids a slot's id is a position in (`[0x4e0350] + 0x3dc`,
/// count at `+0x3d8`; empty when there is no table).
#[derive(Clone, Copy, Debug)]
pub struct IdList<'a>(pub &'a [u32]);

impl IdList<'_> {
    /// `0xaa8e0`: the index of `id` by the binary search `0x13ddd0` with the
    /// comparator `0x122cf0` (`key - element`, as 32 bits), or -1.
    pub fn index(&self, id: u32) -> i32 {
        if id == NONE {
            return -1;
        }
        let (mut base, mut n) = (0usize, self.0.len());
        while n != 0 {
            let mid = base + (n >> 1);
            let c = (id as i32).wrapping_sub(self.0[mid] as i32);
            if c == 0 {
                return mid as i32;
            }
            if c > 0 {
                base = mid + 1;
                n -= 1;
            }
            n >>= 1;
        }
        -1
    }

    /// The decode's lookup (`0x9e788`): the id at `code`, or [`NONE`].
    pub fn at(&self, code: i32) -> u32 {
        usize::try_from(code).ok().and_then(|i| self.0.get(i)).copied().unwrap_or(NONE)
    }
}

/// `0x99640`: whether the entity manager lets id `id` be sent, given its
/// row: `row_id` the id the row holds, `flags` the byte at `rows + index * 8
/// + 0x44` and `state` the word at `+0x2c` of the row's record. The row
///   must hold this id; a row flagged 4 may be sent only in state 3 and
///   without flag 2.
pub fn row_allows(id: u32, row_id: u32, flags: u8, state: u16) -> bool {
    row_id == id && (flags & 4 == 0 || (state == 3 && flags & 2 == 0))
}

/// One of the four slots, by retail offset from `+0xac + 0x10 i`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    /// +0, the id.
    pub id: u32,
    /// +4, -1 to 14 (sent plus one in 4 bits); the decode accepts -1 to 8.
    pub w4: i16,
    /// +6, 8 bits.
    pub w6: i16,
    /// +8, 11 bits.
    pub w8: i16,
    /// +0xc, 0 to 1 in 7 bits.
    pub f0c: f32,
}

impl Default for Slot {
    fn default() -> Self {
        Self { id: NONE, w4: -1, w6: 0, w8: 0, f0c: 0.0 }
    }
}

/// The unit's record: the object's, then its own, by retail offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unit {
    pub object: Object,
    /// +0x90, -1 or 0 to 15.
    pub w90: i16,
    /// +0x92, -1 or 0 to 15.
    pub w92: i16,
    /// +0x94: an entity id or [`NONE`].
    pub id94: u32,
    /// +0x98, 5 bits (-1 with no id).
    pub w98: i16,
    /// +0x9c, a unit vector.
    pub v9c: [f32; 3],
    /// +0xa8: the field less one, -1 to 30.
    pub wa8: i16,
    /// +0xaa: the field less one, -1 to 6.
    pub ba_a: i8,
    /// +0xab: the field less one, -1 to 6.
    pub ba_b: i8,
    /// +0xac, four slots of 0x10.
    pub slots: [Slot; 4],
    /// +0xec, 16 raw bits.
    pub raw_ec: [u8; 2],
    /// +0xee.
    pub b_ee: bool,
    /// +0xf0, 0 to 1.
    pub f_f0: f32,
    /// +0xf4, 0 to 1.
    pub f_f4: f32,
}

impl Default for Unit {
    fn default() -> Self {
        Self {
            object: Object::default(),
            w90: -1,
            w92: -1,
            id94: NONE,
            w98: -1,
            v9c: [0.0; 3],
            wa8: -1,
            ba_a: -1,
            ba_b: -1,
            slots: [Slot::default(); 4],
            raw_ec: [0; 2],
            b_ee: false,
            f_f0: 0.0,
            f_f4: 0.0,
        }
    }
}

/// What the entity manager says about an id (`0x99640` for the row it
/// holds): given only when the caller has a manager.
pub type Gate<'a> = &'a dyn Fn(u32) -> bool;

/// `0x9dfc0`: the object's fields of `requested`'s low ten bits, then the
/// unit's of bits 10 to 23. `extra` is the caller's reserve; `snap` the
/// position flag. `None` if the packet cannot hold the presence bits of
/// either part (retail returns false; the object's fields are then already
/// written).
#[allow(clippy::too_many_arguments)]
pub fn encode(
    u: &Unit,
    requested: u32,
    extra: i32,
    snap: bool,
    gate: Option<Gate<'_>>,
    ids: IdList<'_>,
    space: &Space<'_>,
    w: &mut Stream,
) -> Result<Option<Encoded>, Refusal> {
    encode_with(IdWire::RETAIL, u, requested, extra, snap, gate, ids, space, w)
}

/// [`encode`] with the parent id (f11) on `wire`.
#[allow(clippy::too_many_arguments)]
pub fn encode_with(
    wire: IdWire,
    u: &Unit,
    requested: u32,
    extra: i32,
    snap: bool,
    gate: Option<Gate<'_>>,
    ids: IdList<'_>,
    space: &Space<'_>,
    w: &mut Stream,
) -> Result<Option<Encoded>, Refusal> {
    let reserve = extra + FIELDS as i32;
    let Some(base) = object::encode(&u.object, requested & 0x3ff, reserve, snap, space, w)? else {
        return Ok(None);
    };
    if w.remaining() < reserve {
        return Ok(None);
    }
    let mut f = Frame::new(w, u64::from(requested & 0x00ff_fc00), reserve);
    write_fields(&mut f, wire, u, gate, ids)?;
    Ok(Some(Encoded { written: base.written | f.written as u32, dropped: base.dropped | f.dropped as u32 }))
}

fn write_fields(f: &mut Frame<'_>, wire: IdWire, u: &Unit, gate: Option<Gate<'_>>, ids: IdList<'_>) -> Result<(), Refusal> {
    if f.begin(10) {
        for v in [u.w90, u.w92] {
            f.w.write_bit(v != -1);
            if v != -1 {
                f.w.write_bits(fit("f10", i64::from(v), 16)?, 4);
            }
        }
    }
    f.end();
    if f.begin(11) {
        let id = u.id94;
        if id != NONE && gate.is_some_and(|g| !g(id)) {
            f.skip();
        } else {
            f.w.write_bit(id != NONE);
            if id != NONE {
                write_id(f.w, id, wire);
                f.w.write_bits(fit("f11.w98", i64::from(u.w98), 32)?, 5);
            }
        }
    }
    f.end();
    if f.begin(12) {
        quantize::write(f.w, u.v9c).ok_or(Refusal::NoFace("f12.v9c"))?;
    }
    f.end();
    if f.begin(13) {
        f.w.write_bits(fit("f13.wa8", i64::from(u.wa8) + 1, 32)?, 5);
        f.w.write_bits(fit("f13.ba_a", i64::from(u.ba_a) + 1, 8)?, 3);
        f.w.write_bits(fit("f13.ba_b", i64::from(u.ba_b) + 1, 8)?, 3);
    }
    f.end();
    for i in 0..4 {
        let s = &u.slots[i];
        if f.begin(14 + i as u32) {
            let code = ids.index(s.id);
            f.w.write_bits(fit("f14.id", i64::from(code) + 1, 0x200)?, 9);
            f.w.write_bits(fit("f14.w4", i64::from(s.w4) + 1, 16)?, 4);
        }
        f.end();
        if f.begin(18 + i as u32) {
            f.w.write_bits(fit("f18.w6", i64::from(s.w6), 0x100)?, 8);
            f.w.write_bits(fit("f18.w8", i64::from(s.w8), 0x800)?, 11);
            f.w.write_bits(fistp(s.f0c * SLOT_SCALE) as u32, 7);
        }
        f.end();
    }
    if f.begin(22) {
        f.w.write_raw(&u.raw_ec, 16);
    }
    f.end();
    if f.begin(23) {
        f.w.write_bit(u.b_ee);
        f.w.write_bits(fistp(u.f_f0 * TAIL_SCALE) as u32, 6);
        f.w.write_bits(fistp(u.f_f4 * TAIL_SCALE) as u32, 6);
    }
    f.end();
    Ok(())
}

/// What a decode saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decoded {
    /// The fields present, bits 0 to 23.
    pub mask: u32,
    /// Retail's return value.
    pub good: bool,
}

/// A 6- or 7-bit float: 0 is 0, the top value (`top`) is 1, between
/// `v * inv` (the term `(top - v) * 0` retail adds first is 0).
pub(crate) fn small_float(v: u32, top: u32, inv: f32) -> f32 {
    if v == 0 {
        0.0
    } else if v >= top {
        1.0
    } else {
        (((top - v) as f32 * 0.0) + v as f32) * inv
    }
}

/// `0x9e520`: reads one update into `out`, whose untouched fields keep
/// their values.
pub fn decode(out: &mut Unit, ids: IdList<'_>, space: &Space<'_>, r: &mut Stream) -> Decoded {
    let base = object::decode(&mut out.object, space, r);
    let mut mask = base.mask;
    let mut ok = base.good;
    if r.read_bit() {
        out.w90 = if r.read_bit() { r.read_bits(4) as i16 } else { -1 };
        out.w92 = if r.read_bit() { r.read_bits(4) as i16 } else { -1 };
        // Each value is 4 bits, so within 0 to 16; both set is not allowed.
        ok = ok && (out.w90 == -1 || out.w92 == -1);
        mask |= 0x400;
    }
    if r.read_bit() {
        if r.read_bit() {
            out.id94 = read_entity_id(r);
            out.w98 = r.read_bits(5) as i16;
        } else {
            out.id94 = NONE;
            out.w98 = -1;
        }
        mask |= 0x800;
        ok = ok && if out.id94 != NONE { (0..32).contains(&out.w98) } else { out.w98 == -1 };
    }
    if r.read_bit() {
        match quantize::read(r) {
            Ok(v) => {
                out.v9c = v;
                if ok {
                    ok = unit_length(v);
                }
            }
            Err(_) => ok = false,
        }
        mask |= 0x1000;
    }
    if r.read_bit() {
        out.wa8 = (r.read_bits(5) as i32 - 1) as i16;
        out.ba_a = (r.read_bits(3) as u8).wrapping_sub(1) as i8;
        out.ba_b = (r.read_bits(3) as u8).wrapping_sub(1) as i8;
        mask |= 0x2000;
        if out.ba_a != -1 && out.ba_a == out.ba_b {
            ok = false;
        }
    }
    for i in 0..4 {
        let s = &mut out.slots[i];
        if r.read_bit() {
            s.id = ids.at(r.read_bits(9) as i32 - 1);
            s.w4 = (r.read_bits(4) as i32 - 1) as i16;
            mask |= 1 << (14 + i);
            if ok {
                ok = s.w4 == -1 || (0..9).contains(&s.w4);
            }
        }
        if r.read_bit() {
            s.w6 = r.read_bits(8) as i16;
            s.w8 = r.read_bits(11) as i16;
            s.f0c = small_float(r.read_bits(7), 126, INV_126);
            mask |= 1 << (18 + i);
        }
    }
    if r.read_bit() {
        r.read_raw(16, &mut out.raw_ec);
        mask |= 0x40_0000;
        ok = ok && out.raw_ec.iter().all(|b| (*b as i8) >= 0);
    }
    if r.read_bit() {
        out.b_ee = r.read_bit();
        out.f_f0 = small_float(r.read_bits(6), 62, INV_62);
        out.f_f4 = small_float(r.read_bits(6), 62, INV_62);
        mask |= 0x80_0000;
    }
    Decoded { mask, good: ok && !r.overrun() }
}

/// `0xa0190`: `|x*x + y*y + z*z - 1|` finite and under 1e-3.
fn unit_length(v: [f32; 3]) -> bool {
    let d = (v[0] * v[0] + v[1] * v[1]) + v[2] * v[2] - 1.0;
    d.is_finite() && f32::from_bits(0x3a83_126f) > d.abs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space::Bsp;

    fn one_leaf() -> (Vec<[u8; 8]>, Vec<[f32; 4]>) {
        (vec![[0, 0, 1, 0, 0x80, 1, 0, 0x80]], vec![[0.0, 0.0, 1.0, 0.0]])
    }

    fn space<'a>(n: &'a [[u8; 8]], p: &'a [[f32; 4]]) -> Space<'a> {
        Space { bounds: [[-100.0, 100.0], [-100.0, 100.0], [-50.0, 50.0]], bsp: Bsp { nodes: n, planes: p } }
    }

    const IDS: [u32; 5] = [3, 10, 77, 300, 5000];

    fn sample() -> Unit {
        let up = quantize::normalize([0.2, 0.1, 0.9]);
        let (forward, _) = crate::vector::basis(up);
        Unit {
            object: Object {
                position: [1.0, 2.0, 3.0],
                forward,
                up,
                velocity: [0.0, 4.0, 0.0],
                angular: [0.0; 3],
                f24: 2.0,
                f40: 0.0,
                f48: 1.0,
                ..Object::default()
            },
            w90: 5,
            w92: -1,
            id94: 0x2000_0033,
            w98: 21,
            v9c: quantize::normalize([0.0, 1.0, 1.0]),
            wa8: 12,
            ba_a: 2,
            ba_b: -1,
            slots: [
                Slot { id: 10, w4: 3, w6: 200, w8: 1500, f0c: 0.5 },
                Slot { id: 5000, w4: -1, w6: 1, w8: 2, f0c: 1.0 },
                Slot { id: 99, w4: 0, w6: 3, w8: 4, f0c: 0.0 },
                Slot { id: 3, w4: 8, w6: 5, w8: 6, f0c: 0.25 },
            ],
            raw_ec: [0x12, 0x7f],
            b_ee: true,
            f_f0: 0.5,
            f_f4: 1.0,
        }
    }

    #[test]
    fn the_id_list_finds_ids_by_the_retail_search() {
        let l = IdList(&IDS);
        assert_eq!(IDS.map(|i| l.index(i)), [0, 1, 2, 3, 4]);
        assert_eq!((l.index(4), l.index(NONE), IdList(&[]).index(3)), (-1, -1, -1));
        assert_eq!((l.at(2), l.at(5), l.at(-1)), (77, NONE, NONE));
    }

    #[test]
    fn the_manager_gate_is_the_rows_flags() {
        assert!(row_allows(7, 7, 0, 0));
        assert!(!row_allows(7, 8, 0, 0));
        assert!(!row_allows(7, 7, 4, 1));
        assert!(row_allows(7, 7, 4, 3));
        assert!(!row_allows(7, 7, 6, 3));
    }

    #[test]
    fn what_is_written_is_read_back() {
        let (n, p) = one_leaf();
        let s = space(&n, &p);
        let mut w = Stream::writer(256);
        let u = sample();
        let done = encode(&u, 0x00ff_ffff, 0, false, None, IdList(&IDS), &s, &mut w).unwrap().unwrap();
        assert_eq!(done, Encoded { written: 0x00ff_ffff, dropped: 0 });
        let mut got = Unit::default();
        let d = decode(&mut got, IdList(&IDS), &s, &mut Stream::reader(w.bytes()));
        assert_eq!(d, Decoded { mask: 0x00ff_ffff, good: true });
        assert_eq!((got.w90, got.w92, got.id94, got.w98), (5, -1, 0x2000_0033, 21));
        assert!(got.v9c[1] > 0.69 && got.v9c[2] > 0.69);
        assert_eq!((got.wa8, got.ba_a, got.ba_b), (12, 2, -1));
        // Id 99 is not in the list: it is sent as none and comes back so.
        assert_eq!(got.slots.map(|s| s.id), [10, 5000, NONE, 3]);
        assert_eq!(got.slots.map(|s| (s.w4, s.w6, s.w8)), [(3, 200, 1500), (-1, 1, 2), (0, 3, 4), (8, 5, 6)]);
        assert!((got.slots[0].f0c - 0.5).abs() < 0.005 && got.slots[1].f0c == 1.0);
        assert_eq!((got.raw_ec, got.b_ee), ([0x12, 0x7f], true));
        assert!((got.f_f0 - 0.5).abs() < 0.01 && got.f_f4 == 1.0);
    }

    #[test]
    fn the_widths_are_the_disassemblys() {
        let (n, p) = one_leaf();
        let s = space(&n, &p);
        let u = sample();
        let width = |mask: u32| {
            let mut w = Stream::writer(256);
            encode(&u, mask, 0, false, None, IdList(&IDS), &s, &mut w).unwrap().unwrap();
            w.pos - 24
        };
        assert_eq!(width(0x400), 1 + 4 + 1);
        assert_eq!(width(0x800), 1 + 14 + 5);
        assert_eq!(width(0x1000), 17);
        assert_eq!(width(0x2000), 11);
        assert_eq!(width(0x4000), 13);
        assert_eq!(width(0x40000), 26);
        assert_eq!(width(0x400000), 16);
        assert_eq!(width(0x800000), 1 + 12);
    }

    #[test]
    fn the_slots_interleave_on_the_stream() {
        let (n, p) = one_leaf();
        let s = space(&n, &p);
        let mut u = sample();
        u.slots[0] = Slot { id: 3, w4: 1, w6: 0xff, w8: 0, f0c: 0.0 };
        let mut w = Stream::writer(256);
        // f14, f18 and f15 requested. Ten object presence bits and f10 to f13's four come first.
        encode(&u, 0x4000 | 0x8000 | 0x40000, 0, false, None, IdList(&IDS), &s, &mut w).unwrap();
        let mut r = Stream::reader(w.bytes());
        r.pos = 14;
        assert!(r.read_bit());
        // Slot 0's id (3 is index 0, so code 1) and word (1 + 1), then f18 straight after.
        assert_eq!((r.read_bits(9), r.read_bits(4)), (1, 2));
        assert!(r.read_bit());
        assert_eq!(r.read_bits(8), 0xff);
    }

    #[test]
    fn a_gated_id_is_skipped_without_a_dropped_mark() {
        let (n, p) = one_leaf();
        let s = space(&n, &p);
        let u = sample();
        let deny = |_: u32| false;
        let mut w = Stream::writer(256);
        let done = encode(&u, 0x800 | 0x400, 0, false, Some(&deny), IdList(&IDS), &s, &mut w).unwrap().unwrap();
        assert_eq!(done, Encoded { written: 0x400, dropped: 0 });
        // 24 presence bits and f10's 6.
        assert_eq!(w.pos, 24 + 6);
        let allow = |_: u32| true;
        let mut w = Stream::writer(256);
        let done = encode(&u, 0x800, 0, false, Some(&allow), IdList(&IDS), &s, &mut w).unwrap().unwrap();
        assert_eq!(done.written, 0x800);
        // No id: the gate is not asked.
        let mut none = sample();
        none.id94 = NONE;
        none.w98 = -1;
        let mut w = Stream::writer(256);
        let done = encode(&none, 0x800, 0, false, Some(&deny), IdList(&IDS), &s, &mut w).unwrap().unwrap();
        assert_eq!(done.written, 0x800);
    }

    #[test]
    fn a_packet_without_room_for_the_presence_bits_writes_nothing() {
        let (n, p) = one_leaf();
        let s = space(&n, &p);
        // The object part needs its 10 presence bits and the unit's 14.
        let mut w = Stream::writer(2);
        assert_eq!(encode(&sample(), 0x00ff_ffff, 0, false, None, IdList(&IDS), &s, &mut w).unwrap(), None);
        assert_eq!(w.pos, 0);
    }

    #[test]
    fn the_decode_judges_what_it_read() {
        let (n, p) = one_leaf();
        let s = space(&n, &p);
        // Both optional values set.
        let mut u = sample();
        u.w92 = 4;
        let mut w = Stream::writer(256);
        encode(&u, 0x400, 0, false, None, IdList(&IDS), &s, &mut w).unwrap();
        let d = decode(&mut Unit::default(), IdList(&IDS), &s, &mut Stream::reader(w.bytes()));
        assert_eq!(d, Decoded { mask: 0x400, good: false });
        // Two equal 3-bit values.
        let mut u = sample();
        u.ba_b = 2;
        let mut w = Stream::writer(256);
        encode(&u, 0x2000, 0, false, None, IdList(&IDS), &s, &mut w).unwrap();
        assert!(!decode(&mut Unit::default(), IdList(&IDS), &s, &mut Stream::reader(w.bytes())).good);
        // A slot word past 8.
        let mut u = sample();
        u.slots[3].w4 = 9;
        let mut w = Stream::writer(256);
        encode(&u, 0x20000, 0, false, None, IdList(&IDS), &s, &mut w).unwrap();
        assert!(!decode(&mut Unit::default(), IdList(&IDS), &s, &mut Stream::reader(w.bytes())).good);
        // A negative raw byte.
        let mut u = sample();
        u.raw_ec = [0x80, 0];
        let mut w = Stream::writer(256);
        encode(&u, 0x400000, 0, false, None, IdList(&IDS), &s, &mut w).unwrap();
        assert!(!decode(&mut Unit::default(), IdList(&IDS), &s, &mut Stream::reader(w.bytes())).good);
    }
}
