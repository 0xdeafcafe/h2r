//! The biped's state 3 step `e0ef0`, as a typed kernel
//! (docs/engine/sim-objects/object-update-bodies-units.md, "Slice 7a bodies"),
//! transcribed from `h2 disasm`. Every guest callee stays one [`Callout`]
//! with the registers and stack arguments retail sets; the frame is
//! retail's, so a callee handed a pointer into it (the cluster out word, the
//! centroid vectors) reads what retail wrote there.
//!
//! `e0ef0 (stack: object)`; `ret 4`; `al` is whether the step ran. It
//! branches on the body's state byte (`+34b`):
//!
//! | State | Does |
//! |---|---|
//! | 0 | the unit's idle gates (`e4050`, `1ecef0`), the definition and animation gates (`138fa0`, `10f720`), then the entry: state 1, the settle `b9b90`, the animation start `e16b0`, the contact's cluster (`1ed430`, `183c60`) and the impulses along the body's records (`1d1010`) |
//! | 1 | when the debug byte `[5107ec]` is clear and the flags `+c1` set, state 2 and the wake `b77d0` with the request `1c3770`; else the periodic `e1a80` and `e0e00` |
//! | other | `e18d0` unless `+c1` has bit 0 set |
//!
//! The result is the byte retail keeps in its argument slot (`res` below).
//! The frame is `0x4c` bytes of locals and three saved registers (`edi` is
//! pushed on the entry path); `a` below is `ESP` after the three
//! ([`Frame`]), and a retail `[esp + x]` there is `a + x` (`a + x - p` with
//! `p` bytes pushed since).

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};
use sim_tags::generated::layout::Bipd;

use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::kinds::biped::{BipedPart, LATCH, tail};
use crate::object_core::ObjectCore;
use crate::unit_part::UnitPart;
use crate::x80::f32_from_f80;
use crate::xmm::Xmm;

const NONE: u32 = u32::MAX;

/// Bytes of the frame below the entry's `ESP`: `0x4c` of locals, three
/// saved registers and `edi`.
pub const FRAME_BYTES: u32 = 0x5c;

/// The guest functions.
pub mod callee {
    /// `1ecef0`: the unit's idle gate over the timer block (`eax`).
    pub const UNIT_GATE: u32 = 0x001e_cef0;
    /// `138fa0`: the game's gate on entering the state.
    pub const STATE_GATE: u32 = 0x0013_8fa0;
    /// `10f720`: whether the object's animation is ready (asked twice).
    pub const ANIMATION_READY: u32 = 0x0010_f720;
    /// `b9b90`: settles the body.
    pub const SETTLE: u32 = 0x000b_9b90;
    /// `1ed430`: the contact's cluster into the stack word and a vector.
    pub const CLUSTER: u32 = 0x001e_d430;
    /// `183c60`: the physics record of the cluster's object.
    pub const CLUSTER_OBJECT: u32 = 0x0018_3c60;
    /// `259d0`: a random value in a range, in `st(0)`.
    pub const RANDOM_RANGE: u32 = 0x0002_59d0;
    /// `1d0bb0`: a physics record's weight, in `xmm0`.
    pub const RECORD_WEIGHT: u32 = 0x001d_0bb0;
    /// `30bf0`: normalises the vector at `eax`; `xmm0` is its length.
    pub const NORMALISE: u32 = 0x0003_0bf0;
    /// `1d1010`: an impulse (`edx`) on a physics record (`ecx`).
    pub const IMPULSE: u32 = 0x001d_1010;
    /// `b67a0`: the physics object's root record index.
    pub const RECORD_INDEX: u32 = 0x000b_67a0;
    /// `e18d0`: the other states' step.
    pub const FALLBACK: u32 = 0x000e_18d0;
    /// `b77d0`: wakes the object.
    pub const WAKE: u32 = 0x000b_77d0;
    /// `1c3770`: asks for the unit's request.
    pub const REQUEST: u32 = 0x001c_3770;
}
use callee::*;

/// The globals and image constants.
pub mod global {
    /// Debug bytes: `+0` holds state 1 and marks the body, `+1` stops state 0.
    pub const DEBUG_BYTES: u32 = 0x0051_07ec;
    /// The game clock's pointer: `+2` ticks a second, `+8` the tick.
    pub const CLOCK: u32 = 0x0051_0c54;
    /// The random state's pointer.
    pub const RANDOM_STATE: u32 = 0x004e_7408;
    /// The physics records' pointer: rows of `0xa0` bytes at `[+44]`.
    pub const PHYSICS_RECORDS: u32 = 0x0051_e9b8;
    /// The game mode's record; `+1130` counts the bodies in state 1.
    pub const COUNTER: u32 = 0x004e_6948;
    /// The vector the wake takes (a pointer).
    pub const WAKE_VECTOR: u32 = 0x0046_87a4;
    /// The vector the centroid starts from (a pointer).
    pub const UNIT_VECTOR: u32 = 0x0046_8788;
    /// The vector a body with no cluster is pushed along (a pointer).
    pub const OFFSET_VECTOR: u32 = 0x0046_87bc;
    /// `1.0`.
    pub const K_ONE: u32 = 0x0045_dbc0;
    /// Seconds between periodic updates, times the ticks a second.
    pub const K_RATE: u32 = 0x0044_ae90;
    /// The data table [`super::callee::CLUSTER_OBJECT`] keys.
    pub const CLUSTER_TABLE: u32 = 0x004e_3b44;
    /// The shortest offset from the centroid that pushes.
    pub const MIN_OFFSET: u32 = 0x0045_dc70;
    /// The cap on the definition's push scale.
    pub const PUSH_CAP: u32 = 0x0045_dd1c;
    /// The push's scale for a record behind the centroid.
    pub const BEHIND_SCALE: u32 = 0x0045_dc28;
    /// The push's scale for the cluster's own record, and the no-cluster
    /// push.
    pub const CLUSTER_SCALE: u32 = 0x0045_dc0c;
}
use global::*;

/// Body `+3fd`: non-zero asks the landing test before the unit gate.
const LANDING_GATE: Off<u8> = Off::new(0x3fd);
/// Definition `+1f0`: the biped's flags; bit 11 keeps it out of state 0's entry.
const BIPED_FLAGS: Off<u32> = Off::new(0x1f0);
/// A physics record's flags (`+4`; bit 11 has the cluster push), records
/// (`+70`, `0x60` bytes apiece) and their count (`+74`).
const PHYSICS_FLAGS: u32 = 0x04;
const PHYSICS_PARTS: u32 = 0x70;
const PHYSICS_PART_COUNT: u32 = 0x74;
/// A physics part: `0x60` bytes, `+40` points at its rigid body, whose
/// `+3c` points at its state, whose `+70` is the position.
const PART_STRIDE: u32 = 0x60;
const PART_RIGID: u32 = 0x40;
const RIGID_STATE: u32 = 0x3c;
const STATE_POSITION: u32 = 0x70;

guest_layout::layout! {
    /// The step's frame at `a` (`ESP` after the three saved registers).
    pub struct Frame: 0x60 {
        /// The body's flags bit 9, kept over the animation start.
        HELD_BIT held_bit @ 0x0f: u8,
        /// The records' summed weight.
        WEIGHT weight @ 0x10: f32,
        /// The record the push loop is at.
        RECORD_INDEX record_index @ 0x10: u32,
        /// State 1: the rounded period.
        PERIOD period @ 0x14: u32,
        /// The cluster word [`callee::CLUSTER`] answers.
        CLUSTER cluster @ 0x14: u32,
        /// The weight loop's record pointer.
        RECORD_CURSOR record_cursor @ 0x14: u32,
        /// The definition.
        DEFINITION definition @ 0x18: u32,
        /// The push's random spread (`1.5..3.25`).
        SPREAD spread @ 0x1c: f32,
        /// Then one over the largest reach.
        INVERSE_REACH inverse_reach @ 0x1c: f32,
        /// The record [`callee::CLUSTER_OBJECT`] answers.
        CLUSTER_OBJECT cluster_object @ 0x20: u32,
        /// The push's random lift (`0.75..1.5`).
        LIFT lift @ 0x24: f32,
        /// The records' weighted centroid.
        CENTROID centroid @ 0x28: [f32; 3],
        /// The cluster's vector, then the push direction.
        DIRECTION direction @ 0x34: [f32; 3],
        /// The offset from the centroid to the cluster.
        OFFSET offset @ 0x40: [f32; 3],
        /// The impulse handed to [`callee::IMPULSE`].
        IMPULSE impulse @ 0x4c: [f32; 3],
        /// The object argument's slot; state 1 spills the period's product
        /// there.
        ARGUMENT argument @ 0x5c: u32,
    }
}

/// Float `k` of the three-float field `f` of the structure at `base`.
fn component(base: u32, f: Off<[f32; 3]>, k: u32) -> u32 {
    f.at(base).wrapping_add(4 * k)
}

/// The address of the position in the state of the rigid body the part
/// slot at `slot` points to.
fn position<H: Callout>(h: &H, slot: u32) -> u32 {
    let rigid = h.read_u32(slot);
    h.read_u32(rigid.wrapping_add(RIGID_STATE)).wrapping_add(STATE_POSITION)
}

/// `fistp dword` of `v` under the game's round-to-nearest-even control
/// word: the integer indefinite for a value out of range.
fn fistp(v: f32) -> i32 {
    let r = v.round_ties_even();
    if r.is_nan() || r >= 2_147_483_648.0 || r < -2_147_483_648.0 { i32::MIN } else { r as i32 }
}

/// `e0ef0`; `entry` is the callee's `ESP` at its first instruction.
#[allow(unused_assignments, unused_variables, clippy::too_many_lines)]
pub async fn state3_step<H: Callout>(h: &mut H, entry: u32, object: u32, entry_edi: u32) -> u8 {
    let t = entry.wrapping_sub(0x4c);
    // `ebx`, `ebp` and `esi` are pushed; `edi` joins them past the gates.
    let a = t.wrapping_sub(12);
    h.enter(a.wrapping_sub(4));
    let mut x = Xmm::new();
    let mut esi;
    let mut res = 0u8;

    let header = h.header(Datum(object));
    let body = h.read_u32(header.wrapping_add(8));
    let idx = object & 0xffff;
    let state = i32::from(h.field(kind_part(body), BipedPart::STATE3_FLAG) as i8);
    if state != 0 && state != 1 {
        if h.field(body, LATCH) & 1 != 0 {
            return res;
        }
        h.call("biped state fallback e18d0", GuestCall::new(FALLBACK).eax(object).ebx(body).args([1])).await;
        return res;
    }
    if state == 1 {
        let debug = h.read_u8(DEBUG_BYTES) != 0;
        if !debug && h.field(body, LATCH) & 1 != 0 {
            if object != NONE && h.field(body, tail::NODE_WORD) != 0xffff {
                h.set_field(body, ObjectCore::BODY_FLAGS, h.field(body, ObjectCore::BODY_FLAGS) | 0x2000_0000);
            }
            let vector = h.read_u32(WAKE_VECTOR);
            h.set_field(kind_part(body), BipedPart::STATE3_FLAG, 2);
            h.call("biped state 1 wake b77d0", GuestCall::new(WAKE).eax(vector).esi(object).args([vector])).await;
            h.call("biped state 1 request 1c3770", GuestCall::new(REQUEST).args([object, 0])).await;
            let counter = h.read_u32(COUNTER);
            h.write_u32(counter.wrapping_add(0x1130), h.read_u32(counter.wrapping_add(0x1130)).wrapping_sub(1));
            return 1;
        }
        let clock = h.read_u32(CLOCK);
        let rate = f32::from(h.read_u16(clock.wrapping_add(2)) as i16);
        let mut s = crate::sse::Sse::new();
        let scaled = s.mul(rate, h.f32_at(K_RATE));
        // retail spills the product (`[esp + 5c]`) and the rounded period
        // (`[esp + 14]`, frame word `+8`) before the `idiv` reads it.
        h.put_f32(Frame::ARGUMENT.at(a), scaled);
        let period = fistp(scaled);
        h.set_field(a, Frame::PERIOD, period as u32);
        let tick = h.read_u32(clock.wrapping_add(8)).wrapping_add(idx) as i32;
        // `idiv`: a zero or overflowing divisor faults on retail's CPU.
        // A zero or overflowing divisor faults on retail; the periodic is skipped.
        let due = match tick.checked_rem(period) {
            Some(r) => r == 0,
            None => logging::gap!(false, "biped state 1: the periodic's divide faults ({tick} / {period}); periodic skipped"),
        };
        if due {
            super::state1::periodic(h, a.wrapping_sub(4), object).await;
        }
        // `e1a80` and `e0e00` are `super::state1`'s kernels, called at `A`.
        super::state1::tick(h, a.wrapping_sub(4), object).await;
        return 1;
    }

    // State 0.
    esi = body.wrapping_add(tail::TIMER_BLOCK);
    let mut gate = true;
    if h.field(body, LANDING_GATE) != 0 && h.read_u8(esi.wrapping_add(0x12)) == 0 {
        // No call intervenes. e4050 already rejects +c1 bit 0.
        gate = super::post::landing_at(h, body);
    }
    if gate {
        let r = h.call("biped state 0 unit gate 1ecef0", GuestCall::new(UNIT_GATE).eax(esi)).await;
        if r.eax as u8 == 0 {
            return res;
        }
    }
    let def = h.definition(h.read_u32(body));
    let def2 = h.definition(h.field(def, Bipd::MODEL).0);
    if h.read_u32(def2.wrapping_add(0x24)) == NONE {
        return res;
    }
    esi = u32::from(h.read_u16(BipedPart::FLAGS.at(kind_part(body))));
    if (esi >> 10) & 1 != 0 {
        return res;
    }
    res = 1;
    if h.read_u8(DEBUG_BYTES.wrapping_add(1)) != 0 {
        h.set_field(kind_part(body), BipedPart::MARKS, h.field(kind_part(body), BipedPart::MARKS) | 1);
        return res;
    }
    if (h.field(def, BIPED_FLAGS) >> 11) & 1 != 0 {
        return res;
    }
    let held = (h.field(kind_part(body), UnitPart::FLAGS) >> 27) & 1 != 0 && (esi >> 9) & 1 == 0;
    let gate_arg = u32::from(!held);
    let r = h.call("biped state 0 state gate 138fa0", GuestCall::new(STATE_GATE).ecx(gate_arg).args([gate_arg])).await;
    if r.eax as u8 == 0 {
        h.set_field(kind_part(body), BipedPart::MARKS, h.field(kind_part(body), BipedPart::MARKS) | 2);
        return res;
    }
    let first = h.call("biped state 0 animation 10f720", GuestCall::new(ANIMATION_READY).eax(object).ecx(r.ecx).esi(esi).args([1])).await;
    esi = first.eax;
    let second = h.call("biped state 0 animation 10f720", GuestCall::new(ANIMATION_READY).eax(object).ecx(first.ecx).esi(esi).args([0])).await;
    if (h.field(kind_part(body), UnitPart::FLAGS) >> 27) & 1 == 0 && (first.eax == 2 || second.eax == 2) {
        return res;
    }
    h.set_field(kind_part(body), BipedPart::STATE3_FLAG, 1);
    h.call("biped state 0 settle b9b90", GuestCall::new(SETTLE).edx(0).args([object])).await;
    esi = 0x100;
    if h.read_u8(DEBUG_BYTES) != 0 {
        h.write_u16(ObjectCore::PHYSICS_FLAGS.at(body), h.read_u16(ObjectCore::PHYSICS_FLAGS.at(body)) | 0x100);
    }
    let held_bit = ((u32::from(h.read_u16(BipedPart::FLAGS.at(kind_part(body)))) >> 9) & 1) as u8;
    h.set_field(a, Frame::HELD_BIT, held_bit);
    // `e16b0` (`super::state1::animation_start`) below the pushed object.
    let started = super::state1::animation_start(h, a.wrapping_sub(8), object).await;
    if started == 0 {
        h.set_field(kind_part(body), BipedPart::STATE3_FLAG, 0);
        h.write_u16(BipedPart::FLAGS.at(kind_part(body)), h.read_u16(BipedPart::FLAGS.at(kind_part(body))) | esi as u16);
        return res;
    }
    let counter = h.read_u32(COUNTER);
    h.write_u32(counter.wrapping_add(0x1130), h.read_u32(counter.wrapping_add(0x1130)).wrapping_add(1));
    let physics = h.field(body, ObjectCore::PHYSICS);
    if physics == NONE {
        h.set_field(kind_part(body), BipedPart::MARKS, h.field(kind_part(body), BipedPart::MARKS) & 0xfe);
        return res;
    }
    // `edi` is pushed: every `[esp + x]` below is `a + x - 4` until the
    // pushed arguments move it again. `record` is the physics record
    // (retail's `edi`), handed to the weight and impulse callees.
    let rows = h.read_u32(PHYSICS_RECORDS);
    let rows = h.read_u32(rows.wrapping_add(0x44));
    let record = (physics & 0xffff).wrapping_mul(0xa0).wrapping_add(rows);
    'entry: {
        if (h.read_u32(record.wrapping_add(PHYSICS_FLAGS)) >> 11) & 1 == 0 {
            break 'entry;
        }
        let out = Frame::CLUSTER.at(a);
        let direction = Frame::DIRECTION.at(a);
        let timer = body.wrapping_add(tail::TIMER_BLOCK);
        let r = h.call("biped state 0 cluster 1ed430", GuestCall::new(CLUSTER).ecx(timer).esi(direction).args([out])).await;
        if r.eax as u8 == 0 {
            break 'entry;
        }
        let cluster = h.field(a, Frame::CLUSTER);
        let r = h.call("biped state 0 cluster object 183c60", GuestCall::new(CLUSTER_OBJECT).ecx(object).args([cluster])).await;
        let cluster_object = r.eax;
        h.set_field(a, Frame::CLUSTER_OBJECT, cluster_object);
        if cluster_object == NONE {
            break 'entry;
        }
        // Retail loads the tag and the cluster table here and keeps
        // neither.
        let _ = h.read_u32(body);
        let _ = h.read_u32(CLUSTER_TABLE);
        let random = h.read_u32(RANDOM_STATE);
        let def = h.definition(h.read_u32(body));
        h.set_field(a, Frame::DEFINITION, def);
        let r = h.call("biped state 0 random 259d0", GuestCall::new(RANDOM_RANGE).ecx(random).args([0x3fc0_0000, 0x4050_0000])).await;
        h.write_u32(Frame::SPREAD.at(a), f32_from_f80(r.st0.expect("biped state 0: 259d0 left nothing in st(0)")).to_bits());
        let r = h.call("biped state 0 random 259d0", GuestCall::new(RANDOM_RANGE).ecx(random).args([0x3f40_0000, 0x3fc0_0000])).await;
        h.write_u32(Frame::LIFT.at(a), f32_from_f80(r.st0.expect("biped state 0: 259d0 left nothing in st(0)")).to_bits());

        // `e1214`: the parts' centroid, weighted by `1d0bb0` and starting
        // from the unit vector, and the cluster part's position.
        let unit = h.read_u32(UNIT_VECTOR);
        let ux = h.read_u32(unit);
        let uy = h.read_u32(unit.wrapping_add(4));
        let uz = h.read_u32(unit.wrapping_add(8));
        x.r[3] = 0.0;
        h.write_u32(Frame::CENTROID.at(a), ux);
        x.r[6] = h.f32_at(Frame::CENTROID.at(a));
        let cluster_part = cluster_object.wrapping_mul(3) << 5;
        let count = h.read_u32(record.wrapping_add(PHYSICS_PART_COUNT));
        h.write_u32(component(a, Frame::CENTROID, 1), uy);
        let parts = h.read_u32(record.wrapping_add(PHYSICS_PARTS));
        x.r[5] = h.f32_at(component(a, Frame::CENTROID, 1));
        h.write_u32(component(a, Frame::CENTROID, 2), uz);
        let at = position(h, cluster_part.wrapping_add(parts).wrapping_add(PART_RIGID));
        x.r[1] = h.f32_at(at);
        x.r[2] = h.f32_at(at.wrapping_add(4));
        x.r[7] = h.f32_at(at.wrapping_add(8));
        x.r[4] = h.f32_at(component(a, Frame::CENTROID, 2));
        h.set_field(a, Frame::WEIGHT, x.r[3]);
        h.put_f32(Frame::OFFSET.at(a), x.r[1]);
        h.put_f32(component(a, Frame::OFFSET, 1), x.r[2]);
        h.put_f32(component(a, Frame::OFFSET, 2), x.r[7]);
        if count as i32 > 0 {
            h.set_field(a, Frame::RECORD_CURSOR, parts.wrapping_add(PART_RIGID));
            let mut k = 0u32;
            loop {
                let call = x.pass(GuestCall::new(RECORD_WEIGHT).eax(k).ecx(record), &[3, 4, 5, 6]);
                let r = h.call("biped state 0 record weight 1d0bb0", call).await;
                x.adopt(&r, &[3, 4, 5, 6]);
                x.r[0] = f32::from_bits(r.xmm0 as u32);
                let cursor = h.field(a, Frame::RECORD_CURSOR);
                let at = position(h, cursor);
                x.r[1] = h.f32_at(at.wrapping_add(4));
                x.r[2] = h.f32_at(at.wrapping_add(8));
                let weight = Xmm::cvtt(x.r[0]);
                x.r[0] = h.f32_at(at);
                x.r[3] = (weight as i32) as f32;
                x.mul(0, x.r[3]);
                x.mul(1, x.r[3]);
                x.mul(2, x.r[3]);
                x.add(3, h.field(a, Frame::WEIGHT));
                k = k.wrapping_add(1);
                x.add(0, x.r[6]);
                x.add(1, x.r[5]);
                x.add(2, x.r[4]);
                x.r[6] = x.r[0];
                x.r[5] = x.r[1];
                x.r[4] = x.r[2];
                h.set_field(a, Frame::WEIGHT, x.r[3]);
                h.set_field(a, Frame::RECORD_CURSOR, cursor.wrapping_add(PART_STRIDE));
                if k as i32 >= count as i32 {
                    break;
                }
            }
            x.r[7] = h.f32_at(component(a, Frame::OFFSET, 2));
            x.r[2] = h.f32_at(component(a, Frame::OFFSET, 1));
            x.r[1] = h.f32_at(Frame::OFFSET.at(a));
        }

        // `e1306`: the centroid over the weight; the offset from it to the
        // cluster part, normalised.
        x.r[0] = h.f32_at(K_ONE);
        x.div(0, x.r[3]);
        x.mul(6, x.r[0]);
        x.mul(5, x.r[0]);
        x.mul(4, x.r[0]);
        x.sub(1, x.r[6]);
        x.sub(2, x.r[5]);
        x.sub(7, x.r[4]);
        h.put_f32(Frame::CENTROID.at(a), x.r[6]);
        h.put_f32(component(a, Frame::CENTROID, 1), x.r[5]);
        h.put_f32(component(a, Frame::CENTROID, 2), x.r[4]);
        h.put_f32(Frame::OFFSET.at(a), x.r[1]);
        h.put_f32(component(a, Frame::OFFSET, 1), x.r[2]);
        h.put_f32(component(a, Frame::OFFSET, 2), x.r[7]);
        let r = h.call("biped state 0 normalise 30bf0", GuestCall::new(NORMALISE).eax(Frame::OFFSET.at(a))).await;
        x.r[0] = f32::from_bits(r.xmm0 as u32);
        if !x.cmp(x.r[0], h.f32_at(MIN_OFFSET)).ja() {
            break 'entry;
        }

        // `e1364`: the cluster's direction less its part along the
        // offset, normalised.
        x.r[2] = h.f32_at(component(a, Frame::DIRECTION, 2));
        x.r[4] = h.f32_at(Frame::OFFSET.at(a));
        x.r[1] = h.f32_at(Frame::DIRECTION.at(a));
        x.r[6] = h.f32_at(component(a, Frame::OFFSET, 2));
        x.r[5] = h.f32_at(component(a, Frame::OFFSET, 1));
        x.r[0] = x.r[4];
        x.mul(0, x.r[1]);
        x.r[3] = x.r[2];
        x.mul(3, x.r[6]);
        x.add(0, x.r[3]);
        x.r[3] = h.f32_at(component(a, Frame::DIRECTION, 1));
        x.r[7] = x.r[3];
        x.mul(7, x.r[5]);
        x.add(0, x.r[7]);
        x.mul(4, x.r[0]);
        x.mul(5, x.r[0]);
        x.mul(6, x.r[0]);
        x.sub(1, x.r[4]);
        x.sub(3, x.r[5]);
        x.sub(2, x.r[6]);
        h.put_f32(Frame::DIRECTION.at(a), x.r[1]);
        h.put_f32(component(a, Frame::DIRECTION, 1), x.r[3]);
        h.put_f32(component(a, Frame::DIRECTION, 2), x.r[2]);
        let r = h.call("biped state 0 normalise 30bf0", GuestCall::new(NORMALISE).eax(direction)).await;
        x.r[0] = f32::from_bits(r.xmm0 as u32);
        x.r[4] = 0.0;
        if x.ucmp(x.r[0], x.r[4]).jnp() {
            break 'entry;
        }

        // `e13e8`: the direction scaled by the definition's push (capped)
        // and the spread; the parts' farthest reach along the offset.
        let def = h.field(a, Frame::DEFINITION);
        x.r[1] = h.field(def, Bipd::HEADSHOT_ACCELERATION_SCALE);
        x.r[0] = h.f32_at(PUSH_CAP);
        if !x.cmp(x.r[1], x.r[0]).ja() {
            x.r[0] = x.r[1];
        }
        x.mul(0, h.field(a, Frame::SPREAD));
        x.r[7] = h.f32_at(component(a, Frame::DIRECTION, 1));
        x.r[1] = h.f32_at(component(a, Frame::DIRECTION, 2));
        x.r[6] = x.r[0];
        x.mul(6, h.f32_at(Frame::DIRECTION.at(a)));
        x.mul(7, x.r[0]);
        x.mul(1, x.r[0]);
        h.put_f32(Frame::DIRECTION.at(a), x.r[6]);
        h.put_f32(component(a, Frame::DIRECTION, 1), x.r[7]);
        h.put_f32(component(a, Frame::DIRECTION, 2), x.r[1]);
        x.r[3] = x.r[4];
        if count as i32 > 0 {
            let parts = h.read_u32(record.wrapping_add(PHYSICS_PARTS));
            let mut slot = parts.wrapping_add(PART_RIGID);
            let mut left = count;
            loop {
                let at = position(h, slot);
                x.r[0] = h.f32_at(at);
                x.sub(0, h.f32_at(Frame::CENTROID.at(a)));
                x.r[2] = h.f32_at(at.wrapping_add(8));
                x.r[1] = h.f32_at(at.wrapping_add(4));
                x.sub(2, h.f32_at(component(a, Frame::CENTROID, 2)));
                x.mul(0, h.f32_at(Frame::OFFSET.at(a)));
                x.sub(1, h.f32_at(component(a, Frame::CENTROID, 1)));
                x.mul(2, h.f32_at(component(a, Frame::OFFSET, 2)));
                x.mul(1, h.f32_at(component(a, Frame::OFFSET, 1)));
                x.add(0, x.r[2]);
                x.add(0, x.r[1]);
                if !x.cmp(x.r[3], x.r[0]).ja() {
                    x.r[3] = x.r[0];
                }
                slot = slot.wrapping_add(PART_STRIDE);
                left = left.wrapping_sub(1);
                if left == 0 {
                    break;
                }
            }
        }
        h.set_field(a, Frame::RECORD_INDEX, 0);
        if count as i32 <= 0 {
            h.set_field(kind_part(body), BipedPart::MARKS, h.field(kind_part(body), BipedPart::MARKS) & 0xfe);
            return res;
        }

        // `e14af`: an impulse on each part: the direction scaled by the
        // part's reach over the farthest (by `BEHIND_SCALE` behind the
        // centroid, and `CLUSTER_SCALE` more for the cluster's part), lifted.
        x.r[5] = h.f32_at(K_ONE);
        x.div(5, x.r[3]);
        h.set_field(a, Frame::INVERSE_REACH, x.r[5]);
        let mut offset = 0u32;
        let mut index = 0u32;
        let mut first = true;
        loop {
            if !first {
                x.r[7] = h.f32_at(component(a, Frame::DIRECTION, 1));
                x.r[5] = h.field(a, Frame::INVERSE_REACH);
                x.r[6] = h.f32_at(Frame::DIRECTION.at(a));
                x.r[4] = 0.0;
                index = h.field(a, Frame::RECORD_INDEX);
            }
            first = false;
            let parts = h.read_u32(record.wrapping_add(PHYSICS_PARTS));
            let at = position(h, parts.wrapping_add(offset).wrapping_add(PART_RIGID));
            x.r[0] = h.f32_at(at);
            x.sub(0, h.f32_at(Frame::CENTROID.at(a)));
            x.r[2] = h.f32_at(at.wrapping_add(8));
            x.r[1] = h.f32_at(at.wrapping_add(4));
            x.sub(1, h.f32_at(component(a, Frame::CENTROID, 1)));
            x.sub(2, h.f32_at(component(a, Frame::CENTROID, 2)));
            x.mul(0, h.f32_at(Frame::OFFSET.at(a)));
            x.mul(2, h.f32_at(component(a, Frame::OFFSET, 2)));
            x.mul(1, h.f32_at(component(a, Frame::OFFSET, 1)));
            x.add(0, x.r[2]);
            x.add(0, x.r[1]);
            let behind = x.cmp(x.r[4], x.r[0]).ja();
            x.r[1] = if behind { h.f32_at(BEHIND_SCALE) } else { h.f32_at(K_ONE) };
            let cluster_part = index == h.field(a, Frame::CLUSTER_OBJECT);
            x.mul(1, x.r[5]);
            x.mul(1, x.r[0]);
            x.r[0] = x.r[1];
            if cluster_part {
                x.mul(0, h.f32_at(CLUSTER_SCALE));
            }
            x.r[1] = h.f32_at(component(a, Frame::DIRECTION, 2));
            x.mul(1, x.r[0]);
            x.add(1, h.field(a, Frame::LIFT));
            x.mul(6, x.r[0]);
            x.mul(7, x.r[0]);
            let impulse = Frame::IMPULSE.at(a);
            h.put_f32(impulse, x.r[6]);
            h.put_f32(component(a, Frame::IMPULSE, 1), x.r[7]);
            h.put_f32(component(a, Frame::IMPULSE, 2), x.r[1]);
            h.call("biped state 0 impulse 1d1010", GuestCall::new(IMPULSE).ecx(index).edx(impulse).esi(record)).await;
            let next = h.field(a, Frame::RECORD_INDEX).wrapping_add(1);
            let count = h.read_u32(record.wrapping_add(PHYSICS_PART_COUNT));
            offset = offset.wrapping_add(PART_STRIDE);
            // Retail stores the index back (`[esp + 14]`) before the `jl`.
            h.set_field(a, Frame::RECORD_INDEX, next);
            if next as i32 >= count as i32 {
                break;
            }
        }
        h.set_field(kind_part(body), BipedPart::MARKS, h.field(kind_part(body), BipedPart::MARKS) & 0xfe);
        return res;
    }
    // `e15b7`: no cluster: one impulse, the offset vector scaled, on the
    // part `b67a0` names.
    if (h.read_u32(record.wrapping_add(PHYSICS_PART_COUNT)) as i32) > 0 {
        let vector = h.read_u32(OFFSET_VECTOR);
        x.r[0] = h.f32_at(CLUSTER_SCALE);
        x.r[1] = h.f32_at(vector);
        x.mul(1, x.r[0]);
        h.put_f32(Frame::IMPULSE.at(a), x.r[1]);
        x.r[1] = h.f32_at(vector.wrapping_add(4));
        x.mul(1, x.r[0]);
        h.put_f32(component(a, Frame::IMPULSE, 1), x.r[1]);
        x.r[1] = h.f32_at(vector.wrapping_add(8));
        x.mul(1, x.r[0]);
        h.put_f32(component(a, Frame::IMPULSE, 2), x.r[1]);
        let r = h.call("biped state 0 record index b67a0", GuestCall::new(RECORD_INDEX).ecx(record)).await;
        let index = i32::from(r.eax as u16 as i16) as u32;
        h.call("biped state 0 impulse 1d1010", GuestCall::new(IMPULSE).ecx(index).edx(Frame::IMPULSE.at(a)).esi(record)).await;
    }
    h.set_field(kind_part(body), BipedPart::MARKS, h.field(kind_part(body), BipedPart::MARKS) & 0xfe);
    res
}
