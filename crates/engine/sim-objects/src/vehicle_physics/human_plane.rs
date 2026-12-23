//! The human plane's physics (vehicle type 3, retail `f2360`, the jump
//! table's `f00a0`), as a typed kernel
//! (docs/engine/sim-objects/object-update-bodies-units.md, "Slice 10 body"),
//! transcribed from `h2 disasm`. Every guest callee stays one [`Callout`]
//! with the registers and stack arguments retail sets; the frame is
//! retail's ([`Frame`]), so a callee handed a pointer into it (the root
//! velocity, the two orientations, the quaternion) sees what retail wrote
//! there. The slide `2053c0` is [`slide`], over the up speed.
//!
//! `human_plane(object, buffer)`; `ret 8`, no answer. The driver's facing
//! ([`UnitPart::DESIRED_FACING`]) and the up axis square to it make three
//! axes: facing, up and left (`up x facing`). The plane's forward, left and
//! up speeds ([`VehiclePart::SPEED`], [`VehiclePart::INPUT_358`],
//! [`VehiclePart::INPUT_370`]; the up one slides toward the up throttle
//! here) are each held to the definition's top speed, and the root's linear
//! velocity along each axis is pushed toward them; an axis whose speed is
//! zero is pulled to rest by the definition's deceleration. The up axis is
//! then swung about the facing by the bank the left speed and the turn ask
//! for, and the turn from the body's orientation to the facing's is
//! converted to an axis and angle (`141590`, `142a60`, `141f60`,
//! `11d790`), which, against the body's angular velocity, gives the
//! correction. Both vectors, scaled by the driver seat's power, go to the
//! contact solver `2056e0` ([`super::solve`], a kernel too).
//!
//! Each op runs on the game's SSE ([`Sse`]) in retail's operand order, the
//! x87 sequences on [`Fpu`]. Only the registers a callee can see
//! (`xmm5..xmm7` across the root velocity call) are [`Xmm`]'s.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::Vehi;
use x87::abi::arith_op;

use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ONE, SMALL};
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;
use crate::unit_part::UnitPart;
use crate::vehicle::VehiclePart;
use crate::vehicle_gather::ContactBuffer;
use crate::vehicle_leaves::slide;
use crate::xmm::Xmm;

/// Bytes of the frame below the entry's `ESP`: `0xfc` of locals and four
/// saved registers.
pub const FRAME_BYTES: u32 = 0x10c;

/// The guest functions the update calls.
pub mod callee {
    /// `d1210`: the unit's import fraction, here the boost's (`xmm0`).
    pub const IMPORT_FRACTION: u32 = 0x000d_1210;
    /// `ba1d0 (eax: object, ecx: linear; stack: angular)`: the root's
    /// velocities.
    pub const ROOT_VELOCITY: u32 = 0x000b_a1d0;
    /// `141590 (eax: out, ecx: matrix)`: inverts a matrix.
    pub const MATRIX_INVERT: u32 = 0x0014_1590;
    /// `142a60 (ecx: left, edx: right; stack: out)`: multiplies two
    /// matrices.
    pub const MATRIX_MULTIPLY: u32 = 0x0014_2a60;
    /// `141f60 (ebx: quaternion, ecx: rotation)`: a rotation's quaternion.
    pub const MATRIX_TO_QUATERNION: u32 = 0x0014_1f60;
    /// `11d790 (eax: quaternion, esi: axis, edi: angle)`: a quaternion's
    /// axis and angle.
    pub const QUATERNION_TO_AXIS_ANGLE: u32 = 0x0011_d790;
}

/// The guest globals and image constants the update reads.
pub mod global {
    /// The game time globals' pointer: the ticks a second (`i16`) at `+2`,
    /// a tick's seconds at `+4`.
    pub const CLOCK: u32 = 0x0051_0c54;
    /// Bit 0: [`REST_TICKS`] has been computed.
    pub const REST_TICKS_SET: u32 = 0x0055_eff8;
    /// The ticks in [`TENTH`] of a second, computed on first use.
    pub const REST_TICKS: u32 = 0x0055_eff4;
    /// `-1.0`.
    pub const MINUS_ONE: u32 = 0x0045_dbcc;
    /// `0.1`.
    pub const TENTH: u32 = 0x0045_dc68;
    /// `15.0`: the flight torque scale to the correction's gain.
    pub const TORQUE_GAIN: u32 = 0x0045_dbf8;
    /// `2pi/3`: the turn rate the correction is held to.
    pub const TURN_LIMIT: u32 = 0x0045_e60c;
    /// `pi/2`: the bank limit.
    pub const BANK_LIMIT: u32 = 0x0041_23ec;
    /// `2.5` (a writable global): the turn limit's scale while control
    /// flag 12 is set, specific type 4.
    pub const TURN_BOOST: u32 = 0x0047_ff30;
    /// `pi/4`: specific type 4's bank limit.
    pub const SMALL_BANK_LIMIT: u32 = 0x0045_e01c;
    /// `0.001`: a top speed below which its ratio is zero.
    pub const SPEED_FLOOR: u32 = 0x0045_dc70;
    /// `-0.25`: the bank the left speed asks for, per bank limit.
    pub const BANK_FROM_SLIDE: u32 = 0x0044_5634;
    /// `0.075`: the part of the bank limit below which the turn's bank
    /// wins.
    pub const BANK_DEAD_ZONE: u32 = 0x0044_08a4;
    /// `3/pi`: the angle to a fraction of the turn limit.
    pub const ANGLE_TO_TURN: u32 = 0x0045_e608;
}

use callee::*;
use global::*;

/// Specific type 4 banks less and may turn faster.
const SPECIFIC_TYPE_4: u16 = 4;

guest_layout::layout! {
    /// The update's frame (`ESP` after the four saved registers, which sit
    /// at `+0`). Several slots hold one value and then another; each name
    /// below is one of them, in the order the update uses them.
    pub struct Frame: 0x10c {
        /// A tick's seconds.
        STEP step @ 0x10: f32,
        /// The up axis's length before it is made a unit.
        UP_LENGTH up_length @ 0x10: f32,
        /// The linear velocity along the up axis.
        UP_DOT up_dot @ 0x10: f32,
        /// The left speed over the top left slide.
        SLIDE_RATIO slide_ratio @ 0x10: f32,
        /// The bank the turn asks for, then the bank, clamped.
        BANK bank @ 0x10: f32,
        /// The root's angular velocity ([`callee::ROOT_VELOCITY`]'s stack
        /// out).
        ANGULAR angular @ 0x14: [f32; 3],
        /// The gains along facing, left and up.
        FACING_GAIN facing_gain @ 0x14: f32,
        LEFT_GAIN left_gain @ 0x18: f32,
        UP_GAIN up_gain @ 0x1c: f32,
        /// The push on the linear velocity, the solver's first vector.
        PUSH push @ 0x14: [f32; 3],
        /// The up axis square to the facing, then turned by the bank.
        UP up @ 0x20: [f32; 3],
        /// The turn's quaternion ([`callee::MATRIX_TO_QUATERNION`]).
        QUATERNION quaternion @ 0x20: [f32; 4],
        /// The forward speed times the boost.
        FORWARD forward @ 0x30: f32,
        /// How much more the forward speed asks for than the left speed.
        TURN_EXCESS turn_excess @ 0x30: f32,
        /// The definition's thrust multiplier.
        THRUST thrust @ 0x34: f32,
        /// The bank limit.
        BANK_LIMIT bank_limit @ 0x34: f32,
        /// The top forward speed times the boost.
        TOP_SPEED top_speed @ 0x38: f32,
        /// The bank's sine.
        BANK_SIN bank_sin @ 0x38: f32,
        /// The linear velocity along the left axis.
        LEFT_DOT left_dot @ 0x3c: f32,
        /// The turn rate the correction is held to.
        TURN_LIMIT turn_limit @ 0x3c: f32,
        /// The root's linear velocity ([`callee::ROOT_VELOCITY`]'s `ecx`
        /// out).
        LINEAR linear @ 0x40: [f32; 3],
        /// The turn's axis ([`callee::QUATERNION_TO_AXIS_ANGLE`]), then the
        /// correction, the solver's second vector.
        AXIS axis @ 0x40: [f32; 3],
        /// One over [`Self::TOP_SPEED`].
        INVERSE_TOP_SPEED inverse_top_speed @ 0x4c: f32,
        /// The bank's cosine.
        BANK_COS bank_cos @ 0x4c: f32,
        /// `up.y * facing.x`, a term of the left axis.
        UP_Y_FACING_X up_y_facing_x @ 0x50: f32,
        /// The turn's angle ([`callee::QUATERNION_TO_AXIS_ANGLE`]).
        ANGLE angle @ 0x50: f32,
        /// The linear velocity's x and y, copied.
        LINEAR_XY linear_xy @ 0x54: [u32; 2],
        /// The left axis's y and z.
        LEFT_YZ left_yz @ 0x58: [f32; 2],
        /// The flight torque scale times [`global::TORQUE_GAIN`].
        TORQUE_SCALE torque_scale @ 0x60: f32,
        /// `up.z * facing.x`, a term of the left axis.
        UP_Z_FACING_X up_z_facing_x @ 0x64: f32,
        /// The facing's x and y, copied.
        FACING_XY facing_xy @ 0x68: [u32; 2],
        /// The body's orientation; inverted in place.
        CURRENT current @ 0x70: [u8; 0x34],
        /// The orientation the facing and the banked up axis make.
        TARGET target @ 0xa4: [u8; 0x34],
        /// `target * inverse(current)`.
        TURN turn @ 0xd8: [u8; 0x34],
    }
}

guest_layout::layout! {
    /// An orientation as the matrix callees take it: a scale, three axes
    /// and a position.
    pub struct Matrix: 0x34 {
        SCALE scale @ 0x00: f32,
        FORWARD forward @ 0x04: [f32; 3],
        LEFT left @ 0x10: [f32; 3],
        UP up @ 0x1c: [f32; 3],
        POSITION position @ 0x28: [f32; 3],
    }
}

/// The definition's slide rates `+22c..+238` in the order [`slide`] takes
/// them.
fn slide_rates<H: GuestMem + ?Sized>(h: &H, definition: u32) -> [f32; 4] {
    [Vehi::MAXIMUM_LEFT_SLIDE, Vehi::MAXIMUM_RIGHT_SLIDE, Vehi::SLIDE_ACCELERATION, Vehi::SLIDE_DECELERATION]
        .map(|f| h.field(definition, f))
}

/// `value` limited to `low..=high` the way retail's compare chain does it:
/// below `low` gives `low`, otherwise above `high` gives `high`.
pub(super) fn clamp_to(s: &mut Sse, value: f32, low: f32, high: f32) -> f32 {
    if s.above(low, value) {
        low
    } else if s.above(value, high) {
        high
    } else {
        value
    }
}

/// `|v|` the way retail's compare does it: `0 - v` below zero (or unordered).
pub(super) fn abs_of(s: &mut Sse, v: f32) -> f32 {
    if s.below(v, 0.0) { s.sub(0.0, v) } else { v }
}

/// The pull to rest along an axis whose speed is zero: `along` (the linear
/// velocity along the axis) gives the sign and, by `rest_ticks`, the reach;
/// `deceleration` the definition's rate, `drag` its air drag; `thrust` the
/// thrust multiplier where retail multiplies it in. The push is minus the
/// limit, kept inside the reach, times the mass.
#[allow(clippy::too_many_arguments)]
fn pull<H: GuestMem + ?Sized>(
    s: &mut Sse,
    h: &H,
    along: f32,
    deceleration: f32,
    drag: f32,
    thrust: Option<f32>,
    rest_ticks: f32,
    mass: f32,
) -> f32 {
    let zero = 0.0f32;
    let sign = if s.above(along, zero) { h.f32_at(ONE) } else { h.f32_at(MINUS_ONE) };
    let magnitude = if s.below(along, zero) { s.sub(zero, along) } else { along };
    let rate = if s.below(deceleration, zero) { s.sub(zero, deceleration) } else { deceleration };
    let reach = s.mul(magnitude, rest_ticks);
    let rated = s.mul(drag, rate);
    let mut limit = s.mul(rated, sign);
    if let Some(thrust) = thrust {
        limit = s.mul(limit, thrust);
    }
    let toward_zero = s.sub(zero, limit);
    let low = s.sub(zero, reach);
    let held = clamp_to(s, toward_zero, low, reach);
    s.mul(held, mass)
}

/// Copies a word: a vector moved without arithmetic.
fn copy_word<H: GuestMem + ?Sized>(h: &mut H, to: u32, from: u32) {
    let w = h.read_u32(from);
    h.write_u32(to, w);
}

/// The update; `entry` is the callee's `ESP` at its first instruction.
#[allow(clippy::too_many_lines)]
pub async fn human_plane<H: Callout>(h: &mut H, entry: u32, object: u32, buffer: u32) {
    let frame = entry.wrapping_sub(FRAME_BYTES);
    h.enter(frame);
    let mut f = Fpu::new();
    let mut s = Sse::new();

    let body = h.body(Datum(object));
    let def = h.definition(h.read_u32(body));
    // The unit and vehicle fields share the kind part.
    let part = kind_part(body);
    let current = Frame::CURRENT.at(frame);
    let target = Frame::TARGET.at(frame);

    // The step, the thrust and the top speed, times the boost.
    let step = h.f32_at(h.read_u32(CLOCK).wrapping_add(4));
    h.set_field(frame, Frame::STEP, step);
    let thrust = h.field(def, Vehi::THRUST_MULTIPLIER);
    h.set_field(frame, Frame::THRUST, thrust);
    let state = h.field(part, VehiclePart::STATE);
    let boosting = (state >> 4) & 1 != 0;
    let (boost, one) = if boosting {
        let r = h.call("hover unit scale d1210", GuestCall::new(IMPORT_FRACTION).eax(object)).await;
        let one = h.f32_at(ONE);
        let fraction = f32::from_bits(r.xmm0 as u32);
        let span = s.sub(h.field(def, Vehi::BOOST_PEAK), one);
        let scaled = s.mul(fraction, span);
        (s.add(scaled, one), one)
    } else {
        let one = h.f32_at(ONE);
        (one, one)
    };
    let top_speed = s.mul(h.field(def, Vehi::MAXIMUM_FORWARD_SPEED), boost);
    h.set_field(frame, Frame::TOP_SPEED, top_speed);
    let facing_at = UnitPart::DESIRED_FACING.at(part);
    // The root velocity's callee may leave `xmm5..xmm7` changed.
    let mut x = Xmm::new();
    x.r[5] = top_speed;
    x.r[6] = boost;
    x.r[7] = one;
    let call = GuestCall::new(ROOT_VELOCITY)
        .eax(object)
        .ecx(Frame::LINEAR.at(frame))
        .args([Frame::ANGULAR.at(frame)]);
    let call = x.pass(call, &[5, 6, 7]);
    let r = h.call("hover root velocity ba1d0", call).await;
    x.adopt(&r, &[5, 6, 7]);
    let (top_speed, boost, one) = (x.r[5], x.r[6], x.r[7]);

    // The up speed slides toward the up throttle times the top forward or
    // reverse speed.
    let up_throttle = 2;
    if (h.field(part, UnitPart::FLAGS) >> 23) & 1 != 0 {
        let minus_one = h.f32_at(MINUS_ONE);
        h.set_element(part, UnitPart::THROTTLE, up_throttle, minus_one);
    } else if h.read_u8(UnitPart::CONTROL_FLAGS.at(part)) & 2 != 0 {
        h.set_element(part, UnitPart::THROTTLE, up_throttle, one);
    }
    let throttle = h.element(part, UnitPart::THROTTLE, up_throttle);
    let zero = 0.0f32;
    let top = if s.at_most(zero, throttle) {
        h.field(def, Vehi::MAXIMUM_FORWARD_SPEED)
    } else {
        h.field(def, Vehi::MAXIMUM_REVERSE_SPEED)
    };
    let up_target = s.mul(top, throttle);
    let up_now = h.field(part, VehiclePart::INPUT_370);
    let slide_step = h.field(frame, Frame::STEP);
    // `2053c0`: a pure leaf that leaves `ecx`, `edx` and `xmm3..xmm7` alone.
    let one_mem = h.f32_at(ONE);
    if s.above(up_now, up_target) {
        let up = slide(up_now, slide_rates(h, def), one_mem, -1.0, slide_step);
        h.set_field(part, VehiclePart::INPUT_370, up);
        if s.at_least(up_target, up) {
            h.set_field(part, VehiclePart::INPUT_370, up_target);
        }
    } else if s.above(up_target, up_now) {
        let up = slide(up_now, slide_rates(h, def), one_mem, 1.0, slide_step);
        h.set_field(part, VehiclePart::INPUT_370, up);
        if s.at_least(up, up_target) {
            h.set_field(part, VehiclePart::INPUT_370, up_target);
        }
    }

    // The three speeds, each held to plus or minus the top speed.
    let low = s.sub(zero, top_speed);
    let forward = s.mul(h.field(part, VehiclePart::SPEED), boost);
    h.set_field(frame, Frame::FORWARD, forward);
    let forward_held = clamp_to(&mut s, forward, low, top_speed);
    let left_speed = h.field(part, VehiclePart::INPUT_358);
    let inverse_top = s.div(one, top_speed);
    h.set_field(frame, Frame::INVERSE_TOP_SPEED, inverse_top);
    let forward_part = s.mul(forward_held, inverse_top);
    let left_held = clamp_to(&mut s, left_speed, low, top_speed);
    let up_held = clamp_to(&mut s, h.field(part, VehiclePart::INPUT_370), low, top_speed);
    let left_part = s.mul(left_held, inverse_top);

    // The gains (each speed's part of the top speed, squared, times the
    // seat's power) and the up axis square to the facing.
    let (fx, fy, fz) = (h.f32_at(facing_at), h.f32_at(facing_at.wrapping_add(4)), h.f32_at(facing_at.wrapping_add(8)));
    let up_part = s.mul(up_held, inverse_top);
    f.ld(h.read_u32(facing_at.wrapping_add(8)));
    f.op_mem(arith_op::MUL, h.read_u32(facing_at));
    let up_part_sq = s.mul(up_part, up_part);
    let power = h.element(part, UnitPart::SEAT_POWER, 0);
    f.chs();
    let forward_part_sq = s.mul(forward_part, forward_part);
    h.write_u32(Frame::UP.at(frame), f.store(true));
    f.ld(h.read_u32(facing_at.wrapping_add(8)));
    let facing_gain = s.mul(power, forward_part_sq);
    f.op_mem(arith_op::MUL, h.read_u32(facing_at.wrapping_add(4)));
    let up_gain = s.mul(power, up_part_sq);
    h.set_field(frame, Frame::UP_GAIN, up_gain);
    f.chs();
    h.write_u32(Frame::UP.at(frame).wrapping_add(4), f.store(true));
    let left_part_sq = s.mul(left_part, left_part);
    let left_gain = s.mul(power, left_part_sq);
    h.set_field(frame, Frame::LEFT_GAIN, left_gain);
    let fz_sq = s.mul(fz, fz);
    let up_z = s.sub(one, fz_sq);
    let up_z_at = Frame::UP.at(frame).wrapping_add(8);
    h.put_f32(up_z_at, up_z);
    h.set_field(frame, Frame::FACING_GAIN, facing_gain);
    let (up_x_at, up_y_at) = (Frame::UP.at(frame), Frame::UP.at(frame).wrapping_add(4));
    f.ld(h.read_u32(up_z_at));
    f.op_mem(arith_op::MUL, h.read_u32(up_z_at));
    f.ld(h.read_u32(up_y_at));
    f.op_mem(arith_op::MUL, h.read_u32(up_y_at));
    f.faddp();
    f.ld(h.read_u32(up_x_at));
    f.op_mem(arith_op::MUL, h.read_u32(up_x_at));
    f.faddp();
    f.sqrt();
    h.write_u32(Frame::UP_LENGTH.at(frame), f.store(false));
    f.abs();
    f.ld(h.read_u32(SMALL));
    let short = f.above();
    f.drop_top();
    let mut use_default = short;
    let (mut ux, mut uy, mut uz) = (one, zero, zero);
    if !short {
        let len = h.field(frame, Frame::UP_LENGTH);
        let exact_zero = !s.differs(len, zero);
        let inv_len = s.div(one, len);
        ux = s.mul(inv_len, h.f32_at(up_x_at));
        uy = s.mul(inv_len, h.f32_at(up_y_at));
        uz = s.mul(inv_len, up_z);
        h.set_field(frame, Frame::UP, [ux, uy, uz]);
        use_default = exact_zero;
    }
    if use_default {
        ux = one;
        uy = zero;
        uz = zero;
        h.set_field(frame, Frame::UP, [ux, uy, uz]);
    }

    // The pushes: the left axis is `up x facing`; each speed less the
    // linear velocity along its axis, times its gain, the thrust and the
    // mass, pushes along the axis.
    let lx = {
        let fz_uy = s.mul(fz, uy);
        let fy_uz = s.mul(fy, uz);
        s.sub(fz_uy, fy_uz)
    };
    let uz_fx = s.mul(uz, fx);
    h.set_field(frame, Frame::UP_Z_FACING_X, uz_fx);
    let fz_ux = s.mul(fz, ux);
    let ly = s.sub(uz_fx, fz_ux);
    let left_yz = Frame::LEFT_YZ.at(frame);
    h.put_f32(left_yz, ly);
    let uy_fx = s.mul(uy, fx);
    let fy_ux = s.mul(fy, ux);
    let lz = s.sub(fy_ux, uy_fx);
    h.set_field(frame, Frame::UP_Y_FACING_X, uy_fx);
    h.put_f32(left_yz.wrapping_add(4), lz);
    let [vx, vy, vz] = h.field(frame, Frame::LINEAR);
    let facing_dot = {
        let p = s.mul(vx, fx);
        let q = s.mul(vy, fy);
        let sum = s.add(q, p);
        let r = s.mul(fz, vz);
        s.add(sum, r)
    };
    let up_dot = {
        let p = s.mul(vz, uz);
        let q = s.mul(vy, uy);
        let sum = s.add(p, q);
        let r = s.mul(vx, ux);
        s.add(sum, r)
    };
    h.set_field(frame, Frame::UP_DOT, up_dot);
    let left_dot = {
        let p = s.mul(vz, lz);
        let q = s.mul(vy, ly);
        let sum = s.add(p, q);
        let r = s.mul(vx, lx);
        s.add(sum, r)
    };
    h.set_field(frame, Frame::LEFT_DOT, left_dot);
    let thrust = h.field(frame, Frame::THRUST);
    let mass = h.field(buffer, ContactBuffer::MASS);
    let push_left = {
        let err = s.sub(left_speed, left_dot);
        let p = s.mul(err, h.field(frame, Frame::LEFT_GAIN));
        let p = s.mul(p, thrust);
        s.mul(p, mass)
    };
    let push_up = {
        let err = s.sub(h.field(part, VehiclePart::INPUT_370), up_dot);
        let p = s.mul(err, h.field(frame, Frame::UP_GAIN));
        let p = s.mul(p, thrust);
        s.mul(p, mass)
    };
    let push_facing = {
        let err = s.sub(h.field(frame, Frame::FORWARD), facing_dot);
        let p = s.mul(err, h.field(frame, Frame::FACING_GAIN));
        let p = s.mul(p, thrust);
        s.mul(p, mass)
    };
    let along = |s: &mut Sse, f: f32, u: f32, l: f32| {
        let pf = s.mul(f, push_facing);
        let pu = s.mul(u, push_up);
        let sum = s.add(pf, pu);
        let pl = s.mul(l, push_left);
        s.add(sum, pl)
    };
    let push_x = along(&mut s, fx, ux, lx);
    let push_at = Frame::PUSH.at(frame);
    h.put_f32(push_at, push_x);
    let push_y = along(&mut s, fy, uy, ly);
    let push_z = along(&mut s, fz, uz, lz);
    h.put_f32(push_at.wrapping_add(4), push_y);
    h.put_f32(push_at.wrapping_add(8), push_z);
    if h.read_u8(REST_TICKS_SET) & 1 == 0 {
        h.write_u32(REST_TICKS_SET, h.read_u32(REST_TICKS_SET) | 1);
        let clock = h.read_u32(CLOCK);
        let rate = f32::from(h.read_u16(clock.wrapping_add(2)) as i16);
        let ticks = s.mul(rate, h.f32_at(TENTH));
        h.put_f32(REST_TICKS, ticks);
    }

    // Each speed that is exactly zero pulls its axis to rest: forward along
    // the facing, left along the left axis and up along the up axis.
    let (mut push_x, mut push_y, mut push_z) = (push_x, push_y, push_z);
    let rest_ticks = h.f32_at(REST_TICKS);
    let drag = h.field(def, Vehi::AIR_DRAG_DECELERATION);
    let mut add_pull = |h: &mut H, s: &mut Sse, delta: f32, [ax, ay, az]: [f32; 3], swap_z: bool| {
        let dx = s.mul(delta, ax);
        push_x = s.add(dx, push_x);
        let dy = s.mul(delta, ay);
        push_y = s.add(dy, push_y);
        let dz = if swap_z { s.mul(az, delta) } else { s.mul(delta, az) };
        push_z = s.add(dz, push_z);
        h.set_field(frame, Frame::PUSH, [push_x, push_y, push_z]);
    };
    if !s.differs(h.field(part, VehiclePart::SPEED), zero) {
        let deceleration = h.field(def, Vehi::SPEED_DECELERATION);
        let delta = pull(&mut s, &*h, facing_dot, deceleration, drag, Some(thrust), rest_ticks, mass);
        add_pull(h, &mut s, delta, [fx, fy, fz], true);
    }
    if !s.differs(h.field(part, VehiclePart::INPUT_358), zero) {
        let deceleration = h.field(def, Vehi::SLIDE_DECELERATION);
        let delta = pull(&mut s, &*h, left_dot, deceleration, drag, None, rest_ticks, mass);
        add_pull(h, &mut s, delta, [lx, ly, lz], false);
    }
    if !s.differs(h.field(part, VehiclePart::INPUT_370), zero) {
        let deceleration = h.field(def, Vehi::SLIDE_DECELERATION);
        let delta = pull(&mut s, &*h, up_dot, deceleration, drag, None, rest_ticks, mass);
        add_pull(h, &mut s, delta, [ux, uy, uz], false);
    }

    // The bank: the left speed's share of the top slide against the turn
    // the facing asks of the linear velocity, held to the bank limit.
    let specific_type = h.field(def, Vehi::SPECIFIC_TYPE);
    let torque_scale = s.mul(h.field(def, Vehi::FLIGHT_TORQUE_SCALE), h.f32_at(TORQUE_GAIN));
    h.set_field(frame, Frame::TORQUE_SCALE, torque_scale);
    let turn_limit = h.f32_at(TURN_LIMIT);
    let mut bank_limit = h.f32_at(BANK_LIMIT);
    h.set_field(frame, Frame::TURN_LIMIT, turn_limit);
    h.set_field(frame, Frame::BANK_LIMIT, bank_limit);
    if specific_type == SPECIFIC_TYPE_4 {
        if (h.field(part, UnitPart::CONTROL_FLAGS) >> 12) & 1 != 0 {
            let boosted = s.mul(h.f32_at(TURN_BOOST), turn_limit);
            h.set_field(frame, Frame::TURN_LIMIT, boosted);
        }
        bank_limit = h.f32_at(SMALL_BANK_LIMIT);
        h.set_field(frame, Frame::BANK_LIMIT, bank_limit);
    }
    let facing_xy = Frame::FACING_XY.at(frame);
    let linear_xy = Frame::LINEAR_XY.at(frame);
    copy_word(h, facing_xy, facing_at);
    copy_word(h, facing_xy.wrapping_add(4), facing_at.wrapping_add(4));
    copy_word(h, linear_xy, Frame::LINEAR.at(frame));
    copy_word(h, linear_xy.wrapping_add(4), Frame::LINEAR.at(frame).wrapping_add(4));
    let floor = h.f32_at(SPEED_FLOOR);
    let top_left_at = Vehi::MAXIMUM_LEFT_SLIDE.at(def);
    let slide_ratio = if s.above(floor, h.f32_at(top_left_at)) {
        zero
    } else {
        f.ld(h.read_u32(top_left_at));
        f.abs();
        f.op_mem(arith_op::DIVR, h.read_u32(VehiclePart::INPUT_358.at(part)));
        h.write_u32(Frame::SLIDE_RATIO.at(frame), f.store(true));
        h.field(frame, Frame::SLIDE_RATIO)
    };
    let forward_ratio = if s.above(floor, h.field(frame, Frame::TOP_SPEED)) {
        zero
    } else {
        s.mul(h.field(frame, Frame::INVERSE_TOP_SPEED), h.field(frame, Frame::FORWARD))
    };
    let abs_forward = abs_of(&mut s, forward_ratio);
    let abs_slide = abs_of(&mut s, slide_ratio);
    let excess = s.sub(abs_forward, abs_slide);
    h.set_field(frame, Frame::TURN_EXCESS, if s.above(zero, excess) { zero } else { excess });
    // The turn's bank: `(v.y f.x - f.y v.x) / |top speed| * excess * limit`.
    f.ld(h.read_u32(linear_xy.wrapping_add(4)));
    let slide_bank = s.mul(slide_ratio, bank_limit);
    f.op_mem(arith_op::MUL, h.read_u32(facing_xy));
    let mut bank = s.mul(slide_bank, h.f32_at(BANK_FROM_SLIDE));
    f.ld(h.read_u32(facing_xy.wrapping_add(4)));
    f.op_mem(arith_op::MUL, h.read_u32(linear_xy));
    f.op_pop(arith_op::SUB, 1);
    f.ld(h.read_u32(Frame::TOP_SPEED.at(frame)));
    f.abs();
    f.xch(1);
    f.xch(1);
    f.op_pop(arith_op::DIV, 1);
    f.op_mem(arith_op::MUL, h.read_u32(Frame::TURN_EXCESS.at(frame)));
    f.op_mem(arith_op::MUL, h.read_u32(Frame::BANK_LIMIT.at(frame)));
    h.write_u32(Frame::BANK.at(frame), f.store(true));
    let abs_bank = abs_of(&mut s, bank);
    let dead_zone = s.mul(bank_limit, h.f32_at(BANK_DEAD_ZONE));
    if s.above(abs_bank, dead_zone) {
        let turn_bank = h.field(frame, Frame::BANK);
        if s.at_most(zero, bank) {
            if !s.above(bank, turn_bank) {
                bank = turn_bank;
            }
        } else if s.above(bank, turn_bank) {
            bank = turn_bank;
        }
    } else {
        let turn_bank = h.field(frame, Frame::BANK);
        let abs_turn = abs_of(&mut s, turn_bank);
        let abs_bank = abs_of(&mut s, bank);
        if s.above(abs_turn, abs_bank) {
            bank = turn_bank;
        }
    }
    let low = s.sub(zero, bank_limit);
    h.set_field(frame, Frame::BANK, clamp_to(&mut s, bank, low, bank_limit));

    // The up axis turned by the bank about the facing (`m = facing x up`),
    // the body's orientation and the target one.
    f.ld(h.read_u32(Frame::BANK.at(frame)));
    f.cos();
    let m_z = {
        let q = s.mul(fy, ux);
        s.sub(uy_fx, q)
    };
    let m_x = {
        let p = s.mul(fy, uz);
        let q = s.mul(fz, uy);
        s.sub(p, q)
    };
    let m_y = {
        let p = s.mul(fz, ux);
        s.sub(p, h.field(frame, Frame::UP_Z_FACING_X))
    };
    let body_forward = ObjectCore::FORWARD.at(body);
    let body_up = ObjectCore::UP.at(body);
    let current_forward = Matrix::FORWARD.at(current);
    let current_up = Matrix::UP.at(current);
    copy_word(h, current_forward, body_forward);
    copy_word(h, current_forward.wrapping_add(4), body_forward.wrapping_add(4));
    copy_word(h, current_up, body_up);
    copy_word(h, current_forward.wrapping_add(8), body_forward.wrapping_add(8));
    copy_word(h, current_up.wrapping_add(8), body_up.wrapping_add(8));
    h.set_field(current, Matrix::POSITION, [zero; 3]);
    h.write_u32(Frame::BANK_COS.at(frame), f.store(true));
    f.ld(h.read_u32(Frame::BANK.at(frame)));
    let cos = h.field(frame, Frame::BANK_COS);
    f.sin();
    h.write_u32(Frame::BANK_SIN.at(frame), f.store(true));
    let sin = h.field(frame, Frame::BANK_SIN);
    let [bfx, bfy, bfz] = h.field(body, ObjectCore::FORWARD);
    let [bux, buy, buz] = h.field(body, ObjectCore::UP);
    // The banked up axis `up'`.
    let bx = {
        let c = s.mul(cos, ux);
        let t = s.mul(m_x, sin);
        s.add(c, t)
    };
    let bz = {
        let c = s.mul(cos, uz);
        let t = s.mul(m_z, sin);
        s.add(c, t)
    };
    let by = {
        let c = s.mul(cos, uy);
        let t = s.mul(m_y, sin);
        s.add(c, t)
    };
    // The body's left axis, `up x forward`.
    let current_left = Matrix::LEFT.at(current);
    let left_x = {
        let p = s.mul(bfz, buy);
        let q = s.mul(buz, bfy);
        s.sub(p, q)
    };
    h.put_f32(current_left, left_x);
    let left_y = {
        let p = s.mul(buz, bfx);
        let q = s.mul(bfz, bux);
        s.sub(p, q)
    };
    h.put_f32(current_left.wrapping_add(4), left_y);
    let left_z = {
        let p = s.mul(bux, bfy);
        let q = s.mul(bfx, buy);
        s.sub(p, q)
    };
    let one_mem = h.f32_at(ONE);
    copy_word(h, current_up.wrapping_add(4), body_up.wrapping_add(4));
    h.set_field(frame, Frame::UP, [bx, by, bz]);
    h.set_field(current, Matrix::SCALE, one_mem);
    h.put_f32(current_left.wrapping_add(8), left_z);
    h.set_field(target, Matrix::SCALE, one_mem);
    let target_forward = Matrix::FORWARD.at(target);
    copy_word(h, target_forward, facing_at);
    // The target's left axis, `up' x facing`.
    let target_left = Matrix::LEFT.at(target);
    let cross_x = {
        let p = s.mul(fz, by);
        let q = s.mul(fy, bz);
        s.sub(p, q)
    };
    h.put_f32(target_left, cross_x);
    let cross_y = {
        let p = s.mul(bz, fx);
        let q = s.mul(fz, bx);
        s.sub(p, q)
    };
    let cross_z = {
        let p = s.mul(fy, bx);
        let q = s.mul(by, fx);
        s.sub(p, q)
    };
    let (target_up, banked_up) = (Matrix::UP.at(target), Frame::UP.at(frame));
    copy_word(h, target_forward.wrapping_add(4), facing_at.wrapping_add(4));
    copy_word(h, target_up, banked_up);
    copy_word(h, target_forward.wrapping_add(8), facing_at.wrapping_add(8));
    copy_word(h, target_up.wrapping_add(4), banked_up.wrapping_add(4));
    copy_word(h, target_up.wrapping_add(8), banked_up.wrapping_add(8));
    h.put_f32(target_left.wrapping_add(4), cross_y);
    h.put_f32(target_left.wrapping_add(8), cross_z);
    h.set_field(target, Matrix::POSITION, [zero; 3]);
    h.call("hover invert 141590", GuestCall::new(MATRIX_INVERT).eax(current).ecx(current)).await;

    // The turn from the body's orientation to the target, as an axis and
    // angle.
    let turn = Frame::TURN.at(frame);
    let call = GuestCall::new(MATRIX_MULTIPLY).ecx(target).edx(current).args([turn]);
    h.call("hover multiply 142a60", call).await;
    let quaternion = Frame::QUATERNION.at(frame);
    let call = GuestCall::new(MATRIX_TO_QUATERNION).ebx(quaternion).ecx(Matrix::FORWARD.at(turn));
    h.call("hover trace 141f60", call).await;
    let call = GuestCall::new(QUATERNION_TO_AXIS_ANGLE)
        .eax(quaternion)
        .esi(Frame::AXIS.at(frame))
        .edi(Frame::ANGLE.at(frame));
    h.call("hover orient 11d790", call).await;

    // The axis, times the angle's share of the turn limit (held to it),
    // less the body's angular velocity, times the torque scale and the
    // mass: the correction.
    let high = h.field(frame, Frame::TURN_LIMIT);
    let low = s.sub(zero, high);
    let raw = {
        let p = s.mul(h.field(frame, Frame::ANGLE), high);
        s.mul(p, h.f32_at(ANGLE_TO_TURN))
    };
    let rate = clamp_to(&mut s, raw, low, high);
    let [ax, ay, az] = h.field(frame, Frame::AXIS);
    let gain = {
        let k = h.field(frame, Frame::TORQUE_SCALE);
        s.mul(k, h.field(buffer, ContactBuffer::MASS))
    };
    let [wx, wy, wz] = h.field(body, ObjectCore::ANGULAR_VELOCITY);
    let err_x = {
        let p = s.mul(ax, rate);
        s.sub(p, wx)
    };
    let err_y = {
        let p = s.mul(ay, rate);
        s.sub(p, wy)
    };
    let err_z = {
        let p = s.mul(az, rate);
        s.sub(p, wz)
    };
    let (err_x, err_y, err_z) = (s.mul(err_x, gain), s.mul(err_y, gain), s.mul(err_z, gain));
    let power = h.element(part, UnitPart::SEAT_POWER, 0);
    let weighted_x = s.mul(power, h.f32_at(push_at));
    h.put_f32(push_at, weighted_x);
    let weighted_z = s.mul(power, h.f32_at(push_at.wrapping_add(8)));
    let weighted_y = s.mul(power, h.f32_at(push_at.wrapping_add(4)));
    h.put_f32(push_at.wrapping_add(8), weighted_z);
    h.put_f32(push_at.wrapping_add(4), weighted_y);
    let (out_x, out_y, out_z) = (s.mul(power, err_x), s.mul(power, err_y), s.mul(power, err_z));
    h.set_field(frame, Frame::AXIS, [out_x, out_y, out_z]);
    // Five pushes and the call: the solver enters at `frame - 18`.
    let pushed = [object, buffer, 0, push_at, Frame::AXIS.at(frame)];
    super::solve::pushed(h, frame.wrapping_sub(0x18), pushed).await;
}
