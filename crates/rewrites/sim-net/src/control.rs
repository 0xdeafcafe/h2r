//! Retail's 32-slot client: the third replication client of a view
//! (`view + 0x14`, the "control client"), whose vtable is at `0x450c94`.
//! docs/live/netcode-options.md calls it the events client's slot layout; the
//! records it carries are a control record (aim, move axes, action bits, an
//! effect code) and a unit state record (position, orientation, velocity,
//! angular velocity). Each machine has one client of 32 slots, a slot being
//! a player's control (the host forwards `players` of them, then as many
//! units: [`crate::limits::NetLimits::control_slots`]).
//!
//! ```text
//!  client + 0x04   the client id the candidates carry
//!  client + 0x0c   the manager (vtable +4: a slot's relevance and age limit)
//!  client + 0x10   pending mask, control records       client + 0x18 + 0x34 slot   the record
//!  client + 0x718  pending mask, state records         client + 0x720 + 0x40 slot  the record
//!  client + 0x698  the time each slot was last sent, ms (4 bytes a slot)
//!
//!  0x8b890  gather   per slot with something pending: a 0x14-byte candidate
//!                    (client, priority, bits, -1, slot), bits 8 [+ 0x32] [+ 0x71]
//!  0x8b9e0  write    1, slot (5), pending-A bit, [A], pending-B bit, [B]; takes it back
//!                    when the packet lacks the reserve, else clears the bits, stamps the time
//!  0x8bbd0  read     the same back, into 0x80-byte entries (control kind 9, state kind 10)
//!  0xaaef0 / 0xab2f0   the control record's write / read (+ validate 0xab510)
//!  0xab7f0 / 0xab960   the state record's write / read (+ validate 0xab9f0)
//!  0xab5e0 / 0xab700   the effect code's write / read
//! ```
//!
//! The control record is 0x34 bytes: yaw (13 bits, `0..2 pi`), pitch (12
//! bits, `-pi..pi`), two axes (5 bits each, `-1..1` in steps of 1/15), an
//! optional 4-bit mask, a 5-bit and two 3-bit counts and a 2-bit one (each
//! sent plus one), five flags, an effect code under the fifth and three more
//! flags. The state record is 0x40: the entity id, the position on the 16-bit
//! grid, orientation (`0x194d30`), velocity clamped to 350 (10 bits) and
//! angular velocity clamped to 30 (8 bits).
//!
//! A value past its field's width is logged and its low bits go out
//! ([`crate::range`]), as in retail. The retail producer that fills the
//! slots (`0x69a00` and its callers) is not ported here: [`Client::queue_control`]
//! and [`Client::queue_state`] are the Rust-owned producer.

// The comparisons are retail's: a NaN falls on the side `!(a > b)` says.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::object::Refusal;
use crate::quantize::fistp;
use crate::range::low_bits;
use crate::space::Space;
use crate::stream::Stream;
use crate::tags::{read_entity_id, write_entity_id};
use crate::tuning::ControlTuning;
use crate::vector::{read_magnitude_vector, read_orientation, write_magnitude_vector, write_orientation};

/// Slots in a client.
pub const SLOTS: usize = 32;
/// The candidate client id this client's candidates carry.
pub const CLIENT_ID: u32 = 3;
/// No entity or effect id.
pub const NONE: u32 = u32::MAX;
/// The entry kinds `0x8bbd0` stamps on what it reads (`+0x42`, `+0x4a`).
pub const KIND_CONTROL: u16 = 9;
pub const KIND_STATE: u16 = 10;

/// `0x45e0bc`: 8191 / 2 pi.
const YAW_STEPS: f32 = f32::from_bits(0x44a2_f46b);
/// `0x45e0b8`: 4095 / 2 pi.
const PITCH_STEPS: f32 = f32::from_bits(0x4422_ef54);
/// `0x45df50`, `0x45dddc`: -pi, pi.
const NEG_PI: f32 = f32::from_bits(0xc049_0fdb);
const PI: f32 = f32::from_bits(0x4049_0fdb);
/// `0x43f17c`: 2 pi.
const TWO_PI: f32 = f32::from_bits(0x40c9_0fdb);
/// `0x45df54`: 1 / 8191; `0x45dd44`: 1 / 4095.
const INV_YAW: f32 = f32::from_bits(0x3900_0400);
const INV_PITCH: f32 = f32::from_bits(0x3980_0801);
/// `0x45dc6c`: 1 / 30; `0x45dd34`: 1 / 15.
const INV_30: f32 = f32::from_bits(0x3d08_8889);
const INV_15: f32 = f32::from_bits(0x3d88_8889);
/// `0x45dbf8`.
const FIFTEEN: f32 = 15.0;
/// `0x45dc70`: the tolerance of the unit and perpendicular checks.
const TOLERANCE: f32 = f32::from_bits(0x3a83_126f);
/// `0x45e0c4`, `0x45e0c0`: 350 and 30 squared.
const MAX_VELOCITY: f32 = 350.0;
const MAX_VELOCITY_SQ: f32 = 122_500.0;
const MAX_ANGULAR: f32 = 30.0;
const MAX_ANGULAR_SQ: f32 = 900.0;
/// The minimum length of a magnitude vector (the immediate `0x3cf5c28f`).
const MIN_LENGTH: f32 = f32::from_bits(0x3cf5_c28f);
/// The position grid's bits (`0xab7f0` passes 0x10).
const POSITION_BITS: u32 = 16;

/// The effect code (`0xab5e0`, `0xab700`): two 4-bit strengths, an entity
/// and a 5-bit value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectCode {
    pub strength: [f32; 2],
    pub id: u32,
    /// `-1` when none.
    pub extra: i32,
}

impl Default for EffectCode {
    /// What `0xab2f0` and `0xab700` leave before they read.
    fn default() -> Self {
        Self { strength: [0.0; 2], id: NONE, extra: -1 }
    }
}

/// The control record (`0x34` bytes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlRecord {
    /// `+0x00`, radians `0..2 pi`.
    pub yaw: f32,
    /// `+0x04`, radians.
    pub pitch: f32,
    /// `+0x08`, `+0x0c`: the axes, `-1..1`.
    pub axes: [f32; 2],
    /// `+0x10`: sent in 4 bits behind a "not zero" bit.
    pub mask: u16,
    /// `+0x12`, `+0x14`, `+0x15`, `+0x16`: each goes plus one, in 5, 3, 3 and 2 bits.
    pub counts: [i16; 4],
    /// `+0x18` to `+0x1c`; the fifth says an effect follows.
    pub flags: [bool; 5],
    /// `+0x20`.
    pub effect: EffectCode,
    /// `+0x30` to `+0x32`.
    pub tail: [bool; 3],
}

impl Default for ControlRecord {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: 0.0,
            axes: [0.0; 2],
            mask: 0,
            counts: [0; 4],
            flags: [false; 5],
            effect: EffectCode::default(),
            tail: [false; 3],
        }
    }
}

/// The unit state record (`0x40` bytes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StateRecord {
    /// `+0x00`.
    pub id: u32,
    /// `+0x04`.
    pub position: [f32; 3],
    /// `+0x10`.
    pub forward: [f32; 3],
    /// `+0x1c`.
    pub up: [f32; 3],
    /// `+0x28`.
    pub velocity: [f32; 3],
    /// `+0x34`.
    pub angular: [f32; 3],
}

impl Default for StateRecord {
    fn default() -> Self {
        Self { id: NONE, position: [0.0; 3], forward: [0.0; 3], up: [0.0; 3], velocity: [0.0; 3], angular: [0.0; 3] }
    }
}

fn put(w: &mut Stream, field: &'static str, value: i64, limit: i64, bits: u32) {
    w.write_bits(low_bits(field, value, limit), bits);
}

// The effect code.

/// `0xab5e0`: a present bit; if the code has a strength over 0 and an
/// entity, the two strengths in 4 bits (`v * 15`, the one not over 0 sent as
/// 0), the entity and a bit and 5 bits for the value.
pub fn write_effect(w: &mut Stream, e: &EffectCode) {
    let [a, b] = e.strength;
    if !((a > 0.0 || b > 0.0) && e.id != NONE) {
        w.write_bit(false);
        return;
    }
    w.write_bit(true);
    let a = if a > 0.0 { a } else { 0.0 };
    let b = if b > 0.0 { b } else { 0.0 };
    w.write_bits(fistp(a * FIFTEEN) as u32, 4);
    w.write_bits(fistp(b * FIFTEEN) as u32, 4);
    write_entity_id(w, e.id);
    w.write_bit(e.extra != -1);
    if e.extra != -1 {
        put(w, "control.effect.extra", i64::from(e.extra), 0x20, 5);
    }
}

fn strength(code: u32) -> f32 {
    match code {
        0 => 0.0,
        15.. => 1.0,
        v => ((15 - v) as f32 * 0.0 + v as f32) * INV_15,
    }
}

/// `0xab700`: the code and whether it is good (the entity is not none).
pub fn read_effect(r: &mut Stream) -> (EffectCode, bool) {
    let mut e = EffectCode::default();
    if !r.read_bit() {
        return (e, true);
    }
    e.strength[0] = strength(r.read_bits(4));
    e.strength[1] = strength(r.read_bits(4));
    e.id = read_entity_id(r);
    let good = e.id != NONE;
    if r.read_bit() {
        e.extra = r.read_bits(5) as i32;
    }
    (e, good)
}

// The control record.

/// `0xaaef0`.
pub fn write_control(w: &mut Stream, c: &ControlRecord) {
    w.write_bits(fistp(c.yaw * YAW_STEPS) as u32, 13);
    w.write_bits(fistp((c.pitch - NEG_PI) * PITCH_STEPS) as u32, 12);
    w.write_bits(fistp((c.axes[0] - -1.0) * FIFTEEN) as u32, 5);
    w.write_bits(fistp((c.axes[1] - -1.0) * FIFTEEN) as u32, 5);
    w.write_bit(c.mask != 0);
    if c.mask != 0 {
        put(w, "control.mask", i64::from(c.mask), 0x10, 4);
    }
    put(w, "control.count0", i64::from(c.counts[0]) + 1, 0x20, 5);
    put(w, "control.count1", i64::from(c.counts[1] as i8) + 1, 8, 3);
    put(w, "control.count2", i64::from(c.counts[2] as i8) + 1, 8, 3);
    put(w, "control.count3", i64::from(c.counts[3]) + 1, 4, 2);
    for f in c.flags {
        w.write_bit(f);
    }
    if c.flags[4] {
        write_effect(w, &c.effect);
    }
    for f in c.tail {
        w.write_bit(f);
    }
}

/// `0xab2f0`'s axis decode: 0 is -1, 30 and over 1, between `(v - (30 - v)) / 30`.
fn axis(code: u32) -> f32 {
    match code {
        0 => -1.0,
        30.. => 1.0,
        v => (v as f32 - (30 - v) as f32) * INV_30,
    }
}

/// `0xab2f0`: the record and whether the effect read and `0xab510` accept it.
pub fn read_control(r: &mut Stream) -> (ControlRecord, bool) {
    let mut c = ControlRecord::default();
    let yaw = r.read_bits(13);
    c.yaw = match yaw {
        0 => 0.0,
        0x1fff.. => TWO_PI,
        v => ((0x1fff - v) as f32 * 0.0 + v as f32 * TWO_PI) * INV_YAW,
    };
    let pitch = r.read_bits(12);
    c.pitch = match pitch {
        0 => NEG_PI,
        0xfff.. => PI,
        v => (v as f32 * PI - (0xfff - v) as f32 * PI) * INV_PITCH,
    };
    c.axes[0] = axis(r.read_bits(5));
    c.axes[1] = axis(r.read_bits(5));
    if r.read_bit() {
        c.mask = r.read_bits(4) as u16;
    }
    c.counts[0] = (r.read_bits(5) as i32 - 1) as i16;
    c.counts[1] = i16::from((r.read_bits(3) as i32 - 1) as i8);
    c.counts[2] = i16::from((r.read_bits(3) as i32 - 1) as i8);
    c.counts[3] = (r.read_bits(2) as i32 - 1) as i16;
    for f in &mut c.flags {
        *f = r.read_bit();
    }
    let mut good = true;
    if c.flags[4] {
        let (e, ok) = read_effect(r);
        c.effect = e;
        good = ok;
    }
    for f in &mut c.tail {
        *f = r.read_bit();
    }
    (c, good && valid_control(&c))
}

/// `0xab510` (with `0xaba40`): the angles are finite and in range, the axes
/// finite and at most 1, the mask 4 bits, and the counts a weapon index.
pub fn valid_control(c: &ControlRecord) -> bool {
    let half_pi = PI / 2.0;
    if !(c.yaw.is_finite() && c.pitch.is_finite()) {
        return false;
    }
    if c.yaw < 0.0 || TWO_PI < c.yaw || c.pitch < -half_pi || half_pi < c.pitch {
        return false;
    }
    if !(c.axes[0].is_finite() && c.axes[1].is_finite()) || c.axes[0].abs() > 1.0 || c.axes[1].abs() > 1.0 {
        return false;
    }
    if c.mask & 0xfff0 != 0 {
        return false;
    }
    let (a, b) = (c.counts[1] as i8, c.counts[2] as i8);
    if a != -1 && !(0..4).contains(&a) {
        return false;
    }
    if b != -1 && !(0..4).contains(&b) {
        return false;
    }
    if a != -1 && a == b {
        return false;
    }
    let s = c.counts[3];
    s == -1 || (0..4).contains(&s)
}

// The state record.

/// `0xab7f0`'s clamp: a vector longer than `max` (its squared length over
/// `max_sq`) is scaled to `max` in extended precision; the sum goes in the
/// order the code adds it, `order` naming the axis it starts with.
fn clamp_length(v: [f32; 3], max: f32, max_sq: f32, order: [usize; 3]) -> [f32; 3] {
    let sq = v[order[0]] * v[order[0]] + v[order[1]] * v[order[1]] + v[order[2]] * v[order[2]];
    if !(sq > max_sq) {
        return v;
    }
    let scale = f64::from(max) / f64::from(sq).sqrt();
    v.map(|c| (f64::from(c) * scale) as f32)
}

/// `0xab7f0`: the id, the position on the 16-bit grid, the orientation, the
/// velocity clamped to 350 and the angular velocity clamped to 30.
pub fn write_state(w: &mut Stream, s: &StateRecord, space: &Space<'_>) -> Result<(), Refusal> {
    write_entity_id(w, s.id);
    space.write_position(w, s.position, POSITION_BITS, false);
    write_orientation(w, s.up, s.forward).map_err(|_| Refusal::NoFace("control.state.orientation"))?;
    let v = clamp_length(s.velocity, MAX_VELOCITY, MAX_VELOCITY_SQ, [0, 1, 2]);
    write_magnitude_vector(w, v, MIN_LENGTH, MAX_VELOCITY, 10).map_err(|_| Refusal::NoFace("control.state.velocity"))?;
    let a = clamp_length(s.angular, MAX_ANGULAR, MAX_ANGULAR_SQ, [2, 1, 0]);
    write_magnitude_vector(w, a, MIN_LENGTH, MAX_ANGULAR, 8).map_err(|_| Refusal::NoFace("control.state.angular"))?;
    Ok(())
}

/// `0xab960`: the record and whether `0xab9f0` accepts it. A direction with a
/// face past retail's table makes it bad (retail reads what lies past the table).
pub fn read_state(r: &mut Stream, space: &Space<'_>) -> (StateRecord, bool) {
    let mut s = StateRecord { id: read_entity_id(r), ..StateRecord::default() };
    s.position = space.read_position(r, POSITION_BITS);
    let mut good = true;
    match read_orientation(r) {
        Ok((up, forward)) => {
            s.up = up;
            s.forward = forward;
        }
        Err(_) => good = false,
    }
    match read_magnitude_vector(r, MIN_LENGTH, MAX_VELOCITY, 10) {
        Ok(v) => s.velocity = v,
        Err(_) => good = false,
    }
    match read_magnitude_vector(r, MIN_LENGTH, MAX_ANGULAR, 8) {
        Ok(v) => s.angular = v,
        Err(_) => good = false,
    }
    (s, good && valid_state(&s))
}

fn finite3(v: [f32; 3]) -> bool {
    v.iter().all(|c| c.is_finite())
}

/// The unit test of `0xa0190` and `0xa74c0`: the squared length within the
/// tolerance of 1.
fn unit_length(v: [f32; 3]) -> bool {
    let d = v[0] * v[0] + v[1] * v[1] + v[2] * v[2] - 1.0;
    d.is_finite() && TOLERANCE > d.abs()
}

/// `0xab9f0`: an id, finite vectors, a unit forward and up, perpendicular
/// (`0xa74c0`).
pub fn valid_state(s: &StateRecord) -> bool {
    if s.id == NONE || !finite3(s.position) {
        return false;
    }
    if !(unit_length(s.forward) && unit_length(s.up)) {
        return false;
    }
    let dot = s.up[2] * s.forward[2] + s.up[1] * s.forward[1] + s.forward[0] * s.up[0];
    if !(dot.is_finite() && TOLERANCE > dot.abs()) {
        return false;
    }
    finite3(s.velocity) && finite3(s.angular)
}

// The client.

/// What the manager answers for a slot (vtable `+4` of `client + 0xc`): the
/// relevance and the age past which the slot has waited long enough.
pub trait Manager {
    fn probe(&mut self, slot: usize) -> (f32, i32);
}

/// One gathered candidate (`0x8b890`'s 0x14 bytes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gathered {
    pub client: u32,
    pub priority: f32,
    /// The bits it is expected to take.
    pub bits: u32,
    pub slot: usize,
}

/// One machine's slots.
#[derive(Clone, Debug)]
pub struct Client {
    pub id: u32,
    pending_control: u32,
    pending_state: u32,
    control: [ControlRecord; SLOTS],
    state: [StateRecord; SLOTS],
    sent_at: [i32; SLOTS],
}

impl Default for Client {
    fn default() -> Self {
        Self {
            id: CLIENT_ID,
            pending_control: 0,
            pending_state: 0,
            control: [ControlRecord::default(); SLOTS],
            state: [StateRecord::default(); SLOTS],
            sent_at: [0; SLOTS],
        }
    }
}

impl Client {
    /// Sets a slot's control record and its pending bit.
    pub fn queue_control(&mut self, slot: usize, record: ControlRecord) {
        assert!(slot < SLOTS, "sim-net control client: slot {slot} (retail has {SLOTS})");
        self.control[slot] = record;
        self.pending_control |= 1 << slot;
    }

    /// Sets a slot's state record and its pending bit.
    pub fn queue_state(&mut self, slot: usize, record: StateRecord) {
        assert!(slot < SLOTS, "sim-net control client: slot {slot} (retail has {SLOTS})");
        self.state[slot] = record;
        self.pending_state |= 1 << slot;
    }

    pub fn control_pending(&self, slot: usize) -> bool {
        self.pending_control >> slot & 1 != 0
    }

    pub fn state_pending(&self, slot: usize) -> bool {
        self.pending_state >> slot & 1 != 0
    }

    pub fn any_pending(&self) -> bool {
        self.pending_control | self.pending_state != 0
    }

    pub fn control(&self, slot: usize) -> &ControlRecord {
        &self.control[slot]
    }

    pub fn state(&self, slot: usize) -> &StateRecord {
        &self.state[slot]
    }

    pub fn sent_at(&self, slot: usize) -> i32 {
        self.sent_at[slot]
    }

    /// Sets the time a slot was last sent, ms (for a client rebuilt from a
    /// saved state).
    pub fn set_sent_at(&mut self, slot: usize, ms: i32) {
        self.sent_at[slot] = ms;
    }

    /// `0x8b890`: a candidate for each slot with a record waiting, in slot
    /// order, up to `max`. `now` is the host clock in ms.
    pub fn gather(&self, manager: &mut impl Manager, max: usize, now: i32, t: &ControlTuning) -> Vec<Gathered> {
        let mut out = Vec::new();
        for slot in 0..SLOTS {
            if out.len() >= max {
                break;
            }
            let (c, s) = (self.control_pending(slot), self.state_pending(slot));
            if !c && !s {
                continue;
            }
            let mut bits = (if c { 0x39 } else { 7 }) + 1;
            if s {
                bits += 0x71;
            }
            let priority = if c {
                let (relevance, limit) = manager.probe(slot);
                let age = now.wrapping_sub(self.sent_at[slot]);
                if age >= t.stale_after {
                    t.stale_priority
                } else if age < limit {
                    t.fresh[1] * relevance + t.fresh[0]
                } else {
                    t.aged[1] * relevance + t.aged[0]
                }
            } else {
                t.default_priority
            };
            out.push(Gathered { client: self.id, priority, bits, slot });
        }
        out
    }

    /// `0x8b9e0`: writes a slot, or takes the write back and answers false
    /// when fewer than `reserve` bits are left. A slot past 31 is logged and
    /// its low bits go out. On true the pending bits are cleared and the
    /// time stamped.
    pub fn write_slot(&mut self, slot: usize, w: &mut Stream, reserve: i32, space: &Space<'_>, now: i32) -> Result<bool, Refusal> {
        w.push_marker();
        w.write_bit(true);
        put(w, "control.slot", slot as i64, SLOTS as i64, 5);
        let in_range = slot < SLOTS;
        let c = in_range && self.control_pending(slot);
        w.write_bit(c);
        if c {
            write_control(w, &self.control[slot]);
        }
        let s = in_range && self.state_pending(slot);
        w.write_bit(s);
        if s {
            write_state(w, &self.state[slot], space)?;
        }
        if w.remaining() < reserve {
            w.rollback();
            return Ok(false);
        }
        w.pop_marker();
        if in_range {
            self.pending_control &= !(1 << slot);
            self.pending_state &= !(1 << slot);
            self.sent_at[slot] = now;
        }
        Ok(true)
    }
}

/// An entry `0x8bbd0` reads: the records a slot carried (retail stamps kinds
/// 9 and 10 and a present flag on each).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Received {
    pub slot: usize,
    pub control: Option<ControlRecord>,
    pub state: Option<StateRecord>,
}

/// `0x8bbd0`'s verdict: 0 done, 3 a malformed or oversized stream (2, no
/// memory for a record, cannot happen here).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Done,
    Malformed,
}

/// `0x8bbd0`: reads slots while a continuation bit is set, up to `max`. An
/// entry with neither record, a record the validator refuses, or more than
/// `max` slots is [`Status::Malformed`], with the entries read so far.
pub fn read_slots(r: &mut Stream, max: usize, space: &Space<'_>) -> (Vec<Received>, Status) {
    let mut out = Vec::new();
    loop {
        if !r.read_bit() {
            return (out, Status::Done);
        }
        let slot = r.read_bits(5) as usize;
        if out.len() >= max {
            return (out, Status::Malformed);
        }
        let mut bad = false;
        let control = if r.read_bit() {
            let (c, ok) = read_control(r);
            bad |= !ok;
            Some(c)
        } else {
            None
        };
        let state = if r.read_bit() {
            let (s, ok) = read_state(r, space);
            bad |= !ok;
            Some(s)
        } else {
            None
        };
        if bad || (control.is_none() && state.is_none()) {
            return (out, Status::Malformed);
        }
        out.push(Received { slot, control, state });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space::{Bsp, Space};

    const T: ControlTuning = crate::NetTuning::RETAIL.control;

    fn space() -> Space<'static> {
        Space { bounds: [[-200.0, 300.0], [-150.0, 250.0], [-40.0, 60.0]], bsp: Bsp { nodes: &[], planes: &[] } }
    }

    struct Fixed(f32, i32);

    impl Manager for Fixed {
        fn probe(&mut self, _slot: usize) -> (f32, i32) {
            (self.0, self.1)
        }
    }

    fn control() -> ControlRecord {
        ControlRecord {
            yaw: 1.0,
            pitch: 0.5,
            axes: [1.0, -1.0],
            mask: 5,
            counts: [3, 1, 2, 1],
            flags: [true, false, true, false, false],
            effect: EffectCode::default(),
            tail: [false, true, false],
        }
    }

    fn state() -> StateRecord {
        StateRecord {
            id: 77,
            position: [10.0, 20.0, 5.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            velocity: [3.0, 0.0, 0.0],
            angular: [0.0; 3],
        }
    }

    #[test]
    fn a_control_record_reads_back_what_was_written() {
        let mut w = Stream::writer(64);
        write_control(&mut w, &control());
        let mut r = Stream::reader(w.bytes());
        let (got, ok) = read_control(&mut r);
        assert!(ok);
        assert_eq!(r.pos, w.pos);
        let want = control();
        assert!((got.yaw - want.yaw).abs() < 1e-3);
        assert!((got.pitch - want.pitch).abs() < 2e-3);
        assert_eq!(got.axes, want.axes);
        assert_eq!((got.mask, got.counts, got.flags, got.tail), (want.mask, want.counts, want.flags, want.tail));
    }

    #[test]
    fn the_effect_code_is_a_bit_when_absent_and_reads_back_when_present() {
        let mut w = Stream::writer(16);
        write_effect(&mut w, &EffectCode::default());
        assert_eq!(w.pos, 1);
        let e = EffectCode { strength: [1.0, 0.0], id: 12, extra: 7 };
        let mut w = Stream::writer(16);
        write_effect(&mut w, &e);
        assert_eq!(w.pos, 1 + 4 + 4 + 14 + 1 + 5);
        let (got, ok) = read_effect(&mut Stream::reader(w.bytes()));
        assert!(ok);
        assert_eq!((got.strength, got.id, got.extra), ([1.0, 0.0], 12, 7));
    }

    #[test]
    fn a_state_record_reads_back_what_was_written() {
        let sp = space();
        let mut w = Stream::writer(64);
        write_state(&mut w, &state(), &sp).unwrap();
        let mut r = Stream::reader(w.bytes());
        let (got, ok) = read_state(&mut r, &sp);
        assert!(ok);
        assert_eq!(r.pos, w.pos);
        assert_eq!(got.id, 77);
        assert!((got.position[0] - 10.0).abs() < 0.02);
        assert!((got.velocity[0] - 3.0).abs() < 0.1);
    }

    #[test]
    fn the_validators_refuse_what_retails_do() {
        let mut c = control();
        c.pitch = 2.0;
        assert!(!valid_control(&c));
        let mut c = control();
        c.counts[1] = 2;
        c.counts[2] = 2;
        assert!(!valid_control(&c));
        let mut s = state();
        s.up = [1.0, 0.0, 0.0];
        assert!(!valid_state(&s));
        s = state();
        s.id = NONE;
        assert!(!valid_state(&s));
    }

    #[test]
    fn a_velocity_over_350_goes_out_at_350() {
        let v = clamp_length([700.0, 0.0, 0.0], MAX_VELOCITY, MAX_VELOCITY_SQ, [0, 1, 2]);
        assert!((v[0] - 350.0).abs() < 1e-3);
        assert_eq!(clamp_length([3.0, 0.0, 0.0], MAX_VELOCITY, MAX_VELOCITY_SQ, [0, 1, 2]), [3.0, 0.0, 0.0]);
    }

    #[test]
    fn gather_estimates_bits_and_ages_the_priority() {
        let mut c = Client::default();
        c.queue_control(2, control());
        c.queue_state(2, state());
        c.queue_state(5, state());
        let g = c.gather(&mut Fixed(0.5, 200), 8, 100, &T);
        assert_eq!(g.len(), 2);
        assert_eq!((g[0].slot, g[0].bits), (2, 0x3a + 0x71));
        assert_eq!((g[1].slot, g[1].bits, g[1].priority), (5, 8 + 0x71, T.default_priority));
        // Sent 100 ms ago, the limit 200: fresh.
        assert_eq!(g[0].priority, T.fresh[1] * 0.5 + T.fresh[0]);
        let g = c.gather(&mut Fixed(0.5, 50), 8, 100, &T);
        assert_eq!(g[0].priority, T.aged[1] * 0.5 + T.aged[0]);
        let g = c.gather(&mut Fixed(0.5, 50), 8, 1000, &T);
        assert_eq!(g[0].priority, T.stale_priority);
        assert_eq!(c.gather(&mut Fixed(0.5, 50), 1, 0, &T).len(), 1);
    }

    #[test]
    fn a_slot_written_clears_its_bits_and_a_slot_that_does_not_fit_is_taken_back() {
        let sp = space();
        let mut c = Client::default();
        c.queue_control(3, control());
        let mut w = Stream::writer(64);
        assert!(c.write_slot(3, &mut w, 3, &sp, 55).unwrap());
        assert!(!c.control_pending(3));
        assert_eq!(c.sent_at(3), 55);
        let (got, status) = read_slots(&mut Stream::reader(w.bytes()), 4, &sp);
        assert_eq!(status, Status::Done);
        assert_eq!((got.len(), got[0].slot), (1, 3));
        assert!(got[0].control.is_some() && got[0].state.is_none());

        c.queue_control(4, control());
        c.queue_state(4, state());
        let mut small = Stream::writer(8);
        assert!(!c.write_slot(4, &mut small, 3, &sp, 60).unwrap());
        assert_eq!(small.pos, 0);
        assert!(c.control_pending(4) && c.state_pending(4));
        assert_eq!(c.sent_at(4), 0);
    }

    #[test]
    fn reading_stops_at_max_and_refuses_an_empty_slot() {
        let sp = space();
        let mut w = Stream::writer(8);
        w.write_bit(true);
        w.write_bits(1, 5);
        w.write_bit(false);
        w.write_bit(false);
        assert_eq!(read_slots(&mut Stream::reader(w.bytes()), 4, &sp).1, Status::Malformed);
        let mut w = Stream::writer(8);
        w.write_bit(true);
        w.write_bits(1, 5);
        assert_eq!(read_slots(&mut Stream::reader(w.bytes()), 0, &sp).1, Status::Malformed);
    }
}
