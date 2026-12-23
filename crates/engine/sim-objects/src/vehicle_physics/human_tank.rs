//! The human tank's physics (vehicle type 0, retail `f1cd0`,
//! `VEHICLE_TREAD_UPDATE`, the jump table's `f007f`: the treads), as a typed kernel
//! (docs/engine/sim-objects/object-update-bodies-units.md,
//! "Slice 10 body"), transcribed from `h2 disasm`.
//!
//! `f1cd0 (ebx: object; stack: buffer)`; `ret 4`. The speed (the length of
//! the driver's throttle `+1b0`, on the x87 under 53-bit precision), at most
//! 1, drives the engine (`f1740`, then `f1950`, which moves the engine
//! speed `+378` through the gears `+38b`); the gear's power (`f14f0`, times
//! `+378`) splits between the treads by the steering `+358` over the
//! definition's turn limit `+22c`. Each contact (`+b9c`, `d8h` apart) takes
//! its side's tread speed by parity, left on even, right on odd. The tread
//! travels `+368` and `+36c` move by the speeds over the step and wrap at
//! the definition's `+20c` (the CRT's `fmod`), else are zero. The tail is
//! the contact solver ([`super::solve`], with `f5e00`'s fraction) and the
//! two callees after it.
//!
//! Every other guest callee stays one [`Callout`] with the registers and
//! stack arguments retail sets (the names in [`callee`]); `fmod` takes its
//! operands on the x87 stack and answers in `st(0)`. The frame is
//! retail's: `a` below is `ESP` after the three saved registers, a retail
//! `[esp + x]` there is `a + x`, and `a + 20` is the stack argument's slot,
//! which retail reuses for the `fmod` operand. Each op runs on the game's
//! SSE ([`Sse`]) in retail's operand order, the x87 sequences on [`Fpu`].
//! No value lives in a register across a callee.

use guest_layout::Datum;
use guest_layout::entry::{GuestCall, f80_from_f32};
use sim_tags::generated::layout::Vehi;
use x87::abi::arith_op;

use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;
use crate::unit_part::UnitPart;
use crate::vehicle::VehiclePart;
use crate::vehicle_gather::{FRICTION_CONTACTS, FrictionContact, buffer_definition};

/// Bytes of the frame below the entry's `ESP`: `10h` of locals and three
/// saved registers.
pub const FRAME_BYTES: u32 = 0x1c;

/// The guest functions the update calls.
pub mod callee {
    /// `f1740 (eax: object; stack: speed) -> eax`; `ret 4`: the engine's
    /// load.
    pub const ENGINE_LOAD: u32 = 0x000f_1740;
    /// `f1950 (stack: object, speed, load)`; `ret 0Ch`: the engine and
    /// gears (`+378`, `+38b`).
    pub const ENGINE_GEARS: u32 = 0x000f_1950;
    /// `f14f0 (ecx: object, ax: gear) -> xmm0`: the gear's power.
    pub const GEAR_POWER: u32 = 0x000f_14f0;
    /// `f5e00 (eax: object) -> xmm0`: the solver's fraction.
    pub const SOLVER_FRACTION: u32 = 0x000f_5e00;
    /// `f1c80 (eax: object, edx: buffer)`: the contacts' summary.
    pub const CONTACT_SUMMARY: u32 = 0x000f_1c80;
    /// `f5ee0 (eax: object)`: the after-step.
    pub const AFTER_STEP: u32 = 0x000f_5ee0;
    /// The CRT's `_CIfmod` (`st(1)` over `st(0)`, both popped).
    pub const FMOD: u32 = 0x0037_3b6a;
}

/// The guest globals and image constants the update reads.
pub mod global {
    /// The game time globals' pointer (a tick's seconds at `+4`).
    pub const CLOCK: u32 = 0x0051_0c54;
    /// `0.001`: the floor under the turn limit and the wrap length.
    pub const FLOOR: u32 = 0x0045_dc70;
    /// `1.0`.
    pub const ONE: u32 = 0x0045_dbc0;
}
use callee::*;
use global::*;

guest_layout::layout! {
    /// The update's frame (`ESP` after the three saved registers); `+20` is
    /// the stack argument's slot, which retail reuses. Several slots hold
    /// one value and then another; each name is one of them.
    pub struct Frame: 0x24 {
        /// The speed at most one, handed to [`callee::ENGINE_LOAD`].
        LOAD_SPEED load_speed @ 0x0c: f32,
        /// The throttle's length, then the speed at most one again, handed
        /// to [`callee::ENGINE_GEARS`].
        SPEED speed @ 0x10: f32,
        GEARS_SPEED gears_speed @ 0x10: f32,
        /// A tick's seconds.
        STEP step @ 0x14: f32,
        /// The steering over the turn limit, then the right tread's speed.
        RATIO ratio @ 0x18: f32,
        RIGHT right @ 0x18: f32,
        /// A tread's travel, the operand and answer of the CRT's `fmod`.
        TRAVEL travel @ 0x20: f32,
    }
}

/// `fmod(dividend, divisor)` through the CRT, both loaded with `fld dword`:
/// its answer stored with `fstp dword`, and the `eax` the CRT leaves.
pub(super) async fn fmod<H: Callout>(h: &mut H, what: &'static str, dividend: u32, divisor: u32) -> (u32, u32) {
    let c = GuestCall::new(FMOD).st(f80_from_f32(f32::from_bits(dividend))).st(f80_from_f32(f32::from_bits(divisor)));
    let r = h.call(what, c).await;
    let mut f = Fpu::new();
    f.ld_f80(r.st0.unwrap_or_else(|| panic!("vehicle physics: {what} left nothing in st(0)")));
    (f.store(true), r.eax)
}

/// Moves a tread's travel `travel` (already advanced by its speed over the
/// step) into `0..wrap`: `travel` itself, or the wrap added back when it is
/// not above zero, through the CRT's `fmod`; nothing when the wheel
/// circumference is not above the floor.
async fn wrap_travel<H: Callout>(h: &mut H, s: &mut Sse, a: u32, def: u32, travel: f32) -> Option<f32> {
    let zero = 0.0f32;
    let wrap = h.field(def, Vehi::WHEEL_CIRCUMFERENCE);
    if s.above(wrap, h.f32_at(FLOOR)) {
        let v = if s.above(travel, zero) { travel } else { s.add(travel, wrap) };
        h.set_field(a, Frame::TRAVEL, v);
        let (dividend, divisor) = (h.field(a, Frame::TRAVEL).to_bits(), h.field(def, Vehi::WHEEL_CIRCUMFERENCE).to_bits());
        let (r, _) = fmod(h, "tread fmod 373b6a", dividend, divisor).await;
        h.set_field(a, Frame::TRAVEL, f32::from_bits(r));
        Some(h.field(a, Frame::TRAVEL))
    } else {
        None
    }
}

/// The update (`f1cd0`); `entry` is the callee's `ESP` at its first instruction. The
/// answer is the `eax` retail leaves (`f5ee0`'s; no caller reads it).
#[allow(clippy::too_many_lines)]
pub async fn human_tank<H: Callout>(h: &mut H, entry: u32, object: u32, buffer: u32) -> u32 {
    let a = entry.wrapping_sub(FRAME_BYTES);
    h.enter(a);
    let mut s = Sse::new();
    let mut f = Fpu::new();
    let zero = 0.0f32;

    let step = h.f32_at(h.read_u32(CLOCK).wrapping_add(4));
    let body = h.body(Datum(object));
    let def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
    // The unit and vehicle fields share the kind part.
    let part = kind_part(body);

    // The speed: the throttle's length on the x87, stored as `f32`.
    let [forward, left_throttle, up_throttle] = [0, 1, 2].map(|k| h.element(part, UnitPart::THROTTLE, k).to_bits());
    f.ld(up_throttle);
    f.ld(left_throttle);
    f.ld(forward);
    f.ld_st(0);
    f.op_st(arith_op::MUL, 0, 1);
    f.ld_st(2);
    f.op_st(arith_op::MUL, 0, 3);
    f.faddp();
    f.ld_st(3);
    f.op_st(arith_op::MUL, 0, 4);
    f.faddp();
    f.sqrt();
    f.store_st(3, true);
    f.drop_top();
    f.drop_top();
    h.set_field(a, Frame::STEP, step);
    h.set_field(a, Frame::SPEED, f32::from_bits(f.store(true)));

    // The steering over the turn limit (at least the floor), and the speed
    // at most 1 (twice, at `a + c` and `a + 10`).
    let floor = h.f32_at(FLOOR);
    let limit = h.field(def, Vehi::MAXIMUM_LEFT_SLIDE);
    let limit = if s.above(floor, limit) { floor } else { limit };
    let ratio = s.div(h.field(part, VehiclePart::INPUT_358), limit);
    let one = h.f32_at(ONE);
    h.set_field(a, Frame::RATIO, ratio);
    let speed = h.field(a, Frame::SPEED);
    h.set_field(a, Frame::LOAD_SPEED, one);
    if !s.above(speed, one) {
        h.set_field(a, Frame::LOAD_SPEED, speed);
    }
    h.set_field(a, Frame::GEARS_SPEED, one);
    if !s.above(speed, one) {
        h.set_field(a, Frame::GEARS_SPEED, speed);
    }

    let raw = h.field(a, Frame::LOAD_SPEED).to_bits();
    // At f1da4/f1db0 ESI still holds the body and EDI the byte
    // displacement in the array of 12-byte headers (f1cf0..f1cf6).
    let offset = (object & 0xffff) * 12;
    let load = h.call("tread engine load f1740", GuestCall::new(ENGINE_LOAD).eax(object).esi(body).args([raw])).await;
    let raw = h.field(a, Frame::GEARS_SPEED).to_bits();
    let engine = h.call("tread engine f1950", GuestCall::new(ENGINE_GEARS).edi(offset).args([object, raw, load.eax])).await;

    // The gear's power (none without a gear) and its size.
    let gear = h.field(part, VehiclePart::GEAR) as i8 as i16 as u16;
    let (power, size) = if gear == 0xffff {
        (zero, zero)
    } else {
        let ax = (engine.eax & 0xffff_0000) | u32::from(gear);
        let r = h.call("tread gear power f14f0", GuestCall::new(GEAR_POWER).ecx(object).eax(ax)).await;
        let part = kind_part(h.body(Datum(object)));
        let power = s.mul(f32::from_bits(r.xmm0 as u32), h.field(part, VehiclePart::INPUT_378));
        let size = if s.below(power, zero) { s.sub(zero, power) } else { power };
        (power, size)
    };

    // The treads' speeds: `(1 - |r|) p - |p| r` on the left, `+ |p| r` on
    // the right.
    let ratio = h.field(a, Frame::RATIO);
    let ratio_size = if s.below(ratio, zero) { s.sub(zero, ratio) } else { ratio };
    let turning = s.below(ratio, zero);
    let one = h.f32_at(ONE);
    let turn = s.mul(size, ratio);
    let left = {
        let rest = s.sub(one, ratio_size);
        let drive = s.mul(rest, power);
        s.sub(drive, turn)
    };
    let ratio_size = if turning { s.sub(zero, ratio) } else { ratio };
    let right = {
        let rest = s.sub(one, ratio_size);
        let drive = s.mul(rest, power);
        s.add(drive, turn)
    };
    h.set_field(a, Frame::RIGHT, right);
    let contacts = |h: &H| h.field(buffer_definition(h, buffer), Vehi::FRICTION_POINTS_COUNT);
    if contacts(h) > 0 {
        let mut i = 0u32;
        let mut contact = buffer.wrapping_add(FRICTION_CONTACTS);
        loop {
            h.set_field(contact, FrictionContact::SPIN, if i & 1 != 0 { right } else { left });
            i = i.wrapping_add(1);
            contact = contact.wrapping_add(FrictionContact::SIZE);
            if i as i32 >= contacts(h) {
                break;
            }
        }
    }

    // The left tread's travel, wrapped.
    let travel = {
        let p = s.mul(left, h.field(a, Frame::STEP));
        s.add(p, h.element(part, VehiclePart::TREADS, 0))
    };
    h.set_element(part, VehiclePart::TREADS, 0, travel);
    let (left_travel, right) = match wrap_travel(h, &mut s, a, def, travel).await {
        Some(v) => (v, h.field(a, Frame::RIGHT)),
        None => (zero, right),
    };

    // The right tread's travel, wrapped.
    let travel = {
        let p = s.mul(right, h.field(a, Frame::STEP));
        s.add(p, h.element(part, VehiclePart::TREADS, 1))
    };
    h.set_element(part, VehiclePart::TREADS, 0, left_travel);
    h.set_element(part, VehiclePart::TREADS, 1, travel);
    let right_travel = wrap_travel(h, &mut s, a, def, travel).await.unwrap_or(zero);
    h.set_element(part, VehiclePart::TREADS, 1, right_travel);

    // The solver (`push 0; push 0`, `f5e00`'s fraction, the buffer, the
    // object), then the two callees after it.
    let fraction = h.call("tread fraction f5e00", GuestCall::new(SOLVER_FRACTION).eax(object)).await;
    super::solve::pushed(h, a.wrapping_sub(0x18), [object, buffer, fraction.xmm0 as u32, 0, 0]).await;
    h.call("tread contacts f1c80", GuestCall::new(CONTACT_SUMMARY).eax(object).edx(buffer)).await;
    h.call("tread after f5ee0", GuestCall::new(AFTER_STEP).eax(object)).await.eax
}
