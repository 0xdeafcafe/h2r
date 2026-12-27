//! The builders of the movement out block (docs/engine/sim-objects/
//! object-update-bodies-units.md, "The movement block"), written from
//! `h2 disasm`: the prepare `1e5bb0` every biped's movement input `dc5c0`
//! runs, and the per-state finishers it then runs by the movement state.
//!
//! | Retail | Here | Does |
//! |---|---|---|
//! | `1e5bb0` | [`prepare`] | the header, flag word and vectors; then turns the body's velocity `+f4` about the block's up vector by the animation's yaw rate (`1cd6c0`) and sets flag `20` when the turn crosses the body's `+150` |
//! | `1e6120` | [`state1`] | the ground block: the crouch and seat bytes and the speeds of the throttle's direction |
//! | `1e6360` | [`state2`] | the air block: the air control and its limits |
//! | `1e67a0` | [`state3`] | the dead block |
//! | `1e67f0` | [`state5`] | the block of states 4 and 5 |
//! | `1e6850` | [`state6`] | the seat block |
//!
//! The animation and air builders carry scalar lanes into later calls.
//! The ground and move-input builders write only their output records.
//!
//! The one guest callee is the animation's root motion `1cd6c0`, a
//! [`Callout`]. Its two out pointers are retail's own stack slots below (and,
//! for the float, above) `entry`, the `ESP` retail would enter the builder
//! with. Each builder leaves `xmm3..xmm7` in `x` as retail does, for the
//! callees `dc5c0` calls afterwards.

use guest_layout::Off;
use guest_layout::entry::GuestCall;
use guest_layout::memory::{GuestMemory, MemFault};
use x87::abi::arith_op;

use super::state1::UnitRow;
use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::fields::Fields;
use crate::projectile_hit::fpu::Fpu;
use crate::scenery::AnimationBlock;
use crate::sse::Sse;
use crate::xmm::Xmm;

/// The guest functions.
pub mod callee {
    pub const PREPARE: u32 = 0x001e_5bb0;
    pub const STATE2: u32 = 0x001e_6360;
    pub const STATE3: u32 = 0x001e_67a0;
    pub const STATE5: u32 = 0x001e_67f0;
    pub const STATE6: u32 = 0x001e_6850;
    pub const ROOT_MOTION: u32 = 0x001c_d6c0;
}

/// The globals read.
mod at {
    pub const UNITS: u32 = 0x0051_e9b8;
    pub const TICK: u32 = 0x0051_0c54;
    pub const GAME_GLOBALS: u32 = 0x004e_034c;
    pub const ZERO_VECTOR: u32 = 0x0046_87a4;
    pub const UP_VECTOR: u32 = 0x0046_87b0;
    /// The yaw rate below which nothing turns.
    pub const SMALL_RATE: u32 = 0x0045_dbdc;
    pub const ONE: u32 = 0x0045_dbc0;
    pub const ZERO: u32 = 0x0045_dbd8;
    pub const FACING_MIN: u32 = 0x0045_dbbc;
    pub const FACING_AHEAD: u32 = 0x0045_e0dc;
    pub const PREPARE_SCALE: u32 = 0x0045_e528;
    pub const AIR_FLOOR: u32 = 0x0044_aed4;
    /// A debug byte: the air block's animation-driven control.
    pub const DEBUG_ROOT_MOTION: u32 = 0x0046_fcc4;
    /// A debug byte: the air block's test nudges.
    pub const DEBUG_NUDGE: u32 = 0x0051_e9bc;
    pub const NUDGE_SCALE: u32 = 0x0045_dc5c;
    pub const NUDGE_DOWN: u32 = 0x0045_dbcc;
}

const NONE: u32 = u32::MAX;

guest_layout::layout! {
    /// The movement out block (`0x150` bytes) the prepare `1e5bb0` fills and
    /// the finisher of the movement state completes; the fields of the
    /// state-specific parts are [`GroundBlock`], [`DeadBlock`],
    /// [`PursuitBlock`] and [`SeatBlock`], over the same bytes.
    pub struct MovementBlock: 0x150 {
        /// The movement state (`+3dc`) the block is for.
        KIND kind @ 0x00: u32,
        /// Set to 0 by the prepare and to 1 by each finisher.
        BUILT built @ 0x04: u8,
        /// The movement profile the caller passes ([`Profile`]).
        PROFILE profile @ 0x08: u32,
        /// Two words of the state record, from its `+8`.
        STATE_WORDS state_words @ 0x0c: [u32; 2],
        /// Flags: bit 0 the crouch byte, bits 1 to 4 the caller's bytes (`b2`,
        /// `b4`, `b8`, `b10`), bit 5 the turn crossed the body's forward
        /// vector, bit 6 the unit row's `+4` bit 1 clear.
        FLAGS flags @ 0x14: u32,
        /// The unit datum (`+b4`).
        UNIT unit @ 0x18: u32,
        /// The body's animation part.
        PART part @ 0x1c: u32,
        /// The throttle's scale.
        SCALE scale @ 0x20: f32,
        /// A word the caller passes.
        WORD24 word24 @ 0x24: u32,
        /// The scale again, the air finisher's.
        AIR_SCALE air_scale @ 0x28: u32,
        /// The throttle's direction.
        THROTTLE throttle @ 0xdc: [f32; 3],
        /// A vector the caller passes.
        VECTOR_E8 vector_e8 @ 0xe8: [u32; 3],
        /// The body's velocity (`+f4`), turned by the animation's yaw rate.
        VELOCITY velocity @ 0xf4: [f32; 3],
        /// The up vector the velocity turns about.
        UP up @ 0x100: [f32; 3],
        /// The forward vector.
        FORWARD forward @ 0x10c: [u32; 3],
        /// A vector the caller passes.
        VECTOR_118 vector_118 @ 0x118: [u32; 3],
        /// The look vector.
        LOOK look @ 0x124: [u32; 3],
        /// The game time record's `+4` word, as the caller passes it.
        TIME time @ 0x130: u32,
        /// The caller's import word.
        IMPORT import @ 0x134: f32,
        /// The animation's velocity scaled, then the finisher's wish
        /// velocity.
        WISH wish @ 0x138: [f32; 3],
        /// The finisher's ground (or air) speed.
        SPEED speed @ 0x144: f32,
        /// The finisher's second speed.
        SPEED_2 speed_2 @ 0x148: f32,
        /// The gaze word the caller passes.
        GAZE gaze @ 0x14c: u32,
    }
}

guest_layout::layout! {
    /// [`MovementBlock`] built for state 1 (ground).
    pub struct GroundBlock: 0x150 {
        /// The state record's `+2c`.
        WORD_2C word_2c @ 0x54: u32,
        /// The state record's `+34`, thirteen words.
        WORDS_34 words_34 @ 0x58: [u32; 13],
        /// The state record's `+74`.
        VECTOR_74 vector_74 @ 0x8c: [u32; 3],
        /// The finisher's scale.
        SCALE scale @ 0x98: u32,
        /// The velocity, then the forward vector.
        HEADING heading @ 0x9c: [u32; 3],
        /// The crouch byte.
        CROUCH crouch @ 0xa8: u8,
    }
}

guest_layout::layout! {
    /// [`MovementBlock`] built for state 3 (dead).
    pub struct DeadBlock: 0xba {
        /// The up vector: the state's, or the world's.
        UP up @ 0xac: [u32; 3],
        /// The first byte the caller passes.
        FIRST first @ 0xb8: u8,
        /// The flag byte the caller passes.
        FLAG flag @ 0xb9: u8,
    }
}

guest_layout::layout! {
    /// [`MovementBlock`] built for states 4 and 5.
    pub struct PursuitBlock: 0x54 {
        /// The velocity.
        VELOCITY velocity @ 0x2c: [u32; 3],
        /// The position.
        POSITION position @ 0x38: [u32; 3],
        /// The look vector.
        LOOK look @ 0x44: [u32; 3],
        /// The word the caller passes.
        WORD word @ 0x50: u32,
    }
}

guest_layout::layout! {
    /// [`MovementBlock`] built for state 6 (seat).
    pub struct SeatBlock: 0xdc {
        /// Whether the seat was found.
        FOUND found @ 0xbc: u8,
        /// The target point.
        TARGET target @ 0xc0: [u32; 3],
        /// The look vector.
        LOOK look @ 0xcc: [u32; 3],
        /// The distance.
        DISTANCE distance @ 0xd8: u32,
    }
}

guest_layout::layout! {
    /// The movement profile [`MovementBlock::PROFILE`] points at.
    pub struct Profile: 0x94 {
        /// Flags; bit 2 lets the ground finisher build the speeds.
        FLAGS flags @ 0x00: u32,
        /// The air acceleration along the throttle's first axis.
        AIR_ACCEL_X air_accel_x @ 0x78: f32,
        /// The air acceleration along its second and third axes.
        AIR_ACCEL_YZ air_accel_yz @ 0x7c: f32,
        /// The air speed with no throttle.
        AIR_SPEED_IDLE air_speed_idle @ 0x80: f32,
        /// The air speed at a full throttle.
        AIR_SPEED_FULL air_speed_full @ 0x84: f32,
        /// The boost: above zero, the blend takes it in.
        AIR_BOOST air_boost @ 0x90: f32,
    }
}

guest_layout::layout! {
    /// The ground speeds, the game globals' `+134` element.
    pub struct Speeds: 0x50 {
        /// The seat's forward speed.
        SEAT_AHEAD seat_ahead @ 0x24: f32,
        /// The base speeds, blended to the faster set by the forward speed.
        BASE_X_AHEAD base_x_ahead @ 0x2c: f32,
        BASE_X_BEHIND base_x_behind @ 0x30: f32,
        BASE_Y base_y @ 0x34: f32,
        BASE_SPEED base_speed @ 0x38: f32,
        BLEND_X_AHEAD blend_x_ahead @ 0x3c: f32,
        BLEND_X_BEHIND blend_x_behind @ 0x40: f32,
        BLEND_Y blend_y @ 0x44: f32,
        BLEND_SPEED blend_speed @ 0x48: f32,
        /// Copied to [`MovementBlock::SPEED_2`].
        SPEED_2 speed_2 @ 0x4c: u32,
    }
}

guest_layout::layout! {
    /// The movement state record (body `+3dc`), the prepare's `state_at`.
    pub struct StateRecord: 0x80 {
        /// The movement state.
        KIND kind @ 0x00: u8,
        /// Two words copied to [`MovementBlock::STATE_WORDS`].
        WORDS words @ 0x08: [u32; 2],
        /// The dead state's own up vector.
        UP up @ 0x10: [u32; 3],
        /// Zero: the dead block takes the world's up vector.
        NO_UP no_up @ 0x1d: u8,
        /// Copied to [`GroundBlock::WORD_2C`].
        WORD_2C word_2c @ 0x2c: u32,
        /// Copied to [`GroundBlock::WORDS_34`].
        WORDS_34 words_34 @ 0x34: [u32; 13],
        /// Copied to [`GroundBlock::VECTOR_74`].
        VECTOR_74 vector_74 @ 0x74: [u32; 3],
    }
}

/// `n` words from `from` to `to`, in order.
fn copy<H: GuestMem + ?Sized>(h: &mut H, from: u32, to: u32, n: u32) {
    for i in 0..n {
        let v = h.read_u32(from.wrapping_add(i * 4));
        h.write_u32(to.wrapping_add(i * 4), v);
    }
}

fn vec3<H: GuestMem + ?Sized>(h: &H, at: u32) -> [f32; 3] {
    [0, 4, 8].map(|o| h.f32_at(at.wrapping_add(o)))
}

fn put3<H: GuestMem + ?Sized>(h: &mut H, at: u32, v: [f32; 3]) {
    for (i, v) in (0..).zip(v) {
        h.put_f32(at.wrapping_add(i * 4), v);
    }
}

/// `1cd6c0 (eax: object, ebx: part, esi: vector, stack: rate)`; `ret 4`. It
/// writes both on every path.
async fn root_motion<H: Callout>(h: &mut H, x: &mut Xmm, what: &'static str, object: u32, part: u32, out: u32, [vector, rate]: [u32; 2]) {
    // Both callers carry the block in EDI through the animation call.
    let call = GuestCall::new(callee::ROOT_MOTION).eax(object).ebx(part).esi(vector).edi(out).args([rate]);
    let regs = h.call(what, x.pass(call, &[3, 4, 5, 6, 7])).await;
    x.adopt(&regs, &[3, 4, 5, 6, 7]);
}

/// The registers `1e5bb0` takes.
#[derive(Clone, Copy)]
pub struct PrepareRegs {
    /// `eax`: the body's animation part.
    pub part: u32,
    /// `ecx`: the body's movement state (`+3dc`).
    pub state_at: u32,
    /// `edx`: the unit datum (`+b4`).
    pub unit: u32,
    /// `edi`: the out block.
    pub out: u32,
    /// `xmm0`: the throttle's scale.
    pub scale: u32,
}

/// `1e5bb0`, the 21 stack words first first.
pub async fn prepare<H: Callout>(h: &mut H, entry: u32, x: &mut Xmm, r: PrepareRegs, args: &[u32; 21]) {
    let PrepareRegs { part, state_at, unit, out, scale } = r;
    let [object, flags_at, word24, crouch, special, turns, aim, b2, b4, b8, b10, time, import, v_dc, v_e8, v_f4, up, forward, v_118, look, gaze] = *args;
    h.enter(entry.wrapping_sub(0x24));
    let units = h.read_u32(h.read_u32(at::UNITS).wrapping_add(0x44));
    let row = units.wrapping_add((unit & 0xffff).wrapping_mul(160));
    let kind = u32::from(h.field(state_at, StateRecord::KIND));
    h.set_field(out, MovementBlock::KIND, kind);
    h.set_field(out, MovementBlock::UNIT, unit);
    h.set_field(out, MovementBlock::PROFILE, flags_at);
    copy(h, StateRecord::WORDS.at(state_at), MovementBlock::STATE_WORDS.at(out), 2);
    h.set_field(out, MovementBlock::WORD24, word24);
    h.set_field(out, MovementBlock::FLAGS, u32::from(crouch as u8 != 0));
    h.set_field(out, MovementBlock::PART, part);
    h.set_field(out, MovementBlock::SCALE, f32::from_bits(scale));
    let mut flags = u32::from(crouch as u8 != 0);
    for (byte, bit) in [(b2, 2), (b4, 4), (b8, 8), (b10, 0x10)] {
        flags = if byte as u8 != 0 { flags | bit } else { flags & !bit };
    }
    flags = if h.field(row, UnitRow::FLAGS) & 2 == 0 { flags | 0x40 } else { flags & !0x40 };
    h.set_field(out, MovementBlock::FLAGS, flags);
    h.set_field(out, MovementBlock::TIME, time);
    h.set_field(out, MovementBlock::IMPORT, f32::from_bits(import));
    for (from, to) in [
        (v_dc, MovementBlock::THROTTLE.at(out)),
        (v_e8, MovementBlock::VECTOR_E8.at(out)),
        (v_f4, MovementBlock::VELOCITY.at(out)),
        (up, MovementBlock::UP.at(out)),
        (v_118, MovementBlock::VECTOR_118.at(out)),
        (forward, MovementBlock::FORWARD.at(out)),
        (look, MovementBlock::LOOK.at(out)),
    ] {
        copy(h, from, to, 3);
    }
    h.set_field(out, MovementBlock::GAZE, gaze);
    let zero = h.read_u32(at::ZERO_VECTOR);
    let prepare_scale = h.read_u32(at::PREPARE_SCALE);
    copy(h, zero, MovementBlock::WISH.at(out), 3);
    h.set_field(out, MovementBlock::SPEED, f32::from_bits(prepare_scale));
    h.set_field(out, MovementBlock::SPEED_2, 0.0);
    h.set_field(out, MovementBlock::BUILT, 0);

    // No playing animation, or the aim bit: the block stands.
    if h.field(part, AnimationBlock::STATE) == NONE
        || h.field(part, AnimationBlock::TAG) == NONE
        || h.field(part, AnimationBlock::INDEX) == 0xffff
        || aim as u8 != 0
    {
        return;
    }

    // The animation's velocity and yaw rate.
    let motion = entry.wrapping_sub(0x18);
    let rate_at = entry.wrapping_add(0x10);
    root_motion(h, x, "movement prepare root motion 1cd6c0", object, part, out, [motion, rate_at]).await;
    let rate = h.read_u32(rate_at);
    let scale = h.field(out, MovementBlock::SCALE);
    let v = vec3(h, motion);
    for (i, v) in (0..).zip(v) {
        x.r[1] = v;
        x.mul(1, scale);
        h.set_element(out, MovementBlock::WISH, i, x.r[1]);
    }
    if h.f32_at(at::SMALL_RATE) > f32::from_bits(rate).abs() {
        return;
    }

    // `v` turns about the up vector `a` (`+100`) by the rate times the tick.
    let ahead = MovementBlock::VELOCITY.at(out);
    let v = vec3(h, ahead);
    let a = MovementBlock::UP.at(out);
    let mut f = Fpu::new();
    let tick = h.read_u32(at::TICK);
    f.ld(rate);
    f.op_mem(arith_op::MUL, h.read_u32(tick.wrapping_add(4)));
    f.ld_st(0);
    f.sin();
    x.r[5] = v[1];
    x.r[4] = h.f32_at(a.wrapping_add(8));
    x.r[6] = v[2];
    x.r[0] = x.r[5];
    x.mul(0, h.f32_at(a.wrapping_add(4)));
    x.r[1] = x.r[6];
    x.mul(1, h.f32_at(a.wrapping_add(8)));
    x.add(0, x.r[1]);
    x.r[1] = v[0];
    x.r[2] = x.r[1];
    x.mul(2, h.f32_at(a));
    x.add(0, x.r[2]);
    x.r[2] = h.f32_at(at::ONE);
    x.mul(4, x.r[1]);
    x.r[7] = x.r[5];
    x.mul(7, h.f32_at(a));
    let sin = f32::from_bits(f.store(true));
    f.cos();
    let cos = f32::from_bits(f.store(true));
    x.r[3] = cos;
    x.sub(2, x.r[3]);
    x.mul(0, x.r[2]);
    x.r[2] = x.r[6];
    x.mul(2, h.f32_at(a));
    x.sub(2, x.r[4]);
    x.r[4] = h.f32_at(a.wrapping_add(4));
    x.mul(4, x.r[1]);
    x.mul(1, x.r[3]);
    x.sub(4, x.r[7]);
    x.r[3] = x.r[0];
    x.mul(3, h.f32_at(a));
    x.add(1, x.r[3]);
    x.r[3] = x.r[5];
    x.mul(3, h.f32_at(a.wrapping_add(8)));
    x.r[7] = x.r[6];
    x.mul(7, h.f32_at(a.wrapping_add(4)));
    x.sub(3, x.r[7]);
    x.r[7] = sin;
    x.mul(3, x.r[7]);
    x.sub(1, x.r[3]);
    x.r[3] = h.f32_at(a.wrapping_add(4));
    x.mul(2, x.r[7]);
    let turned_x = x.r[1];
    x.r[1] = cos;
    x.mul(3, x.r[0]);
    x.mul(5, x.r[1]);
    x.add(3, x.r[5]);
    x.sub(3, x.r[2]);
    x.r[2] = h.f32_at(a.wrapping_add(8));
    x.mul(2, x.r[0]);
    x.mul(6, x.r[1]);
    x.add(2, x.r[6]);
    x.mul(4, x.r[7]);
    x.sub(2, x.r[4]);
    let turned = [turned_x, x.r[3], x.r[2]];

    // Without the turn and special-part bytes the turned vector is taken.
    if turns as u8 == 0 || special as u8 == 0 {
        put3(h, ahead, turned);
        return;
    }
    let b = forward;
    let b_at = |o: u32| b.wrapping_add(o);
    let w = |o: u32| ahead.wrapping_add(o);
    x.r[0] = h.f32_at(w(4));
    x.mul(0, h.f32_at(b_at(4)));
    x.r[1] = h.f32_at(w(8));
    x.mul(1, h.f32_at(b_at(8)));
    x.add(0, x.r[1]);
    x.r[1] = h.f32_at(b_at(0));
    x.mul(1, h.f32_at(w(0)));
    x.add(0, x.r[1]);
    let facing = x.r[0];
    if !x.cmp(facing, h.f32_at(at::FACING_MIN)).ja() {
        put3(h, ahead, turned);
        return;
    }
    // `c` = the old vector across `b`; `d` = the turned one across `b`.
    x.r[0] = h.f32_at(w(8));
    x.r[1] = h.f32_at(b_at(8));
    x.mul(1, h.f32_at(w(4)));
    x.mul(0, h.f32_at(b_at(4)));
    x.r[4] = h.f32_at(w(0));
    x.mul(4, h.f32_at(b_at(8)));
    x.r[5] = h.f32_at(b_at(0));
    x.mul(5, h.f32_at(w(4)));
    x.r[7] = h.f32_at(b_at(8));
    x.mul(7, turned_x);
    x.sub(0, x.r[1]);
    x.r[1] = h.f32_at(w(8));
    x.mul(1, h.f32_at(b_at(0)));
    x.sub(4, x.r[1]);
    x.r[1] = h.f32_at(w(0));
    x.mul(1, h.f32_at(b_at(4)));
    x.sub(5, x.r[1]);
    x.r[1] = h.f32_at(b_at(8));
    x.mul(1, x.r[3]);
    x.r[6] = x.r[2];
    x.mul(6, h.f32_at(b_at(4)));
    x.sub(6, x.r[1]);
    x.r[1] = h.f32_at(b_at(0));
    x.mul(1, x.r[2]);
    x.sub(7, x.r[1]);
    x.r[1] = h.f32_at(b_at(0));
    x.mul(1, x.r[3]);
    let b_x_turned_y = x.r[1];
    x.r[1] = h.f32_at(b_at(4));
    x.mul(1, turned_x);
    let d_y = x.r[7];
    x.r[7] = b_x_turned_y;
    x.sub(7, x.r[1]);
    let d_z = x.r[7];
    x.r[1] = facing;
    let ahead_enough = x.cmp(x.r[1], h.f32_at(at::FACING_AHEAD)).ja();
    let mut crosses = false;
    if ahead_enough {
        x.mul(3, h.f32_at(b_at(4)));
        x.r[1] = h.f32_at(b_at(0));
        x.mul(1, turned_x);
        x.add(1, x.r[3]);
        x.r[3] = h.f32_at(b_at(8));
        x.mul(3, x.r[2]);
        x.r[2] = facing;
        x.add(1, x.r[3]);
        crosses = x.cmp(x.r[2], x.r[1]).ja();
    }
    x.r[1] = h.f32_at(a.wrapping_add(8));
    x.r[2] = h.f32_at(a.wrapping_add(4));
    x.mul(2, x.r[4]);
    x.mul(1, x.r[5]);
    x.add(1, x.r[2]);
    x.r[2] = h.f32_at(a);
    x.mul(2, x.r[0]);
    x.r[0] = h.f32_at(a.wrapping_add(8));
    x.mul(0, d_z);
    x.add(1, x.r[2]);
    x.r[2] = h.f32_at(a.wrapping_add(4));
    x.mul(2, d_y);
    x.add(0, x.r[2]);
    x.r[2] = h.f32_at(a);
    x.mul(2, x.r[6]);
    x.add(0, x.r[2]);
    x.mul(1, x.r[0]);
    x.r[0] = 0.0;
    // The turn carried the vector over `b` (or past it): it is `b` itself.
    if x.cmp(x.r[0], x.r[1]).jae() || crosses {
        copy(h, b, ahead, 3);
        let flags = h.field(out, MovementBlock::FLAGS);
        h.set_field(out, MovementBlock::FLAGS, flags | 0x20);
    } else {
        put3(h, ahead, turned);
    }
}

/// Inputs to the ground-state movement record.
pub struct GroundInput {
    pub special: bool,
    pub seated: bool,
    pub crouch: u8,
    pub scale: f32,
    pub forward_speed: f32,
}

/// Complete a ground-state update datum from the movement state and profile.
pub fn state1<H: GuestMem + ?Sized>(h: &mut H, out: u32, state_at: u32, input: GroundInput) {
    copy(h, StateRecord::WORD_2C.at(state_at), GroundBlock::WORD_2C.at(out), 1);
    copy(h, StateRecord::WORDS_34.at(state_at), GroundBlock::WORDS_34.at(out), 13);
    copy(h, StateRecord::VECTOR_74.at(state_at), GroundBlock::VECTOR_74.at(out), 3);
    h.set_field(out, GroundBlock::CROUCH, input.crouch);
    copy(h, MovementBlock::VELOCITY.at(out), GroundBlock::HEADING.at(out), 3);
    let flags = h.field(out, MovementBlock::FLAGS);
    h.set_field(out, GroundBlock::SCALE, input.scale.to_bits());
    h.set_field(out, MovementBlock::BUILT, 1);
    let profile = h.field(out, MovementBlock::PROFILE);
    if h.field(profile, Profile::FLAGS) & 4 == 0 || input.special {
        if flags & 0xc == 0 {
            let floor = h.f32_at(at::AIR_FLOOR);
            h.set_field(out, MovementBlock::SPEED, floor);
        }
        return;
    }
    let speeds = h.read_u32(h.read_u32(at::GAME_GLOBALS).wrapping_add(0x134));
    let speed = |h: &H, f: Off<f32>| h.field(speeds, f);
    let mut sse = Sse::new();
    let [mut x, mut y, z] = vec3(h, MovementBlock::THROTTLE.at(out));
    let zz = sse.mul(z, z);
    let yy = sse.mul(y, y);
    let xx = sse.mul(x, x);
    let zy = sse.add(zz, yy);
    let length = sse.add(zy, xx);
    let one = h.f32_at(at::ONE);
    if sse.above(length, one) {
        let mut f = Fpu::new();
        f.ld(length.to_bits());
        f.sqrt();
        f.op_mem(arith_op::DIVR, one.to_bits());
        f.ld(x.to_bits());
        f.op_st(arith_op::MUL, 0, 1);
        x = f32::from_bits(f.store(true));
        f.op_mem(arith_op::MUL, y.to_bits());
        y = f32::from_bits(f.store(true));
    }
    let forwards = sse.above(x, 0.0);
    let blend = if flags & 4 == 0 { input.forward_speed } else { 0.0 };
    let base_weight = sse.sub(one, blend);
    let (base_x, blend_x) = if forwards {
        (Speeds::BASE_X_AHEAD, Speeds::BLEND_X_AHEAD)
    } else {
        (Speeds::BASE_X_BEHIND, Speeds::BLEND_X_BEHIND)
    };
    let x_base = sse.mul(speed(h, base_x), base_weight);
    let x_blend = sse.mul(speed(h, blend_x), blend);
    let wish_x = sse.add(x_base, x_blend);
    let y_base = sse.mul(speed(h, Speeds::BASE_Y), base_weight);
    let y_blend = sse.mul(speed(h, Speeds::BLEND_Y), blend);
    let wish_y = sse.add(y_base, y_blend);
    h.set_element(out, MovementBlock::WISH, 0, wish_x);
    h.set_element(out, MovementBlock::WISH, 1, wish_y);
    h.set_element(out, MovementBlock::WISH, 2, 0.0);
    let speed_base = sse.mul(speed(h, Speeds::BASE_SPEED), base_weight);
    let speed_blend = sse.mul(speed(h, Speeds::BLEND_SPEED), blend);
    h.set_field(out, MovementBlock::SPEED, sse.add(speed_base, speed_blend));
    copy(h, Speeds::SPEED_2.at(speeds), MovementBlock::SPEED_2.at(out), 1);
    if input.seated {
        h.set_element(out, MovementBlock::WISH, 0, if forwards { speed(h, Speeds::SEAT_AHEAD) } else { 0.0 });
        h.set_element(out, MovementBlock::WISH, 1, 0.0);
    }
    for (axis, component) in (0u32..).zip([x, y]) {
        let wish = h.element(out, MovementBlock::WISH, axis);
        h.set_element(out, MovementBlock::WISH, axis, sse.mul(wish, component));
    }
    copy(h, MovementBlock::FORWARD.at(out), GroundBlock::HEADING.at(out), 3);
}

/// Inputs to the move record shared by biped physics and creature post-update.
pub struct MoveInput {
    pub profile: u32,
    pub component: u32,
    pub early_mover: u32,
    pub flags: [bool; 5],
    pub position: u32,
    pub direction: u32,
    pub throttle: u32,
}

/// Initialize the move record. The state and vectors are read by address so
/// callers can use their existing object fields and scratch vectors.
pub fn initialize_move(
    mem: &mut dyn GuestMemory,
    out: u32,
    state: u32,
    input: MoveInput,
) -> Result<(), MemFault> {
    let at = |offset| out.wrapping_add(offset);
    let first = mem.u32(state.wrapping_add(8))?;
    mem.write(at(4), &first.to_le_bytes())?;
    let second = mem.u32(state.wrapping_add(12))?;
    mem.write(at(8), &second.to_le_bytes())?;
    mem.write(at(0xc), &input.early_mover.to_le_bytes())?;
    let kind = u32::from(mem.u8(state)?);
    mem.write(out, &input.profile.to_le_bytes())?;
    mem.write(at(0x40), &input.component.to_le_bytes())?;
    mem.write(at(0x10), &kind.to_le_bytes())?;
    mem.write(at(0x14), &[0])?;
    let flags = input.flags.into_iter().enumerate().fold(0u32, |bits, (i, flag)| bits | (u32::from(flag) << i));
    mem.write(at(0x18), &flags.to_le_bytes())?;
    for (destination, source) in [(0x1c, input.position), (0x28, input.direction), (0x34, input.throttle)] {
        for offset in [0u32, 4, 8] {
            let word = mem.u32(source.wrapping_add(offset))?;
            mem.write(at(destination + offset), &word.to_le_bytes())?;
        }
    }
    Ok(())
}

/// `1e6360 (edi: out, xmm0, stack: object, air blend)`; `ret 8`.
pub async fn state2<H: Callout>(h: &mut H, entry: u32, x: &mut Xmm, out: u32, scale: u32, object: u32, blend: u32) {
    h.enter(entry.wrapping_sub(0x34));
    h.set_field(out, MovementBlock::AIR_SCALE, scale);
    h.set_field(out, MovementBlock::BUILT, 1);
    let profile = h.field(out, MovementBlock::PROFILE);
    x.r[3] = h.f32_at(at::ONE);
    // The throttle's length, clamped to one (also when unordered), summed
    // in x87's 53-bit mode.
    let [vx, vy, vz] = vec3(h, MovementBlock::THROTTLE.at(out)).map(f64::from);
    let length = ((vx * vx + vy * vy) + vz * vz).sqrt();
    x.r[0] = if f64::from(x.r[3]) > length { length as f32 } else { x.r[3] };
    let air = |h: &H, f: Off<f32>| h.field(profile, f);
    x.r[1] = air(h, Profile::AIR_BOOST);
    x.r[4] = 0.0;
    let has_boost = x.cmp(x.r[1], x.r[4]).ja();
    x.r[2] = x.r[3];
    x.sub(2, x.r[0]);
    x.r[0] = x.r[3];
    if has_boost {
        x.r[1] = f32::from_bits(blend);
        if x.r[1] == x.r[3] {
            x.r[0] = air(h, Profile::AIR_BOOST);
        } else if x.cmp(x.r[1], x.r[4]).ja() {
            x.r[0] = air(h, Profile::AIR_BOOST);
            x.sub(0, x.r[3]);
            x.mul(0, x.r[1]);
            x.add(0, x.r[3]);
        }
    }
    x.r[1] = h.field(out, MovementBlock::IMPORT);
    x.r[5] = air(h, Profile::AIR_SPEED_FULL);
    x.r[4] = air(h, Profile::AIR_ACCEL_X);
    x.mul(4, h.field(out, MovementBlock::SCALE));
    x.mul(1, x.r[0]);
    x.r[0] = air(h, Profile::AIR_ACCEL_YZ);
    x.mul(0, h.field(out, MovementBlock::SCALE));
    let root_driven = h.read_u8(at::DEBUG_ROOT_MOTION) != 0;
    x.mul(0, x.r[1]);
    x.r[6] = x.r[0];
    x.r[7] = x.r[0];
    x.r[0] = x.r[3];
    x.sub(0, x.r[2]);
    x.mul(0, air(h, Profile::AIR_SPEED_IDLE));
    x.mul(5, x.r[2]);
    x.add(0, x.r[5]);
    x.mul(0, h.field(out, MovementBlock::SCALE));
    x.mul(0, x.r[1]);
    h.set_field(out, MovementBlock::SPEED, x.r[0]);
    h.set_field(out, MovementBlock::SPEED_2, x.r[0]);
    x.r[0] = h.element(out, MovementBlock::THROTTLE, 0);
    x.mul(4, x.r[1]);
    x.mul(0, x.r[4]);
    h.set_element(out, MovementBlock::WISH, 0, x.r[0]);
    x.r[0] = h.element(out, MovementBlock::THROTTLE, 1);
    x.mul(0, x.r[6]);
    h.set_element(out, MovementBlock::WISH, 1, x.r[0]);
    x.r[0] = h.element(out, MovementBlock::THROTTLE, 2);
    x.mul(0, x.r[7]);
    let accel = [x.r[4], x.r[6], x.r[7]];
    h.set_element(out, MovementBlock::WISH, 2, x.r[0]);

    if root_driven {
        let motion = entry.wrapping_sub(0x24);
        let part = h.field(out, MovementBlock::PART);
        root_motion(h, x, "movement state 2 root motion 1cd6c0", object, part, out, [motion, entry.wrapping_add(8)]).await;
        x.r[0] = h.field(out, MovementBlock::SCALE);
        let [mx, my, mz] = vec3(h, motion);
        (x.r[5], x.r[6], x.r[4]) = (my, mz, mx);
        x.mul(5, x.r[0]);
        x.mul(6, x.r[0]);
        x.mul(4, x.r[0]);
        let add = [x.r[4], x.r[5], x.r[6]];
        // The motion's direction: the throttle loses its part along it.
        (x.r[2], x.r[1], x.r[3]) = (x.r[6], x.r[5], x.r[4]);
        x.r[0] = x.r[2];
        x.mul(0, x.r[2]);
        x.r[3] = x.r[1];
        x.mul(3, x.r[1]);
        x.add(0, x.r[3]);
        x.r[3] = add[0];
        x.r[7] = x.r[3];
        x.mul(7, x.r[3]);
        x.add(0, x.r[7]);
        let length_squared = x.r[0];
        if length_squared != h.f32_at(at::ZERO) {
            x.r[0] = f32::from_bits(sim_core::det::rsqrt(length_squared.to_bits()));
            x.r[7] = x.r[0];
            x.mul(7, x.r[3]);
            x.r[3] = x.r[7];
            x.mul(1, x.r[0]);
            x.mul(2, x.r[0]);
        }
        x.r[7] = h.element(out, MovementBlock::WISH, 2);
        x.r[0] = h.element(out, MovementBlock::WISH, 1);
        x.mul(0, x.r[1]);
        x.mul(7, x.r[2]);
        x.add(7, x.r[0]);
        x.r[0] = x.r[3];
        x.mul(0, h.element(out, MovementBlock::WISH, 0));
        x.add(7, x.r[0]);
        x.r[0] = 0.0;
        x.sub(0, x.r[7]);
        x.r[7] = x.r[0];
        x.mul(1, x.r[0]);
        x.mul(7, x.r[3]);
        x.add(7, h.element(out, MovementBlock::WISH, 0));
        x.r[3] = h.f32_at(at::ONE);
        h.set_element(out, MovementBlock::WISH, 0, x.r[7]);
        x.add(1, h.element(out, MovementBlock::WISH, 1));
        x.mul(2, x.r[0]);
        h.set_element(out, MovementBlock::WISH, 1, x.r[1]);
        x.add(2, h.element(out, MovementBlock::WISH, 2));
        h.set_element(out, MovementBlock::WISH, 2, x.r[2]);
        x.r[0] = x.r[7];
        x.r[7] = accel[2];
        x.add(0, add[0]);
        x.r[4] = accel[0];
        h.set_element(out, MovementBlock::WISH, 0, x.r[0]);
        x.r[0] = h.element(out, MovementBlock::WISH, 1);
        x.add(0, x.r[5]);
        h.set_element(out, MovementBlock::WISH, 1, x.r[0]);
        x.r[0] = h.element(out, MovementBlock::WISH, 2);
        x.add(0, x.r[6]);
        x.r[6] = accel[1];
        h.set_element(out, MovementBlock::WISH, 2, x.r[0]);
    }

    // The debug nudges: seven bits of the tick times the unit datum.
    let nudging = h.read_u8(at::DEBUG_NUDGE) != 0;
    x.r[0] = 0.0;
    if !nudging {
        return;
    }
    let tick = h.read_u32(at::TICK);
    let bits = h.read_u32(tick.wrapping_add(8)).wrapping_mul(h.field(out, MovementBlock::UNIT));
    let set = |n: u32| bits & (1 << n) != 0;
    let down = h.f32_at(at::NUDGE_DOWN);
    let low = h.f32_at(at::FACING_MIN);
    let pick = |n: u32, other: f32, one: f32| if set(n) { one } else { other };
    let one = x.r[3];
    x.r[0] = down;
    x.r[2] = pick(0, 0.0, one);
    x.r[5] = pick(1, 0.0, one);
    let third = pick(2, 0.0, one);
    x.r[1] = pick(3, down, one);
    x.mul(1, x.r[2]);
    x.r[2] = x.r[1];
    x.r[1] = pick(4, down, one);
    x.mul(1, x.r[5]);
    let second = x.r[1];
    x.r[0] = pick(5, down, one);
    x.mul(0, third);
    x.r[5] = x.r[0];
    x.r[1] = pick(6, low, one);
    x.mul(1, x.r[2]);
    x.r[2] = pick(7, low, one);
    x.mul(2, second);
    x.r[0] = pick(8, low, one);
    x.r[3] = h.f32_at(at::NUDGE_SCALE);
    x.mul(1, x.r[3]);
    x.mul(1, x.r[4]);
    x.add(1, h.element(out, MovementBlock::WISH, 0));
    h.set_element(out, MovementBlock::WISH, 0, x.r[1]);
    x.r[1] = h.element(out, MovementBlock::WISH, 1);
    x.mul(2, x.r[3]);
    x.mul(0, x.r[5]);
    x.mul(2, x.r[6]);
    x.add(1, x.r[2]);
    h.set_element(out, MovementBlock::WISH, 1, x.r[1]);
    x.r[1] = h.element(out, MovementBlock::WISH, 2);
    x.mul(0, x.r[3]);
    x.mul(0, x.r[7]);
    x.add(1, x.r[0]);
    h.set_element(out, MovementBlock::WISH, 2, x.r[1]);
}

/// `1e67a0 (eax: state, ecx: out, stack: byte, byte)`; `ret 8`.
pub fn state3<H: GuestMem + ?Sized>(h: &mut H, state_at: u32, out: u32, first: u32, flag: u32) {
    let from = if h.field(state_at, StateRecord::NO_UP) == 0 { h.read_u32(at::UP_VECTOR) } else { StateRecord::UP.at(state_at) };
    copy(h, from, DeadBlock::UP.at(out), 3);
    h.set_field(out, DeadBlock::FIRST, first as u8);
    h.set_field(out, DeadBlock::FLAG, flag as u8);
    h.set_field(out, MovementBlock::BUILT, 1);
}

/// `1e67f0 (eax: out, ecx: look, edx: position, stack: word, velocity)`;
/// `ret 8`.
pub fn state5<H: GuestMem + ?Sized>(h: &mut H, out: u32, look: u32, position: u32, word: u32, velocity: u32) {
    h.set_field(out, PursuitBlock::WORD, word);
    copy(h, velocity, PursuitBlock::VELOCITY.at(out), 3);
    copy(h, position, PursuitBlock::POSITION.at(out), 3);
    copy(h, look, PursuitBlock::LOOK.at(out), 3);
    h.set_field(out, MovementBlock::BUILT, 1);
}

/// `1e6850 (eax: out, ecx: look, edx: found, xmm0: distance, stack: target)`;
/// `ret 4`.
pub fn state6<H: GuestMem + ?Sized>(h: &mut H, out: u32, look: u32, found: u32, distance: u32, target: u32) {
    h.set_field(out, SeatBlock::FOUND, found as u8);
    copy(h, target, SeatBlock::TARGET.at(out), 3);
    copy(h, look, SeatBlock::LOOK.at(out), 3);
    h.set_field(out, SeatBlock::DISTANCE, distance);
    h.set_field(out, MovementBlock::BUILT, 1);
}
