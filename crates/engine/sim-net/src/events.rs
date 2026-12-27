//! The 26 event types' codecs (the event half of the type table the routine
//! at `0x82240` fills; docs/live/actor-net/notes/ai-networking.md lists them). An event
//! is a payload record: its encode (vtable slot 9) writes the payload to a
//! stream, its decode (slot 10) reads one into a record and says whether the
//! values are acceptable. There is no mask or frame: every field goes out.
//!
//! ```text
//!  #   event                      encode   decode
//!  0   damage aftermath           0x9bf30  0x9c350
//!  1   damage section response    0x9c830  0x9c8e0
//!  2   breakable surface damage   0x9ca90  0x9cbc0
//!  3   projectile attached        0xa1410  0xa14d0
//!  4   projectile effect          0xa1670  0xa1700
//!  5   projectile impact effect   0xa18c0  0xa1960
//!  6   impact effect on an object 0xa1ba0  0xa1cc0
//!  7   game engine event          0xa5210  0xa5570
//!  8, 11, 24  unit boards, exits, enters a vehicle   0x9ef50  0x9ec30
//!  9   unit pickup                0x9feb0  0x9ff20
//!  10  weapon effect              0xa3600  0xa3660
//!  12  weapon fire                0xa28e0  0xa2a80
//!  13, 19, 21  reload, vehicle flip, device touch    0x2dae30 (writes nothing)  0xa4870 (true)
//!  14  grenade throw starts       0x9f1f0  0x9f240   (slot widened to 2 bits, below)
//!  15  melee starts               0x9fa40  0x9fa90
//!  16  weapon pickup              0xa32d0  0xa33b0
//!  17, 18  weapon put away, drop  0xa2f80  0xa3010
//!  20  vehicle trick              0x9fd40  0x9fd90
//!  22  grenade release            0x9f3a0  0x9f410   (slot widened to 2 bits, below)
//!  23  melee damage               0x9f5c0  0x9f780
//!  25  request to boot a player   0xa57a0  0xa5820
//! ```
//!
//! A value past its field's width is logged and its low bits go out
//! ([`crate::range`]). An entity id is the 9-bit position in the sorted id
//! list plus one (`0xaa8e0`); a decode that finds no such id stores
//! [`NONE`]. A direction is the 17-bit code (`0x194bc0`, `0x24f6b0`).
//!
//! Retail's direction decode does not refuse a face past its table of 20; it
//! reads what lies after the table and accepts the event. Reading that is not
//! possible here, so a decode sets [`Decoded::bad_face`], leaves the vector
//! zero, and reads on; the caller refuses the event.

use crate::aim::{self, Aim};
use crate::object::Refusal;
use crate::quantize::{self, fistp};
use crate::range::low_bits;
use crate::space::{Bsp, Space};
use crate::stream::Stream;
use crate::tags::{read_entity_id, write_entity_id};
use crate::unit::{IdList, small_float};
use crate::vector::DEFAULT_UP;

/// No entity.
pub const NONE: u32 = u32::MAX;

/// What the codecs need of the world: the sorted id list, and the position
/// grid's bounds and leaf tree.
#[derive(Clone, Copy, Debug)]
pub struct Ctx<'a> {
    pub ids: IdList<'a>,
    pub space: &'a Space<'a>,
}

/// A decode's verdict.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Decoded {
    /// Retail's answer: the values are acceptable.
    pub good: bool,
    /// A direction named a face past retail's table of 20 (see the module).
    pub bad_face: bool,
}

impl Decoded {
    fn good() -> Self {
        Self { good: true, bad_face: false }
    }
}

// The pieces.

fn put(w: &mut Stream, field: &'static str, value: i64, limit: i64, bits: u32) {
    w.write_bits(low_bits(field, value, limit), bits);
}

/// `0xaa8e0`.
fn put_id(w: &mut Stream, ids: IdList<'_>, id: u32) {
    put(w, "event.id", i64::from(ids.index(id)) + 1, 0x200, 9);
}

fn get_id(r: &mut Stream, ids: IdList<'_>) -> u32 {
    ids.at(r.read_bits(9) as i32 - 1)
}

/// `0x194bc0`.
fn put_dir(w: &mut Stream, v: [f32; 3], field: &'static str) -> Result<(), Refusal> {
    quantize::write(w, v).map(|_| ()).ok_or(Refusal::NoFace(field))
}

/// `0x24f6b0` on 17 bits.
fn get_dir(r: &mut Stream, d: &mut Decoded) -> [f32; 3] {
    quantize::read(r).unwrap_or_else(|_| {
        d.bad_face = true;
        [0.0; 3]
    })
}

/// `0x440214`: the muzzle offset's grid, 10 either way on every axis.
fn offset_space() -> Space<'static> {
    Space { bounds: [[-10.0, 10.0]; 3], bsp: Bsp { nodes: &[], planes: &[] } }
}

/// `0x86f10`.
fn put_offset(w: &mut Stream, p: [f32; 3], bits: u32) {
    for c in offset_space().quantize(p, bits) {
        w.write_bits(c as u32, bits);
    }
}

/// A fraction of `bits` bits: 0 is 0, the top value is `k`, between
/// `v * k * inv` (retail adds `(top - v) * 0` first).
fn scaled(v: u32, bits: u32, k: f32, inv: f32) -> f32 {
    let top = (1u32 << bits) - 1;
    if v == 0 {
        0.0
    } else if v >= top {
        k
    } else {
        (((top - v) as f32 * 0.0) + v as f32 * k) * inv
    }
}

fn sub1(r: &mut Stream, bits: u32) -> i32 {
    r.read_bits(bits) as i32 - 1
}

/// `0x45e268`: 126.
const SCALE_126: f32 = 126.0;
/// `0x45e264`: 1/126.
const INV_126: f32 = f32::from_bits(0x3c02_0821);

// 0: damage aftermath.

/// Event 0 (payload `0x38`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DamageAftermath {
    /// +0, an entity id.
    pub id: u32,
    /// +4, set to 0 by the decode.
    pub d4: u32,
    /// +8, -1 to 30.
    pub w8: i16,
    /// +0xa, whether a direction follows.
    pub has_dir: u8,
    /// +0xc, read only with `has_dir`; else 0.
    pub dir: [f32; 3],
    /// +0x18, 0 to 2 (5 bits, read back as v * 2 / 31).
    pub f18: f32,
    /// +0x1c, as +0x18.
    pub f1c: f32,
    /// +0x20, bits 1 to 6, 7 and 9 go out.
    pub flags: u32,
    /// +0x24, 6 bits times 21; read back as v * 3 / 63.
    pub f24: f32,
    /// +0x28, 7 bits times 127/9; read back as v * 9 / 127.
    pub f28: f32,
    /// +0x2c, -1 to 14.
    pub w2c: i16,
    /// +0x2e, -1 to 254.
    pub w2e: i16,
    /// +0x30, 0 to 7.
    pub d30: u32,
    /// +0x34.
    pub b34: u8,
}

/// The bits of `flags` the event carries, in order.
const AFTERMATH_FLAGS: [u32; 8] = [1, 2, 3, 4, 5, 6, 9, 7];

/// `0x9bf30`.
pub fn encode_damage_aftermath(e: &DamageAftermath, c: &Ctx<'_>, w: &mut Stream) -> Result<(), Refusal> {
    put_id(w, c.ids, e.id);
    put(w, "aftermath.w8", i64::from(e.w8) + 1, 0x20, 5);
    w.write_bit(e.has_dir != 0);
    if e.has_dir != 0 {
        put_dir(w, e.dir, "aftermath.dir")?;
    }
    // Both multiplies in 0x9bf30 read 0x45e0d0 (0x41780000).
    const SCALE: f32 = 31.0 / 2.0;
    w.write_bits(fistp(e.f18 * SCALE) as u32, 5);
    w.write_bits(fistp(e.f1c * SCALE) as u32, 5);
    for bit in AFTERMATH_FLAGS {
        w.write_bit(e.flags >> bit & 1 != 0);
    }
    w.write_bits(fistp(e.f28 * f32::from_bits(0x4161_c71c)) as u32, 7);
    w.write_bits(fistp(e.f24 * 21.0) as u32, 6);
    put(w, "aftermath.w2c", i64::from(e.w2c) + 1, 0x10, 4);
    put(w, "aftermath.w2e", i64::from(e.w2e) + 1, 0x100, 8);
    put(w, "aftermath.d30", i64::from(e.d30), 8, 3);
    put(w, "aftermath.b34", i64::from(e.b34), 0x100, 8);
    Ok(())
}

/// `0x9c350`: always acceptable.
pub fn decode_damage_aftermath(out: &mut DamageAftermath, c: &Ctx<'_>, r: &mut Stream) -> Decoded {
    let mut d = Decoded::good();
    out.id = get_id(r, c.ids);
    out.w8 = sub1(r, 5) as i16;
    out.d4 = 0;
    out.has_dir = u8::from(r.read_bit());
    out.dir = if out.has_dir != 0 { get_dir(r, &mut d) } else { [0.0; 3] };
    let inv5 = f32::from_bits(0x3d04_2108);
    out.f18 = scaled(r.read_bits(5), 5, 2.0, inv5);
    out.f1c = scaled(r.read_bits(5), 5, 2.0, inv5);
    out.flags = 0;
    for bit in AFTERMATH_FLAGS {
        if r.read_bit() {
            out.flags |= 1 << bit;
        }
    }
    out.f28 = scaled(r.read_bits(7), 7, 9.0, f32::from_bits(0x3c01_0204));
    out.f24 = scaled(r.read_bits(6), 6, 3.0, f32::from_bits(0x3c82_0821));
    out.w2c = sub1(r, 4) as i16;
    out.w2e = sub1(r, 8) as i16;
    out.d30 = r.read_bits(3);
    out.b34 = r.read_bits(8) as u8;
    d
}

// 1: damage section response.

/// Event 1 (payload `0xc`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DamageSection {
    /// 4 bits.
    pub a: u32,
    /// 4 bits.
    pub b: u32,
    /// 1 bit.
    pub c: u32,
}

/// `0x9c830`.
pub fn encode_damage_section(e: &DamageSection, w: &mut Stream) {
    put(w, "section.a", i64::from(e.a), 0x10, 4);
    put(w, "section.b", i64::from(e.b), 0x10, 4);
    put(w, "section.c", i64::from(e.c), 2, 1);
}

/// `0x9c8e0`: always acceptable.
pub fn decode_damage_section(out: &mut DamageSection, r: &mut Stream) -> Decoded {
    out.a = r.read_bits(4);
    out.b = r.read_bits(4);
    out.c = r.read_bits(1);
    Decoded::good()
}

// 2: breakable surface damage.

/// Event 2 (payload `0x34`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BreakableDamage {
    /// +0, -1 to 1022.
    pub a: i32,
    /// +4, -1 to 254.
    pub b: i32,
    /// +8, -1 to 131070.
    pub c: i32,
    /// +0xc, 64 raw bits.
    pub raw: [u8; 8],
    /// +0x14; a direction follows when it is 0.
    pub b14: u8,
    /// +0x18, read when `b14` is 0, else (0, 0, 1).
    pub dir: [f32; 3],
    /// +0x24, 13 bits an axis, not snapped.
    pub pos: [f32; 3],
    /// +0x30, an entity id.
    pub id: u32,
}

/// `0x9ca90`.
pub fn encode_breakable_damage(e: &BreakableDamage, c: &Ctx<'_>, w: &mut Stream) -> Result<(), Refusal> {
    put(w, "breakable.a", i64::from(e.a.wrapping_add(1)), 0x400, 10);
    put(w, "breakable.b", i64::from(e.b.wrapping_add(1)), 0x100, 8);
    put(w, "breakable.c", i64::from(e.c.wrapping_add(1)), 0x2_0000, 17);
    w.write_raw(&e.raw, 64);
    w.write_bit(e.b14 != 0);
    if e.b14 == 0 {
        put_dir(w, e.dir, "breakable.dir")?;
    }
    c.space.write_position(w, e.pos, 13, false);
    put_id(w, c.ids, e.id);
    Ok(())
}

/// `0x9cbc0`: always acceptable.
pub fn decode_breakable_damage(out: &mut BreakableDamage, c: &Ctx<'_>, r: &mut Stream) -> Decoded {
    let mut d = Decoded::good();
    out.a = sub1(r, 10);
    out.b = sub1(r, 8);
    out.c = sub1(r, 17);
    r.read_raw(64, &mut out.raw);
    out.b14 = u8::from(r.read_bit());
    out.dir = if out.b14 == 0 { get_dir(r, &mut d) } else { DEFAULT_UP };
    out.pos = c.space.read_position(r, 13);
    out.id = get_id(r, c.ids);
    d
}

// 3: projectile attached.

/// Event 3 (payload `0x18`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProjectileAttached {
    /// +0.
    pub b0: u8,
    /// +2, 0 to 255 when `b0` is set; else -1.
    pub w2: i16,
    /// +4, 13 bits an axis, not snapped.
    pub pos: [f32; 3],
    /// +0x10, 64 raw bits.
    pub raw: [u8; 8],
}

/// `0xa1410`.
pub fn encode_projectile_attached(e: &ProjectileAttached, c: &Ctx<'_>, w: &mut Stream) {
    w.write_bit(e.b0 != 0);
    if e.b0 != 0 {
        put(w, "attached.w2", i64::from(e.w2), 0x100, 8);
    }
    c.space.write_position(w, e.pos, 13, false);
    w.write_raw(&e.raw, 64);
}

/// `0xa14d0`: always acceptable.
pub fn decode_projectile_attached(out: &mut ProjectileAttached, c: &Ctx<'_>, r: &mut Stream) -> Decoded {
    out.b0 = u8::from(r.read_bit());
    out.w2 = if out.b0 != 0 { r.read_bits(8) as i16 } else { -1 };
    out.pos = c.space.read_position(r, 13);
    r.read_raw(64, &mut out.raw);
    Decoded::good()
}

// 4: projectile effect.

/// Event 4 (payload `0x30`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProjectileEffect {
    /// +0, an entity id.
    pub id: u32,
    /// +4, 12 bits an axis, snapped.
    pub pos: [f32; 3],
    /// +0x10.
    pub dir: [f32; 3],
    /// +0x1c, 4 bits; bit 2 says a second direction follows.
    pub flags: u32,
    /// +0x20, read with flag 4, else (0, 0, 1).
    pub dir2: [f32; 3],
    /// +0x2c, 16 raw bits with flag 4, else `0xffff`.
    pub raw: [u8; 2],
}

/// `0xa1670`.
pub fn encode_projectile_effect(e: &ProjectileEffect, c: &Ctx<'_>, w: &mut Stream) -> Result<(), Refusal> {
    put(w, "effect.flags", i64::from(e.flags), 0x10, 4);
    put_id(w, c.ids, e.id);
    c.space.write_position(w, e.pos, 12, true);
    put_dir(w, e.dir, "effect.dir")?;
    if e.flags & 4 != 0 {
        w.write_raw(&e.raw, 16);
        put_dir(w, e.dir2, "effect.dir2")?;
    }
    Ok(())
}

/// `0xa1700`: always acceptable.
pub fn decode_projectile_effect(out: &mut ProjectileEffect, c: &Ctx<'_>, r: &mut Stream) -> Decoded {
    let mut d = Decoded::good();
    out.flags = r.read_bits(4);
    out.id = get_id(r, c.ids);
    out.pos = c.space.read_position(r, 12);
    out.dir = get_dir(r, &mut d);
    if out.flags & 4 != 0 {
        r.read_raw(16, &mut out.raw);
        out.dir2 = get_dir(r, &mut d);
    } else {
        out.raw = [0xff, 0xff];
        out.dir2 = DEFAULT_UP;
    }
    d
}

// 5 and 6: projectile impact effect, and on an object.

/// Event 5 (payload `0x34`); event 6 adds [`ImpactOnObject`]'s fields.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Impact {
    /// +0, an entity id.
    pub id: u32,
    /// +4, 0 to 1 in 7 bits times 126.
    pub f4: f32,
    /// +8, as +4.
    pub f8: f32,
    /// +0xc.
    pub dir: [f32; 3],
    /// +0x18, 12 bits an axis, snapped.
    pub pos: [f32; 3],
    /// +0x24.
    pub dir2: [f32; 3],
    /// +0x30, 16 raw bits.
    pub raw: [u8; 2],
}

fn encode_impact_body(e: &Impact, c: &Ctx<'_>, w: &mut Stream) -> Result<(), Refusal> {
    put_id(w, c.ids, e.id);
    w.write_bits(fistp(e.f4 * SCALE_126) as u32, 7);
    w.write_bits(fistp(e.f8 * SCALE_126) as u32, 7);
    put_dir(w, e.dir, "impact.dir")?;
    c.space.write_position(w, e.pos, 12, true);
    put_dir(w, e.dir2, "impact.dir2")?;
    w.write_raw(&e.raw, 16);
    Ok(())
}

fn decode_impact_body(out: &mut Impact, c: &Ctx<'_>, r: &mut Stream, d: &mut Decoded) {
    out.id = get_id(r, c.ids);
    out.f4 = small_float(r.read_bits(7), 126, INV_126);
    out.f8 = small_float(r.read_bits(7), 126, INV_126);
    out.dir = get_dir(r, d);
    out.pos = c.space.read_position(r, 12);
    out.dir2 = get_dir(r, d);
    r.read_raw(16, &mut out.raw);
}

/// `0xa18c0`.
pub fn encode_impact(e: &Impact, c: &Ctx<'_>, w: &mut Stream) -> Result<(), Refusal> {
    encode_impact_body(e, c, w)
}

/// `0xa1960`: always acceptable.
pub fn decode_impact(out: &mut Impact, c: &Ctx<'_>, r: &mut Stream) -> Decoded {
    let mut d = Decoded::good();
    decode_impact_body(out, c, r, &mut d);
    d
}

/// Event 6 (payload `0x3c`): the impact, a value and a flag.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ImpactOnObject {
    pub impact: Impact,
    /// +0x34.
    pub b34: u8,
    /// +0x38, 8 bits.
    pub d38: u32,
}

/// `0xa1ba0`.
pub fn encode_impact_on_object(e: &ImpactOnObject, c: &Ctx<'_>, w: &mut Stream) -> Result<(), Refusal> {
    encode_impact_body(&e.impact, c, w)?;
    put(w, "impact.d38", i64::from(e.d38), 0x100, 8);
    w.write_bit(e.b34 != 0);
    Ok(())
}

/// `0xa1cc0`: always acceptable.
pub fn decode_impact_on_object(out: &mut ImpactOnObject, c: &Ctx<'_>, r: &mut Stream) -> Decoded {
    let mut d = Decoded::good();
    decode_impact_body(&mut out.impact, c, r, &mut d);
    out.d38 = r.read_bits(8);
    out.b34 = u8::from(r.read_bit());
    d
}

// 7: game engine event.

/// Event 7 (payload `0x24`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GameEngineEvent {
    /// +0, 4 bits.
    pub kind: u32,
    /// +4, 6 bits.
    pub d4: u32,
    /// +8, +0xc, +0x10, +0x14, +0x18: 4 bits each, or -1 for none.
    pub slots: [i32; 5],
    /// +0x1c: 0 and 1 are a bit each, any other value is 32 bits.
    pub d1c: u32,
    /// +0x20, -1 to 14; with kind 9.
    pub w20: i16,
}

/// `0xa5210`.
pub fn encode_game_engine_event(e: &GameEngineEvent, w: &mut Stream) {
    put(w, "engine.kind", i64::from(e.kind), 0x10, 4);
    put(w, "engine.d4", i64::from(e.d4), 0x40, 6);
    for s in e.slots {
        w.write_bit(s == -1);
        if s != -1 {
            put(w, "engine.slot", i64::from(s as u32), 0x10, 4);
        }
    }
    w.write_bit(e.d1c == 0);
    if e.d1c != 0 {
        w.write_bit(e.d1c == 1);
        if e.d1c != 1 {
            w.write_bits(e.d1c, 32);
        }
    }
    if e.kind == 9 {
        put(w, "engine.w20", i64::from(e.w20) + 1, 0x10, 4);
    }
}

/// `0xa5570`: always acceptable.
pub fn decode_game_engine_event(out: &mut GameEngineEvent, r: &mut Stream) -> Decoded {
    out.kind = r.read_bits(4);
    out.d4 = r.read_bits(6);
    for s in &mut out.slots {
        *s = -1;
        if !r.read_bit() {
            *s = r.read_bits(4) as i32;
        }
    }
    out.d1c = 0;
    if !r.read_bit() {
        out.d1c = 1;
        if !r.read_bit() {
            out.d1c = r.read_bits(32);
        }
    }
    // `0xa5640`: any other kind clears the word.
    out.w20 = if out.kind == 9 { sub1(r, 4) as i16 } else { 0 };
    Decoded::good()
}

// 8, 11, 24: a unit and a vehicle.

/// Events 8, 11 and 24 (payload 4): a seat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VehicleSeat {
    /// 5 bits.
    pub seat: u32,
}

/// `0x9ef50`.
pub fn encode_vehicle_seat(e: &VehicleSeat, w: &mut Stream) {
    put(w, "seat.seat", i64::from(e.seat), 0x20, 5);
}

/// `0x9ec30`: always acceptable.
pub fn decode_vehicle_seat(out: &mut VehicleSeat, r: &mut Stream) -> Decoded {
    out.seat = r.read_bits(5);
    Decoded::good()
}

// 9: unit pickup.

/// Event 9 (payload `0xc`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UnitPickup {
    /// +0, 3 bits.
    pub w0: i16,
    /// +4, an entity id.
    pub id: u32,
    /// +8, 16 raw bits, with `w0` 1.
    pub raw: [u8; 2],
}

/// `0x9feb0`.
pub fn encode_unit_pickup(e: &UnitPickup, c: &Ctx<'_>, w: &mut Stream) {
    put(w, "pickup.w0", i64::from(e.w0), 8, 3);
    put_id(w, c.ids, e.id);
    if e.w0 == 1 {
        w.write_raw(&e.raw, 16);
    }
}

/// `0x9ff20`: always acceptable.
pub fn decode_unit_pickup(out: &mut UnitPickup, c: &Ctx<'_>, r: &mut Stream) -> Decoded {
    out.w0 = r.read_bits(3) as i16;
    out.id = get_id(r, c.ids);
    if out.w0 == 1 {
        r.read_raw(16, &mut out.raw);
    }
    Decoded::good()
}

// 10: weapon effect.

/// Event 10 (payload `0x10`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeaponEffect {
    /// +0, 1 bit.
    pub d0: u32,
    /// +4, 12 bits an axis, snapped.
    pub pos: [f32; 3],
}

/// `0xa3600`.
pub fn encode_weapon_effect(e: &WeaponEffect, c: &Ctx<'_>, w: &mut Stream) {
    put(w, "weapon_effect.d0", i64::from(e.d0), 2, 1);
    c.space.write_position(w, e.pos, 12, true);
}

/// `0xa3660`: acceptable when the value is 0 or 1.
pub fn decode_weapon_effect(out: &mut WeaponEffect, c: &Ctx<'_>, r: &mut Stream) -> Decoded {
    out.d0 = r.read_bits(1);
    out.pos = c.space.read_position(r, 12);
    Decoded { good: out.d0 <= 1, bad_face: false }
}

// 12: weapon fire.

/// Event 12 (payload `0x44`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeaponFire {
    /// +0, -1 to 6.
    pub d0: i32,
    /// +4, an entity id.
    pub id: u32,
    /// +8, 1 bit.
    pub d8: u32,
    /// +0xc; a muzzle record follows.
    pub b0c: u8,
    /// +0xe, 8 bits, with `b0c`.
    pub w0e: i16,
    /// +0x10, 12 bits an axis on the offset grid, with `b0c`.
    pub offset: [f32; 3],
    /// +0x1c.
    pub dir: [f32; 3],
    /// +0x28.
    pub aim: Aim,
    /// +0x38; an entity follows.
    pub b38: u8,
    /// +0x3c, an entity id (10 and 4 bits), with `b38`.
    pub entity: u32,
    /// +0x40, 5 bits, with `b38`.
    pub d40: u32,
}

/// `0xa28e0`.
pub fn encode_weapon_fire(e: &WeaponFire, c: &Ctx<'_>, w: &mut Stream) -> Result<(), Refusal> {
    put(w, "fire.d0", i64::from(e.d0.wrapping_add(1)), 8, 3);
    put_id(w, c.ids, e.id);
    put(w, "fire.d8", i64::from(e.d8), 2, 1);
    w.write_bit(e.b0c != 0);
    if e.b0c != 0 {
        put(w, "fire.w0e", i64::from(e.w0e), 0x100, 8);
        put_offset(w, e.offset, 12);
    }
    aim::write(w, &e.aim);
    put_dir(w, e.dir, "fire.dir")?;
    w.write_bit(e.b38 != 0);
    if e.b38 != 0 {
        put(w, "fire.d40", i64::from(e.d40), 0x20, 5);
        write_entity_id(w, e.entity);
    }
    Ok(())
}

/// `0xa2a80`: acceptable when `d0` is -1 or 0 to 3, `d8` is 0 or 1 and the
/// aim is.
pub fn decode_weapon_fire(out: &mut WeaponFire, c: &Ctx<'_>, r: &mut Stream) -> Decoded {
    let mut d = Decoded::good();
    out.d0 = sub1(r, 3);
    d.good &= out.d0 == -1 || (0..4).contains(&out.d0);
    out.id = get_id(r, c.ids);
    out.d8 = r.read_bits(1);
    d.good &= out.d8 <= 1;
    out.b0c = u8::from(r.read_bit());
    if out.b0c != 0 {
        out.w0e = r.read_bits(8) as i16;
        out.offset = offset_space().read_position(r, 12);
    }
    let (aim, aim_ok) = aim::read(r);
    out.aim = aim;
    d.good &= aim_ok;
    out.dir = get_dir(r, &mut d);
    out.b38 = u8::from(r.read_bit());
    if out.b38 != 0 {
        out.d40 = r.read_bits(5);
        out.entity = read_entity_id(r);
    }
    d
}

// 13, 19, 21: events with no payload.

/// `0x2dae30`: reload, vehicle flip and device touch write nothing.
pub fn encode_empty(_w: &mut Stream) {}

/// `0xa4870`: and read nothing; always acceptable.
pub fn decode_empty(_r: &mut Stream) -> Decoded {
    Decoded::good()
}

// 14: grenade throw starts.

/// Event 14 (payload 2).
///
/// The grenade slot: Halo 2's `0x9f1f0` sends one bit (two slots); the field
/// is two bits for every match so Halo 3's four slots fit
/// (docs/games/h3/weapon-sim.md, choice 6). Slots 0 and 1 keep their values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GrenadeStart {
    /// 2 bits.
    pub w0: i16,
}

/// `0x9f1f0`, with the slot widened to two bits.
pub fn encode_grenade_start(e: &GrenadeStart, w: &mut Stream) {
    put(w, "grenade_start.w0", i64::from(e.w0), 4, 2);
}

/// `0x9f240`, widened: every two-bit value is acceptable (a slot with no
/// grenades in the match is the unit's to refuse).
pub fn decode_grenade_start(out: &mut GrenadeStart, r: &mut Stream) -> Decoded {
    out.w0 = r.read_bits(2) as i16;
    Decoded { good: (0..4).contains(&out.w0), bad_face: false }
}

// 15: melee starts.

/// Event 15 (payload 2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeleeStart {
    /// 2 bits.
    pub w0: i16,
}

/// `0x9fa40`.
pub fn encode_melee_start(e: &MeleeStart, w: &mut Stream) {
    put(w, "melee_start.w0", i64::from(e.w0), 4, 2);
}

/// `0x9fa90`: acceptable when the value is 1 or 2.
pub fn decode_melee_start(out: &mut MeleeStart, r: &mut Stream) -> Decoded {
    out.w0 = r.read_bits(2) as i16;
    Decoded { good: (1..3).contains(&out.w0), bad_face: false }
}

// 16: weapon pickup.

/// Event 16 (payload 8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WeaponPickup {
    /// +0, -1 to 30.
    pub w0: i16,
    /// +2, -1 to 6.
    pub b2: i8,
    /// +3, -1 to 6.
    pub b3: i8,
    /// +4, 3 bits.
    pub d4: u32,
}

/// `0xa32d0`.
pub fn encode_weapon_pickup(e: &WeaponPickup, w: &mut Stream) {
    put(w, "weapon_pickup.w0", i64::from(e.w0) + 1, 0x20, 5);
    put(w, "weapon_pickup.b2", i64::from(e.b2) + 1, 8, 3);
    put(w, "weapon_pickup.b3", i64::from(e.b3) + 1, 8, 3);
    put(w, "weapon_pickup.d4", i64::from(e.d4), 8, 3);
}

/// `0xa33b0`: acceptable when the two bytes are -1 or 0 to 3.
pub fn decode_weapon_pickup(out: &mut WeaponPickup, r: &mut Stream) -> Decoded {
    out.w0 = sub1(r, 5) as i16;
    out.b2 = (r.read_bits(3) as u8).wrapping_sub(1) as i8;
    out.b3 = (r.read_bits(3) as u8).wrapping_sub(1) as i8;
    out.d4 = r.read_bits(3);
    let seat = |b: i8| b == -1 || (0..4).contains(&b);
    Decoded { good: seat(out.b2) && seat(out.b3) && out.d4 < 8, bad_face: false }
}

// 17, 18: weapon put away, drop.

/// Events 17 and 18 (payload 8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WeaponStow {
    /// +0, 1 bit.
    pub w0: i16,
    /// +2, 3 bits.
    pub w2: i16,
    /// +4, an entity id.
    pub id: u32,
}

/// `0xa2f80`.
pub fn encode_weapon_stow(e: &WeaponStow, c: &Ctx<'_>, w: &mut Stream) {
    put(w, "stow.w0", i64::from(e.w0), 2, 1);
    put(w, "stow.w2", i64::from(e.w2), 8, 3);
    put_id(w, c.ids, e.id);
}

/// `0xa3010`: acceptable when `w0` is 0 or 1 and `w2` is 0 to 3.
pub fn decode_weapon_stow(out: &mut WeaponStow, c: &Ctx<'_>, r: &mut Stream) -> Decoded {
    out.w0 = r.read_bits(1) as i16;
    out.w2 = r.read_bits(3) as i16;
    out.id = get_id(r, c.ids);
    Decoded { good: (0..2).contains(&out.w0) && (0..4).contains(&out.w2), bad_face: false }
}

// 20: vehicle trick.

/// Event 20 (payload 4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VehicleTrick {
    /// 2 bits.
    pub trick: u32,
}

/// `0x9fd40`.
pub fn encode_vehicle_trick(e: &VehicleTrick, w: &mut Stream) {
    put(w, "trick.trick", i64::from(e.trick), 4, 2);
}

/// `0x9fd90`: always acceptable.
pub fn decode_vehicle_trick(out: &mut VehicleTrick, r: &mut Stream) -> Decoded {
    out.trick = r.read_bits(2);
    Decoded::good()
}

// 22: grenade release.

/// Event 22 (payload `0x1c`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GrenadeRelease {
    /// +0, 2 bits (the slot; Halo 2's one bit widened, choice 6).
    pub w0: i16,
    /// +4, 16 bits an axis, not snapped.
    pub pos: [f32; 3],
    /// +0x10.
    pub dir: [f32; 3],
}

/// `0x9f3a0`, with the slot widened to two bits.
pub fn encode_grenade_release(e: &GrenadeRelease, c: &Ctx<'_>, w: &mut Stream) -> Result<(), Refusal> {
    put(w, "release.w0", i64::from(e.w0), 4, 2);
    c.space.write_position(w, e.pos, 16, false);
    put_dir(w, e.dir, "release.dir")
}

/// `0x9f410`, widened: acceptable when `w0` is 0 to 3.
pub fn decode_grenade_release(out: &mut GrenadeRelease, c: &Ctx<'_>, r: &mut Stream) -> Decoded {
    let mut d = Decoded::good();
    out.w0 = r.read_bits(2) as i16;
    out.pos = c.space.read_position(r, 16);
    out.dir = get_dir(r, &mut d);
    d.good = (0..4).contains(&out.w0);
    d
}

// 23: melee damage.

/// Event 23 (payload `0x1c`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeleeDamage {
    /// +0, an entity id.
    pub id: u32,
    /// +4, 8 bits; -1 for none, and then +8 and +0xc go unsent.
    pub a: i32,
    /// +8, 10 bits; -1 for none.
    pub b: i32,
    /// +0xc, 17 bits.
    pub c: i32,
    /// +0x10, 16 raw bits.
    pub raw: [u8; 2],
    /// +0x14, 8 bits times 255.
    pub f14: f32,
    /// +0x18, 8 bits.
    pub b18: u8,
}

impl Default for MeleeDamage {
    fn default() -> Self {
        Self { id: NONE, a: -1, b: -1, c: -1, raw: [0; 2], f14: 0.0, b18: 0 }
    }
}

/// `0x9f5c0`.
pub fn encode_melee_damage(e: &MeleeDamage, c: &Ctx<'_>, w: &mut Stream) {
    put_id(w, c.ids, e.id);
    w.write_bit(e.a != -1);
    if e.a != -1 {
        put(w, "melee.a", i64::from(e.a as u32), 0x100, 8);
        w.write_bit(e.b != -1);
        if e.b != -1 {
            put(w, "melee.b", i64::from(e.b as u32), 0x400, 10);
        }
        put(w, "melee.c", i64::from(e.c as u32), 0x2_0000, 17);
    }
    w.write_raw(&e.raw, 16);
    w.write_bits(fistp(e.f14 * f32::from_bits(0x437f_0000)) as u32, 8);
    put(w, "melee.b18", i64::from(e.b18), 0x100, 8);
}

/// `0x9f780`: always acceptable.
pub fn decode_melee_damage(out: &mut MeleeDamage, c: &Ctx<'_>, r: &mut Stream) -> Decoded {
    out.id = get_id(r, c.ids);
    if r.read_bit() {
        out.a = r.read_bits(8) as i32;
        if r.read_bit() {
            out.b = r.read_bits(10) as i32;
            out.c = r.read_bits(17) as i32;
        } else {
            out.b = -1;
            out.c = r.read_bits(17) as i32;
        }
    } else {
        out.a = -1;
        out.b = -1;
        out.c = -1;
    }
    r.read_raw(16, &mut out.raw);
    out.f14 = small_float(r.read_bits(8), 255, f32::from_bits(0x3b80_8081));
    out.b18 = r.read_bits(8) as u8;
    Decoded::good()
}

// 25: request to boot a player.

/// Event 25 (payload 8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BootPlayer {
    /// 4 bits.
    pub a: u32,
    /// 4 bits.
    pub b: u32,
}

/// `0xa57a0`.
pub fn encode_boot_player(e: &BootPlayer, w: &mut Stream) {
    put(w, "boot.a", i64::from(e.a), 0x10, 4);
    put(w, "boot.b", i64::from(e.b), 0x10, 4);
}

/// `0xa5820`: always acceptable.
pub fn decode_boot_player(out: &mut BootPlayer, r: &mut Stream) -> Decoded {
    out.a = r.read_bits(4);
    out.b = r.read_bits(4);
    Decoded::good()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NODES: [[u8; 8]; 1] = [[0, 0, 0xff, 0xff, 0xff, 5, 0, 0x80]];
    const PLANES: [[f32; 4]; 1] = [[1.0, 0.0, 0.0, -0.001]];
    const IDS: [u32; 3] = [0x1000_0001, 0x2000_0005, 0x3000_0009];

    fn ctx<'a>(space: &'a Space<'a>) -> Ctx<'a> {
        Ctx { ids: IdList(&IDS), space }
    }

    fn space() -> Space<'static> {
        Space { bounds: [[-200.0, 300.0], [-150.0, 250.0], [-40.0, 60.0]], bsp: Bsp { nodes: &NODES, planes: &PLANES } }
    }

    #[test]
    fn aftermath_uses_the_whole_five_bit_range_for_both_amounts() {
        let s = space();
        let c = ctx(&s);
        for (f18, f1c, codes) in [(2.0, 1.0, (31, 16)), (1.0, 2.0, (16, 31))] {
            let event = DamageAftermath { id: IDS[0], f18, f1c, ..DamageAftermath::default() };
            let mut w = Stream::writer(16);
            encode_damage_aftermath(&event, &c, &mut w).unwrap();
            let mut r = Stream::reader(w.bytes());
            r.read_bits(9 + 5 + 1); // entity, w8 and no direction
            assert_eq!((r.read_bits(5), r.read_bits(5)), codes);
        }
    }

    #[test]
    fn a_melee_start_round_trips_and_a_zero_is_refused() {
        let mut w = Stream::writer(4);
        encode_melee_start(&MeleeStart { w0: 2 }, &mut w);
        let mut out = MeleeStart::default();
        let d = decode_melee_start(&mut out, &mut Stream::reader(w.bytes()));
        assert_eq!((out.w0, d.good), (2, true));
        let d = decode_melee_start(&mut out, &mut Stream::reader(&[0]));
        assert!(!d.good);
    }

    #[test]
    fn a_grenade_start_carries_four_slots_in_two_bits() {
        for slot in 0..4 {
            let mut w = Stream::writer(4);
            encode_grenade_start(&GrenadeStart { w0: slot }, &mut w);
            assert_eq!(w.pos, 2, "slot {slot}: two bits");
            let mut out = GrenadeStart::default();
            let d = decode_grenade_start(&mut out, &mut Stream::reader(w.bytes()));
            assert_eq!((out.w0, d.good), (slot, true));
        }
    }

    #[test]
    fn a_grenade_release_carries_four_slots_and_keeps_its_position() {
        let s = space();
        let c = ctx(&s);
        for slot in 0..4 {
            let e = GrenadeRelease { w0: slot, pos: [1.0, 2.0, 3.0], dir: [0.0, 0.0, 1.0] };
            let mut w = Stream::writer(16);
            encode_grenade_release(&e, &c, &mut w).unwrap();
            let mut out = GrenadeRelease::default();
            let d = decode_grenade_release(&mut out, &c, &mut Stream::reader(w.bytes()));
            assert_eq!((out.w0, d.good), (slot, true));
            let off = out.dir.iter().zip(e.dir).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(off < 0.01, "slot {slot}: the quantised direction {:?} is near {:?}", out.dir, e.dir);
        }
    }

    #[test]
    fn a_value_past_its_width_keeps_its_low_bits() {
        let mut w = Stream::writer(4);
        encode_boot_player(&BootPlayer { a: 0x1f, b: 3 }, &mut w);
        let mut out = BootPlayer::default();
        decode_boot_player(&mut out, &mut Stream::reader(w.bytes()));
        assert_eq!(out, BootPlayer { a: 0xf, b: 3 });
    }

    #[test]
    fn a_game_engine_event_round_trips_each_form_of_its_word() {
        for d1c in [0, 1, 77] {
            let e = GameEngineEvent { kind: 9, d4: 12, slots: [-1, 3, -1, 15, 0], d1c, w20: 5 };
            let mut w = Stream::writer(16);
            encode_game_engine_event(&e, &mut w);
            let mut out = GameEngineEvent::default();
            assert!(decode_game_engine_event(&mut out, &mut Stream::reader(w.bytes())).good);
            assert_eq!(out, e);
        }
    }

    #[test]
    fn a_melee_damage_without_a_target_part_sends_neither() {
        let s = space();
        let c = ctx(&s);
        let e = MeleeDamage { id: IDS[1], f14: 1.0, b18: 7, raw: [1, 2], ..MeleeDamage::default() };
        let mut w = Stream::writer(16);
        encode_melee_damage(&e, &c, &mut w);
        assert_eq!(w.pos, 9 + 1 + 16 + 8 + 8);
        let mut out = MeleeDamage::default();
        decode_melee_damage(&mut out, &c, &mut Stream::reader(w.bytes()));
        assert_eq!(out, e);
    }

    #[test]
    fn an_entity_id_is_its_position_in_the_list_plus_one() {
        let s = space();
        let c = ctx(&s);
        let mut w = Stream::writer(4);
        encode_weapon_stow(&WeaponStow { w0: 1, w2: 2, id: IDS[2] }, &c, &mut w);
        let mut r = Stream::reader(w.bytes());
        assert_eq!((r.read_bits(1), r.read_bits(3), r.read_bits(9)), (1, 2, 3));
    }
}
