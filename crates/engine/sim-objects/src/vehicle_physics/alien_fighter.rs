//! The alien fighter's physics (vehicle type 5, the Banshee; retail
//! `f4800`, the jump table's `f00c5`), as a typed kernel
//! (docs/engine/sim-objects/object-update-bodies-units.md, "The type
//! physics"), transcribed from `h2 disasm`. The first sixteen blocks
//! (`0xf4800` to `0xf51ad`) are named values, each op on the game's SSE
//! ([`Sse`]) in retail's operand order and the x87 sequences on [`Fpu`], as
//! [`super::human_plane`]; [`Xmm`] holds `xmm3..xmm7` only across the calls that
//! leave them live. The rest, from `0xf51ad`, keeps retail's registers
//! (`xmm0..xmm7` [`Xmm`]'s, since the matrix callees see `xmm3..xmm7`)
//! over structured control flow: each branch is the comparison retail
//! makes, the basic block's address in the comment on each instruction.
//! The frame is retail's ([`Frame`]): a pushed word, an outgoing argument
//! and a vector a callee is handed are where retail put them.
//!
//! `alien_fighter(object, buffer)`; `ret 8`, no answer. Every guest callee
//! is one [`Callout`] with the registers and stack arguments retail sets:
//! the trick start `f4360` and its test `f42f0` (type 5's roll and loop: mode byte `+350`, tick counter `+351`), the trick step `f44a0` with
//! its fraction `f4250`, `a9120`, the unit scale `d1210`, the root
//! velocity `ba1d0`, the difference `f1380` (three stack arguments, which
//! retail writes into its frame rather than pushing), the vector
//! normaliser `30bf0`, the matrix product `142eb0` and trace `141f60`. The
//! contact solver `2056e0` is [`super::solve`], entered at the `ESP`
//! retail's call gives it.

use guest_layout::entry::GuestCall;
use guest_layout::{DatumArray, ObjectHeader};
use sim_tags::generated::layout::Vehi;
use x87::abi::arith_op;

use crate::callout::Callout;
use crate::damage::guest::{ONE, SMALL, ZERO};
use crate::fields::{Fields, kind_part};
use crate::object_core::{ObjectCore, header_data, header_offset};
use crate::unit_part::UnitPart;
use crate::vehicle_gather::ContactBuffer;
use crate::vehicle::VehiclePart;
use crate::projectile_hit::fpu::Fpu;
use crate::x86::{self, Fl};
use crate::sse::Sse;
use crate::xmm::Xmm;

use super::human_plane::abs_of;

/// Bytes of the frame below the entry's `ESP`: the locals, the four saved
/// registers and the deepest stack arguments.
pub const FRAME_BYTES: u32 = 0xfc;

/// The guest functions the update calls.
pub mod callee {
    /// `f4360 (eax: object) -> eax`: the trick to start (mode byte `+350`),
    /// zero for none.
    pub const TRICK_START: u32 = 0x000f_4360;
    /// `a9120 (stack: object, mode)`: handed the trick that started.
    pub const TRICK_STARTED: u32 = 0x000a_9120;
    /// `f44a0 (eax: object, ecx: out; stack: buffer, out) -> al`: runs the
    /// trick; whether one is running.
    pub const TRICK_STEP: u32 = 0x000f_44a0;
    /// `d1210`: the unit's import fraction, here the boost's (`xmm0`).
    pub const IMPORT_FRACTION: u32 = 0x000d_1210;
    /// `ba1d0 (eax: object, ecx: linear; stack: angular)`: the root's
    /// velocities.
    pub const ROOT_VELOCITY: u32 = 0x000b_a1d0;
    /// `f1380 (eax: out, ecx: target, edx: current; stack: up, down,
    /// step)`: the change a step that takes `current` toward `target`,
    /// held to the rising and falling rates.
    pub const ACCELERATION_TOWARD: u32 = 0x000f_1380;
    /// `30bf0 (eax: vector) -> xmm0`: makes a vector unit, its length.
    pub const NORMALISE: u32 = 0x0003_0bf0;
    /// `f42f0 (eax: object) -> al`: whether the trick still holds its mode.
    pub const TRICK_TEST: u32 = 0x000f_42f0;
    /// `f4250 (eax: object) -> xmm0`: how far the trick has run.
    pub const TRICK_FRACTION: u32 = 0x000f_4250;
    /// `142eb0 (eax: out, edx: a, ecx: b)`: the matrix product.
    pub const MATRIX_PRODUCT: u32 = 0x0014_2eb0;
    /// `141f60 (ebx: quaternion, ecx: rotation)`: a rotation's quaternion.
    pub const MATRIX_TO_QUATERNION: u32 = 0x0014_1f60;
}

/// The guest globals and image constants the update reads.
pub mod global {
    /// The game time globals' pointer: the ticks a second (`i16`) at `+2`,
    /// a tick's seconds at `+4` (`f4806`, `f4b1a`, `f4e02`).
    pub const CLOCK: u32 = 0x0051_0c54;
    /// The pointer to the record the contact forces read gravity from
    /// ([`super::super::forces::addr::GRAVITY`]): the vector at `+c` the
    /// root velocity is taken against (`f4a01`).
    pub const PHYSICS_GLOBALS: u32 = 0x0051_e9c4;
    /// The object headers' table pointer (`+44` its data, `0xc` a header).
    pub const OBJECT_HEADERS: u32 = guest_layout::points::OBJECTS.base;
    /// The tag instances' table pointer (`0x10` a tag, its definition at
    /// `+8`).
    pub const TAG_INSTANCES: u32 = guest_layout::points::TAG_ENTRIES.base;
    /// `-1.0`.
    pub const MINUS_ONE: u32 = 0x0045_dbcc;
    /// `0.001`: a divisor below which its ratio is zero.
    pub const SPEED_FLOOR: u32 = 0x0045_dc70;
    /// `0.2`: how much the up speed eases the blend.
    pub const EASE: u32 = 0x0045_dc5c;
    /// `3pi/16`: the heading the tilt is held to.
    pub const HEADING_LIMIT: u32 = 0x0045_e5e4;
    /// `0.4` and `1.6977`: the held heading to the tilt.
    pub const TILT_SCALE: u32 = 0x0046_78d8;
    pub const TILT_GAIN: u32 = 0x0045_e5e0;
    /// `1.5`: the trick's limit, in seconds.
    pub const TRICK_SECONDS: u32 = 0x0046_78b8;
    /// `7.5`: the trick's remaining fraction to the ramp.
    pub const TRICK_RAMP: u32 = 0x0046_78cc;
    /// `0.1`: a tenth, the share of the deceleration a step pulls by.
    pub const TENTH: u32 = 0x0046_78d0;
    /// `0.5` and `1.5`: the speeds the blend ramps between.
    pub const BLEND_LOW: u32 = 0x0046_78c8;
    pub const BLEND_HIGH: u32 = 0x0046_78c4;
    /// `pi/180`: degrees to radians.
    pub const DEGREES: u32 = 0x0045_dc54;
    /// The pointer to the world's up vector (`forces::addr::NORMAL`).
    pub const WORLD_UP: u32 = 0x0046_87b0;
    /// The pointer to the vector the target's up axis takes when the
    /// facing leaves it degenerate.
    pub const FALLBACK_UP: u32 = 0x0046_87a8;
    /// `2.0`: the steering's share to the turn's dead zone.
    pub const STEER_DEAD_ZONE: u32 = 0x0045_dc0c;
    /// `-0.7`: the slide's share to the bank.
    pub const SLIDE_BANK: u32 = 0x0045_e5dc;
    /// Writable globals, zero in the image: the turn's angle past which its
    /// axis flips, and the angle it is then taken from (a half and a full
    /// turn).
    pub const HALF_TURN: u32 = 0x0054_76c4;
    pub const FULL_TURN: u32 = 0x0054_76c8;
    /// `1/pi`.
    pub const INVERSE_PI: u32 = 0x0045_df80;
    /// `0.005`, `0.05` and `0.01`: the floor, the limit and the scale of
    /// the step [`crate::vehicle::VehiclePart::INPUT_374`] takes.
    pub const RISE_FLOOR: u32 = 0x0045_e21c;
    pub const RISE_LIMIT: u32 = 0x0045_dc1c;
    pub const RISE_STEP: u32 = 0x0045_dc7c;
}
use global::*;

use callee::*;

const NONE: u32 = u32::MAX;

/// The contact buffer's 3x3 at `+3c` (what `1d0b20` writes), the torque's
/// second factor.
const BUFFER_ROW_MATRIX: u32 = 0x3c;
/// The anti-gravity points' count, from the address of the definition's
/// physics flags the buffer holds ([`Vehi::ANTI_GRAVITY_POINTS_COUNT`] less
/// [`Vehi::VEHICLE_PHYSICS_FLAGS`]).
const ANTI_GRAVITY_COUNT_FROM_FLAGS: u32 = 0x2e8 - 0x2ac;
/// Where the first anti-gravity entry of the buffer keeps the seat's power,
/// and the entries' stride.
const ANTI_GRAVITY_POWER: u32 = 0x12c;
const ANTI_GRAVITY_STRIDE: u32 = 0xa8;

guest_layout::layout! {
    /// The update's frame: its lowest address is the entry's `ESP` less
    /// [`FRAME_BYTES`] (retail's `[esp - o]` at the entry is `+fc - o`).
    /// Several slots hold one value and then another; each name below is
    /// one of them, in the order the update uses them.
    pub struct Frame: 0xfc {
        /// The words the callees and the solver take on the stack.
        OUT_ARGS out_args @ 0x00: [u32; 5],
        /// The four saved registers (`edi`, `esi`, `ebp`, `ebx`), written as
        /// zero at entry.
        SAVED saved @ 0x14: [u32; 4],
        /// Where an x87 result is stored for the SSE: the trick's tick limit
        /// (an `i32`), the heading, the boost, the up axis's length, the
        /// speed's share of the top speed, the turn's angle, the spin's share.
        SPILL spill @ 0x24: f32,
        /// The speed's share of the lift.
        CAP_SHARE cap_share @ 0x28: f32,
        /// The fixed weapon pitch's sine.
        PITCH_SIN pitch_sin @ 0x28: f32,
        /// The steering's share of the turn limit, its size.
        STEER_SIZE steer_size @ 0x28: f32,
        /// The bank.
        BANK bank @ 0x28: f32,
        /// Whether the trick runs (`f44a0`'s answer).
        TRICK_RUNNING trick_running @ 0x2f: u8,
        /// The root's linear velocity less the gravity record's vector,
        /// then the turn's axis (the quaternion's vector part).
        LINEAR linear @ 0x30: [f32; 3],
        /// The object's header offset (its index times `0xc`).
        SLOT slot @ 0x3c: u32,
        /// The steering's share of the turn limit, then twice its size.
        STEER steer @ 0x3c: f32,
        /// The bank's cosine.
        BANK_COS bank_cos @ 0x3c: f32,
        /// The trick's tick limit as a float.
        TICKS ticks @ 0x40: f32,
        /// The linear velocity along the basis's left axis.
        ALONG_LEFT along_left @ 0x40: f32,
        /// The flat speed.
        FLAT_SPEED flat_speed @ 0x40: f32,
        /// The left speed's share of the top slide.
        SLIDE slide @ 0x40: f32,
        /// The bank's sine.
        BANK_SIN bank_sin @ 0x40: f32,
        /// The change toward the drive (`f1380`), the force before the mass.
        ACCEL accel @ 0x44: [f32; 3],
        /// The target orientation: the trick's, or the facing with the up
        /// axis square to it, banked.
        TARGET_FORWARD target_forward @ 0x50: [f32; 3],
        TARGET_LEFT target_left @ 0x5c: [f32; 3],
        TARGET_UP target_up @ 0x68: [f32; 3],
        /// Bit 4 of the state word: boosting.
        HOVERING hovering @ 0x77: u8,
        /// The drive: the body's forward axis times the speed, the boost and
        /// the tilt; then the targets of the changes.
        DRIVE drive @ 0x78: [f32; 3],
        /// A basis: the trick step's (`f44a0`'s `ecx` out), then the body's
        /// (transposed before the product), then the world matrix's rotation.
        BASIS_FORWARD basis_forward @ 0x84: [f32; 3],
        BASIS_LEFT basis_left @ 0x90: [f32; 3],
        BASIS_UP basis_up @ 0x9c: [f32; 3],
        /// The root's angular velocity, then the second change (`f1380`),
        /// then the turn's quaternion, then the torque: the solver's second
        /// vector.
        SPIN spin @ 0xa8: [f32; 4],
        /// The push along the left axis, then the force: the solver's first
        /// vector.
        FORCE force @ 0xb8: [f32; 3],
        /// The definition.
        DEFINITION definition @ 0xc4: u32,
        /// The turn rate in radians, twice: a factor and a divisor.
        TURN_RATE turn_rate @ 0xc8: f32,
        TURN_RATE_DIVISOR turn_rate_divisor @ 0xcc: f32,
        /// The top forward speed times the boost and the tilt.
        LIFT lift @ 0xd0: f32,
        /// The top left turn in radians.
        TURN_LIMIT turn_limit @ 0xd4: f32,
        /// The trick's basis (`f44a0`'s stack out), then the turn
        /// (`142eb0`'s out).
        TRICK_BASIS trick_basis @ 0xd8: [u32; 9],
    }
}

#[allow(unused_assignments, unused_variables, unused_mut, clippy::all)]
pub async fn alien_fighter<H: Callout>(h: &mut H, entry: u32, object: u32, buffer: u32) {
    let frame = entry.wrapping_sub(FRAME_BYTES);
    h.enter(frame);
    let mut s = Sse::new();
    let mut f = Fpu::new();

    // Block 1: the object's slot, its attach counter against the clock.
    // The four saved registers are written as the caller left them (the
    // transcription starts them at zero).
    let clock = h.read_u32(CLOCK);
    let tick = i32::from(h.read_u16(clock.wrapping_add(2)) as i16);
    h.set_element(frame, Frame::SAVED, 3, 0);
    let tables = h.read_u32(OBJECT_HEADERS);
    h.set_element(frame, Frame::SAVED, 2, 0);
    h.set_element(frame, Frame::SAVED, 1, 0);
    h.set_element(frame, Frame::SAVED, 0, 0);
    let slot = header_offset(object);
    let body = h.read_u32(ObjectHeader::BODY.at(slot.wrapping_add(h.read_u32(DatumArray::DATA.at(tables)))));
    let part = kind_part(body);
    let ticks = s.mul(tick as f32, h.f32_at(TRICK_SECONDS));
    h.set_field(frame, Frame::SLOT, slot);
    h.set_field(frame, Frame::TICKS, ticks);
    f.ld(h.read_u32(Frame::TICKS.at(frame)));
    h.write_u32(Frame::SPILL.at(frame), f.store_i32(true));
    let counter = u32::from(h.field(part, VehiclePart::TRICK_TICKS));

    // Block 2: past the limit, the attach timer decides whether the
    // counter restarts (`a9120` is told).
    if (counter as i32) > (h.read_u32(Frame::SPILL.at(frame)) as i32) {
        // Both calls keep the header table in EBX and its byte offset in
        // EDI. The start routine reads the offset before assigning EDI.
        let start = GuestCall::new(TRICK_START).eax(object).ebx(tables).edi(slot);
        let timer = h.call("trick start f4360", start).await.eax;
        if timer != 0 {
            let restart = h.read_u32(ObjectHeader::BODY.at(slot.wrapping_add(h.read_u32(DatumArray::DATA.at(tables)))));
            h.set_element(frame, Frame::OUT_ARGS, 4, timer);
            h.set_element(frame, Frame::OUT_ARGS, 3, object);
            h.set_field(kind_part(restart), VehiclePart::TRICK_MODE, timer as u8);
            h.set_field(kind_part(restart), VehiclePart::TRICK_TICKS, 0);
            let started = GuestCall::new(TRICK_STARTED)
                .ebx(tables)
                .esi(object)
                .edi(slot)
                .args([object, timer]);
            h.call("trick started a9120", started).await;
        }
    }

    // Block 3: the attach test `f44a0` over the buffer, and the counter
    // stepped up to its cap of `0xfe`.
    h.set_element(frame, Frame::OUT_ARGS, 4, Frame::TRICK_BASIS.at(frame));
    h.set_element(frame, Frame::OUT_ARGS, 3, buffer);
    let attached = h.call("trick step f44a0", GuestCall::new(TRICK_STEP).eax(object).ecx(Frame::BASIS_FORWARD.at(frame)).args([buffer, Frame::TRICK_BASIS.at(frame)])).await.eax;
    h.set_field(frame, Frame::TRICK_RUNNING, attached as u8);
    let counter = (u32::from(h.field(part, VehiclePart::TRICK_TICKS)) + 1).min(0xfe);

    // Block 4: the body's heading, `atan2` of its first axis's lengths
    // (the x87 sequence), the sign retail picks for it and the tilt it
    // scales to.
    h.set_field(part, VehiclePart::TRICK_TICKS, counter as u8);
    f.ld(h.read_u32(ObjectCore::FORWARD.at(body).wrapping_add(4)));
    f.ld(h.read_u32(ObjectCore::FORWARD.at(body)));
    let axis = ObjectCore::FORWARD.at(body);
    f.ld(h.read_u32(ObjectCore::FORWARD.at(body).wrapping_add(8)));
    let model = h.read_u32(body);
    f.ld_st(1);
    let types = h.read_u32(TAG_INSTANCES);
    f.op_st(arith_op::MUL, 0, 2);
    let one = h.f32_at(ONE);
    f.ld_st(3);
    f.op_st(arith_op::MUL, 0, 4);
    let def = h.read_u32(guest_layout::tags::entry_layout::data_field(types, model));
    h.set_field(frame, Frame::DEFINITION, def);
    f.faddp();
    f.sqrt();
    f.store_st(3, true);
    f.xch(1);
    f.xch(2);
    f.patan();
    f.store_st(1, true);
    h.write_u32(Frame::SPILL.at(frame), f.store(false));
    f.ld(h.read_u32(ZERO));
    let heading_above = Fl::from_eflags(f.comip(1)).ja();
    f.store_st(0, true);
    let sign = if heading_above { one } else { h.f32_at(MINUS_ONE) };
    let angle = h.field(frame, Frame::SPILL);
    let zero = 0.0f32;
    let magnitude = abs_of(&mut s, angle);
    let reach = if s.above(zero, magnitude) {
        zero
    } else if s.above(magnitude, h.f32_at(HEADING_LIMIT)) {
        h.f32_at(HEADING_LIMIT)
    } else {
        magnitude
    };
    let hovering = (h.field(part, VehiclePart::STATE) >> 4) & 1 != 0;
    let signed = s.mul(reach, sign);
    let scaled = s.mul(signed, h.f32_at(TILT_SCALE));
    let turned = s.mul(scaled, h.f32_at(TILT_GAIN));
    let tilt = s.add(turned, one);

    // Block 5: a hovering body scales by the unit scale `d1210`, between
    // one and the definition's `+1d0`.
    let mut x = Xmm::new();
    x.r[4] = zero;
    x.r[5] = tilt;
    x.r[6] = one;
    let scale = if hovering {
        let call = x.pass(GuestCall::new(IMPORT_FRACTION).eax(object), &[4, 5, 6]);
        let r = h.call("unit scale d1210", call).await;
        x.adopt(&r, &[4, 5, 6]);
        let unit_scale = f32::from_bits(r.xmm0 as u32);
        let span = s.sub(h.field(def, Vehi::BOOST_PEAK), x.r[6]);
        let spanned = s.mul(unit_scale, span);
        let scale = s.add(spanned, x.r[6]);
        h.set_field(frame, Frame::SPILL, scale);
        scale
    } else {
        h.set_field(frame, Frame::SPILL, one);
        one
    };
    let (zero, tilt, one) = (x.r[4], x.r[5], x.r[6]);

    // Block 6: the root velocity (`ba1d0`) into [`Frame::LINEAR`], less the
    // global record's vector, and the body's first axis scaled by the
    // lean.
    let lift = {
        let reach = s.mul(h.field(def, Vehi::MAXIMUM_FORWARD_SPEED), scale);
        s.mul(reach, tilt)
    };
    h.set_element(frame, Frame::OUT_ARGS, 4, Frame::SPIN.at(frame));
    h.set_field(frame, Frame::LIFT, lift);
    x.r[3] = scale;
    x.r[4] = zero;
    x.r[5] = tilt;
    x.r[6] = one;
    let call = x.pass(GuestCall::new(ROOT_VELOCITY).eax(object).ecx(Frame::LINEAR.at(frame)).args([Frame::SPIN.at(frame)]), &[3, 4, 5, 6]);
    let r = h.call("root velocity ba1d0", call).await;
    x.adopt(&r, &[3, 4, 5, 6]);
    let (scale, zero, tilt, one) = (x.r[3], x.r[4], x.r[5], x.r[6]);
    let global = h.read_u32(PHYSICS_GLOBALS);
    let vx = s.sub(h.element(frame, Frame::LINEAR, 0), h.f32_at(global.wrapping_add(0xc)));
    h.set_element(frame, Frame::LINEAR, 0, vx);
    let vy = s.sub(h.element(frame, Frame::LINEAR, 1), h.f32_at(global.wrapping_add(0x10)));
    h.set_element(frame, Frame::LINEAR, 1, vy);
    let vz = s.sub(h.element(frame, Frame::LINEAR, 2), h.f32_at(global.wrapping_add(0x14)));
    let flags = u32::from(h.read_u16(VehiclePart::STATE.at(part)));
    h.set_element(frame, Frame::LINEAR, 2, vz);
    let drive = {
        let p = s.mul(h.field(part, VehiclePart::SPEED), scale);
        s.mul(p, tilt)
    };
    let drive_x = s.mul(h.f32_at(axis), drive);
    h.set_element(frame, Frame::DRIVE, 0, drive_x);
    let drive_y = s.mul(h.f32_at(axis.wrapping_add(4)), drive);
    h.set_element(frame, Frame::DRIVE, 1, drive_y);
    let drive_z = s.mul(h.f32_at(axis.wrapping_add(8)), drive);
    h.set_element(frame, Frame::DRIVE, 2, drive_z);
    h.set_field(frame, Frame::HOVERING, ((flags >> 4) & 1) as u8);

    // Block 7: how much of the lean the body's reach uses: one for a body
    // that is hovering with nothing attached, otherwise the reach over the
    // definition's `+1f4` (or `+1f8` when the reach is not positive), zero
    // when that divisor is below the epsilon.
    let reach_in = h.field(part, VehiclePart::SPEED);
    let ratio = if (flags >> 4) & 1 != 0 && h.field(frame, Frame::TRICK_RUNNING) == 0 && (flags >> 3) & 1 == 0 {
        one
    } else if s.above(reach_in, zero) {
        let magnitude = abs_of(&mut s, lift);
        if s.above(h.f32_at(SPEED_FLOOR), magnitude) { zero } else { s.div(reach_in, lift) }
    } else {
        let divisor = h.field(def, Vehi::MAXIMUM_REVERSE_SPEED);
        let magnitude = abs_of(&mut s, divisor);
        if s.above(h.f32_at(SPEED_FLOOR), magnitude) {
            zero
        } else {
            let q = s.div(reach_in, divisor);
            s.sub(zero, q)
        }
    };

    // Block 8: the difference `f1380` of the two scaled definition rates
    // (`+1fc`, `+200`) and the step, over the root velocity.
    let clock_step = h.read_u32(h.read_u32(CLOCK).wrapping_add(4));
    let rate_b = s.mul(h.field(def, Vehi::SPEED_DECELERATION), ratio);
    h.set_element(frame, Frame::OUT_ARGS, 4, clock_step);
    h.set_element(frame, Frame::OUT_ARGS, 3, rate_b.to_bits());
    let rate_a = s.mul(h.field(def, Vehi::SPEED_ACCELERATION), ratio);
    h.set_element(frame, Frame::OUT_ARGS, 2, rate_a.to_bits());
    h.call(
        "difference f1380",
        GuestCall::new(ACCELERATION_TOWARD).eax(Frame::ACCEL.at(frame)).ecx(Frame::DRIVE.at(frame)).edx(Frame::LINEAR.at(frame)).args([rate_a.to_bits(), rate_b.to_bits(), clock_step]),
    )
    .await;

    // Block 9: a body whose reach is exactly zero takes the velocity's
    // part off the first axis, normalises it (`30bf0`) and, when its length
    // is not the retail constant, pushes the difference along it by the
    // definition's `+200`. Zero is reloaded after the difference call.
    let reach_in = h.field(part, VehiclePart::SPEED);
    let zero = 0.0f32;
    if !s.differs(reach_in, zero) {
        let (p, q, r) = (h.element(frame, Frame::BASIS_LEFT, 0), h.element(frame, Frame::BASIS_LEFT, 1), h.element(frame, Frame::BASIS_LEFT, 2));
        let (dx, dy) = (h.element(frame, Frame::LINEAR, 0), h.element(frame, Frame::LINEAR, 1));
        let along_x = s.mul(p, dx);
        let along_y = s.mul(q, dy);
        let along_xy = s.add(along_x, along_y);
        let along_z = s.mul(r, h.element(frame, Frame::LINEAR, 2));
        let along = s.add(along_xy, along_z);
        let part_x = s.mul(p, along);
        let part_y = s.mul(q, along);
        let rest_x = s.sub(dx, part_x);
        let rest_y = s.sub(dy, part_y);
        h.set_element(frame, Frame::DRIVE, 0, rest_x);
        h.set_element(frame, Frame::DRIVE, 1, rest_y);
        h.set_element(frame, Frame::DRIVE, 2, zero);
        let r = h.call("normalise 30bf0", GuestCall::new(NORMALISE).eax(Frame::DRIVE.at(frame))).await;
        let length = f32::from_bits(r.xmm0 as u32);
        if s.differs(length, h.f32_at(ZERO)) {
            let rate = abs_of(&mut s, h.field(def, Vehi::SPEED_DECELERATION));
            let pushed = s.mul(rate, h.f32_at(TENTH));
            let back = s.sub(0.0, pushed);
            let (bx, by) = (h.element(frame, Frame::ACCEL, 0), h.element(frame, Frame::ACCEL, 1));
            let along_x = s.mul(h.element(frame, Frame::DRIVE, 0), back);
            let along_y = s.mul(h.element(frame, Frame::DRIVE, 1), back);
            let along_z = s.mul(back, h.element(frame, Frame::DRIVE, 2));
            let bz = s.add(along_z, h.element(frame, Frame::ACCEL, 2));
            let nx = s.add(bx, along_x);
            let ny = s.add(by, along_y);
            h.set_element(frame, Frame::ACCEL, 0, nx);
            h.set_element(frame, Frame::ACCEL, 1, ny);
            h.set_element(frame, Frame::ACCEL, 2, bz);
        }
    }

    // Block 10: a body whose reach is not above zero takes the difference
    // plus the velocity as its [`Frame::DRIVE`], then flips each cell of
    // the difference whose sign disagrees with it.
    let mut diff_y = h.element(frame, Frame::ACCEL, 1);
    let mut diff_x = h.element(frame, Frame::ACCEL, 0);
    let vel_z = h.element(frame, Frame::LINEAR, 2);
    if !s.below(zero, h.field(part, VehiclePart::SPEED)) {
        let sum_x = s.add(diff_x, h.element(frame, Frame::LINEAR, 0));
        let sum_y = s.add(diff_y, h.element(frame, Frame::LINEAR, 1));
        let sum_z = s.add(vel_z, h.element(frame, Frame::ACCEL, 2));
        h.set_element(frame, Frame::DRIVE, 0, sum_x);
        h.set_element(frame, Frame::DRIVE, 1, sum_y);
        h.set_element(frame, Frame::DRIVE, 2, sum_z);
        for cell in [0u32, 4, 8] {
            let at_b = Frame::ACCEL.at(frame).wrapping_add(cell);
            let not_above = !s.below(zero, h.f32_at(at_b));
            let not_below = !s.below(h.f32_at(Frame::DRIVE.at(frame).wrapping_add(cell)), zero);
            let flipped = if not_below != not_above {
                let d = h.f32_at(Frame::LINEAR.at(frame).wrapping_add(cell));
                s.sub(zero, d)
            } else {
                h.f32_at(at_b)
            };
            h.put_f32(at_b, flipped);
        }
        diff_y = h.element(frame, Frame::ACCEL, 1);
        diff_x = h.element(frame, Frame::ACCEL, 0);
        h.set_element(frame, Frame::ACCEL, 2, zero);
    }

    // Block 11: the attach timer test `f42f0`, which with the attach state
    // (`+350` one or two) says the body is armed. A hovering body that is
    // not armed goes straight to the magnitude blocks; otherwise the ramp
    // is the attach fraction `f4250` (one less it, scaled by `[4678cc]` and
    // the boost in [`Frame::SPILL`]) when armed, one when not.
    x.r[3] = diff_y;
    x.r[4] = zero;
    x.r[5] = diff_x;
    x.r[6] = vel_z;
    let call = x.pass(GuestCall::new(TRICK_TEST).eax(object), &[3, 4, 5, 6]);
    let r = h.call("trick test f42f0", call).await;
    x.adopt(&r, &[3, 4, 5, 6]);
    let state = h.field(part, VehiclePart::TRICK_MODE);
    let armed = (r.eax & 0xff) != 0 && (state == 1 || state == 2);
    let hover_bit = h.field(frame, Frame::HOVERING) != 0;
    let skip_ramp = hover_bit && !armed;
    if armed {
        let call = x.pass(GuestCall::new(TRICK_FRACTION).eax(object), &[4, 6]);
        let r = h.call("attach fraction f4250", call).await;
        x.adopt(&r, &[4, 6]);
        let fraction = f32::from_bits(r.xmm0 as u32);
        let remaining = s.sub(h.f32_at(ONE), fraction);
        let scaled = s.mul(remaining, h.f32_at(TRICK_RAMP));
        x.r[5] = s.mul(scaled, h.field(frame, Frame::SPILL));
    } else if !skip_ramp {
        x.r[5] = h.f32_at(ONE);
    }

    if !skip_ramp {
        // Block 12: the ramp scales the definition's `+1f4` lift and the
        // body's `+358` cap; [`Frame::CAP_SHARE`] is the cap over the lift (negated
        // when the cap is not above zero), zero when the lift is below the
        // epsilon.
        let ramp = x.r[5];
        let zero = x.r[4];
        let eps = h.f32_at(SPEED_FLOOR);
        let limit = s.mul(h.field(def, Vehi::MAXIMUM_FORWARD_SPEED), ramp);
        let cap = s.mul(h.field(part, VehiclePart::INPUT_358), ramp);
        let limit_size = abs_of(&mut s, limit);
        let along = if s.above(eps, limit_size) {
            zero
        } else if s.above(cap, zero) {
            s.div(cap, limit)
        } else {
            let q = s.div(cap, limit);
            s.sub(zero, q)
        };
        h.set_field(frame, Frame::CAP_SHARE, along);

        // Block 13: the basis's left axis `n` ([`Frame::BASIS_LEFT`]) scaled by the cap, the
        // velocity's part along it, and the difference `f1380` of the
        // definition's `+234`/`+238` rates.
        let (nx, ny, nz) = (h.element(frame, Frame::BASIS_LEFT, 0), h.element(frame, Frame::BASIS_LEFT, 1), h.element(frame, Frame::BASIS_LEFT, 2));
        let clock_step = h.read_u32(h.read_u32(CLOCK).wrapping_add(4));
        let cap_x = s.mul(cap, nx);
        h.set_element(frame, Frame::DRIVE, 0, cap_x);
        let cap_y = s.mul(ny, cap);
        h.set_element(frame, Frame::DRIVE, 1, cap_y);
        let cap_z = s.mul(nz, cap);
        h.set_element(frame, Frame::DRIVE, 2, cap_z);
        let part_x = s.mul(nx, h.element(frame, Frame::LINEAR, 0));
        let part_y = s.mul(ny, h.element(frame, Frame::LINEAR, 1));
        let part_xy = s.add(part_x, part_y);
        let part_z = s.mul(nz, x.r[6]);
        let along_n = s.add(part_xy, part_z);
        let proj_z = s.mul(nz, along_n);
        h.set_element(frame, Frame::FORCE, 2, proj_z);
        let proj_x = s.mul(nx, along_n);
        let proj_y = s.mul(ny, along_n);
        h.set_field(frame, Frame::ALONG_LEFT, along_n);
        h.set_element(frame, Frame::OUT_ARGS, 4, clock_step);
        let rate_a = {
            let p = s.mul(along, ramp);
            s.mul(p, h.field(def, Vehi::SLIDE_DECELERATION))
        };
        h.set_element(frame, Frame::OUT_ARGS, 3, rate_a.to_bits());
        let rate_b = s.mul(h.field(def, Vehi::SLIDE_ACCELERATION), along);
        h.set_element(frame, Frame::FORCE, 0, proj_x);
        h.set_element(frame, Frame::FORCE, 1, proj_y);
        h.set_element(frame, Frame::OUT_ARGS, 2, rate_b.to_bits());
        h.call(
            "difference f1380",
            GuestCall::new(ACCELERATION_TOWARD).eax(Frame::SPIN.at(frame)).ecx(Frame::DRIVE.at(frame)).edx(Frame::FORCE.at(frame)).args([rate_b.to_bits(), rate_a.to_bits(), clock_step]),
        )
        .await;

        // Block 14: the body's third axis crossed with the difference moves
        // the first axis along `n` by the part of the difference on it.
        let (mx, my, mz) = (h.element(frame, Frame::BASIS_LEFT, 0), h.element(frame, Frame::BASIS_LEFT, 1), h.element(frame, Frame::BASIS_LEFT, 2));
        let diff_x = h.element(frame, Frame::ACCEL, 0);
        let p = s.mul(mz, h.element(frame, Frame::ACCEL, 2));
        let q = s.mul(diff_x, mx);
        let pq = s.add(p, q);
        let r = s.mul(h.element(frame, Frame::ACCEL, 1), my);
        let on_n = s.add(pq, r);
        let on_n = s.mul(on_n, along);
        let on_x = s.mul(on_n, mx);
        let on_y = s.mul(my, on_n);
        let on_z = s.mul(mz, on_n);
        let out_x = s.sub(diff_x, on_x);
        let out_y = s.sub(h.element(frame, Frame::ACCEL, 1), on_y);
        let out_z = s.sub(h.element(frame, Frame::ACCEL, 2), on_z);
        let new_x = s.add(h.element(frame, Frame::SPIN, 0), out_x);
        let new_y = s.add(h.element(frame, Frame::SPIN, 1), out_y);
        h.set_element(frame, Frame::ACCEL, 1, new_y);
        let new_z = s.add(h.element(frame, Frame::SPIN, 2), out_z);
        h.set_element(frame, Frame::ACCEL, 2, new_z);
        let cap_358 = h.field(part, VehiclePart::INPUT_358);
        h.set_element(frame, Frame::ACCEL, 0, new_x);

        // Block 15: a body whose `+358` is exactly zero also pulls the
        // difference along `n` by the clamped part of the velocity's
        // projection, up to the definition's `+238` limit.
        if !s.differs(cap_358, h.f32_at(ZERO)) {
            let along_v = h.field(frame, Frame::ALONG_LEFT);
            let size = abs_of(&mut s, along_v);
            let limit = s.mul(h.f32_at(TENTH), h.field(def, Vehi::SLIDE_DECELERATION));
            let below = s.sub(0.0, size);
            let held = if s.above(below, limit) {
                below
            } else if s.above(limit, size) {
                size
            } else {
                limit
            };
            let amount = if s.above(0.0, along_v) { held } else { s.sub(0.0, held) };
            let pull_x = s.mul(mx, amount);
            let pull_x = s.add(pull_x, h.element(frame, Frame::ACCEL, 0));
            let pull_y = s.mul(my, amount);
            let pull_y = s.add(pull_y, h.element(frame, Frame::ACCEL, 1));
            let pull_z = s.mul(mz, amount);
            let pull_z = s.add(pull_z, h.element(frame, Frame::ACCEL, 2));
            h.set_element(frame, Frame::ACCEL, 0, pull_x);
            h.set_element(frame, Frame::ACCEL, 1, pull_y);
            h.set_element(frame, Frame::ACCEL, 2, pull_z);
        }
        x.r[3] = h.element(frame, Frame::ACCEL, 1);
        x.r[5] = h.element(frame, Frame::ACCEL, 0);
        x.r[6] = h.element(frame, Frame::LINEAR, 2);
        x.r[4] = 0.0;
    }

    // Block 16: the blend. The velocity's flat speed ([`Frame::FLAT_SPEED`], the x87
    // square root), the larger of the body's reach cells `+354`/`+358` over
    // it, ramped between the constants `[4678c8]` and `[4678c4]`, and for a
    // body whose reach is zero and not attached, eased by the lean in `z`.
    f.ld(h.read_u32(Frame::LINEAR.at(frame)));
    let reach_cell = h.field(part, VehiclePart::SPEED);
    f.op_mem(arith_op::MUL, h.read_u32(Frame::LINEAR.at(frame)));
    f.ld(h.read_u32(Frame::LINEAR.at(frame).wrapping_add(4)));
    f.op_mem(arith_op::MUL, h.read_u32(Frame::LINEAR.at(frame).wrapping_add(4)));
    f.faddp();
    f.sqrt();
    h.write_u32(Frame::FLAT_SPEED.at(frame), f.store(true));
    let zero = x.r[4];
    let reach_size = abs_of(&mut s, reach_cell);
    let cap_cell = h.field(part, VehiclePart::INPUT_358);
    let cap_size = abs_of(&mut s, cap_cell);
    let speed = h.field(frame, Frame::FLAT_SPEED);
    let bigger = if s.above(cap_size, speed) { cap_size } else { speed };
    let reach_limit = if s.above(reach_size, bigger) {
        reach_size
    } else if s.above(cap_size, speed) {
        cap_size
    } else {
        speed
    };
    let ramp_low = h.f32_at(BLEND_LOW);
    let shifted = s.sub(reach_limit, ramp_low);
    let floor = if s.above(zero, shifted) { zero } else { shifted };
    let ramp_high = h.f32_at(BLEND_HIGH);
    let held = if s.above(floor, ramp_high) {
        ramp_high
    } else if s.above(zero, shifted) {
        zero
    } else {
        shifted
    };
    let span = s.sub(ramp_high, ramp_low);
    let one = h.f32_at(ONE);
    let fraction = s.div(held, span);
    let fraction = if s.above(zero, fraction) {
        zero
    } else if s.above(fraction, one) {
        one
    } else {
        fraction
    };
    let fraction = if !s.differs(h.field(part, VehiclePart::SPEED), zero) && h.field(frame, Frame::TRICK_RUNNING) == 0 {
        let lean = x.r[6];
        let lean = if s.above(zero, lean) {
            zero
        } else if s.above(lean, one) {
            one
        } else {
            lean
        };
        let eased = s.mul(lean, h.f32_at(EASE));
        let rest = s.sub(one, eased);
        s.mul(rest, fraction)
    } else {
        fraction
    };
    let blend = if s.above(zero, fraction) {
        zero
    } else if s.above(fraction, one) {
        one
    } else {
        fraction
    };
    x.r[0] = blend;
    x.r[7] = one;

    // From `f51ad`: the up vector and the trick's or the facing's axes,
    // the bank, the turn and the solver. `xmm3..xmm7` are [`Xmm`]'s: the
    // matrix callees see them.
    // Integer registers whose values carry between blocks.
    let (mut eax, mut ecx, mut edx) = (object, u32::from(hover_bit), 0u32);
    x.r[1] = h.field(def, Vehi::GRAVITY_SCALE);  // f51b4
    edx = h.read_u32(PHYSICS_GLOBALS);  // f51bc
    x.mul(1, x.r[0]);  // f51c2
    x.mul(1, h.f32_at(edx));  // f51c6
    x.r[0] = h.field(buffer, ContactBuffer::MASS);  // f51ca
    x.mul(0, h.element(part, UnitPart::SEAT_POWER, 0));  // f51cf
    x.add(1, h.element(frame, Frame::ACCEL, 2));  // f51d7
    x.r[2] = x.r[0];  // f51dd
    x.mul(3, x.r[0]);  // f51e0
    x.mul(0, x.r[1]);  // f51e4
    x.r[1] = h.element(body, ObjectCore::UP, 0);  // f51e8
    x.mul(1, h.element(body, ObjectCore::FORWARD, 2));  // f51ed
    h.set_element(frame, Frame::FORCE, 2, x.r[0]);  // f51f2
    x.r[0] = h.field(def, Vehi::TURN_RATE);  // f51fb
    x.mul(0, h.f32_at(DEGREES));  // f5203
    h.set_field(frame, Frame::TURN_RATE_DIVISOR, x.r[0]);  // f520b
    h.set_field(frame, Frame::TURN_RATE, x.r[0]);  // f5214
    x.r[0] = h.element(body, ObjectCore::FORWARD, 1);  // f521d
    x.mul(0, h.element(body, ObjectCore::UP, 2));  // f5222
    x.mul(2, x.r[5]);  // f522a
    h.set_element(frame, Frame::FORCE, 0, x.r[2]);  // f522e
    x.r[2] = h.element(body, ObjectCore::UP, 1);  // f5237
    x.mul(2, h.element(body, ObjectCore::FORWARD, 2));  // f523f
    x.sub(2, x.r[0]);  // f5244
    x.r[0] = h.element(body, ObjectCore::UP, 2);  // f5248
    x.mul(0, h.element(body, ObjectCore::FORWARD, 0));  // f5250
    ecx = axis;  // f5254
    edx = h.read_u32(ecx);  // f5256
    eax = h.read_u32(ecx.wrapping_add(0x4));  // f5258
    ecx = h.read_u32(ecx.wrapping_add(0x8));  // f525b
    x.sub(0, x.r[1]);  // f525e
    x.r[1] = h.element(body, ObjectCore::UP, 1);  // f5262
    x.mul(1, h.element(body, ObjectCore::FORWARD, 0));  // f526a
    h.write_u32(Frame::BASIS_FORWARD.at(frame).wrapping_add(4), eax);  // f526e
    eax = h.read_u32(ObjectCore::UP.at(body).wrapping_add(4));  // f5272
    h.set_element(frame, Frame::BASIS_LEFT, 1, x.r[0]);  // f5278
    x.r[0] = h.element(body, ObjectCore::FORWARD, 1);  // f5281
    x.mul(0, h.element(body, ObjectCore::UP, 0));  // f5286
    h.write_u32(Frame::BASIS_UP.at(frame).wrapping_add(4), eax);  // f528b
    eax = (eax & 0xffff_ff00) | u32::from(h.field(frame, Frame::TRICK_RUNNING));  // f5292
    let not_running = eax & 0xff == 0;  // f5296
    h.write_u32(Frame::BASIS_FORWARD.at(frame), edx);  // f5298
    edx = h.read_u32(ObjectCore::UP.at(body));  // f529c
    h.write_u32(Frame::BASIS_FORWARD.at(frame).wrapping_add(8), ecx);  // f529f
    ecx = h.read_u32(ObjectCore::UP.at(body).wrapping_add(8));  // f52a3
    x.sub(0, x.r[1]);  // f52a9
    h.set_element(frame, Frame::FORCE, 1, x.r[3]);  // f52ad
    h.set_element(frame, Frame::BASIS_LEFT, 0, x.r[2]);  // f52b6
    h.set_element(frame, Frame::BASIS_LEFT, 2, x.r[0]);  // f52bc
    h.write_u32(Frame::BASIS_UP.at(frame), edx);  // f52c5
    h.write_u32(Frame::BASIS_UP.at(frame).wrapping_add(8), ecx);  // f52cc
    let reload = if !not_running {
        // f52d5..f52e5: the trick's basis is the target.
        x86::rep_movsd(h, Frame::TARGET_FORWARD.at(frame), Frame::TRICK_BASIS.at(frame), 9);
        x.r[6] = h.element(frame, Frame::TARGET_FORWARD, 1);  // f52e7
        true
    } else {
        edx = UnitPart::DESIRED_FACING.at(part);  // f52f6
        eax = h.read_u32(edx);  // f52fc
        ecx = h.read_u32(edx.wrapping_add(0x4));  // f52fe
        edx = h.read_u32(edx.wrapping_add(0x8));  // f5301
        h.write_u32(Frame::TARGET_FORWARD.at(frame), eax);  // f5304
        eax = h.read_u32(WORLD_UP);  // f5308
        x.r[3] = h.element(frame, Frame::TARGET_FORWARD, 0);  // f530d
        h.write_u32(Frame::TARGET_FORWARD.at(frame).wrapping_add(8), edx);  // f5313
        x.r[1] = h.element(frame, Frame::TARGET_FORWARD, 2);  // f5317
        x.r[0] = x.r[4];  // f531d
        x.sub(0, x.r[1]);  // f5320
        x.mul(3, x.r[0]);  // f5324
        x.add(3, h.f32_at(eax));  // f5328
        h.write_u32(Frame::TARGET_FORWARD.at(frame).wrapping_add(4), ecx);  // f532c
        x.r[6] = h.element(frame, Frame::TARGET_FORWARD, 1);  // f5330
        h.set_element(frame, Frame::TARGET_UP, 0, x.r[3]);  // f5336
        f.ld(h.read_u32(Frame::TARGET_UP.at(frame)));  // f533c
        f.op_mem(arith_op::MUL, h.read_u32(Frame::TARGET_UP.at(frame)));  // f5340
        x.r[5] = x.r[6];  // f5344
        x.mul(5, x.r[0]);  // f5347
        x.add(5, h.f32_at(eax.wrapping_add(0x4)));  // f534b
        x.mul(0, x.r[1]);  // f5350
        x.add(0, h.f32_at(eax.wrapping_add(0x8)));  // f5354
        h.set_element(frame, Frame::TARGET_UP, 2, x.r[0]);  // f5359
        f.ld(h.read_u32(Frame::TARGET_UP.at(frame).wrapping_add(8)));  // f535f
        f.op_mem(arith_op::MUL, h.read_u32(Frame::TARGET_UP.at(frame).wrapping_add(8)));  // f5363
        h.set_element(frame, Frame::TARGET_UP, 1, x.r[5]);  // f5367
        f.faddp();  // f536d
        f.ld(h.read_u32(Frame::TARGET_UP.at(frame).wrapping_add(4)));  // f536f
        f.op_mem(arith_op::MUL, h.read_u32(Frame::TARGET_UP.at(frame).wrapping_add(4)));  // f5373
        f.faddp();  // f5377
        f.sqrt();  // f5379
        h.write_u32(Frame::SPILL.at(frame), f.store(false));  // f537b
        f.abs();  // f537f
        f.ld(h.read_u32(SMALL));  // f5381
        let flags = Fl::from_eflags(f.comip(1));  // f5387
        f.store_st(0, true);  // f5389
        let fallback = flags.ja() || {
            x.r[1] = x.r[7];  // f538d
            x.div(1, h.field(frame, Frame::SPILL));  // f5390
            x.r[7] = x.r[1];  // f5396
            x.mul(7, x.r[3]);  // f5399
            x.mul(0, x.r[1]);  // f539d
            x.r[3] = x.r[0];  // f53a1
            x.r[0] = h.field(frame, Frame::SPILL);  // f53a4
            // f53aa..f53ae: `ucomiss`, then `lahf; test ah, 44h`: the
            // parity is set unless the length is exactly zero.
            let differs = x.ucmp(x.r[0], x.r[4]).0 != Some(std::cmp::Ordering::Equal);
            x.mul(5, x.r[1]);  // f53b1
            h.set_element(frame, Frame::TARGET_UP, 0, x.r[7]);  // f53b5
            h.set_element(frame, Frame::TARGET_UP, 1, x.r[5]);  // f53bb
            h.set_element(frame, Frame::TARGET_UP, 2, x.r[3]);  // f53c1
            !differs
        };
        if fallback {
            eax = h.read_u32(FALLBACK_UP);  // f53c9
            ecx = h.read_u32(eax);  // f53ce
            edx = h.read_u32(eax.wrapping_add(0x4));  // f53d0
            eax = h.read_u32(eax.wrapping_add(0x8));  // f53d3
            h.write_u32(Frame::TARGET_UP.at(frame), ecx);  // f53d6
            h.write_u32(Frame::TARGET_UP.at(frame).wrapping_add(4), edx);  // f53da
            h.write_u32(Frame::TARGET_UP.at(frame).wrapping_add(8), eax);  // f53de
        }
        fallback
    };
    if reload {
        x.r[3] = h.element(frame, Frame::TARGET_UP, 2);  // f53e2
        x.r[5] = h.element(frame, Frame::TARGET_UP, 1);  // f53e8
        x.r[7] = h.element(frame, Frame::TARGET_UP, 0);  // f53ee
    }
    ecx = h.field(part, UnitPart::FLAGS);  // f53f4
    ecx >>= 1;  // f53fa
    let carried = ecx & 1 != 0;  // f53fc
    if carried {
        edx = header_data(h);  // f5405, f540b
        ecx = h.read_u32(ObjectHeader::BODY.at(edx.wrapping_add(slot)));  // f540e: the body
        eax = h.field(kind_part(ecx), VehiclePart::CARRIER);  // f5412
        if eax != NONE {
            eax &= 0xffff;  // f541d
            eax = eax.wrapping_add(eax.wrapping_mul(2));  // f5422
            ecx = h.read_u32(edx.wrapping_add(eax.wrapping_mul(4)).wrapping_add(0x8));  // f5425
        }
        let unoccupied = h.field(kind_part(ecx), VehiclePart::FIRST_WORD) == NONE;  // f5429
        if unoccupied {
            f.ld(h.read_u32(Vehi::FIXED_WEAPON_PITCH.at(def)));  // f5436
            x.r[0] = x.r[4];  // f543c
            f.sin();  // f543f
            x.sub(0, h.element(frame, Frame::TARGET_FORWARD, 0));  // f5441
            x.r[1] = x.r[4];  // f5447
            x.sub(1, x.r[6]);  // f544a
            x.r[2] = x.r[4];  // f544e
            x.sub(2, h.element(frame, Frame::TARGET_FORWARD, 2));  // f5451
            h.write_u32(Frame::PITCH_SIN.at(frame), f.store(true));  // f5457
            f.ld(h.read_u32(Vehi::FIXED_WEAPON_PITCH.at(def)));  // f545b
            x.mul(0, h.field(frame, Frame::PITCH_SIN));  // f5461
            f.cos();  // f5467
            h.write_u32(Frame::SPILL.at(frame), f.store(true));  // f5469
            f.ld(h.read_u32(Frame::PITCH_SIN.at(frame)));  // f546d
            x.r[6] = h.field(frame, Frame::SPILL);  // f5471
            f.op_mem(arith_op::MUL, h.read_u32(Frame::TARGET_UP.at(frame)));  // f5477
            x.mul(6, x.r[7]);  // f547b
            f.ld(h.read_u32(Frame::SPILL.at(frame)));  // f547f
            x.add(0, x.r[6]);  // f5483
            f.op_mem(arith_op::MUL, h.read_u32(Frame::TARGET_FORWARD.at(frame)));  // f5487
            x.r[6] = h.field(frame, Frame::SPILL);  // f548b
            x.r[7] = x.r[0];  // f5491
            x.r[0] = h.field(frame, Frame::PITCH_SIN);  // f5494
            f.faddp();  // f549a
            x.mul(5, x.r[6]);  // f549c
            x.mul(3, x.r[6]);  // f54a0
            x.mul(2, x.r[0]);  // f54a4
            h.write_u32(Frame::TARGET_FORWARD.at(frame), f.store(true));  // f54a8
            x.mul(1, x.r[0]);  // f54ac
            f.ld(h.read_u32(Frame::TARGET_FORWARD.at(frame).wrapping_add(4)));  // f54b0
            x.add(2, x.r[3]);  // f54b4
            f.op_mem(arith_op::MUL, h.read_u32(Frame::SPILL.at(frame)));  // f54b8
            x.add(1, x.r[5]);  // f54bc
            f.ld(h.read_u32(Frame::TARGET_UP.at(frame).wrapping_add(4)));  // f54c0
            x.r[3] = x.r[2];  // f54c4
            f.op_mem(arith_op::MUL, h.read_u32(Frame::PITCH_SIN.at(frame)));  // f54c7
            x.r[2] = h.element(frame, Frame::BASIS_LEFT, 0);  // f54cb
            x.r[5] = x.r[1];  // f54d1
            h.set_element(frame, Frame::TARGET_UP, 0, x.r[7]);  // f54d4
            f.faddp();  // f54da
            h.set_element(frame, Frame::TARGET_UP, 1, x.r[5]);  // f54dc
            h.write_u32(Frame::TARGET_FORWARD.at(frame).wrapping_add(4), f.store(true));  // f54e2
            x.r[6] = h.element(frame, Frame::TARGET_FORWARD, 1);  // f54e6
            f.ld(h.read_u32(Frame::SPILL.at(frame)));  // f54ec
            f.op_mem(arith_op::MUL, h.read_u32(Frame::TARGET_FORWARD.at(frame).wrapping_add(8)));  // f54f0
            f.ld(h.read_u32(Frame::TARGET_UP.at(frame).wrapping_add(8)));  // f54f4
            h.set_element(frame, Frame::TARGET_UP, 2, x.r[3]);  // f54f8
            f.op_mem(arith_op::MUL, h.read_u32(Frame::PITCH_SIN.at(frame)));  // f54fe
            f.faddp();  // f5502
            h.write_u32(Frame::TARGET_FORWARD.at(frame).wrapping_add(8), f.store(true));  // f5504
        }
    }
    eax = (eax & 0xffff_ff00) | u32::from(h.field(frame, Frame::TRICK_RUNNING));  // f5508
    let running = eax & 0xff != 0;  // f550c
    let long_trick = running && {
        h.field(part, VehiclePart::TRICK_MODE) == 3  // f5510
    };
    if !long_trick {
        x.r[1] = h.field(def, Vehi::MAXIMUM_LEFT_TURN);  // f551d
        x.r[2] = h.f32_at(SPEED_FLOOR);  // f5525
        let flags = x.cmp(x.r[2], h.field(def, Vehi::MAXIMUM_FORWARD_SPEED));  // f552d
        x.mul(1, h.f32_at(DEGREES));  // f5534
        h.set_field(frame, Frame::TURN_LIMIT, x.r[1]);  // f553c
        if flags.jbe() {
            x.r[0] = h.field(part, VehiclePart::SPEED);  // f554f
            let flags = x.cmp(x.r[0], x.r[4]);  // f5557
            if flags.jb() {
                x.r[0] = x.r[4];  // f555e
                x.sub(0, h.field(part, VehiclePart::SPEED));  // f5561
            }
            x.div(0, h.field(def, Vehi::MAXIMUM_FORWARD_SPEED));  // f5569
            h.set_field(frame, Frame::SPILL, x.r[0]);  // f5571
        } else {
            h.set_field(frame, Frame::SPILL, x.r[4]);  // f5547
        }
        let flags = x.cmp(x.r[2], x.r[1]);  // f5577
        if flags.jbe() {
            x.r[0] = h.field(part, VehiclePart::STEER);  // f5584
            x.div(0, x.r[1]);  // f558c
            h.set_field(frame, Frame::STEER, x.r[0]);  // f5590
        } else {
            h.set_field(frame, Frame::STEER, x.r[4]);  // f557c
        }
        let flags = x.cmp(x.r[2], h.field(def, Vehi::MAXIMUM_LEFT_SLIDE));  // f5596
        f.ld(h.read_u32(Frame::STEER.at(frame)));  // f559d
        f.abs();  // f55a1
        h.write_u32(Frame::STEER_SIZE.at(frame), f.store(true));  // f55a3
        if flags.jbe() {
            x.r[0] = h.field(part, VehiclePart::INPUT_358);  // f55b1
            x.div(0, h.field(def, Vehi::MAXIMUM_LEFT_SLIDE));  // f55b9
            h.set_field(frame, Frame::SLIDE, x.r[0]);  // f55c1
        } else {
            h.set_field(frame, Frame::SLIDE, x.r[4]);  // f55a9
        }
        x.r[1] = h.field(frame, Frame::STEER_SIZE);  // f55c7
        let flags = x.cmp(x.r[1], x.r[4]);  // f55cd
        if flags.jb() {
            x.r[0] = x.r[4];  // f55d7
            x.sub(0, x.r[1]);  // f55da
        } else {
            x.r[0] = x.r[1];  // f55d2
        }
        x.mul(0, h.f32_at(STEER_DEAD_ZONE));  // f55de
        h.set_field(frame, Frame::STEER, x.r[0]);  // f55e6
        x.r[0] = h.element(frame, Frame::LINEAR, 1);  // f55ec
        x.mul(0, h.element(frame, Frame::TARGET_FORWARD, 0));  // f55f2
        x.r[1] = x.r[6];  // f55f8
        x.mul(1, h.element(frame, Frame::LINEAR, 0));  // f55fb
        x.sub(0, x.r[1]);  // f5601
        let flags = x.cmp(x.r[0], x.r[4]);  // f5605
        if flags.jb() {
            x.r[1] = x.r[4];  // f560f
            x.sub(1, x.r[0]);  // f5612
        } else {
            x.r[1] = x.r[0];  // f560a
        }
        let flags = x.cmp(x.r[2], x.r[1]);  // f5616
        x.r[1] = x.r[4];  // f5619
        if !flags.ja() {
            let flags = x.cmp(x.r[4], x.r[0]);  // f561e
            x.r[2] = h.field(frame, Frame::STEER);  // f5621
            if flags.jbe() {
                x.sub(0, x.r[2]);  // f563b
                let flags = x.cmp(x.r[4], x.r[0]);  // f563f
                if !flags.ja() {
                    x.r[1] = x.r[0];  // f5644
                }
                x.add(1, x.r[2]);  // f5647
            } else {
                x.add(0, x.r[2]);  // f5629
                let flags = x.cmp(x.r[0], x.r[4]);  // f562d
                if !flags.ja() {
                    x.r[1] = x.r[0];  // f5632
                }
                x.sub(1, x.r[2]);  // f5635
            }
        }
        x.r[2] = h.field(frame, Frame::SPILL);  // f564b
        x.r[0] = h.field(frame, Frame::STEER_SIZE);  // f5651
        let flags = x.cmp(x.r[2], x.r[0]);  // f5657
        if !flags.jbe() {
            x.r[0] = x.r[2];  // f565c
        }
        x.div(0, h.field(frame, Frame::LIFT));  // f565f
        x.r[2] = h.field(frame, Frame::TURN_LIMIT);  // f5668
        x.mul(0, x.r[1]);  // f5671
        x.r[1] = h.field(frame, Frame::SLIDE);  // f5675
        x.mul(1, x.r[2]);  // f567b
        x.mul(1, h.f32_at(SLIDE_BANK));  // f567f
        let flags = x.cmp(x.r[4], x.r[1]);  // f5687
        x.mul(0, x.r[2]);  // f568a
        // Which lands in [`Frame::BANK`]: the value (`xmm0`), the limit
        // (`xmm1`) or the limit plus the value.
        let (keep, add) = if flags.jbe() {
            let flags = x.cmp(x.r[0], x.r[4]);  // f56a2
            if flags.jb() {
                (false, true)
            } else {
                let flags = x.cmp(x.r[0], x.r[1]);  // f56a7
                (!flags.jbe(), false)
            }
        } else {
            let flags = x.cmp(x.r[4], x.r[0]);  // f5690
            if flags.jbe() {
                (false, true)
            } else {
                let flags = x.cmp(x.r[0], x.r[1]);  // f5695
                (!flags.ja(), false)
            }
        };
        if keep {
            h.set_field(frame, Frame::BANK, x.r[0]);  // f569a
        } else {
            if add {
                x.add(1, x.r[0]);  // f56b4
            }
            h.set_field(frame, Frame::BANK, x.r[1]);  // f56b8
        }
        f.ld(h.read_u32(Frame::BANK.at(frame)));  // f56be
        x.r[2] = h.element(frame, Frame::TARGET_FORWARD, 2);  // f56c2
        f.cos();  // f56c8
        x.r[0] = x.r[3];  // f56ca
        x.mul(0, x.r[6]);  // f56cd
        x.r[1] = x.r[5];  // f56d1
        x.mul(1, x.r[2]);  // f56d4
        x.sub(0, x.r[1]);  // f56d8
        x.r[1] = x.r[7];  // f56dc
        x.mul(1, x.r[2]);  // f56df
        x.r[2] = x.r[3];  // f56e3
        x.mul(2, h.element(frame, Frame::TARGET_FORWARD, 0));  // f56e6
        x.sub(1, x.r[2]);  // f56ec
        x.r[7] = x.r[6];  // f56f0
        x.r[6] = h.element(frame, Frame::TARGET_UP, 0);  // f56f3
        x.mul(7, x.r[6]);  // f56f9
        x.r[2] = x.r[5];  // f56fd
        x.mul(2, h.element(frame, Frame::TARGET_FORWARD, 0));  // f5700
        x.sub(2, x.r[7]);  // f5706
        h.write_u32(Frame::BANK_COS.at(frame), f.store(true));  // f570a
        f.ld(h.read_u32(Frame::BANK.at(frame)));  // f570e
        x.r[7] = h.field(frame, Frame::BANK_COS);  // f5712
        f.sin();  // f5718
        x.mul(7, x.r[6]);  // f571a
        x.r[6] = h.field(frame, Frame::BANK_COS);  // f571e
        x.mul(5, x.r[6]);  // f5724
        x.mul(3, x.r[6]);  // f5728
        x.r[6] = h.element(frame, Frame::TARGET_FORWARD, 1);  // f572c
        h.write_u32(Frame::BANK_SIN.at(frame), f.store(true));  // f5732
        x.mul(0, h.field(frame, Frame::BANK_SIN));  // f5736
        x.add(0, x.r[7]);  // f573c
        x.r[7] = x.r[0];  // f5740
        x.r[0] = h.field(frame, Frame::BANK_SIN);  // f5743
        x.mul(2, x.r[0]);  // f5749
        x.mul(1, x.r[0]);  // f574d
        x.add(2, x.r[3]);  // f5751
        x.add(1, x.r[5]);  // f5755
        x.r[3] = x.r[2];  // f5759
        x.r[2] = h.element(frame, Frame::BASIS_LEFT, 0);  // f575c
        x.r[5] = x.r[1];  // f5762
        h.set_element(frame, Frame::TARGET_UP, 0, x.r[7]);  // f5765
        h.set_element(frame, Frame::TARGET_UP, 1, x.r[5]);  // f576b
        h.set_element(frame, Frame::TARGET_UP, 2, x.r[3]);  // f5771
    }
    x.r[1] = x.r[3];  // f5777
    x.mul(3, h.element(frame, Frame::TARGET_FORWARD, 0));  // f577a
    x.mul(1, x.r[6]);  // f5780
    x.r[0] = x.r[5];  // f5784
    x.mul(0, h.element(frame, Frame::TARGET_FORWARD, 2));  // f5787
    x.mul(5, h.element(frame, Frame::TARGET_FORWARD, 0));  // f578d
    x.sub(0, x.r[1]);  // f5793
    x.r[1] = h.element(frame, Frame::BASIS_UP, 0);  // f5797
    h.set_element(frame, Frame::TARGET_LEFT, 0, x.r[0]);  // f57a0
    x.r[0] = x.r[7];  // f57a6
    x.mul(0, h.element(frame, Frame::TARGET_FORWARD, 2));  // f57a9
    x.sub(3, x.r[0]);  // f57af
    x.r[0] = h.element(frame, Frame::BASIS_FORWARD, 1);  // f57b3
    h.set_element(frame, Frame::BASIS_LEFT, 0, x.r[0]);  // f57b9
    x.r[0] = h.element(frame, Frame::BASIS_FORWARD, 2);  // f57bf
    h.set_element(frame, Frame::BASIS_FORWARD, 2, x.r[1]);  // f57c5
    x.r[1] = h.element(frame, Frame::BASIS_UP, 1);  // f57cb
    h.set_element(frame, Frame::BASIS_UP, 0, x.r[0]);  // f57d4
    x.r[0] = h.element(frame, Frame::BASIS_LEFT, 2);  // f57dd
    x.mul(6, x.r[7]);  // f57e6
    x.sub(6, x.r[5]);  // f57ea
    eax = Frame::TRICK_BASIS.at(frame);  // f57ee
    ecx = Frame::BASIS_FORWARD.at(frame);  // f57f5
    edx = Frame::TARGET_FORWARD.at(frame);  // f57f9
    h.set_element(frame, Frame::TARGET_LEFT, 1, x.r[3]);  // f57fd
    h.set_element(frame, Frame::TARGET_LEFT, 2, x.r[6]);  // f5803
    h.set_element(frame, Frame::BASIS_FORWARD, 1, x.r[2]);  // f5809
    h.set_element(frame, Frame::BASIS_LEFT, 2, x.r[1]);  // f580f
    h.set_element(frame, Frame::BASIS_UP, 1, x.r[0]);  // f5818
    {
    let call = x.pass(GuestCall::new(MATRIX_PRODUCT).eax(eax).ecx(ecx).edx(edx), &[3, 4, 5, 6, 7]);  // f5821
    let r = h.call("matrix product 142eb0", call).await;  // f5821
    x.adopt(&r, &[3, 4, 5, 6, 7]);  // f5821
    eax = r.eax;  // f5821
    }
    // f5826, f582d: the quaternion into `SPIN`.
    ecx = eax;
    {
    let call = x.pass(GuestCall::new(MATRIX_TO_QUATERNION).ebx(Frame::SPIN.at(frame)).ecx(ecx), &[3, 4, 5, 6, 7]);  // f582f
    let r = h.call("matrix trace 141f60", call).await;  // f582f
    x.adopt(&r, &[3, 4, 5, 6, 7]);  // f582f
    }
    eax = h.read_u32(Frame::SPIN.at(frame).wrapping_add(8));  // f5834
    edx = h.read_u32(Frame::SPIN.at(frame).wrapping_add(4));  // f583b
    ecx = h.read_u32(Frame::SPIN.at(frame));  // f5842
    h.write_u32(Frame::LINEAR.at(frame).wrapping_add(8), eax);  // f5849
    f.ld(h.read_u32(Frame::LINEAR.at(frame).wrapping_add(8)));  // f584d
    f.op_mem(arith_op::MUL, h.read_u32(Frame::LINEAR.at(frame).wrapping_add(8)));  // f5851
    h.write_u32(Frame::LINEAR.at(frame).wrapping_add(4), edx);  // f5855
    f.ld(h.read_u32(Frame::LINEAR.at(frame).wrapping_add(4)));  // f5859
    h.write_u32(Frame::LINEAR.at(frame), ecx);  // f585d
    f.op_mem(arith_op::MUL, h.read_u32(Frame::LINEAR.at(frame).wrapping_add(4)));  // f5861
    x.r[3] = h.element(frame, Frame::LINEAR, 2);  // f5865
    x.r[2] = h.element(frame, Frame::LINEAR, 1);  // f586b
    x.r[7] = h.f32_at(ONE);  // f5871
    f.faddp();  // f5879
    f.ld(h.read_u32(Frame::LINEAR.at(frame)));  // f587b
    f.op_mem(arith_op::MUL, h.read_u32(Frame::LINEAR.at(frame)));  // f587f
    f.faddp();  // f5883
    f.sqrt();  // f5885
    h.write_u32(Frame::SPILL.at(frame), f.store(false));  // f5887
    f.abs();  // f588b
    f.ld(h.read_u32(SMALL));  // f588d
    let flags = Fl::from_eflags(f.comip(1));  // f5893
    f.store_st(0, true);  // f5895
    if flags.ja() {
        x.r[1] = h.element(frame, Frame::LINEAR, 0);  // f58b5
        h.set_field(frame, Frame::SPILL, x.r[4]);  // f58bb
    } else {
        x.r[0] = x.r[7];  // f5899
        x.div(0, h.field(frame, Frame::SPILL));  // f589c
        x.r[1] = x.r[0];  // f58a2
        x.mul(1, h.element(frame, Frame::LINEAR, 0));  // f58a5
        x.mul(2, x.r[0]);  // f58ab
        x.mul(3, x.r[0]);  // f58af
    }
    f.ld(h.read_u32(Frame::SPILL.at(frame)));  // f58c1
    f.ld(h.read_u32(Frame::SPIN.at(frame).wrapping_add(12)));  // f58c5
    f.patan();  // f58cc
    f.op_st(arith_op::ADD, 0, 0);  // f58ce
    h.write_u32(Frame::SPILL.at(frame), f.store(true));  // f58d0
    f.ld(h.read_u32(HALF_TURN));  // f58d4
    f.ld(h.read_u32(Frame::SPILL.at(frame)));  // f58da
    let flags = Fl::from_eflags(f.comip(1));  // f58de
    f.store_st(0, true);  // f58e0
    if flags.jbe() {
        x.r[0] = h.field(frame, Frame::SPILL);  // f5912
    } else {
        x.r[0] = x.r[4];  // f58e4
        x.sub(0, x.r[1]);  // f58e7
        x.r[1] = x.r[0];  // f58eb
        x.r[0] = x.r[4];  // f58ee
        x.sub(0, x.r[2]);  // f58f1
        x.r[2] = x.r[0];  // f58f5
        x.r[0] = x.r[4];  // f58f8
        x.sub(0, x.r[3]);  // f58fb
        x.r[3] = x.r[0];  // f58ff
        x.r[0] = h.f32_at(FULL_TURN);  // f5902
        x.sub(0, h.field(frame, Frame::SPILL));  // f590a
    }
    x.mul(0, h.field(frame, Frame::TURN_RATE));  // f5918
    x.mul(0, h.f32_at(INVERSE_PI));  // f5921
    let clock = h.read_u32(CLOCK);  // f5929
    x.mul(3, x.r[0]);  // f5936
    x.sub(3, h.element(body, ObjectCore::ANGULAR_VELOCITY, 2));  // f593a
    x.mul(2, x.r[0]);  // f5942
    x.sub(2, h.element(body, ObjectCore::ANGULAR_VELOCITY, 1));  // f5946
    x.mul(1, x.r[0]);  // f594e
    x.sub(1, h.element(body, ObjectCore::ANGULAR_VELOCITY, 0));  // f5952
    x.r[0] = x.r[7];  // f595a
    x.div(0, h.f32_at(clock.wrapping_add(4)));  // f595d
    x.r[5] = x.r[3];  // f5962
    // f5965..f5971: the world matrix's rotation into the basis.
    x86::rep_movsd(h, Frame::BASIS_FORWARD.at(frame), ContactBuffer::MATRIX.at(buffer).wrapping_add(4), 9);
    x.r[3] = x.r[0];  // f5973
    x.mul(2, x.r[0]);  // f5976
    ecx = buffer.wrapping_add(BUFFER_ROW_MATRIX);  // f597a
    eax = Frame::TARGET_FORWARD.at(frame);  // f597d
    edx = Frame::BASIS_FORWARD.at(frame);  // f5981
    x.mul(3, x.r[1]);  // f5985
    x.r[6] = x.r[2];  // f5989
    x.mul(5, x.r[0]);  // f598c
    {
    let call = x.pass(GuestCall::new(MATRIX_PRODUCT).eax(eax).ecx(ecx).edx(edx), &[3, 4, 5, 6, 7]);  // f5990
    let r = h.call("matrix product 142eb0", call).await;  // f5990
    x.adopt(&r, &[3, 4, 5, 6, 7]);  // f5990
    eax = r.eax;  // f5990
    }
    x.r[0] = h.element(frame, Frame::BASIS_FORWARD, 1);  // f5995
    x.r[1] = h.element(frame, Frame::BASIS_LEFT, 0);  // f599b
    h.set_element(frame, Frame::BASIS_FORWARD, 1, x.r[1]);  // f59a1
    x.r[1] = h.element(frame, Frame::BASIS_UP, 0);  // f59a7
    h.set_element(frame, Frame::BASIS_LEFT, 0, x.r[0]);  // f59b0
    x.r[0] = h.element(frame, Frame::BASIS_FORWARD, 2);  // f59b6
    h.set_element(frame, Frame::BASIS_FORWARD, 2, x.r[1]);  // f59bc
    x.r[1] = h.element(frame, Frame::BASIS_UP, 1);  // f59c2
    h.set_element(frame, Frame::BASIS_UP, 0, x.r[0]);  // f59cb
    x.r[0] = h.element(frame, Frame::BASIS_LEFT, 2);  // f59d4
    ecx = Frame::BASIS_FORWARD.at(frame);  // f59dd
    edx = eax;  // f59e1
    h.set_element(frame, Frame::BASIS_LEFT, 2, x.r[1]);  // f59e3
    h.set_element(frame, Frame::BASIS_UP, 1, x.r[0]);  // f59ec
    {
    let call = x.pass(GuestCall::new(MATRIX_PRODUCT).eax(eax).ecx(ecx).edx(edx), &[3, 4, 5, 6, 7]);  // f59f5
    let r = h.call("matrix product 142eb0", call).await;  // f59f5
    x.adopt(&r, &[3, 4, 5, 6, 7]);  // f59f5
    eax = r.eax;  // f59f5
    }
    f.ld(h.read_u32(ObjectCore::ANGULAR_VELOCITY.at(body).wrapping_add(8)));  // f59fa
    x.r[0] = h.element(frame, Frame::TARGET_UP, 0);  // f5a00
    f.ld(h.read_u32(ObjectCore::ANGULAR_VELOCITY.at(body).wrapping_add(4)));  // f5a06
    x.r[1] = h.element(frame, Frame::TARGET_LEFT, 0);  // f5a0c
    f.ld(h.read_u32(ObjectCore::ANGULAR_VELOCITY.at(body)));  // f5a12
    x.r[2] = h.element(frame, Frame::TARGET_LEFT, 1);  // f5a18
    f.ld_st(0);  // f5a1e
    edx = h.field(frame, Frame::DEFINITION);  // f5a20
    f.op_st(arith_op::MUL, 0, 1);  // f5a27
    x.mul(1, x.r[6]);  // f5a29
    f.ld_st(2);  // f5a2d
    x.mul(0, x.r[5]);  // f5a2f
    f.op_st(arith_op::MUL, 0, 3);  // f5a33
    x.add(0, x.r[1]);  // f5a35
    x.r[1] = h.element(frame, Frame::TARGET_FORWARD, 0);  // f5a39
    x.mul(1, x.r[3]);  // f5a3f
    x.add(0, x.r[1]);  // f5a43
    x.r[1] = h.element(frame, Frame::TARGET_UP, 1);  // f5a47
    x.mul(2, x.r[6]);  // f5a4d
    x.mul(1, x.r[5]);  // f5a51
    x.add(1, x.r[2]);  // f5a55
    x.r[2] = h.element(frame, Frame::TARGET_FORWARD, 1);  // f5a59
    x.mul(2, x.r[3]);  // f5a5f
    x.add(1, x.r[2]);  // f5a63
    x.r[2] = h.element(frame, Frame::TARGET_UP, 2);  // f5a67
    x.mul(2, x.r[5]);  // f5a6d
    x.r[5] = h.element(frame, Frame::TARGET_LEFT, 2);  // f5a71
    x.mul(5, x.r[6]);  // f5a77
    x.add(2, x.r[5]);  // f5a7b
    x.r[5] = h.element(frame, Frame::TARGET_FORWARD, 2);  // f5a7f
    x.mul(5, x.r[3]);  // f5a85
    x.r[3] = h.field(edx, Vehi::FLIGHT_TORQUE_SCALE);  // f5a89
    x.mul(3, h.element(part, UnitPart::SEAT_POWER, 0));  // f5a91
    x.add(2, x.r[5]);  // f5a99
    x.mul(0, x.r[3]);  // f5a9d
    x.mul(1, x.r[3]);  // f5aa1
    x.mul(2, x.r[3]);  // f5aa5
    h.set_element(frame, Frame::SPIN, 0, x.r[0]);  // f5aa9
    h.set_element(frame, Frame::SPIN, 1, x.r[1]);  // f5ab2
    h.set_element(frame, Frame::SPIN, 2, x.r[2]);  // f5abb
    f.faddp();  // f5ac4
    f.ld_st(3);  // f5ac6
    f.op_st(arith_op::MUL, 0, 4);  // f5ac8
    f.faddp();  // f5aca
    f.sqrt();  // f5acc
    f.store_st(3, true);  // f5ace
    f.store_st(0, true);  // f5ad0
    f.store_st(0, true);  // f5ad2
    f.op_mem(arith_op::DIV, h.read_u32(Frame::TURN_RATE_DIVISOR.at(frame)));  // f5ad4
    h.write_u32(Frame::SPILL.at(frame), f.store(true));  // f5adb
    f.ld(h.read_u32(VehiclePart::INPUT_374.at(part)));  // f5adf
    f.ld(h.read_u32(Frame::SPILL.at(frame)));  // f5ae5
    let flags = Fl::from_eflags(f.comip(1));  // f5ae9
    f.store_st(0, true);  // f5aeb
    if flags.jbe() {
        x.r[0] = h.field(part, VehiclePart::INPUT_374);  // f5b38
        x.r[1] = h.f32_at(RISE_FLOOR);  // f5b40
        x.mul(0, x.r[0]);  // f5b48
        x.mul(0, h.f32_at(RISE_LIMIT));  // f5b4c
        let flags = x.cmp(x.r[0], x.r[1]);  // f5b54
        if !flags.ja() {
            x.r[0] = x.r[1];  // f5b59
        }
        x.r[1] = h.field(frame, Frame::SPILL);  // f5b5c
        x.sub(1, h.field(part, VehiclePart::INPUT_374));  // f5b62
        x.sub(4, x.r[0]);  // f5b6a
        x.r[0] = x.r[4];  // f5b6e
        let flags = x.cmp(x.r[1], x.r[0]);  // f5b71
        if !flags.jbe() {
            x.r[0] = x.r[1];  // f5b76
        }
    } else {
        x.sub(7, h.field(part, VehiclePart::INPUT_374));  // f5aef
        x.r[1] = h.f32_at(RISE_STEP);  // f5af7
        x.r[0] = x.r[7];  // f5aff
        x.mul(0, x.r[0]);  // f5b02
        x.mul(0, h.f32_at(EASE));  // f5b06
        let flags = x.cmp(x.r[1], x.r[0]);  // f5b0e
        let raise = flags.ja() || {
            x.r[1] = h.f32_at(RISE_LIMIT);  // f5b13
            let flags = x.cmp(x.r[0], x.r[1]);  // f5b1b
            !flags.jbe()
        };
        if raise {
            x.r[0] = x.r[1];  // f5b20
        }
        x.r[1] = h.field(frame, Frame::SPILL);  // f5b23
        x.sub(1, h.field(part, VehiclePart::INPUT_374));  // f5b29
        let flags = x.cmp(x.r[1], x.r[0]);  // f5b31
        if !flags.ja() {
            x.r[0] = x.r[1];  // f5b76
        }
    }
    x.r[1] = h.field(part, VehiclePart::INPUT_374);  // f5b79
    x.add(1, x.r[0]);  // f5b81
    h.set_field(part, VehiclePart::INPUT_374, x.r[1]);  // f5b85
    // f5b8d..f5baf: each anti-gravity point's entry in the buffer takes the
    // seat's power; the count is reread from the definition each time.
    let points = |h: &H| {
        let flags = h.field(buffer, ContactBuffer::PHYSICS_FLAGS);
        h.read_u32(flags.wrapping_add(ANTI_GRAVITY_COUNT_FROM_FLAGS)) as i32
    };
    if points(h) > 0 {
        let mut point = 0i32;
        let mut power_at = buffer.wrapping_add(ANTI_GRAVITY_POWER);
        loop {
            let power = h.read_u32(UnitPart::SEAT_POWER.at(part));
            h.write_u32(power_at, power);
            let count = points(h);
            point += 1;
            power_at = power_at.wrapping_add(ANTI_GRAVITY_STRIDE);
            if point >= count {
                break;
            }
        }
    }
    // f5bb9..f5bd4: five pushes (the torque at `SPIN`, the force, no
    // fraction, the buffer, the object) and the solver, which enters below
    // them.
    let (torque, force) = (Frame::SPIN.at(frame), Frame::FORCE.at(frame));
    h.set_element(frame, Frame::OUT_ARGS, 4, torque);
    h.set_element(frame, Frame::OUT_ARGS, 3, force);
    h.set_element(frame, Frame::OUT_ARGS, 2, 0);
    h.set_element(frame, Frame::OUT_ARGS, 1, buffer);
    h.set_element(frame, Frame::OUT_ARGS, 0, object);
    super::solve::solve(h, frame.wrapping_sub(4), object, buffer, 0, force, torque).await;
}
