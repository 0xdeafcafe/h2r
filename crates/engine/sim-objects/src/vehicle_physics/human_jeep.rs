//! The human jeep's physics (vehicle type 1, retail `f1f80`,
//! `VEHICLE_WHEEL_UPDATE`, the jump table's `f0090`: the wheels), as a typed kernel
//! (docs/engine/sim-objects/object-update-bodies-units.md,
//! "Slice 10 body"), transcribed from `h2 disasm`.
//!
//! `f1f80 (stack: object, buffer)`; `ret 8`. Half the steering angle
//! `+35c` gives a quaternion about z (`fcos`, `fsin` on the x87). After
//! `f5bf0`, the engine (`f1740` on the speed `+1b0`, then `f1950`) and the
//! gear's power (`f14f0`, times `+378`) give the wheels' spin, zero while
//! the engine byte `+384` over the step is under `[45dbbc]` or the flags
//! `+148` bit 1 is set (the wheels then also mark each contact's `+5b`).
//! Each contact (`+b38`, `d8h` apart) takes the spin at `+64`; a friction
//! point (the definition's rows at `[buffer+4]+48`, `4ch` each) with flag
//! bit 2 turns its basis by the steering (`141e10`, `142a60`), bit 3 by its
//! negative, any other copies the buffer's basis `+c`. The tail is the
//! contact solver ([`super::solve`], with `f5e00`'s fraction) and the two
//! callees after it; then the wheels' travels `+360` and (unless `+348`
//! bit 5) `+364` move by the spin over the step and wrap at the
//! definition's `+20c` (the CRT's `fmod`), else are zero.
//!
//! Every other guest callee stays one [`Callout`] with the registers and
//! stack arguments retail sets (the names in [`callee`] and
//! [`super::human_tank::callee`]). The frame is retail's: `a` below is `ESP` after
//! the four saved registers, a retail `[esp + x]` there is `a + x`, and
//! `a + 44`, `a + 48` are the stack arguments' slots, which retail reuses.
//! Each op runs on the game's SSE ([`Sse`]) in retail's operand order, the
//! x87 sequences on [`Fpu`]. No value lives in a register across a callee.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::{Vehi, VehiFrictionPoints};
use x87::abi::arith_op;

use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;
use crate::unit_part::UnitPart;
use crate::vehicle::VehiclePart;
use crate::vehicle_gather::{ContactBuffer, FRICTION_CONTACTS, FrictionContact, buffer_definition};

use super::human_tank::callee::{AFTER_STEP, CONTACT_SUMMARY, ENGINE_GEARS, ENGINE_LOAD, GEAR_POWER, SOLVER_FRACTION};
use super::human_tank::fmod;
use super::human_tank::global::{CLOCK, FLOOR, ONE};

/// Bytes of the frame below the entry's `ESP`: `30h` of locals and four
/// saved registers.
pub const FRAME_BYTES: u32 = 0x40;

/// The guest functions the update calls beyond [`super::human_tank::callee`]'s.
pub mod callee {
    /// `f5bf0 (edx: object)`: the jeep's pre-step.
    pub const PRE_STEP: u32 = 0x000f_5bf0;
    /// `141e10 (eax: out, ecx: quaternion)`: the quaternion's matrix.
    pub const QUATERNION_TO_MATRIX: u32 = 0x0014_1e10;
    /// `142a60 (ecx: parent, edx: child; stack: out) -> eax`; `ret 4`: the
    /// matrices' product.
    pub const MATRIX_MULTIPLY: u32 = 0x0014_2a60;
}

/// The image constants beyond [`super::human_tank::global`]'s.
pub mod global {
    /// `0.5`: the steering's scale and the spin floor.
    pub const HALF: u32 = 0x0045_dbbc;
}
use callee::*;
use global::*;

guest_layout::layout! {
    /// The update's frame (`ESP` after the four saved registers); `+44` and
    /// `+48` are the stack arguments' slots, which retail reuses. Several
    /// slots hold one value and then another; each name is one of them.
    pub struct Frame: 0x4c {
        /// One while the wheels coast.
        COASTING coasting @ 0x13: u8,
        /// The friction row's offset the contact loop is at.
        ROW row @ 0x14: u32,
        /// The throttle's length, then the wheels' spin.
        SPEED speed @ 0x18: f32,
        SPIN spin @ 0x18: f32,
        /// The sine of half the steering angle.
        SINE sine @ 0x1c: f32,
        /// The cosine of half the steering angle.
        COSINE cosine @ 0x20: f32,
        /// The contact the loop is at.
        CONTACT_INDEX contact_index @ 0x24: u32,
        /// A tick's seconds.
        STEP step @ 0x28: f32,
        /// The vehicle's definition.
        DEFINITION definition @ 0x2c: u32,
        /// The steering's quaternion `(0, 0, +-sin, cos)`.
        QUATERNION quaternion @ 0x30: [f32; 4],
        /// The wheels' travel over the step.
        DELTA delta @ 0x44: f32,
        /// A wheel's travel, the operand and answer of the CRT's `fmod`.
        TRAVEL travel @ 0x48: f32,
    }
}

/// The update (`f1f80`); `entry` is the callee's `ESP` at its first instruction. The
/// answer is the `eax` retail leaves: the last callee's with `al` the
/// flags byte `+348` (no caller reads it).
#[allow(clippy::too_many_lines)]
pub async fn human_jeep<H: Callout>(h: &mut H, entry: u32, object: u32, buffer: u32) -> u32 {
    let a = entry.wrapping_sub(FRAME_BYTES);
    h.enter(a);
    let mut s = Sse::new();
    let mut f = Fpu::new();
    let zero = 0.0f32;

    // The steering's half angle: its cosine at `a + 20`, sine at `a + 1c`.
    let step = h.f32_at(h.read_u32(CLOCK).wrapping_add(4));
    let body = h.body(Datum(object));
    // The unit and vehicle fields share the kind part.
    let part = kind_part(body);
    f.ld(h.field(part, VehiclePart::STEER).to_bits());
    f.op_mem(arith_op::MUL, h.read_u32(HALF));
    let def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
    f.ld_st(0);
    f.cos();
    h.set_field(a, Frame::STEP, step);
    h.set_field(a, Frame::DEFINITION, def);
    h.set_field(a, Frame::COSINE, f32::from_bits(f.store(true)));
    f.sin();
    h.set_field(a, Frame::SINE, f32::from_bits(f.store(true)));
    h.call("wheel before f5bf0", GuestCall::new(PRE_STEP).edx(object)).await;

    // Coasting: the engine count over the step under the floor, or the
    // mode's bit 1.
    let current = kind_part(h.body(Datum(object)));
    let engine_ticks = h.field(current, VehiclePart::ENGINE_TICKS);
    let coasting = engine_ticks != 0 && {
        let k = h.f32_at(HALF);
        let t = s.mul(f32::from(engine_ticks), h.f32_at(h.read_u32(CLOCK).wrapping_add(4)));
        s.above(k, t) || h.field(current, VehiclePart::MODE) as u8 & 2 != 0
    };
    h.set_field(a, Frame::COASTING, u8::from(coasting));

    // The engine on the speed's size.
    let speed = h.element(part, UnitPart::THROTTLE, 0);
    let size = if s.below(speed, zero) { s.sub(zero, h.element(part, UnitPart::THROTTLE, 0)) } else { speed };
    let raw = h.element(part, UnitPart::THROTTLE, 0).to_bits();
    h.set_field(a, Frame::SPEED, size);
    // f1f9a..f1fa8 keeps the handle in EDI and the byte displacement
    // in the header array in ESI through the two engine calls.
    let offset = (object & 0xffff) * 12;
    let load = h.call("wheel engine load f1740", GuestCall::new(ENGINE_LOAD).eax(object).esi(offset).args([raw])).await;
    let raw = h.field(a, Frame::SPEED).to_bits();
    let engine = h.call("wheel engine f1950", GuestCall::new(ENGINE_GEARS).edi(object).args([object, raw, load.eax])).await;

    // The spin: none while coasting or without a gear.
    if h.field(a, Frame::COASTING) != 0 {
        h.set_field(a, Frame::SPIN, zero);
    } else {
        let gear = h.field(part, VehiclePart::GEAR) as i8 as i16 as u16;
        let spin = if gear == 0xffff {
            zero
        } else {
            let ax = (engine.eax & 0xffff_0000) | u32::from(gear);
            let r = h.call("wheel gear power f14f0", GuestCall::new(GEAR_POWER).ecx(object).eax(ax)).await;
            let current = kind_part(h.body(Datum(object)));
            s.mul(f32::from_bits(r.xmm0 as u32), h.field(current, VehiclePart::INPUT_378))
        };
        h.set_field(a, Frame::SPIN, spin);
    }

    // Each contact: the spin, the coasting mark and the friction point's
    // basis.
    let contacts = |h: &H| h.field(buffer_definition(h, buffer), Vehi::FRICTION_POINTS_COUNT);
    let mut i = 0u32;
    h.set_field(a, Frame::CONTACT_INDEX, 0);
    if contacts(h) > 0 {
        let mut row = 0u32;
        h.set_field(a, Frame::ROW, 0);
        let mut contact = buffer.wrapping_add(FRICTION_CONTACTS);
        loop {
            let rows = h.field(buffer_definition(h, buffer), Vehi::FRICTION_POINTS);
            let flags = h.field(rows.wrapping_add(row), VehiFrictionPoints::FLAGS);
            let mark = h.field(a, Frame::COASTING);
            h.set_field(contact, FrictionContact::SPIN, h.field(a, Frame::SPIN));
            if mark != 0 {
                h.set_field(contact, FrictionContact::COASTING, 1);
            }
            let (steers, counter) = ((flags >> 2) & 1 != 0, (flags >> 3) & 1 != 0);
            if steers || counter {
                // The quaternion `(0, 0, +-sin, cos)`, its matrix at the
                // contact's basis, the basis composed in place.
                h.set_element(a, Frame::QUATERNION, 0, zero);
                h.set_element(a, Frame::QUATERNION, 1, zero);
                let sine = if steers { h.field(a, Frame::SINE) } else { s.sub(zero, h.field(a, Frame::SINE)) };
                h.set_element(a, Frame::QUATERNION, 2, sine);
                h.set_element(a, Frame::QUATERNION, 3, h.field(a, Frame::COSINE));
                h.call(
                    "wheel steering matrix 141e10",
                    GuestCall::new(QUATERNION_TO_MATRIX)
                        .eax(FrictionContact::BASIS.at(contact))
                        .ecx(Frame::QUATERNION.at(a)),
                )
                .await;
                let out = FrictionContact::MATRIX.at(contact);
                for k in 0..3 {
                    h.set_element(contact, FrictionContact::MATRIX_POSITION, k, zero);
                }
                h.set_field(contact, FrictionContact::SCALE, h.f32_at(ONE));
                h.call(
                    "wheel steering compose 142a60",
                    GuestCall::new(MATRIX_MULTIPLY).ecx(ContactBuffer::MATRIX.at(buffer)).edx(out).args([out]),
                )
                .await;
            } else {
                for k in 0..9 {
                    let v = h.element(buffer, ContactBuffer::MATRIX, 1 + k);
                    h.set_element(contact, FrictionContact::BASIS, k, v);
                }
            }
            i = i.wrapping_add(1);
            row = row.wrapping_add(VehiFrictionPoints::SIZE);
            contact = contact.wrapping_add(FrictionContact::SIZE);
            h.set_field(a, Frame::CONTACT_INDEX, i);
            h.set_field(a, Frame::ROW, row);
            if i as i32 >= contacts(h) {
                break;
            }
        }
    }

    // The solver (`push 0; push 0`, `f5e00`'s fraction, the buffer, the
    // object), then the two callees after it.
    let fraction = h.call("wheel fraction f5e00", GuestCall::new(SOLVER_FRACTION).eax(object)).await;
    super::solve::pushed(h, a.wrapping_sub(0x18), [object, buffer, fraction.xmm0 as u32, 0, 0]).await;
    h.call("wheel contacts f1c80", GuestCall::new(CONTACT_SUMMARY).eax(object).edx(buffer)).await;
    let mut eax = h.call("wheel after f5ee0", GuestCall::new(AFTER_STEP).eax(object)).await.eax;

    // The wheels' travels: the front's, then the back's unless the state's
    // bit 5.
    let delta = s.mul(h.field(a, Frame::SPIN), h.field(a, Frame::STEP));
    let def = h.field(a, Frame::DEFINITION);
    for (wheel, last) in [(VehiclePart::FRONT_WHEEL_TRAVEL, false), (VehiclePart::BACK_WHEEL_TRAVEL, true)] {
        if last {
            // `mov al, [ebx + 348h]; shr al, 5; test al, 1`.
            eax = (eax & !0xff) | u32::from(h.field(part, VehiclePart::STATE) >> 5);
            if eax & 1 != 0 {
                break;
            }
        }
        let travel = s.add(h.field(part, wheel), delta);
        h.set_field(a, Frame::TRAVEL, travel);
        h.set_field(part, wheel, travel);
        let wrap = h.field(def, Vehi::WHEEL_CIRCUMFERENCE);
        let wraps = s.above(wrap, h.f32_at(FLOOR));
        if !last {
            h.set_field(a, Frame::DELTA, delta);
        }
        let travel = if wraps {
            let (dividend, divisor) = (h.field(a, Frame::TRAVEL).to_bits(), h.field(def, Vehi::WHEEL_CIRCUMFERENCE).to_bits());
            let (r, left) = fmod(h, "wheel fmod 373b6a", dividend, divisor).await;
            eax = left;
            h.set_field(a, Frame::TRAVEL, f32::from_bits(r));
            h.field(a, Frame::TRAVEL)
        } else {
            zero
        };
        let below = s.above(zero, travel);
        h.set_field(part, wheel, travel);
        if below {
            let v = s.add(h.field(def, Vehi::WHEEL_CIRCUMFERENCE), travel);
            h.set_field(part, wheel, v);
        }
    }
    eax
}
