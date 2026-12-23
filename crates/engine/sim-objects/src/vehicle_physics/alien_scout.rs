//! The alien scout's physics (vehicle type 4, the Ghost and the Wraith;
//! retail `f3010`, the jump table's `f00b0`), as a typed kernel
//! (docs/engine/sim-objects/object-update-bodies-units.md, "The type
//! physics"), transcribed from `h2 disasm` instruction by instruction.
//! Control flow is retail's, structured: each `if` and `loop` is the
//! comparison a retail branch makes, and the comment on each instruction
//! is its address. `xmm0..xmm7` are [`Xmm`]'s (the callees and leaves see
//! them) and the x87 stack is [`Fpu`]'s, so the intermediates keep
//! retail's rounding. The frame is retail's ([`Frame`]): a pushed word is
//! written where retail wrote it, a callee handed a pointer into it (the
//! velocity, the vectors) sees what retail wrote there.
//!
//! `alien_scout(object, buffer, cell)`; `ret 0xc`, no answer. Every guest
//! callee is one [`Callout`] with the registers and stack arguments retail
//! sets: the root velocity `ba1d0`, the unit scale `d1210` and the vector
//! normaliser `30bf0`. The contact solver `2056e0` is [`super::solve`],
//! entered at the `ESP` retail's call gives it. The two-vector
//! normaliser `2b400` and the length clamp `a75d0` are Rust
//! ([`super::leaves`]), run inline over the registers retail leaves.
//!
//! The update, in order: the velocity in the contact matrix's axes; the
//! throttle turned into the heading's frame; while
//! [`VehiclePart::INPUT_370`] is positive, the drive (the top speeds by
//! the throttle's direction, the boost, the lean of specific type 1, the
//! change toward the target speeds held to the acceleration) and the turn
//! (a spin toward the cell's angle about the up axis); below a full
//! `+370`, the righting torque; with state bit 3, the hover's push along
//! the world's up and its pull along the left axis; the seat's power on
//! both; the anti-gravity points' strengths; the solver; and `+370` eased
//! toward the share of points in contact.

use guest_layout::entry::GuestCall;
use guest_layout::ObjectHeader;
use sim_tags::generated::layout::Vehi;
use x87::abi::arith_op;

use crate::callout::Callout;
use crate::damage::guest::{ONE, ZERO};
use crate::fields::{Fields, kind_part};
use crate::object_core::{ObjectCore, header_data, header_offset};
use crate::projectile_hit::fpu::Fpu;
use crate::unit_part::UnitPart;
use crate::vehicle::VehiclePart;
use crate::vehicle_gather::ContactBuffer;
use crate::xmm::Xmm;

use super::leaves;

/// Bytes of the frame below the entry's `ESP`: the locals, the four saved
/// registers and the deepest stack arguments.
pub const FRAME_BYTES: u32 = 0x98;

/// The guest functions.
pub mod callee {
    /// `ba1d0 (eax: object, ecx: linear; stack: angular)`: the root's
    /// velocities.
    pub const ROOT_VELOCITY: u32 = 0x000b_a1d0;
    /// `d1210`: the unit's import fraction, here the boost's (`xmm0`).
    pub const IMPORT_FRACTION: u32 = 0x000d_1210;
    /// `30bf0 (eax: vector) -> xmm0`: makes a vector unit, its length.
    pub const NORMALISE: u32 = 0x0003_0bf0;
}
use callee::*;

/// The guest globals and image constants the update reads.
pub mod global {
    /// The game time globals' pointer: a tick's seconds at `+4`.
    pub const CLOCK: u32 = 0x0051_0c54;
    /// The object headers' table pointer (`+44` its data, `0xc` a header).
    pub const OBJECT_HEADERS: u32 = guest_layout::points::OBJECTS.base;
    /// The tag instances' table pointer (`0x10` a tag, its definition at
    /// `+8`).
    pub const TAG_INSTANCES: u32 = guest_layout::points::TAG_ENTRIES.base;
    /// Two pointers to the zero vector: the force's and torque's start,
    /// and the words added to the righting terms.
    pub const ZERO_VECTOR: u32 = 0x0046_87a4;
    pub const ZERO_VECTOR_FLAT: u32 = 0x0046_8774;
    /// The pointer to the world's up vector.
    pub const WORLD_UP: u32 = 0x0046_87b0;
    /// `-0.2`: the up axis's height above which the scout drives.
    pub const UPRIGHT: u32 = 0x0045_debc;
    /// `-1.0`, `0.5`, `2.0`.
    pub const MINUS_ONE: u32 = 0x0045_dbcc;
    pub const HALF: u32 = 0x0045_dbbc;
    pub const TWO: u32 = 0x0045_dc0c;
    /// `pi/4`, `pi/2`, `pi`, `3pi/2` and `2/pi`.
    pub const QUARTER_TURN: u32 = 0x0045_e01c;
    pub const HALF_PI: u32 = 0x0041_23ec;
    pub const PI: u32 = 0x0045_dddc;
    pub const THREE_HALF_PI: u32 = 0x0045_e600;
    pub const TWO_OVER_PI: u32 = 0x0045_e26c;
    /// `2.315`: the lean's angle to its share (squared, held to 1).
    pub const LEAN_GAIN: u32 = 0x0045_e604;
    /// `0.33`: how much the lean takes off the top speeds.
    pub const LEAN_TAKES: u32 = 0x0045_e1f4;
    /// `0.8`: the top speeds' share while state bit 3 holds.
    pub const BIT3_SPEED: u32 = 0x0044_ae88;
    /// `0.98` and `0.05`: the cap and the step of the share byte `+34f`
    /// takes off the acceleration past a quarter turn of cell.
    pub const SLOWING_CAP: u32 = 0x0045_dc9c;
    pub const SLOWING_STEP: u32 = 0x0045_dc1c;
    /// `0.9`: the change's share under bit 4 of the word `+352` (bit 5
    /// takes [`HALF`]).
    pub const BIT4_CHANGE: u32 = 0x0045_dc84;
    /// `14.0`: the turn rate a spin against the cell adds per radian.
    pub const TURN_GAIN: u32 = 0x0045_e564;
    /// `0.3` and `2.5`: the bounds of the righting gains.
    pub const RIGHTING_LOW: u32 = 0x0044_ae90;
    pub const RIGHTING_HIGH: u32 = 0x0045_dbf4;
    /// `80` and `200` degrees in radians: the righting's throttle gain and
    /// its tilt gain.
    pub const RIGHTING_THROTTLE: u32 = 0x0045_e5fc;
    pub const RIGHTING_TILT: u32 = 0x0045_e5f8;
    /// `-300` degrees in radians and `3.6`: the hover's torque and lift
    /// against the forward speed.
    pub const HOVER_TORQUE: u32 = 0x0045_e5f4;
    pub const HOVER_LIFT: u32 = 0x0045_e5f0;
    /// `1.8` and `0.9`: the pull along the left axis and the push along
    /// the world's up while the byte `+34c` counts.
    pub const PULL_SIDE: u32 = 0x0045_e5ec;
    pub const PULL_UP: u32 = 0x0045_e5e8;
    /// `0.4`: the least up height the contact share is scaled by.
    pub const UP_FLOOR: u32 = 0x0045_dd30;
    /// `0.1` and `-0.1`: the most `+370` moves in a tick.
    pub const EASE_STEP: u32 = 0x0045_dc68;
    pub const EASE_STEP_DOWN: u32 = 0x0044_5630;
}
use global::*;

/// Vehicle `+348` (the state byte, [`VehiclePart::STATE`]): bit 3 the
/// hover's forces and the top speeds' share, bit 4 the boost.
const STATE_BIT3: u32 = 1 << 3;
const STATE_BOOST: u32 = 1 << 4;
/// Body `+34c`: a count the pull along the left axis runs down by.
const PULL_COUNT: u32 = 0x34c;
/// Body `+34f`: a count that slows the acceleration past a quarter turn.
const SLOWING: u32 = 0x34f;
/// Body `+352`: a word whose bits 5 and 4 scale the change down.
const CHANGE_WORD: u32 = 0x352;
const CHANGE_HALF: u32 = 1 << 5;
const CHANGE_BIT4: u32 = 1 << 4;
/// The contact buffer's 3x3 at `+3c` (what `1d0b20` writes): its
/// elements 0, 4 and 8 scale the torques.
const BUFFER_ROW_MATRIX: u32 = 0x3c;
/// The contact matrix's rows in the buffer: the scale at `+8`, then the
/// forward, left and up axes.
const BUFFER_SCALE: u32 = 0x08;
const BUFFER_FORWARD: u32 = 0x0c;
const BUFFER_LEFT: u32 = 0x18;
const BUFFER_UP: u32 = 0x24;
/// Per anti-gravity point, an entry of [`ANTI_GRAVITY_STRIDE`] bytes in the
/// buffer: the seat's power at `+12c`, the point's strength at `+130`,
/// and at `+110` a byte, non-zero while the point is in contact.
const ANTI_GRAVITY_POWER: u32 = 0x12c;
const ANTI_GRAVITY_STRENGTH: u32 = 0x130;
const ANTI_GRAVITY_CONTACT: u32 = 0x110;
const ANTI_GRAVITY_STRIDE: u32 = 0xa8;
/// A definition's anti-gravity point ([`Vehi::ANTI_GRAVITY_POINTS`], `0x4c`
/// bytes): bit 0 of `+4` makes its strength follow a damage region, the
/// region index (`i16`) at `+32`, the strengths per region state at `+38`.
const POINT_BYTES: u32 = 0x4c;
const POINT_FLAGS: u32 = 0x04;
const POINT_REGION: u32 = 0x32;
const POINT_STRENGTHS: u32 = 0x38;
/// The body's damage regions ([`ObjectCore::REGIONS_OFFSET`]): a word per
/// region, then eight bytes per region, the state at `+1`.
const REGION_BYTES: u32 = 10;

guest_layout::layout! {
    /// The update's frame: its lowest address is the entry's `ESP` less
    /// [`FRAME_BYTES`] (retail's `[esp - o]` at the entry is `+98 - o`).
    /// Several slots hold one value and then another; each name below is
    /// one of them, in the order the update uses them.
    pub struct Frame: 0x98 {
        /// The words the root velocity and the solver take on the stack.
        OUT_ARGS out_args @ 0x00: [u32; 5],
        /// The four saved registers (`edi`, `esi`, `ebp`, `ebx`), written as
        /// zero at entry.
        SAVED saved @ 0x14: [u32; 4],
        /// The definition.
        DEFINITION definition @ 0x24: u32,
        /// The side the thrust points to (`1` left, `-1` right), then its
        /// signed share of the side.
        SIDE_SIGN side_sign @ 0x28: f32,
        SIDE_SHARE side_share @ 0x28: f32,
        /// The top slide for that side.
        SLIDE_TOP slide_top @ 0x28: f32,
        /// The change's heading (`fpatan`).
        CHANGE_ANGLE change_angle @ 0x28: f32,
        /// The cell's sign, an `i32` (`fimul`).
        CELL_SIGN cell_sign @ 0x28: u32,
        /// A tick's seconds.
        TICK_SECONDS tick_seconds @ 0x2c: f32,
        /// The boost (1 when off).
        BOOST boost @ 0x30: f32,
        /// The turn's rate limit.
        TURN_RATE turn_rate @ 0x30: f32,
        /// The sign of a righting term, an `i32`.
        RIGHTING_SIGN righting_sign @ 0x30: u32,
        /// The anti-gravity point's offset in the definition's block.
        POINT_OFFSET point_offset @ 0x30: u32,
        /// The thrust's forward share (1 ahead, 0 square, -1 back).
        FORWARD_SHARE forward_share @ 0x34: f32,
        /// The forward axis's pitch.
        PITCH pitch @ 0x34: f32,
        /// The left axis's roll.
        ROLL roll @ 0x38: f32,
        /// The change's forward share, its size.
        CHANGE_SHARE change_share @ 0x38: f32,
        /// The left axis's ground direction (normalised).
        LEFT_FLAT left_flat @ 0x38: [f32; 2],
        /// The righting's pitch term.
        RIGHTING_PITCH righting_pitch @ 0x38: f32,
        /// The righting's roll term.
        RIGHTING_ROLL righting_roll @ 0x3c: f32,
        /// The desired facing's ground direction (normalised).
        FACING_FLAT facing_flat @ 0x40: [f32; 2],
        /// The thrust's forward share, its size.
        FORWARD_SIZE forward_size @ 0x40: f32,
        /// The change's side (`1` or `-1`).
        CHANGE_SIGN change_sign @ 0x40: f32,
        /// The zero vector's first two words.
        ZERO_FLAT zero_flat @ 0x40: [u32; 2],
        /// The seat's power.
        POWER power @ 0x48: f32,
        /// The forward axis's ground direction (normalised).
        HEADING_FLAT heading_flat @ 0x4c: [f32; 2],
        /// The thrust's side share, its size.
        SIDE_SIZE side_size @ 0x4c: f32,
        /// The target speeds: forward, left.
        TARGET_SPEEDS target_speeds @ 0x4c: [f32; 2],
        /// The spin the turn reaches for.
        SPIN_TARGET spin_target @ 0x4c: f32,
        /// The righting's errors: the up axis's lean along the heading and
        /// along the left.
        RIGHTING_ERRORS righting_errors @ 0x4c: [f32; 2],
        /// The object's header offset (its index times `0xc`).
        SLOT slot @ 0x58: u32,
        /// The address of the body's damage region states.
        REGION_STATES region_states @ 0x58: u32,
        /// The torque: the solver's second vector.
        TORQUE torque @ 0x5c: [f32; 3],
        /// The force: the solver's first vector.
        FORCE force @ 0x68: [f32; 3],
        /// The velocity in the contact matrix's axes, then the change toward
        /// the target speeds per second; then the left axis.
        LOCAL local @ 0x74: [f32; 3],
        LEFT left @ 0x74: [f32; 3],
        /// The root's angular velocity (`ba1d0`'s stack out).
        ANGULAR angular @ 0x80: [f32; 3],
        /// The throttle in the heading's frame: forward, left.
        THRUST thrust @ 0x80: [f32; 2],
        /// The zero vector, the righting terms' base.
        ZERO_COPY zero_copy @ 0x80: [u32; 3],
        /// The root's linear velocity (`ba1d0`'s `ecx` out), then the axis
        /// the pull runs along.
        LINEAR linear @ 0x8c: [f32; 3],
        AXIS axis @ 0x8c: [f32; 3],
    }
}

#[allow(clippy::all)]
pub async fn alien_scout<H: Callout>(h: &mut H, entry: u32, object: u32, buffer: u32, cell: u32) {
    let frame = entry.wrapping_sub(FRAME_BYTES);
    h.enter(frame);
    let mut x = Xmm::new();
    let mut f = Fpu::new();

    // The body, the definition, the tick, and the root's velocities. The
    // four saved registers are written as the transcription starts them,
    // zero.
    let clock = h.read_u32(CLOCK);  // f3013
    x.r[0] = h.f32_at(clock.wrapping_add(4));  // f3018
    let headers = header_data(h);  // f301d
    let tags = h.read_u32(TAG_INSTANCES);  // f3026
    h.set_element(frame, Frame::SAVED, 3, 0);  // f302c
    let mut zero = h.read_u32(ZERO_VECTOR);  // f302d
    h.set_element(frame, Frame::SAVED, 2, 0);  // f3033
    h.set_element(frame, Frame::SAVED, 1, 0);  // f3034
    h.set_element(frame, Frame::SAVED, 0, 0);  // f3035
    let slot = header_offset(object);  // f3044
    let body = h.read_u32(ObjectHeader::BODY.at(slot.wrapping_add(headers)));  // f3051
    let part = kind_part(body);
    x.r[2] = h.element(part, UnitPart::SEAT_POWER, 0);  // f3055
    h.set_field(frame, Frame::SLOT, slot);  // f305d
    let tag = h.read_u32(ObjectCore::DEFINITION.at(body));  // f3061
    let def = h.read_u32(guest_layout::tags::entry_layout::data_field(tags, tag));  // f306b
    h.set_field(frame, Frame::DEFINITION, def);  // f306f
    let force = Frame::FORCE.at(frame);
    let torque = Frame::TORQUE.at(frame);
    let (z0, z1, z2) = (h.read_u32(zero), h.read_u32(zero.wrapping_add(4)), h.read_u32(zero.wrapping_add(8)));  // f3075
    h.write_u32(force, z0);  // f307d
    h.write_u32(force.wrapping_add(4), z1);  // f3081
    let t0 = h.read_u32(zero);  // f3087
    h.write_u32(force.wrapping_add(8), z2);  // f3089
    let (t1, t2) = (h.read_u32(zero.wrapping_add(4)), h.read_u32(zero.wrapping_add(8)));  // f308d
    h.write_u32(torque, t0);  // f3093
    h.write_u32(torque.wrapping_add(4), t1);  // f309b
    h.write_u32(torque.wrapping_add(8), t2);  // f309f
    h.set_element(frame, Frame::OUT_ARGS, 4, Frame::ANGULAR.at(frame));  // f30a3
    h.set_field(frame, Frame::TICK_SECONDS, x.r[0]);  // f30aa
    h.set_field(frame, Frame::POWER, x.r[2]);  // f30b0
    {
        let call = x.pass(GuestCall::new(ROOT_VELOCITY).eax(object).ecx(Frame::LINEAR.at(frame)).args([h.element(frame, Frame::OUT_ARGS, 4)]), &[3, 4, 5, 6, 7]);  // f30b6
        let r = h.call("root velocity ba1d0", call).await;  // f30b6
        x.adopt(&r, &[3, 4, 5, 6, 7]);  // f30b6
    }
    x.r[0] = h.element(body, ObjectCore::UP, 2);  // f30bb
    let upright = x.cmp(x.r[0], h.f32_at(UPRIGHT)).ja();  // f30c3
    if upright {
        // The linear velocity in the contact matrix's axes, unscaled.
        x.r[4] = h.f32_at(buffer.wrapping_add(BUFFER_SCALE));  // f30d0
        x.r[0] = h.f32_at(ONE);  // f30d5
        x.r[1] = h.element(frame, Frame::LINEAR, 0);  // f30dd
        x.r[2] = h.element(frame, Frame::LINEAR, 1);  // f30e3
        x.r[3] = h.element(frame, Frame::LINEAR, 2);  // f30e9
        if x.ucmp(x.r[4], x.r[0]).jp() {  // f30f2
            x.div(0, x.r[4]);  // f30fb
            x.mul(1, x.r[0]);  // f30ff
            x.mul(2, x.r[0]);  // f3103
            x.mul(3, x.r[0]);  // f3107
        }
        x.r[0] = h.f32_at(buffer.wrapping_add(BUFFER_FORWARD + 8));  // f310b
        x.r[4] = h.f32_at(buffer.wrapping_add(BUFFER_FORWARD + 4));  // f3110
        x.mul(0, x.r[3]);  // f3115
        x.mul(4, x.r[2]);  // f3119
        x.add(0, x.r[4]);  // f311d
        x.r[4] = h.f32_at(buffer.wrapping_add(BUFFER_FORWARD));  // f3121
        x.mul(4, x.r[1]);  // f3126
        x.add(0, x.r[4]);  // f312a
        h.set_element(frame, Frame::LOCAL, 0, x.r[0]);  // f312e
        x.r[0] = h.f32_at(buffer.wrapping_add(BUFFER_LEFT + 8));  // f3134
        x.mul(0, x.r[3]);  // f3139
        x.r[3] = h.f32_at(buffer.wrapping_add(BUFFER_LEFT + 4));  // f313d
        x.mul(3, x.r[2]);  // f3142
        x.r[2] = h.f32_at(buffer.wrapping_add(BUFFER_LEFT));  // f3146
        x.add(0, x.r[3]);  // f314b
        x.mul(2, x.r[1]);  // f314f
        x.add(0, x.r[2]);  // f3153
        h.set_element(frame, Frame::LOCAL, 1, x.r[0]);  // f3157
        // The throttle turned from the facing into the heading.
        x.r[0] = h.element(part, UnitPart::DESIRED_FACING, 0);  // f315d
        h.set_element(frame, Frame::FACING_FLAT, 0, x.r[0]);  // f3165
        x.r[0] = h.element(part, UnitPart::DESIRED_FACING, 1);  // f316b
        h.set_element(frame, Frame::FACING_FLAT, 1, x.r[0]);  // f3177
        leaves::normalise2(h, &mut x, Frame::FACING_FLAT.at(frame));  // f317d
        x.r[0] = h.element(body, ObjectCore::FORWARD, 0);  // f3182
        h.set_element(frame, Frame::HEADING_FLAT, 0, x.r[0]);  // f3187
        x.r[0] = h.element(body, ObjectCore::FORWARD, 1);  // f318d
        h.set_element(frame, Frame::HEADING_FLAT, 1, x.r[0]);  // f3196
        leaves::normalise2(h, &mut x, Frame::HEADING_FLAT.at(frame));  // f319c
        x.r[3] = h.element(frame, Frame::HEADING_FLAT, 0);  // f31a1
        x.r[2] = h.element(frame, Frame::HEADING_FLAT, 1);  // f31a7
        x.r[4] = h.element(frame, Frame::FACING_FLAT, 0);  // f31ad
        x.r[1] = h.element(frame, Frame::FACING_FLAT, 1);  // f31b3
        x.r[5] = x.r[2];  // f31b9
        x.r[0] = x.r[3];  // f31bc
        x.mul(0, x.r[4]);  // f31bf
        x.mul(5, x.r[1]);  // f31c3
        x.mul(1, x.r[3]);  // f31c7
        x.mul(2, x.r[4]);  // f31cb
        x.r[4] = 0.0;  // f31cf
        x.add(0, x.r[5]);  // f31d2
        x.sub(1, x.r[2]);  // f31d6
        x.r[3] = x.r[0];  // f31da
        x.mul(0, h.element(part, UnitPart::THROTTLE, 1));  // f31dd
        x.mul(3, h.element(part, UnitPart::THROTTLE, 0));  // f31e5
        x.r[2] = x.r[1];  // f31ed
        x.mul(1, h.element(part, UnitPart::THROTTLE, 0));  // f31f0
        x.mul(2, h.element(part, UnitPart::THROTTLE, 1));  // f31f8
        x.add(0, x.r[1]);  // f3200
        h.set_element(frame, Frame::THRUST, 1, x.r[0]);  // f3204
        x.r[0] = h.field(part, VehiclePart::INPUT_370);  // f320a
        let driving = x.cmp(x.r[0], x.r[4]).ja();  // f3212
        x.sub(3, x.r[2]);  // f3215
        h.set_element(frame, Frame::THRUST, 0, x.r[3]);  // f3219
        if driving {
            // The drive: the boost.
            let state = u32::from(h.read_u16(VehiclePart::STATE.at(part)));  // f3225
            x.r[6] = h.f32_at(ONE);  // f322c
            x.r[0] = x.r[6];  // f323b
            h.set_field(frame, Frame::BOOST, x.r[0]);  // f323e
            if state & STATE_BOOST != 0 {  // f3236
                {
                    let call = x.pass(GuestCall::new(IMPORT_FRACTION).eax(object), &[3, 4, 5, 6, 7]);  // f3248
                    let r = h.call("unit scale d1210", call).await;  // f3248
                    x.adopt(&r, &[3, 4, 5, 6, 7]);  // f3248
                    x.r[0] = f32::from_bits(r.xmm0 as u32);  // f3248
                }
                let def = h.field(frame, Frame::DEFINITION);  // f324d
                x.r[1] = h.field(def, Vehi::BOOST_PEAK);  // f3251
                x.sub(1, x.r[6]);  // f3259
                x.mul(0, x.r[1]);  // f325d
                x.add(0, x.r[6]);  // f3261
                h.set_field(frame, Frame::BOOST, x.r[0]);  // f3265
            }
            // The thrust's heading: its forward share, its size, its side.
            f.ld(h.read_u32(Frame::THRUST.at(frame).wrapping_add(4)));  // f326b
            f.ld(h.read_u32(Frame::THRUST.at(frame)));  // f326f
            f.patan();  // f3273
            f.ld_st(0);  // f3275
            f.abs();  // f3277
            f.op_mem(arith_op::SUBR, h.read_u32(HALF_PI));  // f3279
            f.op_mem(arith_op::MUL, h.read_u32(TWO_OVER_PI));  // f327f
            h.write_u32(Frame::FORWARD_SHARE.at(frame), f.store(false));  // f3285
            f.abs();  // f3289
            h.write_u32(Frame::FORWARD_SIZE.at(frame), f.store(true));  // f328b
            f.ld(h.read_u32(ZERO));  // f328f
            f.xch(1);  // f3295
            let left = !comi_jbe(f.comip(1));  // f3297
            f.store_st(0, true);  // f3299
            if left {
                h.set_field(frame, Frame::SIDE_SIGN, x.r[6]);  // f329d
            } else {
                x.r[1] = h.f32_at(MINUS_ONE);  // f32a5
                h.set_field(frame, Frame::SIDE_SIGN, x.r[1]);  // f32ad
            }
            f.ld(h.read_u32(ONE));  // f32b3
            x.r[1] = h.field(frame, Frame::FORWARD_SHARE);  // f32b9
            let ahead = x.cmp(x.r[1], x.r[4]).ja();  // f32bf
            f.op_mem(arith_op::SUB, h.read_u32(Frame::FORWARD_SIZE.at(frame)));  // f32c2
            f.op_mem(arith_op::MUL, h.read_u32(Frame::SIDE_SIGN.at(frame)));  // f32c6
            h.write_u32(Frame::SIDE_SHARE.at(frame), f.store(false));  // f32ca
            f.abs();  // f32ce
            h.write_u32(Frame::SIDE_SIZE.at(frame), f.store(true));  // f32d0
            x.r[1] = h.field(frame, Frame::SIDE_SHARE);  // f32dc
            let leftward = x.cmp(x.r[1], x.r[4]).ja();  // f32e2
            // The top speed and slide for the thrust's direction.
            let def = h.field(frame, Frame::DEFINITION);  // f32ef
            x.r[7] = if ahead {
                h.field(def, Vehi::MAXIMUM_FORWARD_SPEED)  // f32f5
            } else {
                h.field(def, Vehi::MAXIMUM_REVERSE_SPEED)  // f32ff
            };
            x.r[2] = if leftward {
                h.field(def, Vehi::MAXIMUM_LEFT_SLIDE)  // f330b
            } else {
                h.field(def, Vehi::MAXIMUM_RIGHT_SLIDE)  // f3315
            };
            let specific_1 = h.field(def, Vehi::SPECIFIC_TYPE) == 1;  // f331d
            h.set_field(frame, Frame::SLIDE_TOP, x.r[2]);  // f3325
            if specific_1 {
                // Specific type 1: the pitch and roll take off the top
                // speed and slide, more when the lean is against the thrust.
                f.ld(h.read_u32(buffer.wrapping_add(BUFFER_FORWARD + 4)));  // f3331
                x.r[2] = h.f32_at(LEAN_GAIN);  // f3334
                f.ld(h.read_u32(buffer.wrapping_add(BUFFER_FORWARD)));  // f333c
                x.r[0] = x.r[6];  // f333f
                f.ld(h.read_u32(buffer.wrapping_add(BUFFER_FORWARD + 8)));  // f3342
                f.ld_st(1);  // f3345
                f.op_st(arith_op::MUL, 0, 2);  // f3347
                f.ld_st(3);  // f3349
                f.op_st(arith_op::MUL, 0, 4);  // f334b
                f.faddp();  // f334d
                f.sqrt();  // f334f
                f.store_st(3, true);  // f3351
                f.xch(1);  // f3353
                f.xch(2);  // f3355
                f.patan();  // f3357
                f.store_st(1, true);  // f3359
                h.write_u32(Frame::PITCH.at(frame), f.store(true));  // f335b
                f.ld(h.read_u32(buffer.wrapping_add(BUFFER_LEFT + 4)));  // f335f
                x.r[1] = h.field(frame, Frame::PITCH);  // f3362
                f.ld(h.read_u32(buffer.wrapping_add(BUFFER_LEFT)));  // f3368
                x.mul(1, x.r[2]);  // f336b
                f.ld(h.read_u32(buffer.wrapping_add(BUFFER_LEFT + 8)));  // f336f
                x.mul(1, x.r[1]);  // f3372
                let pitch_over = x.cmp(x.r[1], x.r[6]).ja();  // f3376
                f.ld_st(1);  // f3379
                f.op_st(arith_op::MUL, 0, 2);  // f337b
                f.ld_st(3);  // f337d
                f.op_st(arith_op::MUL, 0, 4);  // f337f
                f.faddp();  // f3381
                f.sqrt();  // f3383
                f.store_st(3, true);  // f3385
                f.xch(1);  // f3387
                f.xch(2);  // f3389
                f.patan();  // f338b
                f.store_st(1, true);  // f338d
                h.write_u32(Frame::ROLL.at(frame), f.store(true));  // f338f
                if !pitch_over {
                    x.r[0] = x.r[1];  // f3395
                }
                x.r[1] = h.field(frame, Frame::ROLL);  // f3398
                x.mul(1, x.r[2]);  // f339e
                x.mul(1, x.r[1]);  // f33a2
                let roll_over = x.cmp(x.r[1], x.r[6]).ja();  // f33a6
                x.r[2] = x.r[6];  // f33a9
                if !roll_over {
                    x.r[2] = x.r[1];  // f33ae
                }
                if x.cmp(x.r[0], x.r[4]).jb() {  // f33b1
                    x.r[5] = x.r[4];  // f33bb
                    x.sub(5, x.r[0]);  // f33be
                } else {
                    x.r[5] = x.r[0];  // f33b6
                }
                x.r[0] = h.field(frame, Frame::PITCH);  // f33c2
                let nose_up = x.cmp(x.r[0], x.r[4]).ja();  // f33c8
                x.r[1] = x.r[6];  // f33db
                if ahead != nose_up {  // f33d9
                    x.r[1] = h.f32_at(MINUS_ONE);  // f33e0
                }
                let roll_below = x.cmp(x.r[2], x.r[4]).jb();  // f33e8
                x.r[0] = h.f32_at(LEAN_TAKES);  // f33eb
                x.mul(1, x.r[5]);  // f33f3
                x.mul(1, x.r[7]);  // f33f7
                x.mul(1, x.r[0]);  // f33fb
                x.sub(7, x.r[1]);  // f33ff
                if roll_below {
                    x.r[5] = x.r[4];  // f340a
                    x.sub(5, x.r[2]);  // f340d
                } else {
                    x.r[5] = x.r[2];  // f3405
                }
                x.r[1] = h.field(frame, Frame::ROLL);  // f3411
                let rolled_left = x.cmp(x.r[1], x.r[4]).ja();  // f3417
                x.r[1] = x.r[6];  // f342a
                if leftward != rolled_left {  // f3428
                    x.r[1] = h.f32_at(MINUS_ONE);  // f342f
                }
                x.r[2] = h.field(frame, Frame::SLIDE_TOP);  // f3437
                x.mul(1, x.r[5]);  // f343d
                x.mul(1, x.r[2]);  // f3441
                x.mul(1, x.r[0]);  // f3445
                x.r[0] = h.field(frame, Frame::BOOST);  // f3449
                x.sub(2, x.r[1]);  // f344f
                h.set_field(frame, Frame::SLIDE_TOP, x.r[2]);  // f3453
            }
            // The target speeds, and the change toward them per second.
            x.mul(2, h.field(frame, Frame::SIDE_SIZE));  // f3459
            x.mul(7, h.field(frame, Frame::FORWARD_SIZE));  // f345f
            x.add(2, x.r[7]);  // f346b
            if state & STATE_BIT3 != 0 {  // f3468
                x.mul(2, h.f32_at(BIT3_SPEED));  // f3471
            }
            x.mul(2, x.r[0]);  // f3479
            x.r[1] = x.r[2];  // f347d
            x.mul(2, h.element(frame, Frame::THRUST, 1));  // f3480
            x.mul(1, x.r[3]);  // f3486
            h.set_element(frame, Frame::TARGET_SPEEDS, 0, x.r[1]);  // f348a
            x.sub(1, h.element(frame, Frame::LOCAL, 0));  // f3490
            x.r[3] = x.r[1];  // f3496
            x.r[1] = x.r[6];  // f3499
            x.div(1, h.field(frame, Frame::TICK_SECONDS));  // f349c
            x.r[0] = x.r[1];  // f34a2
            x.mul(0, x.r[3]);  // f34a5
            h.set_element(frame, Frame::LOCAL, 0, x.r[0]);  // f34a9
            x.r[0] = h.element(part, UnitPart::THROTTLE, 0);  // f34af
            let idle_x = !x.ucmp(x.r[0], x.r[4]).jp();  // f34b7
            h.set_element(frame, Frame::TARGET_SPEEDS, 1, x.r[2]);  // f34be
            x.sub(2, h.element(frame, Frame::LOCAL, 1));  // f34c4
            x.mul(1, x.r[2]);  // f34ca
            h.set_element(frame, Frame::LOCAL, 1, x.r[1]);  // f34ce
            h.set_element(frame, Frame::LOCAL, 2, x.r[4]);  // f34d4
            let idle = idle_x && {
                x.r[0] = h.element(part, UnitPart::THROTTLE, 1);  // f34dc
                !x.ucmp(x.r[0], x.r[4]).jp()  // f34e4
            };
            // The change's heading: of the change itself when the throttle
            // is idle, of the target speeds when not.
            if idle {
                f.ld(h.read_u32(Frame::LOCAL.at(frame).wrapping_add(4)));  // f34ed
                f.chs();  // f34f3
                f.ld(h.read_u32(Frame::LOCAL.at(frame)));  // f34f5
                f.chs();  // f34f9
            } else {
                f.ld(h.read_u32(Frame::TARGET_SPEEDS.at(frame).wrapping_add(4)));  // f352c
                f.ld(h.read_u32(Frame::TARGET_SPEEDS.at(frame)));  // f3532
            }
            f.patan();  // f34fb
            h.write_u32(Frame::CHANGE_ANGLE.at(frame), f.store(true));  // f34fd
            f.ld(h.read_u32(Frame::CHANGE_ANGLE.at(frame)));  // f3501
            x.r[0] = h.field(frame, Frame::CHANGE_ANGLE);  // f3505
            let change_left = x.cmp(x.r[0], x.r[4]).ja();  // f350b
            f.abs();  // f350e
            f.op_mem(arith_op::SUBR, h.read_u32(HALF_PI));  // f3510
            f.op_mem(arith_op::MUL, h.read_u32(TWO_OVER_PI));  // f3516
            f.abs();  // f351c
            h.write_u32(Frame::CHANGE_SHARE.at(frame), f.store(true));  // f351e
            if change_left {
                h.set_field(frame, Frame::CHANGE_SIGN, x.r[6]);  // f3524
            } else {
                x.r[0] = h.f32_at(MINUS_ONE);  // f3538
                h.set_field(frame, Frame::CHANGE_SIGN, x.r[0]);  // f3540
            }
            f.ld(h.read_u32(ONE));  // f3546
            f.op_mem(arith_op::SUB, h.read_u32(Frame::CHANGE_SHARE.at(frame)));  // f354e
            let def = h.field(frame, Frame::DEFINITION);  // f3552
            f.op_mem(arith_op::MUL, h.read_u32(Frame::CHANGE_SIGN.at(frame)));  // f3556
            f.abs();  // f355a
            h.write_u32(Frame::SIDE_SIZE.at(frame), f.store(true));  // f355c
            // The acceleration: the deceleration fields when idle.
            if idle {
                x.r[2] = h.field(def, Vehi::SPEED_DECELERATION);  // f3574
                x.r[1] = h.field(def, Vehi::SLIDE_DECELERATION);  // f357c
            } else {
                x.r[2] = h.field(def, Vehi::SPEED_ACCELERATION);  // f3562
                x.r[1] = h.field(def, Vehi::SLIDE_ACCELERATION);  // f356a
            }
            let slowing = u32::from(h.read_u8(body.wrapping_add(SLOWING)));  // f3584
            x.mul(1, h.field(frame, Frame::SIDE_SIZE));  // f358c
            x.mul(2, h.field(frame, Frame::CHANGE_SHARE));  // f3592
            x.add(1, x.r[2]);  // f3598
            let slowed = slowing != 0 && {
                f.ld(cell);  // f359e
                f.abs();  // f35a5
                f.ld(h.read_u32(QUARTER_TURN));  // f35a7
                f.xch(1);  // f35ad
                let past = !comi_jbe(f.comip(1));  // f35af
                f.store_st(0, true);  // f35b1
                past
            };
            if slowed {
                x.r[0] = h.f32_at(SLOWING_CAP);  // f35b5
                x.r[2] = (slowing as i32) as f32;  // f35c0
                x.mul(2, h.f32_at(SLOWING_STEP));  // f35c4
                if x.cmp(x.r[2], x.r[0]).ja() {  // f35cc
                    x.r[2] = x.r[0];  // f35d1
                }
                x.sub(6, x.r[2]);  // f35d4
                x.mul(6, x.r[1]);  // f35d8
                x.r[1] = x.r[6];  // f35dc
            }
            x.mul(1, h.field(frame, Frame::BOOST));  // f35df
            // `push ecx; movss [esp], xmm1`: the pushed word is the limit
            // before any callee sees it.
            h.set_element(frame, Frame::OUT_ARGS, 4, x.r[1].to_bits());  // f35ea
            leaves::clamp_length(h, &mut x, Frame::LOCAL.at(frame), f32::from_bits(h.element(frame, Frame::OUT_ARGS, 4)));  // f35ef
            let word = u32::from(h.read_u16(body.wrapping_add(CHANGE_WORD)));  // f35f4
            x.r[1] = h.element(frame, Frame::LOCAL, 2);  // f35fd
            x.r[2] = h.element(frame, Frame::LOCAL, 1);  // f3603
            x.r[3] = h.element(frame, Frame::LOCAL, 0);  // f3609
            let scaled = if word & CHANGE_HALF != 0 {  // f35fb
                x.r[0] = h.f32_at(HALF);  // f3611
                true
            } else {
                word & CHANGE_BIT4 != 0 && {  // f361b
                    x.r[0] = h.f32_at(BIT4_CHANGE);  // f361f
                    true
                }
            };
            if scaled {
                x.mul(3, x.r[0]);  // f3627
                x.mul(2, x.r[0]);  // f362b
                x.mul(1, x.r[0]);  // f362f
            }
            // Back into the world: rescaled, through the matrix, times the
            // mass and `+370`, onto the force.
            x.r[6] = h.f32_at(buffer.wrapping_add(BUFFER_SCALE));  // f3633
            let rescale = x.ucmp(x.r[6], h.f32_at(ONE)).jp();  // f3638
            x.r[0] = x.r[3];  // f3643
            x.r[4] = x.r[2];  // f3646
            x.r[5] = x.r[1];  // f3649
            if rescale {
                x.r[0] = x.r[6];  // f364e
                x.r[4] = x.r[6];  // f3651
                x.r[5] = x.r[6];  // f3654
                x.mul(0, x.r[3]);  // f3657
                x.mul(4, x.r[2]);  // f365b
                x.mul(5, x.r[1]);  // f365f
            }
            x.r[1] = h.f32_at(buffer.wrapping_add(BUFFER_UP));  // f3663
            x.r[2] = h.f32_at(buffer.wrapping_add(BUFFER_LEFT));  // f3668
            x.r[3] = h.f32_at(buffer.wrapping_add(BUFFER_LEFT + 4));  // f366d
            x.mul(2, x.r[4]);  // f3672
            zero = h.read_u32(ZERO_VECTOR);  // f3676
            x.mul(1, x.r[5]);  // f367c
            x.add(1, x.r[2]);  // f3680
            x.r[2] = h.f32_at(buffer.wrapping_add(BUFFER_FORWARD));  // f3684
            x.mul(3, x.r[4]);  // f3689
            x.mul(2, x.r[0]);  // f368d
            x.add(1, x.r[2]);  // f3691
            x.r[2] = h.f32_at(buffer.wrapping_add(BUFFER_UP + 4));  // f3695
            x.mul(2, x.r[5]);  // f369a
            x.add(2, x.r[3]);  // f369e
            x.r[3] = h.f32_at(buffer.wrapping_add(BUFFER_FORWARD + 4));  // f36a2
            x.mul(3, x.r[0]);  // f36a7
            x.add(2, x.r[3]);  // f36ab
            x.r[3] = h.f32_at(buffer.wrapping_add(BUFFER_UP + 8));  // f36af
            x.mul(3, x.r[5]);  // f36b4
            x.r[5] = h.f32_at(buffer.wrapping_add(BUFFER_LEFT + 8));  // f36b8
            x.mul(5, x.r[4]);  // f36bd
            x.r[4] = h.f32_at(buffer.wrapping_add(BUFFER_FORWARD + 8));  // f36c1
            x.mul(4, x.r[0]);  // f36c6
            x.r[0] = h.field(buffer, ContactBuffer::MASS);  // f36ca
            x.mul(0, h.field(part, VehiclePart::INPUT_370));  // f36cf
            x.add(3, x.r[5]);  // f36d7
            x.add(3, x.r[4]);  // f36db
            x.r[4] = x.r[0];  // f36df
            x.mul(4, x.r[1]);  // f36e2
            x.add(4, h.element(frame, Frame::FORCE, 0));  // f36e6
            x.r[1] = x.r[0];  // f36ec
            x.mul(1, x.r[2]);  // f36ef
            x.add(1, h.element(frame, Frame::FORCE, 1));  // f36f3
            x.mul(0, x.r[3]);  // f36f9
            x.add(0, h.element(frame, Frame::FORCE, 2));  // f36fd
            h.set_element(frame, Frame::FORCE, 0, x.r[4]);  // f3703
            x.r[4] = 0.0;  // f3709
            h.set_element(frame, Frame::FORCE, 1, x.r[1]);  // f370c
            h.set_element(frame, Frame::FORCE, 2, x.r[0]);  // f3712
        }
        // The turn: a spin about the up axis toward the cell's angle.
        x.r[0] = h.field(part, VehiclePart::INPUT_370);  // f3718
        let turning = x.cmp(x.r[0], x.r[4]).ja();  // f3720
        if turning {
            let def = h.field(frame, Frame::DEFINITION);  // f3729
            let specific_type = h.field(def, Vehi::SPECIFIC_TYPE);  // f372d
            let set_rate = if !matches!(specific_type, 1 | 2 | 3) {  // f3734
                // The spin about the up axis; a rate limit of pi.
                x.r[0] = h.element(body, ObjectCore::ANGULAR_VELOCITY, 2);  // f3746
                x.mul(0, h.element(body, ObjectCore::UP, 2));  // f374e
                x.r[1] = h.element(body, ObjectCore::ANGULAR_VELOCITY, 1);  // f3756
                x.mul(1, h.element(body, ObjectCore::UP, 1));  // f375e
                x.r[6] = h.f32_at(PI);  // f3766
                x.r[7] = f32::from_bits(cell);  // f376e
                x.add(0, x.r[1]);  // f3777
                x.r[1] = h.element(body, ObjectCore::ANGULAR_VELOCITY, 0);  // f377b
                x.mul(1, h.element(body, ObjectCore::UP, 0));  // f3783
                x.add(0, x.r[1]);  // f3788
                true
            } else {
                // Specific types 1 to 3: half of the spin about the up axis
                // and the spin's own height; a rate limit of 3pi/2, and
                // more while the spin turns against the cell.
                x.r[0] = h.element(body, ObjectCore::UP, 2);  // f3791
                x.mul(0, h.element(body, ObjectCore::ANGULAR_VELOCITY, 2));  // f3799
                x.r[1] = h.element(body, ObjectCore::UP, 1);  // f37a1
                x.mul(1, h.element(body, ObjectCore::ANGULAR_VELOCITY, 1));  // f37a9
                x.r[7] = f32::from_bits(cell);  // f37b1
                let cell_left = x.cmp(x.r[7], x.r[4]).ja();  // f37ba
                x.r[6] = h.f32_at(THREE_HALF_PI);  // f37bd
                x.add(0, x.r[1]);  // f37c5
                x.r[1] = h.element(body, ObjectCore::UP, 0);  // f37c9
                x.mul(1, h.element(body, ObjectCore::ANGULAR_VELOCITY, 0));  // f37d1
                x.add(0, x.r[1]);  // f37d6
                x.add(0, h.element(body, ObjectCore::ANGULAR_VELOCITY, 2));  // f37da
                x.mul(0, h.f32_at(HALF));  // f37e2
                h.set_field(frame, Frame::TURN_RATE, x.r[6]);  // f37ea
                let spin_left = x.cmp(x.r[0], x.r[4]).ja();  // f37fb
                cell_left != spin_left && {  // f3809
                    if x.cmp(x.r[0], x.r[4]).jb() {  // f380d
                        x.r[1] = x.r[4];  // f3817
                        x.sub(1, x.r[0]);  // f381a
                    } else {
                        x.r[1] = x.r[0];  // f3812
                    }
                    x.r[2] = h.f32_at(QUARTER_TURN);  // f381e
                    if x.cmp(x.r[2], x.r[1]).ja() {  // f3826
                        x.r[1] = x.r[2];  // f382b
                    } else {
                        x.r[3] = h.f32_at(PI);  // f3830
                        if x.cmp(x.r[1], x.r[3]).ja() {  // f3838
                            x.r[1] = x.r[3];  // f383d
                        }
                    }
                    x.sub(1, x.r[2]);  // f3840
                    x.mul(1, h.f32_at(TURN_GAIN));  // f3844
                    x.add(1, x.r[6]);  // f384c
                    x.r[6] = x.r[1];  // f3850
                    true
                }
            };
            if set_rate {
                h.set_field(frame, Frame::TURN_RATE, x.r[6]);  // f3853
            }
            // The spin to reach for: the cell's sign times the root of twice
            // its size times the rate; less when the cell is about to be
            // passed.
            let cell_sign: u32 = if !x.ucmp(x.r[7], x.r[4]).jp() {  // f3859
                0  // f387b
            } else if x.cmp(x.r[4], x.r[7]).jbe() {  // f3862
                1  // f3871
            } else {
                0xffff_ffff  // f3867
            };
            h.set_field(frame, Frame::CELL_SIGN, cell_sign);  // f3867, f3871, f387b
            f.ld(cell);  // f3883
            let cell_moves = x.ucmp(x.r[7], x.r[4]).jp();  // f388a
            f.abs();  // f388d
            f.op_mem(arith_op::MUL, h.read_u32(Frame::TURN_RATE.at(frame)));  // f3893
            f.op_st(arith_op::ADD, 0, 0);  // f3897
            f.sqrt();  // f3899
            f.op_i32(arith_op::MUL, h.read_u32(Frame::CELL_SIGN.at(frame)));  // f389b
            h.write_u32(Frame::SPIN_TARGET.at(frame), f.store(true));  // f389f
            let cell_side: i32 = if !cell_moves {
                0  // f38b6
            } else if x.cmp(x.r[4], x.r[7]).jbe() {  // f38a5
                1  // f38af
            } else {
                -1  // f38aa
            };
            x.r[1] = h.field(frame, Frame::SPIN_TARGET);  // f38b8
            let target_side: i32 = if !x.ucmp(x.r[1], x.r[4]).jp() {  // f38be
                0  // f38da
            } else if x.cmp(x.r[4], x.r[1]).jbe() {  // f38c7
                1  // f38d3
            } else {
                -1  // f38cc
            };
            if cell_side != target_side {  // f38dc
                x.r[3] = h.field(frame, Frame::TICK_SECONDS);  // f392a
            } else {
                if x.cmp(x.r[7], x.r[4]).jb() {  // f38e0
                    x.r[5] = x.r[4];  // f38ea
                    x.sub(5, x.r[7]);  // f38ed
                } else {
                    x.r[5] = x.r[7];  // f38e5
                }
                if x.cmp(x.r[1], x.r[4]).jb() {  // f38f1
                    x.r[2] = x.r[4];  // f38fb
                    x.sub(2, x.r[1]);  // f38fe
                } else {
                    x.r[2] = x.r[1];  // f38f6
                }
                x.r[3] = h.field(frame, Frame::TICK_SECONDS);  // f3902
                x.mul(2, x.r[3]);  // f3908
                x.mul(2, h.f32_at(TWO));  // f390c
                if x.cmp(x.r[2], x.r[5]).ja() {  // f3914
                    x.r[1] = x.r[7];  // f3919
                    x.div(1, x.r[3]);  // f391c
                    x.mul(1, h.f32_at(HALF));  // f3920
                }
            }
            // The spin's change per second, held to the rate, about the up
            // axis through the buffer's `+5c` and `+370`, onto the torque.
            x.sub(1, x.r[0]);  // f3930
            x.r[0] = x.r[4];  // f3934
            x.div(1, x.r[3]);  // f3937
            x.sub(0, x.r[6]);  // f393b
            if x.cmp(x.r[0], x.r[1]).ja() {  // f393f
                x.r[1] = x.r[0];  // f3944
            } else if x.cmp(x.r[1], x.r[6]).ja() {  // f3949
                x.r[1] = x.r[6];  // f394e
            }
            x.r[0] = h.f32_at(buffer.wrapping_add(BUFFER_ROW_MATRIX + 0x20));  // f3951
            x.r[5] = h.element(body, ObjectCore::UP, 0);  // f3956
            x.r[7] = h.element(body, ObjectCore::UP, 1);  // f395b
            x.mul(0, x.r[1]);  // f3963
            x.mul(0, h.field(part, VehiclePart::INPUT_370));  // f3967
            x.r[1] = h.element(body, ObjectCore::UP, 2);  // f396f
            x.mul(5, x.r[0]);  // f3977
            x.add(5, h.element(frame, Frame::TORQUE, 0));  // f397b
            x.mul(7, x.r[0]);  // f3981
            x.add(7, h.element(frame, Frame::TORQUE, 1));  // f3985
            x.mul(1, x.r[0]);  // f398b
            x.add(1, h.element(frame, Frame::TORQUE, 2));  // f398f
            h.set_element(frame, Frame::TORQUE, 0, x.r[5]);  // f3995
            h.set_element(frame, Frame::TORQUE, 1, x.r[7]);  // f399b
            h.set_element(frame, Frame::TORQUE, 2, x.r[1]);  // f39a1
        } else {
            x.r[7] = h.element(frame, Frame::TORQUE, 1);  // f39a9
            x.r[5] = h.element(frame, Frame::TORQUE, 0);  // f39af
        }
        // Below a full `+370`, the righting torque: the up axis's lean,
        // along the heading and the left, against the spin and the thrust.
        x.r[0] = h.f32_at(ONE);  // f39b5
        let partial = x.cmp(x.r[0], h.field(part, VehiclePart::INPUT_370)).ja();  // f39bd
        if partial {
            x.r[0] = h.element(body, ObjectCore::FORWARD, 2);  // f39ca
            x.mul(0, h.element(body, ObjectCore::UP, 1));  // f39cf
            x.r[1] = h.element(body, ObjectCore::FORWARD, 1);  // f39d7
            x.mul(1, h.element(body, ObjectCore::UP, 2));  // f39dc
            let flat = h.read_u32(ZERO_VECTOR_FLAT);  // f39e4
            let flat_y = h.read_u32(flat.wrapping_add(4));  // f39ea
            let flat_x = h.read_u32(flat);  // f39ed
            let forward_x = h.read_u32(ObjectCore::FORWARD.at(body));  // f39ef
            x.sub(0, x.r[1]);  // f39f2
            x.r[1] = h.element(body, ObjectCore::FORWARD, 2);  // f39f6
            x.mul(1, h.element(body, ObjectCore::UP, 0));  // f39fb
            h.set_element(frame, Frame::LEFT, 0, x.r[0]);  // f3a00
            x.r[0] = h.element(body, ObjectCore::FORWARD, 0);  // f3a06
            x.mul(0, h.element(body, ObjectCore::UP, 2));  // f3a0b
            x.sub(0, x.r[1]);  // f3a13
            x.r[1] = h.element(body, ObjectCore::FORWARD, 0);  // f3a17
            x.mul(1, h.element(body, ObjectCore::UP, 1));  // f3a1c
            h.set_element(frame, Frame::LEFT, 1, x.r[0]);  // f3a24
            x.r[0] = h.element(body, ObjectCore::FORWARD, 1);  // f3a2a
            x.mul(0, h.element(body, ObjectCore::UP, 0));  // f3a2f
            h.set_element(frame, Frame::ZERO_FLAT, 1, flat_y);  // f3a34
            let left_x = h.read_u32(Frame::LEFT.at(frame));  // f3a38
            h.set_element(frame, Frame::ZERO_FLAT, 0, flat_x);  // f3a3c
            let forward_y = h.read_u32(ObjectCore::FORWARD.at(body).wrapping_add(4));  // f3a40
            h.write_u32(Frame::HEADING_FLAT.at(frame), forward_x);  // f3a43
            let left_y = h.read_u32(Frame::LEFT.at(frame).wrapping_add(4));  // f3a47
            h.write_u32(Frame::LEFT_FLAT.at(frame), left_x);  // f3a4b
            x.sub(0, x.r[1]);  // f3a4f
            h.set_element(frame, Frame::LEFT, 2, x.r[0]);  // f3a57
            h.write_u32(Frame::HEADING_FLAT.at(frame).wrapping_add(4), forward_y);  // f3a5d
            h.write_u32(Frame::LEFT_FLAT.at(frame).wrapping_add(4), left_y);  // f3a61
            leaves::normalise2(h, &mut x, Frame::HEADING_FLAT.at(frame));  // f3a65
            leaves::normalise2(h, &mut x, Frame::LEFT_FLAT.at(frame));  // f3a6e
            x.r[0] = h.element(body, ObjectCore::UP, 2);  // f3a73
            x.r[3] = 0.0;  // f3a7b
            let up_above = x.cmp(x.r[0], x.r[3]).ja();  // f3a7e
            if up_above {
                x.r[6] = h.element(frame, Frame::HEADING_FLAT, 1);  // f3a87
                x.r[1] = h.element(frame, Frame::HEADING_FLAT, 0);  // f3a8d
                x.r[4] = h.element(body, ObjectCore::UP, 1);  // f3a93
                x.r[0] = h.element(body, ObjectCore::UP, 0);  // f3a9b
                x.r[7] = h.element(frame, Frame::LEFT_FLAT, 1);  // f3aa0
                x.r[2] = h.element(frame, Frame::LEFT_FLAT, 0);  // f3aa6
                x.r[5] = h.element(body, ObjectCore::UP, 1);  // f3aac
                let flat_x = h.read_u32(flat);  // f3ab4
                let flat_y = h.read_u32(flat.wrapping_add(4));  // f3ab6
                x.mul(0, x.r[1]);  // f3ab9
                x.mul(1, h.element(body, ObjectCore::ANGULAR_VELOCITY, 0));  // f3abd
                x.mul(4, x.r[6]);  // f3ac5
                x.add(4, x.r[0]);  // f3ac9
                x.r[0] = h.element(body, ObjectCore::UP, 0);  // f3acd
                x.mul(0, x.r[2]);  // f3ad2
                x.mul(2, h.element(body, ObjectCore::ANGULAR_VELOCITY, 0));  // f3ad6
                x.mul(5, x.r[7]);  // f3ade
                x.add(5, x.r[0]);  // f3ae2
                x.r[0] = h.element(body, ObjectCore::ANGULAR_VELOCITY, 1);  // f3ae6
                x.mul(0, x.r[7]);  // f3aee
                x.add(0, x.r[2]);  // f3af2
                x.r[2] = h.element(body, ObjectCore::ANGULAR_VELOCITY, 1);  // f3af6
                x.mul(2, x.r[6]);  // f3afe
                x.add(2, x.r[1]);  // f3b02
                x.r[1] = x.r[3];  // f3b06
                x.sub(1, x.r[2]);  // f3b09
                h.write_u32(Frame::RIGHTING_ERRORS.at(frame), flat_x);  // f3b0d
                x.r[2] = h.element(frame, Frame::RIGHTING_ERRORS, 0);  // f3b11
                x.sub(2, x.r[4]);  // f3b17
                h.write_u32(Frame::RIGHTING_ERRORS.at(frame).wrapping_add(4), flat_y);  // f3b1b
                x.r[4] = h.element(frame, Frame::RIGHTING_ERRORS, 1);  // f3b1f
                x.sub(4, x.r[5]);  // f3b25
                x.r[5] = h.f32_at(HALF);  // f3b29
                x.mul(0, x.r[5]);  // f3b31
                x.sub(2, x.r[0]);  // f3b35
                x.mul(1, x.r[5]);  // f3b39
                x.r[5] = h.element(frame, Frame::THRUST, 0);  // f3b3d
                x.r[0] = x.r[2];  // f3b43
                x.mul(0, x.r[5]);  // f3b46
                let pitch_moves = x.ucmp(x.r[0], x.r[3]).jp();  // f3b4a
                x.sub(4, x.r[1]);  // f3b51
                h.set_element(frame, Frame::RIGHTING_ERRORS, 0, x.r[2]);  // f3b55
                h.set_element(frame, Frame::RIGHTING_ERRORS, 1, x.r[4]);  // f3b5b
                let sign = if !pitch_moves {
                    0  // f3b7c
                } else if x.cmp(x.r[3], x.r[0]).jbe() {  // f3b63
                    1  // f3b72
                } else {
                    0xffff_ffff  // f3b68
                };
                h.set_field(frame, Frame::RIGHTING_SIGN, sign);  // f3b68, f3b72, f3b7c
                f.ld(h.read_u32(Frame::RIGHTING_ERRORS.at(frame)));  // f3b84
                x.r[0] = x.r[4];  // f3b88
                x.mul(0, h.element(frame, Frame::THRUST, 1));  // f3b8b
                f.abs();  // f3b91
                f.op_i32(arith_op::MUL, h.read_u32(Frame::RIGHTING_SIGN.at(frame)));  // f3b93
                let roll_moves = x.ucmp(x.r[0], x.r[3]).jp();  // f3b97
                h.write_u32(Frame::RIGHTING_PITCH.at(frame), f.store(true));  // f3b9e
                let sign = if !roll_moves {
                    0  // f3bbd
                } else if x.cmp(x.r[3], x.r[0]).jbe() {  // f3ba4
                    1  // f3bb3
                } else {
                    0xffff_ffff  // f3ba9
                };
                h.set_field(frame, Frame::RIGHTING_SIGN, sign);  // f3ba9, f3bb3, f3bbd
                f.ld(h.read_u32(Frame::RIGHTING_ERRORS.at(frame).wrapping_add(4)));  // f3bc5
                x.r[1] = h.field(frame, Frame::RIGHTING_PITCH);  // f3bc9
                x.r[7] = h.f32_at(ONE);  // f3bcf
                f.abs();  // f3bd7
                x.r[0] = h.f32_at(RIGHTING_LOW);  // f3bd9
                x.r[6] = h.f32_at(RIGHTING_HIGH);  // f3be1
                f.op_i32(arith_op::MUL, h.read_u32(Frame::RIGHTING_SIGN.at(frame)));  // f3be9
                x.add(1, x.r[7]);  // f3bed
                let pitch_low = x.cmp(x.r[0], x.r[1]).ja();  // f3bf1
                h.write_u32(Frame::RIGHTING_ROLL.at(frame), f.store(true));  // f3bf4
                if pitch_low {
                    x.r[1] = x.r[0];  // f3bfa
                } else if x.cmp(x.r[1], x.r[6]).ja() {  // f3bff
                    x.r[1] = x.r[6];  // f3c04
                }
                x.r[6] = h.f32_at(RIGHTING_THROTTLE);  // f3c07
                x.mul(1, x.r[5]);  // f3c0f
                x.r[5] = h.field(frame, Frame::RIGHTING_ROLL);  // f3c13
                x.add(5, x.r[7]);  // f3c19
                let roll_low = x.cmp(x.r[0], x.r[5]).ja();  // f3c1d
                x.mul(1, x.r[6]);  // f3c20
                x.add(1, h.f32_at(Frame::ZERO_FLAT.at(frame)));  // f3c24
                let roll_within = !roll_low && {
                    x.r[0] = h.f32_at(RIGHTING_HIGH);  // f3c2c
                    !x.cmp(x.r[5], x.r[0]).ja()  // f3c34
                };
                if roll_within {
                    x.r[0] = x.r[5];  // f3c39
                }
                x.mul(0, h.element(frame, Frame::THRUST, 1));  // f3c3c
                x.mul(0, x.r[6]);  // f3c42
                x.add(0, h.f32_at(Frame::ZERO_FLAT.at(frame).wrapping_add(4)));  // f3c46
                x.r[5] = x.r[0];  // f3c4c
                x.r[0] = x.r[7];  // f3c4f
                x.sub(0, h.element(body, ObjectCore::UP, 2));  // f3c52
                x.mul(0, h.f32_at(RIGHTING_TILT));  // f3c5a
                x.mul(2, x.r[0]);  // f3c62
                x.mul(4, x.r[0]);  // f3c66
                x.add(2, x.r[1]);  // f3c6a
                x.add(4, x.r[5]);  // f3c6e
            } else {
                x.r[0] = h.f32_at(RIGHTING_THROTTLE);  // f3c74
                x.r[2] = h.element(frame, Frame::THRUST, 0);  // f3c7c
                x.r[4] = h.element(frame, Frame::THRUST, 1);  // f3c82
                x.r[7] = h.f32_at(ONE);  // f3c88
                x.mul(2, x.r[0]);  // f3c90
                x.add(2, h.f32_at(Frame::ZERO_FLAT.at(frame)));  // f3c94
                x.mul(4, x.r[0]);  // f3c9a
                x.add(4, h.f32_at(Frame::ZERO_FLAT.at(frame).wrapping_add(4)));  // f3c9e
            }
            let zero_y = h.read_u32(zero.wrapping_add(4));  // f3ca4
            x.r[1] = h.f32_at(buffer.wrapping_add(BUFFER_ROW_MATRIX + 0x10));  // f3ca7
            x.r[0] = h.element(frame, Frame::LEFT, 1);  // f3cac
            let zero_z = h.read_u32(zero.wrapping_add(8));  // f3cb2
            let zero_x = h.read_u32(zero);  // f3cb5
            x.mul(1, x.r[2]);  // f3cb7
            x.mul(0, x.r[1]);  // f3cbb
            h.set_element(frame, Frame::ZERO_COPY, 1, zero_y);  // f3cbf
            x.add(0, h.f32_at(Frame::ZERO_COPY.at(frame).wrapping_add(4)));  // f3cc3
            x.r[5] = x.r[0];  // f3cc9
            x.r[0] = h.element(frame, Frame::LEFT, 2);  // f3ccc
            x.mul(0, x.r[1]);  // f3cd2
            h.set_element(frame, Frame::ZERO_COPY, 2, zero_z);  // f3cd6
            x.add(0, h.f32_at(Frame::ZERO_COPY.at(frame).wrapping_add(8)));  // f3cda
            x.r[6] = x.r[0];  // f3ce0
            x.r[0] = h.f32_at(buffer.wrapping_add(BUFFER_ROW_MATRIX));  // f3ce3
            x.mul(0, x.r[4]);  // f3ce8
            x.r[4] = 0.0;  // f3cec
            x.sub(3, x.r[0]);  // f3cef
            x.r[2] = x.r[1];  // f3cf3
            x.mul(2, h.element(frame, Frame::LEFT, 0));  // f3cf6
            x.r[1] = h.element(body, ObjectCore::FORWARD, 1);  // f3cfc
            x.r[0] = x.r[3];  // f3d01
            x.mul(0, h.element(body, ObjectCore::FORWARD, 0));  // f3d04
            h.set_element(frame, Frame::ZERO_COPY, 0, zero_x);  // f3d09
            x.add(2, h.f32_at(Frame::ZERO_COPY.at(frame)));  // f3d0d
            x.add(0, x.r[2]);  // f3d13
            x.r[2] = h.element(body, ObjectCore::FORWARD, 2);  // f3d17
            x.mul(1, x.r[3]);  // f3d1c
            x.mul(2, x.r[3]);  // f3d20
            x.add(1, x.r[5]);  // f3d24
            x.r[3] = x.r[7];  // f3d28
            x.sub(3, h.field(part, VehiclePart::INPUT_370));  // f3d2b
            x.add(2, x.r[6]);  // f3d33
            x.mul(0, x.r[3]);  // f3d37
            x.add(0, h.element(frame, Frame::TORQUE, 0));  // f3d3b
            x.mul(1, x.r[3]);  // f3d41
            x.add(1, h.element(frame, Frame::TORQUE, 1));  // f3d45
            x.mul(2, x.r[3]);  // f3d4b
            x.add(2, h.element(frame, Frame::TORQUE, 2));  // f3d4f
            h.set_element(frame, Frame::TORQUE, 0, x.r[0]);  // f3d55
            h.set_element(frame, Frame::TORQUE, 1, x.r[1]);  // f3d5b
            h.set_element(frame, Frame::TORQUE, 2, x.r[2]);  // f3d61
            x.r[7] = x.r[1];  // f3d67
            x.r[5] = x.r[0];  // f3d6a
        }
        // With state bit 3, the hover: a torque about the left axis and a
        // lift along the world's up, both by the forward speed's share of
        // the top speed.
        let state = u32::from(h.field(part, VehiclePart::STATE));  // f3d6d
        if state & STATE_BIT3 != 0 {  // f3d76
            x.r[1] = h.element(body, ObjectCore::FORWARD, 1);  // f3d7f
            x.mul(1, h.element(frame, Frame::LINEAR, 1));  // f3d84
            x.r[0] = h.element(body, ObjectCore::FORWARD, 2);  // f3d8a
            x.mul(0, h.element(frame, Frame::LINEAR, 2));  // f3d8f
            let def = h.field(frame, Frame::DEFINITION);  // f3d98
            x.add(1, x.r[0]);  // f3d9c
            x.r[0] = h.element(frame, Frame::LINEAR, 0);  // f3da0
            x.mul(0, h.element(body, ObjectCore::FORWARD, 0));  // f3da6
            x.add(1, x.r[0]);  // f3dab
            x.div(1, h.field(def, Vehi::MAXIMUM_FORWARD_SPEED));  // f3daf
            if x.cmp(x.r[4], x.r[1]).ja() {  // f3db7
                x.r[1] = x.r[4];  // f3dbc
            } else {
                x.r[0] = h.f32_at(ONE);  // f3dc1
                if x.cmp(x.r[1], x.r[0]).ja() {  // f3dc9
                    x.r[1] = x.r[0];  // f3dce
                }
            }
            let moving = x.cmp(x.r[1], x.r[4]).ja();  // f3dd1
            // The left axis, up x forward.
            x.r[6] = h.element(body, ObjectCore::FORWARD, 2);  // f3dd4
            x.r[0] = h.element(body, ObjectCore::FORWARD, 1);  // f3dd9
            x.mul(0, h.element(body, ObjectCore::UP, 2));  // f3dde
            x.mul(6, h.element(body, ObjectCore::UP, 1));  // f3de6
            x.r[3] = h.element(body, ObjectCore::FORWARD, 0);  // f3dee
            x.mul(3, h.element(body, ObjectCore::UP, 2));  // f3df3
            x.r[2] = h.element(body, ObjectCore::UP, 0);  // f3dfb
            x.mul(2, h.element(body, ObjectCore::FORWARD, 1));  // f3e00
            let up = h.read_u32(WORLD_UP);  // f3e05
            x.sub(6, x.r[0]);  // f3e0b
            x.r[0] = h.element(body, ObjectCore::UP, 0);  // f3e0f
            x.mul(0, h.element(body, ObjectCore::FORWARD, 2));  // f3e14
            x.sub(3, x.r[0]);  // f3e19
            x.r[0] = h.element(body, ObjectCore::FORWARD, 0);  // f3e1d
            x.mul(0, h.element(body, ObjectCore::UP, 1));  // f3e22
            x.sub(2, x.r[0]);  // f3e2a
            if moving {
                x.r[0] = h.f32_at(buffer.wrapping_add(BUFFER_ROW_MATRIX + 0x10));  // f3e34
                x.mul(0, x.r[1]);  // f3e39
                x.mul(0, h.field(part, VehiclePart::INPUT_370));  // f3e3d
                x.mul(0, h.f32_at(HOVER_TORQUE));  // f3e45
                x.r[7] = x.r[0];  // f3e4d
                x.mul(7, x.r[6]);  // f3e50
                x.add(7, x.r[5]);  // f3e54
                x.r[5] = x.r[3];  // f3e58
                x.mul(5, x.r[0]);  // f3e5b
                x.add(5, h.element(frame, Frame::TORQUE, 1));  // f3e5f
                h.set_element(frame, Frame::TORQUE, 1, x.r[5]);  // f3e65
                x.r[5] = x.r[2];  // f3e6b
                x.mul(5, x.r[0]);  // f3e6e
                x.r[0] = h.field(buffer, ContactBuffer::MASS);  // f3e72
                x.add(5, h.element(frame, Frame::TORQUE, 2));  // f3e77
                x.mul(0, x.r[1]);  // f3e7d
                x.mul(0, h.field(part, VehiclePart::INPUT_370));  // f3e81
                x.mul(0, h.f32_at(HOVER_LIFT));  // f3e89
                x.r[1] = x.r[0];  // f3e91
                x.mul(1, h.f32_at(up));  // f3e94
                x.add(1, h.element(frame, Frame::FORCE, 0));  // f3e98
                h.set_element(frame, Frame::FORCE, 0, x.r[1]);  // f3e9e
                x.r[1] = h.f32_at(up.wrapping_add(4));  // f3ea4
                x.mul(1, x.r[0]);  // f3ea9
                x.add(1, h.element(frame, Frame::FORCE, 1));  // f3ead
                h.set_element(frame, Frame::FORCE, 1, x.r[1]);  // f3eb3
                x.r[1] = h.f32_at(up.wrapping_add(8));  // f3eb9
                h.set_element(frame, Frame::TORQUE, 0, x.r[7]);  // f3ebe
                x.r[7] = h.element(frame, Frame::TORQUE, 1);  // f3ec4
                x.mul(1, x.r[0]);  // f3eca
                x.add(1, h.element(frame, Frame::FORCE, 2));  // f3ece
                h.set_element(frame, Frame::TORQUE, 2, x.r[5]);  // f3ed4
                x.r[5] = h.element(frame, Frame::TORQUE, 0);  // f3eda
                h.set_element(frame, Frame::FORCE, 2, x.r[1]);  // f3ee0
            }
            // While the byte `+34c` counts, a pull along the left axis
            // flattened against the world's up, and a push up, both less
            // as the count runs and as `+370` rises.
            let pull = u32::from(h.read_u8(body.wrapping_add(PULL_COUNT)));  // f3ee6
            if pull != 0 {  // f3eec
                x.r[1] = x.r[2];  // f3ef4
                x.mul(1, h.f32_at(up.wrapping_add(4)));  // f3ef7
                x.mul(2, h.f32_at(up));  // f3efc
                x.r[0] = x.r[3];  // f3f00
                x.mul(0, h.f32_at(up.wrapping_add(8)));  // f3f03
                x.mul(3, h.f32_at(up));  // f3f08
                x.sub(0, x.r[1]);  // f3f0c
                h.set_element(frame, Frame::AXIS, 0, x.r[0]);  // f3f10
                x.r[0] = x.r[6];  // f3f16
                x.mul(0, h.f32_at(up.wrapping_add(8)));  // f3f19
                x.sub(2, x.r[0]);  // f3f1e
                x.r[0] = h.f32_at(up.wrapping_add(4));  // f3f22
                x.mul(0, x.r[6]);  // f3f27
                x.sub(0, x.r[3]);  // f3f2b
                h.set_element(frame, Frame::AXIS, 1, x.r[2]);  // f3f33
                h.set_element(frame, Frame::AXIS, 2, x.r[0]);  // f3f39
                {
                    let call = x.pass(GuestCall::new(NORMALISE).eax(Frame::AXIS.at(frame)), &[3, 4, 5, 6, 7]);  // f3f42
                    let r = h.call("normalise 30bf0", call).await;  // f3f42
                    x.adopt(&r, &[3, 4, 5, 6, 7]);  // f3f42
                    x.r[0] = f32::from_bits(r.xmm0 as u32);  // f3f42
                }
                if x.cmp(x.r[0], h.f32_at(ZERO)).ja() {  // f3f47
                    x.r[0] = h.f32_at(ONE);  // f3f54
                    x.r[2] = (pull as i32) as f32;  // f3f5f
                    x.mul(2, h.field(frame, Frame::TICK_SECONDS));  // f3f63
                    x.r[1] = x.r[0];  // f3f69
                    x.sub(1, x.r[2]);  // f3f6c
                    x.r[2] = 0.0;  // f3f70
                    if x.cmp(x.r[2], x.r[1]).ja() {  // f3f73
                        x.r[1] = x.r[2];  // f3f78
                    } else if x.cmp(x.r[1], x.r[0]).ja() {  // f3f7d
                        x.r[1] = x.r[0];  // f3f82
                    }
                    x.sub(0, h.field(part, VehiclePart::INPUT_370));  // f3f85
                    x.mul(0, h.field(buffer, ContactBuffer::MASS));  // f3f8d
                    x.r[2] = h.element(frame, Frame::AXIS, 0);  // f3f92
                    x.r[3] = h.element(frame, Frame::AXIS, 1);  // f3f98
                    x.r[4] = h.element(frame, Frame::AXIS, 2);  // f3f9e
                    x.mul(0, x.r[1]);  // f3fa7
                    x.r[1] = x.r[0];  // f3fab
                    x.mul(1, h.f32_at(PULL_SIDE));  // f3fae
                    x.mul(0, h.f32_at(PULL_UP));  // f3fb6
                    x.mul(2, x.r[1]);  // f3fbe
                    x.add(2, h.element(frame, Frame::FORCE, 0));  // f3fc2
                    x.mul(3, x.r[1]);  // f3fc8
                    x.add(3, h.element(frame, Frame::FORCE, 1));  // f3fcc
                    x.mul(4, x.r[1]);  // f3fd2
                    x.add(4, h.element(frame, Frame::FORCE, 2));  // f3fd6
                    x.r[1] = x.r[0];  // f3fdc
                    x.mul(1, h.f32_at(up));  // f3fdf
                    x.add(1, x.r[2]);  // f3fe3
                    h.set_element(frame, Frame::FORCE, 0, x.r[1]);  // f3fe7
                    x.r[1] = h.f32_at(up.wrapping_add(4));  // f3fed
                    x.mul(1, x.r[0]);  // f3ff2
                    x.mul(0, h.f32_at(up.wrapping_add(8)));  // f3ff6
                    x.add(1, x.r[3]);  // f3ffb
                    x.add(0, x.r[4]);  // f3fff
                    h.set_element(frame, Frame::FORCE, 1, x.r[1]);  // f4003
                    h.set_element(frame, Frame::FORCE, 2, x.r[0]);  // f4009
                }
                x.r[7] = h.element(frame, Frame::TORQUE, 1);  // f400f
                x.r[5] = h.element(frame, Frame::TORQUE, 0);  // f4015
                x.r[4] = 0.0;  // f401b
            }
        }
        // The seat's power on both.
        x.r[0] = h.field(frame, Frame::POWER);  // f401e
        x.r[1] = h.element(frame, Frame::FORCE, 0);  // f4024
        x.mul(1, x.r[0]);  // f402a
        h.set_element(frame, Frame::FORCE, 0, x.r[1]);  // f402e
        x.r[1] = h.element(frame, Frame::FORCE, 1);  // f4034
        x.mul(1, x.r[0]);  // f403a
        h.set_element(frame, Frame::FORCE, 1, x.r[1]);  // f403e
        x.r[1] = h.element(frame, Frame::FORCE, 2);  // f4044
        x.mul(1, x.r[0]);  // f404a
        h.set_element(frame, Frame::FORCE, 2, x.r[1]);  // f404e
        x.r[1] = h.element(frame, Frame::TORQUE, 2);  // f4054
        x.mul(5, x.r[0]);  // f405a
        x.mul(7, x.r[0]);  // f405e
        x.mul(1, x.r[0]);  // f4062
        h.set_element(frame, Frame::TORQUE, 0, x.r[5]);  // f4066
        h.set_element(frame, Frame::TORQUE, 1, x.r[7]);  // f406c
        h.set_element(frame, Frame::TORQUE, 2, x.r[1]);  // f4072
        x.r[2] = x.r[0];  // f4078
    } else {
        x.r[4] = 0.0;  // f407d
    }

    // The anti-gravity points: each entry of the buffer takes the power
    // (`xmm2`) and the point's strength for its damage region's state. The
    // body is looked up again for its regions (`esi` keeps the first).
    let headers = header_data(h);  // f4080
    let body_now = h.read_u32(ObjectHeader::BODY.at(h.field(frame, Frame::SLOT).wrapping_add(headers)));  // f408d
    let regions_offset = h.field(body_now, ObjectCore::REGIONS_OFFSET) as i32 as u32;  // f4091
    let regions_size = h.field(body_now, ObjectCore::REGIONS_SIZE) as i16 as i32;  // f4098
    let mut def = h.field(frame, Frame::DEFINITION);  // f409f
    let mut points = h.field(def, Vehi::ANTI_GRAVITY_POINTS_COUNT);  // f40ac
    let regions = regions_size / REGION_BYTES as i32;  // f40aa
    let states = regions_offset.wrapping_add(body_now).wrapping_add((regions as u32).wrapping_mul(2));  // f40bc
    h.set_field(frame, Frame::REGION_STATES, states);  // f40c3
    if points > 0 {  // f40c1
        let mut entry_at = buffer.wrapping_add(ANTI_GRAVITY_STRENGTH);  // f40c9
        h.set_field(frame, Frame::POINT_OFFSET, 0);  // f40d0
        let mut i = 0i32;
        loop {
            let point = h.read_u32(Vehi::ANTI_GRAVITY_POINTS.at(def)).wrapping_add(h.field(frame, Frame::POINT_OFFSET));  // f40e6
            h.put_f32(entry_at.wrapping_sub(ANTI_GRAVITY_STRENGTH - ANTI_GRAVITY_POWER), x.r[2]);  // f40ea
            let mut region = 0i32;
            let fixed = h.read_u8(point.wrapping_add(POINT_FLAGS)) & 1 == 0 || {  // f40ef
                region = i32::from(h.read_u16(point.wrapping_add(POINT_REGION)) as i16);  // f40f5
                region < 0  // f40f9
            } || region >= regions;  // f4101
            if fixed {
                h.put_f32(entry_at, x.r[4]);  // f411a
            } else {
                let states = h.field(frame, Frame::REGION_STATES);  // f4105
                let state = i32::from(h.read_u8(states.wrapping_add((region as u32).wrapping_mul(8)).wrapping_add(1)) as i8) as u32;  // f4109
                let strength = h.read_u32(point.wrapping_add(state.wrapping_mul(4)).wrapping_add(POINT_STRENGTHS));  // f410e
                def = h.field(frame, Frame::DEFINITION);  // f4112
                h.write_u32(entry_at, strength);  // f4116
            }
            let offset = h.field(frame, Frame::POINT_OFFSET).wrapping_add(POINT_BYTES);  // f411e
            h.set_field(frame, Frame::POINT_OFFSET, offset);  // f411e
            points = h.field(def, Vehi::ANTI_GRAVITY_POINTS_COUNT);  // f4123
            i += 1;  // f4129
            entry_at = entry_at.wrapping_add(ANTI_GRAVITY_STRIDE);  // f412a
            if i >= points {  // f4130
                break;
            }
        }
    }

    // The solver, entered below its five stack words; the cell goes to
    // the buffer's `+8c`.
    x.r[0] = f32::from_bits(cell);  // f4142
    h.set_element(frame, Frame::OUT_ARGS, 4, Frame::TORQUE.at(frame));  // f414f
    h.set_element(frame, Frame::OUT_ARGS, 3, Frame::FORCE.at(frame));  // f4154
    h.set_element(frame, Frame::OUT_ARGS, 2, 0);  // f4155
    h.set_element(frame, Frame::OUT_ARGS, 1, buffer);  // f4157
    h.set_element(frame, Frame::OUT_ARGS, 0, object);  // f4158
    h.put_f32(ContactBuffer::CLEARED_8C.at(buffer), x.r[0]);  // f4159
    // The solver leaves `xmm3..xmm7` written before any read here.
    super::solve::solve(h, frame.wrapping_sub(4), object, buffer, 0, Frame::FORCE.at(frame), Frame::TORQUE.at(frame)).await;  // f4161

    // `+370` eased toward the share of points in contact, scaled by the
    // up axis's height (at least 0.4), at most 0.1 a tick.
    x.r[2] = h.f32_at(UP_FLOOR);  // f4166
    if !x.cmp(x.r[2], h.element(body, ObjectCore::UP, 2)).ja() {  // f416e
        x.r[2] = h.element(body, ObjectCore::UP, 2);  // f4177
    }
    let count = h.field(def, Vehi::ANTI_GRAVITY_POINTS_COUNT);  // f417f
    x.r[1] = 0.0;  // f4185
    x.r[0] = x.r[1];  // f418c
    if count > 0 {  // f418a
        let mut touching = 0i32;
        let mut contact = buffer.wrapping_add(ANTI_GRAVITY_CONTACT);  // f4191
        let mut left = count;  // f4197
        loop {
            if h.read_u8(contact) != 0 {  // f41a0
                touching += 1;  // f41a5
            }
            contact = contact.wrapping_add(ANTI_GRAVITY_STRIDE);  // f41a6
            left -= 1;  // f41ab
            if left == 0 {
                break;
            }
        }
        if count > 0 {  // f41ae
            x.r[0] = touching as f32;  // f41b2
            x.r[3] = count as f32;  // f41b6
            x.div(0, x.r[3]);  // f41ba
        }
    }
    x.mul(0, x.r[2]);  // f41be
    let within = !x.cmp(x.r[1], x.r[0]).ja() && {  // f41c2
        x.r[1] = h.f32_at(ONE);  // f41c7
        !x.cmp(x.r[0], x.r[1]).ja()  // f41cf
    };
    if within {
        x.r[1] = x.r[0];  // f41d4
    }
    x.r[2] = h.f32_at(EASE_STEP);  // f41d7
    x.r[0] = x.r[1];  // f41df
    x.sub(0, h.field(part, VehiclePart::INPUT_370));  // f41e2
    if x.cmp(x.r[0], x.r[2]).ja() {  // f41ea
        x.r[0] = h.field(part, VehiclePart::INPUT_370);  // f41ef
        x.add(0, x.r[2]);  // f41f8
        h.set_field(part, VehiclePart::INPUT_370, x.r[0]);  // f41fc
    } else {
        x.r[3] = h.f32_at(EASE_STEP_DOWN);  // f420d
        if x.cmp(x.r[3], x.r[0]).ja() {  // f4215
            x.r[0] = h.field(part, VehiclePart::INPUT_370);  // f421a
            x.sub(0, x.r[2]);  // f4223
            h.set_field(part, VehiclePart::INPUT_370, x.r[0]);  // f4227
        } else {
            h.set_field(part, VehiclePart::INPUT_370, x.r[1]);  // f4239
        }
    }
}

/// `comiss`/`fcomip`'s `jbe`: `CF` or `ZF` set.
fn comi_jbe(eflags: u32) -> bool {
    eflags & 0x41 != 0
}
