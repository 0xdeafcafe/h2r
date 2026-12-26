//! The biped's movement input `dc5c0` as a typed kernel
//! (docs/engine/sim-objects/object-update-bodies-units.md, "Slice 7a bodies"), written
//! from `h2 disasm`: the movement decisions are Rust, and every guest callee
//! stays one [`Callout`] with the registers and stack arguments retail sets.
//!
//! `dc5c0 (stack: object, out)`; `ret 8`. It gathers the unit's look and
//! aim vectors and the body's flags, builds the movement block in
//! `out` with the prepare `1e5bb0`, then finishes it by the body's movement
//! state (`+3dc`, a jump table over 1 to 6). The prepare and the finishers
//! are [`super::movement_block`]:
//!
//! | State | Does |
//! |---|---|
//! | 1 | `1e6120` with the tick over the definition's `+214`, scaled by the crouch byte `+39d` |
//! | 2 | `1e6360` with the body's `+2c4` and `+3a0` |
//! | 3 | `1e67a0` with the byte `+34b` |
//! | 6 | the vehicle-seat aim: a sweep (`1697c0`, twice) from the unit's position toward the seat's target, the clearance `df5f0`, then `1e6850` |
//! | 4, 5 | `e59e0` (the kernel [`super::movement_callees::vectors`]), `1d0870` and `1cd510` into `1e67f0` (both entries of retail's table are `dd051`) |
//!
//! Any other state indexes past retail's table into code; it is a named gap.
//!
//! The frame is retail's, kept in guest memory below the entry's `ESP`
//! ([`Frame`]): a callee handed a pointer into it (the vectors, the sweep
//! record) reads and writes it, and the dwords retail loads from
//! byte-written slots keep the bytes it left. `sp` below is retail's `ESP`
//! after the prologue (`sub esp, 0xfc` and four pushes), so a retail
//! `[esp + x]` with no pushes pending is `sp + x`. State 6 reuses slots:
//! a slot has one name per use.

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, ObjectHeader, Off};
use sim_tags::character_shapes::{ShapeBlock, character_shape};
use sim_tags::generated::layout::Bipd;
use x87::abi::arith_op;

use super::movement_block::{self, PrepareRegs};
use crate::callout::Callout;
use crate::damage::guest::{ONE, ZERO};
use crate::fields::{Fields, kind_part};
use crate::kinds::biped::BipedPart;
use crate::object_core::{ObjectCore, header_address, header_data, header_offset};
use crate::projectile_hit::fpu::Fpu;
use crate::unit_part::UnitPart;
use crate::xmm::Xmm;

/// Bytes of the frame below the entry's `ESP`: the locals, the four saved
/// registers and the return address.
pub const FRAME_BYTES: u32 = 0x10c;
/// Retail's `ESP` at the entry of `1e5bb0` and `1e6360`, below `sp`: their
/// stack words and the return address.
const PREPARE_ARGS: u32 = 21 * 4 + 4;
const STATE2_ARGS: u32 = 2 * 4 + 4;

/// The guest functions.
pub mod callee {
    /// `b9dd0`: an object's position into `esi`.
    pub const POSITION: u32 = 0x000b_9dd0;
    /// `baf80`: the root object of `ecx`.
    pub const TARGET_ROOT: u32 = 0x000b_af80;
    /// `ba1d0`: an object's basis vector into `ecx`.
    pub const TARGET_BASIS: u32 = 0x000b_a1d0;
    /// `183670`: whether one physics record sights another; fills two
    /// points and a distance.
    pub const IN_SIGHT: u32 = 0x0018_3670;
    /// `e5d50`: the sight's frame toward the target.
    pub const SIGHT_FRAME: u32 = 0x000e_5d50;
    /// `1697c0`: sweeps the world along a vector into a sweep record.
    pub const SWEEP: u32 = 0x0016_97c0;
    /// `df5f0`: the seat's reach and floor.
    pub const SEAT_CLEARANCE: u32 = 0x000d_f5f0;
    /// `df380`: the seat's aim point.
    pub const SEAT_AIM: u32 = 0x000d_f380;
    /// `d1210`: the object's import fraction in `xmm0`.
    pub const IMPORT_FRACTION: u32 = 0x000d_1210;
    /// `30bf0`: normalises the vector at `eax`; `xmm0` is its length.
    pub const NORMALIZE: u32 = 0x0003_0bf0;
    /// `11d090`: a reference vector from `ecx` into `edx`.
    pub const REFERENCE: u32 = 0x0011_d090;
    /// `1d0870`: a physics record's velocity into `edi`.
    pub const BODY_VELOCITY: u32 = 0x001d_0870;
    /// `1cd510`: a physics component of `ecx`; `eax` points at its word.
    pub const COMPONENT: u32 = 0x001c_d510;
    /// `1e96a0`: the difficulty's scale for a stack index, in `xmm0`.
    pub const DIFFICULTY_SCALE: u32 = 0x001e_96a0;
}
use callee as a;

/// The globals and image constants the input reads.
pub mod global {
    /// The object table's pointer; rows of 12 bytes at `[+44]`.
    pub const OBJECTS: u32 = guest_layout::points::OBJECTS.base;
    /// The physics records' pointer: rows of `0xa0` bytes at `[+44]`.
    pub const PHYSICS_RECORDS: u32 = 0x0051_e9b8;
    /// The game time's pointer.
    pub const CLOCK: u32 = 0x0051_e9c4;
    /// The zero vector's pointer.
    pub const ZERO_VECTOR: u32 = 0x0046_87a4;
    /// The game mode's record: `+8` the mode, `+132` its difficulty word.
    pub const MODE_RECORD: u32 = 0x004e_6948;
    /// The game globals' pointer; `[+134]` holds the crouch gate's scale.
    pub const GAME_GLOBALS: u32 = 0x004e_034c;
    /// The game clock's pointer; `+4` is seconds per tick.
    pub const TICK: u32 = 0x0051_0c54;
    /// Added to a negative integer loaded as unsigned.
    pub const NEGATIVE_FIX: u32 = 0x0045_dbb8;
    /// The remainder's scale in the random draw.
    pub const RANDOM_SCALE: u32 = 0x0045_e534;
    /// The first sweep's reach along the direction.
    pub const SWEEP_REACH: u32 = 0x0044_5634;
    /// The first sweep's fraction kept short of the hit.
    pub const SWEEP_FRACTION: u32 = 0x0045_dc84;
    /// The second sweep's clearance.
    pub const SWEEP_CLEARANCE: u32 = 0x0045_dc1c;
    /// The seat floor's scale against the seat's reach.
    pub const CLEARANCE_SCALE: u32 = 0x0045_dc0c;
    /// The clearance's factor.
    pub const CLEARANCE_BASE: u32 = 0x0045_dbbc;
    /// The default reach along the facing when no target is found.
    pub const SIGHT_REACH: u32 = 0x0044_ae90;
}
use global as at;

/// The sweep's flags.
const SWEEP_FLAGS: u32 = 0x0480_8c2d;
const NONE: u32 = u32::MAX;

/// The physics record's view pointer (`+70`); its `+40` the view, whose
/// `+40` byte says it has none and `+3c` points at the seat (its `+40` the
/// look vector).
const PHYSICS_VIEW: u32 = 0x70;
/// The animation manager's current animation name (`+7c` of it).
const ANIMATION_NAME: u32 = 0x7c;
/// The animation manager's mode word (`+70` of it).
const ANIMATION_MODE: u32 = 0x70;
/// Definition `+bc`: the unit's flags; bit 11 takes the facing from the
/// body's forward.
const UNIT_FLAGS: Off<u32> = Off::new(0xbc);
/// Definition `+1f0`: the biped's flags; bit 6 turns on the random draw.
const BIPED_FLAGS: Off<u32> = Off::new(0x1f0);
/// Body `+3f9`: non-zero keeps the default reach off.
const NO_DEFAULT_REACH: Off<u8> = Off::new(0x3f9);
/// Body `+434`: the default reach, stored when no target is found.
const DEFAULT_REACH: Off<f32> = Off::new(0x434);
/// Body `+444`: the record [`callee::SIGHT_FRAME`] fills.
const SIGHT_RECORD: Off<u32> = Off::new(0x444);

guest_layout::layout! {
    /// The input's frame (`sp`, retail's `ESP` after the prologue).
    pub struct Frame: 0x10c {
        /// A flag bit retail stores and tests from memory: the definition's
        /// facing bit, the crouch gate bit, the draw bit, the gaze bit.
        FLAG flag @ 0x13: u8,
        /// State 6: whether a target or the default reach was found.
        FOUND found @ 0x13: u8,
        /// The definition.
        DEFINITION definition @ 0x14: u32,
        /// State 6: the clearance handed to the finisher.
        CLEARANCE clearance @ 0x14: f32,
        /// State 6: this body's position, the sweeps' start and where they
        /// leave it.
        SEAT_POSITION seat_position @ 0x18: [f32; 3],
        /// Physics flags bit 6, a prepare word (its upper bytes as left).
        PHYSICS_BIT6 physics_bit6 @ 0x24: u8,
        /// The object index modulo `0x89` the draw converts.
        REMAINDER remainder @ 0x24: u32,
        /// State 6: the target's body.
        TARGET_BODY target_body @ 0x24: u32,
        /// State 6: the seat's reach [`callee::SEAT_CLEARANCE`] answers.
        SEAT_REACH seat_reach @ 0x24: f32,
        /// Whether the animation is one of two special ones, a prepare word.
        SPECIAL_PART special_part @ 0x28: u8,
        /// The difficulty scale, then the random draw.
        DRAW draw @ 0x28: u32,
        /// States 4, 5: the physics record's velocity.
        VELOCITY velocity @ 0x2c: [f32; 3],
        /// State 6: the sighted target's point.
        TARGET_POINT target_point @ 0x2c: [f32; 3],
        /// State 6: this body's forward, then the first sweep's vector.
        SWEEP_DIRECTION sweep_direction @ 0x2c: [f32; 3],
        /// Whether the animation is the crouch gate's.
        SPECIAL_A special_a @ 0x38: u8,
        /// State 6: the horizontal distance to the target.
        DISTANCE distance @ 0x38: u32,
        /// The look vector.
        LOOK look @ 0x3c: [f32; 3],
        /// State 6: the position lifted to the seat's height.
        LIFTED lifted @ 0x48: [f32; 3],
        /// State 6: the sighting point.
        SIGHT_FROM sight_from @ 0x54: [f32; 3],
        /// State 6: the reference's vector, then where the first sweep
        /// stopped (the second sweep's start).
        SWEEP_MID sweep_mid @ 0x54: [f32; 3],
        /// The object's offset in the object table.
        HEADER_OFFSET header_offset @ 0x60: u32,
        /// State 6: the seat's floor [`callee::SEAT_CLEARANCE`] answers.
        SEAT_FLOOR seat_floor @ 0x60: f32,
        /// State 6: the sight's direction; the normalised vector from the
        /// position to the lifted one.
        DIRECTION direction @ 0x64: [f32; 3],
        /// The aim byte's address.
        AIM aim @ 0x70: u32,
        /// The aim byte's bit 2.
        AIM_BIT aim_bit @ 0x70: u8,
        /// The object's position.
        POSITION position @ 0x74: [f32; 3],
        /// The facing: the body's forward or its `+168`.
        FACING facing @ 0x80: [f32; 3],
        /// State 6: the aim point the finisher takes.
        AIM_POINT aim_point @ 0x8c: [f32; 3],
        /// The import scale.
        SCALE scale @ 0x98: f32,
        /// The gaze: a shape list's address, or zero.
        GAZE gaze @ 0x9c: u32,
        /// Physics flags bit 8, a prepare word.
        PHYSICS_BIT8 physics_bit8 @ 0xa0: u8,
        /// The biped's falling bit (`flags` bit 1), a prepare word.
        FALLING falling @ 0xa4: u8,
        /// The body's physics record.
        PHYSICS physics @ 0xa8: u32,
        /// The game time.
        TIME time @ 0xac: u32,
        /// State 6: the sweeps' record ([`SweepRecord`]).
        SWEEP sweep @ 0xb0: [u32; 10],
    }
}

guest_layout::layout! {
    /// The record [`callee::SWEEP`] fills, in [`Frame`].
    pub struct SweepRecord: 0x28 {
        /// Where along the vector it hit.
        FRACTION fraction @ 0x04: f32,
        /// The hit point.
        POINT point @ 0x08: [f32; 3],
        /// A word set to all ones before the sweeps.
        MARK mark @ 0x24: u16,
    }
}

/// Float `k` of the three-float field `f` of the structure at `base`.
fn component(base: u32, f: Off<[f32; 3]>, k: u32) -> u32 {
    f.at(base).wrapping_add(4 * k)
}

/// `dc5c0 (object, out)`.
#[allow(clippy::too_many_lines)]
pub async fn movement_input<H: Callout>(h: &mut H, entry: u32, object: u32, out: u32) {
    let sp = entry.wrapping_sub(FRAME_BYTES);
    h.enter(sp);
    let mut x = Xmm::new();
    let mut f = Fpu::new();

    // A guest call keeping `xmm3..xmm7` as retail's callee leaves them.
    macro_rules! call {
        ($what:expr, $c:expr) => {{
            let c = x.pass($c, &[3, 4, 5, 6, 7]);
            let r = h.call($what, c).await;
            x.adopt(&r, &[3, 4, 5, 6, 7]);
            r
        }};
    }
    // Three words from `from` to `to`.
    macro_rules! copy3 {
        ($from:expr, $to:expr) => {{
            let (from, to) = ($from, $to);
            for i in 0..3 {
                let v = h.read_u32(from.wrapping_add(i * 4));
                h.write_u32(to.wrapping_add(i * 4), v);
            }
        }};
    }
    // The body and its definition.
    let header = h.header(Datum(object));
    h.set_field(sp, Frame::HEADER_OFFSET, header_offset(object));
    let body = h.read_u32(ObjectHeader::BODY.at(header));
    let tag = h.read_u32(ObjectCore::DEFINITION.at(body));
    let def = h.definition(tag);
    h.set_field(sp, Frame::DEFINITION, def);
    // The animation manager (body `+12a`), the physics record (`+b4`, 160
    // bytes apiece) and the aim byte pointer.
    let animation = body.wrapping_add(h.field(body, ObjectCore::ANIMATION_MANAGER) as i32 as u32);
    let special_a = h.read_u32(animation.wrapping_add(ANIMATION_NAME)) == 0x0e00_00c2;
    let physics_records = h.read_u32(h.read_u32(at::PHYSICS_RECORDS).wrapping_add(0x44));
    let physics = physics_records.wrapping_add((h.field(body, ObjectCore::PHYSICS) & 0xffff).wrapping_mul(160));
    h.set_field(sp, Frame::PHYSICS, physics);
    let aim = body.wrapping_add(h.field(kind_part(body), UnitPart::CHANNELS_OFFSET) as i32 as u32);
    h.set_field(sp, Frame::AIM, aim);
    h.set_field(sp, Frame::SPECIAL_A, u8::from(special_a));
    h.set_field(sp, Frame::GAZE, 0);
    x.r[6] = h.f32_at(ONE);
    x.r[5] = x.r[6];
    call!("movement position b9dd0", GuestCall::new(a::POSITION).eax(object).ebx(body).esi(Frame::POSITION.at(sp)).edi(physics));

    // The look vector: the physics record view's seat, or zero.
    let view = h.read_u32(h.read_u32(physics.wrapping_add(PHYSICS_VIEW)).wrapping_add(0x40));
    if h.read_u8(view.wrapping_add(0x40)) == 0 {
        let q = h.read_u32(view.wrapping_add(0x3c));
        copy3!(q.wrapping_add(0x40), Frame::LOOK.at(sp));
    } else {
        copy3!(h.read_u32(at::ZERO_VECTOR), Frame::LOOK.at(sp));
    }

    // The second vector: the body's `+70`, or `+168` when the definition's
    // `+bc` bit 11 is clear.
    let bit = ((h.field(def, UNIT_FLAGS) >> 11) & 1) as u8;
    h.set_field(sp, Frame::FLAG, bit);
    copy3!(body.wrapping_add(if bit != 0 { 0x70 } else { 0x168 }), Frame::FACING.at(sp));

    // The scale (`xmm5`): zero under word `+34c` of 1; else, in state 1 with
    // the gate bit set, the crouch gate's product; then (flags bit 6 of the
    // definition's `+1f0` set) a draw keyed on the object.
    if h.field(kind_part(body), BipedPart::LANDING_KIND) == 1 {
        x.r[5] = 0.0;
    } else {
        if h.field(kind_part(body), BipedPart::STATE) == 1 {
            let b = ((h.field(def, Bipd::PHYSICS_FLAGS) >> 2) & 1) as u8;
            h.set_field(sp, Frame::FLAG, b);
            if b != 0 && h.field(sp, Frame::SPECIAL_A) == 0 {
                let globals = h.read_u32(at::GAME_GLOBALS);
                let g = h.read_u32(globals.wrapping_add(0x134));
                // `dfa60` (`movement_callees::crouch_gate`) leaves the gate in `xmm0`.
                super::movement_callees::crouch_gate(h, sp.wrapping_sub(4), object, &mut x).await;
                x.r[1] = h.f32_at(UnitPart::TIMED_VALUE.at(kind_part(body)));
                x.mul(1, h.f32_at(g.wrapping_add(0x78)));
                x.r[5] = h.f32_at(ONE);
                x.r[6] = h.f32_at(ONE);
                let t = x.r[1];
                x.sub(5, t);
                let m = x.r[0];
                x.mul(5, m);
            }
        }
        let b = ((h.field(def, BIPED_FLAGS) >> 6) & 1) as u8;
        h.set_field(sp, Frame::FLAG, b);
        if b != 0 && h.field(kind_part(body), UnitPart::CONTROL_ANIMATION) == 0 {
            let mode = h.read_u32(at::MODE_RECORD);
            let ecx = if h.read_u32(mode.wrapping_add(8)) == 1 { h.read_u16(mode.wrapping_add(0x132)) as i16 as i32 as u32 } else { 1 };
            let r = call!("movement difficulty 1e96a0", GuestCall::new(a::DIFFICULTY_SCALE).ecx(ecx).args([8]));
            let rem = object % 0x89;
            h.set_field(sp, Frame::DRAW, r.xmm0 as u32);
            h.set_field(sp, Frame::REMAINDER, rem);
            f.ld_int(rem as i32);
            if (rem as i32) < 0 {
                f.op_mem(arith_op::ADD, h.read_u32(at::NEGATIVE_FIX));
            }
            f.op_mem(arith_op::MUL, h.read_u32(at::RANDOM_SCALE));
            f.op_mem(arith_op::MUL, h.field(sp, Frame::DRAW));
            f.op_mem(arith_op::ADD, h.read_u32(ONE));
            let v = f.store(true);
            h.set_field(sp, Frame::DRAW, v);
            x.r[5] = f32::from_bits(v);
        }
    }

    // The gaze: the definition's seat reach, when the body's `+148` bit 0 is
    // clear and `+134` bit 23 set.
    let flags = h.field(kind_part(body), UnitPart::CONTROL_FLAGS);
    if flags & 1 == 0 {
        let b = ((h.field(kind_part(body), UnitPart::FLAGS) >> 23) & 1) as u8;
        h.set_field(sp, Frame::FLAG, b);
        if b != 0 {
            let count = h.field(def, Bipd::PILL_SHAPES_COUNT);
            let shape = character_shape(count, 0);
            let base = match shape.block {
                ShapeBlock::Pills => h.field(def, Bipd::PILL_SHAPES),
                ShapeBlock::Spheres => h.field(def, Bipd::SPHERE_SHAPES),
            };
            h.set_field(sp, Frame::GAZE, shape.in_block(base));
        }
    }
    // The import scale `+98` (flags bit 11).
    if flags & 0x800 != 0 {
        let r = call!("movement import fraction d1210", GuestCall::new(a::IMPORT_FRACTION).eax(object).esi(def).edi(object));
        x.r[0] = f32::from_bits(r.xmm0 as u32);
        x.r[1] = h.field(def, Bipd::BOOST_PEAK_POWER);
        let one = x.r[6];
        x.sub(1, one);
        let m = x.r[1];
        x.mul(0, m);
        x.add(0, one);
        h.set_field(sp, Frame::SCALE, x.r[0]);
    } else {
        h.set_field(sp, Frame::SCALE, x.r[6]);
    }

    // The special-animation byte (`+7c` of the animation), the clock, the flag bits.
    let name = h.read_u32(animation.wrapping_add(ANIMATION_NAME));
    h.set_field(sp, Frame::SPECIAL_PART, u8::from(name == 0x0900_000e || name == 0x0a00_000f));
    let time = h.read_u32(h.read_u32(at::CLOCK));
    let b348 = (h.field(kind_part(body), BipedPart::FLAGS) >> 1) & 1;
    let w = h.read_u16(ObjectCore::PHYSICS_FLAGS.at(body));
    h.set_field(sp, Frame::TIME, time);
    h.set_field(sp, Frame::FALLING, b348);
    h.set_field(sp, Frame::PHYSICS_BIT8, ((w >> 8) & 1) as u8);
    let aim_bit = (h.read_u8(h.field(sp, Frame::AIM)) >> 2) & 1;
    h.set_field(sp, Frame::PHYSICS_BIT6, ((w as u8) >> 6) & 1);
    h.set_field(sp, Frame::AIM_BIT, aim_bit);

    // The prepare: 21 stack words, first first.
    let gate = u32::from(super::post::landing_at(h, h.body(guest_layout::Datum(object))));
    let flags3 = (h.field(kind_part(body), UnitPart::CONTROL_FLAGS) >> 3) & 0xffff_ff01;
    let args = [
        object,
        Bipd::PHYSICS_FLAGS.at(def),
        9,
        h.read_u32(Frame::PHYSICS_BIT6.at(sp)),
        h.read_u32(Frame::SPECIAL_PART.at(sp)),
        flags3,
        h.field(sp, Frame::AIM),
        h.read_u32(Frame::PHYSICS_BIT8.at(sp)),
        gate,
        h.read_u32(Frame::FALLING.at(sp)),
        (UnitPart::THROTTLE.at(kind_part(body)) & !0xff) | u32::from(h.field(kind_part(body), BipedPart::TIMER_COUNTER) != 0),
        h.field(sp, Frame::TIME),
        h.read_u32(Frame::SCALE.at(sp)),
        UnitPart::THROTTLE.at(kind_part(body)),
        Frame::POSITION.at(sp),
        ObjectCore::FORWARD.at(body),
        ObjectCore::UP.at(body),
        UnitPart::DESIRED_FACING.at(kind_part(body)),
        Frame::FACING.at(sp),
        Frame::LOOK.at(sp),
        h.field(sp, Frame::GAZE),
    ];
    let state_at = BipedPart::STATE.at(kind_part(body));
    let regs = PrepareRegs { part: animation, state_at, unit: h.field(body, ObjectCore::PHYSICS), out, scale: x.r[5].to_bits() };
    movement_block::prepare(h, sp.wrapping_sub(PREPARE_ARGS), &mut x, regs, &args).await;

    match h.read_u8(state_at) {
        1 => {
            let tick = h.f32_at(h.read_u32(at::TICK).wrapping_add(4));
            x.r[0] = tick;
            x.div(0, h.field(def, Bipd::STUN_DURATION));
            x.r[1] = f32::from(h.field(kind_part(body), BipedPart::TIMER_COUNTER));
            let m = x.r[1];
            x.mul(0, m);
            let crouch = u32::from(h.field(kind_part(body), BipedPart::FLAGS) >> 7);
            let seat = u32::from(h.read_u32(animation.wrapping_add(ANIMATION_MODE)) == 0x0600_0085);
            let input = movement_block::GroundInput {
                special: h.read_u8(Frame::SPECIAL_A.at(sp)) != 0,
                seated: seat != 0,
                crouch: crouch as u8,
                scale: x.r[0],
                forward_speed: h.f32_at(UnitPart::CROUCH.at(kind_part(body))),
            };
            movement_block::state1(h, out, state_at, input);
        }
        2 => {
            let scale = h.read_u32(BipedPart::STATE2_SCALE.at(kind_part(body)));
            let blend = h.read_u32(UnitPart::CROUCH.at(kind_part(body)));
            movement_block::state2(h, sp.wrapping_sub(STATE2_ARGS), &mut x, out, scale, object, blend).await;
        }
        3 => {
            let flag = u32::from(h.field(kind_part(body), BipedPart::STATE3_FLAG) != 0);
            movement_block::state3(h, state_at, out, 1, flag);
        }
        6 => seat_aim(h, &mut x, &mut f, sp, object, out, body, def).await,
        4 | 5 => {
            super::movement_callees::vectors(h, sp.wrapping_sub(4), object, Frame::LOOK.at(sp), Frame::POSITION.at(sp), &mut x).await;
            let ecx = h.field(sp, Frame::PHYSICS);
            call!("movement body velocity 1d0870", GuestCall::new(a::BODY_VELOCITY).eax(0).ecx(ecx).edi(Frame::VELOCITY.at(sp)));
            let r = call!("movement component 1cd510", GuestCall::new(a::COMPONENT).eax(Frame::PHYSICS_BIT8.at(sp)).ecx(animation));
            let word = h.read_u32(r.eax);
            movement_block::state5(h, out, Frame::LOOK.at(sp), Frame::POSITION.at(sp), word, Frame::VELOCITY.at(sp));
        }
        other => {
            logging::gap!(
                (),
                "movement input dc5c0: state {other} indexes past retail's jump table (object {object:#010x}); nothing is asked of the physics"
            );
        }
    }
}

/// State 6 (`dca7a`): the seat's aim. The target is the body's `+390`; the
/// output position `8c` starts as the position `74`, and the look vector as
/// the zero vector. When the target is a biped in state 2 that `183670`
/// sights, the position is swept toward it and the output's height lowered
/// by the clearance; `1e6850` takes the result.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
async fn seat_aim<H: Callout>(h: &mut H, x: &mut Xmm, f: &mut Fpu, sp: u32, object: u32, out: u32, body: u32, def: u32) {
    macro_rules! call {
        ($what:expr, $c:expr) => {{
            let c = x.pass($c, &[3, 4, 5, 6, 7]);
            let r = h.call($what, c).await;
            x.adopt(&r, &[3, 4, 5, 6, 7]);
            r
        }};
    }
    macro_rules! copy3 {
        ($from:expr, $to:expr) => {{
            let (from, to) = ($from, $to);
            for i in 0..3 {
                let v = h.read_u32(from.wrapping_add(i * 4));
                h.write_u32(to.wrapping_add(i * 4), v);
            }
        }};
    }
    let _ = def;
    let target = h.field(kind_part(body), BipedPart::SEAT_TARGET);
    copy3!(Frame::POSITION.at(sp), Frame::AIM_POINT.at(sp));
    copy3!(h.read_u32(at::ZERO_VECTOR), Frame::LOOK.at(sp));
    h.set_field(sp, Frame::FOUND, 0);
    h.set_field(sp, Frame::CLEARANCE, 0.0);

    // The target's body, when it has a unit (`+b4` not none); else no target.
    let table = header_data(h);
    let mut aimed = false;
    if target != NONE {
        let root = call!("movement target root baf80", GuestCall::new(a::TARGET_ROOT).ecx(target).ebx(body)).eax;
        let tb = h.read_u32(ObjectHeader::BODY.at(header_address(table, root)));
        h.set_field(sp, Frame::TARGET_BODY, tb);
        if h.field(tb, ObjectCore::PHYSICS) != NONE {
            aimed = true;
            call!("movement target position b9dd0", GuestCall::new(a::POSITION).eax(target).esi(Frame::AIM_POINT.at(sp)).ebx(body));
            call!("movement target basis ba1d0", GuestCall::new(a::TARGET_BASIS).eax(root).ecx(Frame::LOOK.at(sp)).args([0]));
            let sighted = call!(
                "movement in sight 183670",
                GuestCall::new(a::IN_SIGHT)
                    .eax(h.field(body, ObjectCore::PHYSICS))
                    .ecx(h.field(tb, ObjectCore::PHYSICS))
                    .ebx(body)
                    .args([Frame::SIGHT_FROM.at(sp), Frame::TARGET_POINT.at(sp), Frame::CLEARANCE.at(sp)])
            );
            if sighted.eax as u8 != 0 {
                call!(
                    "movement sight frame e5d50",
                    GuestCall::new(a::SIGHT_FRAME)
                        .eax(object)
                        .ebx(body)
                        .esi(Frame::AIM_POINT.at(sp))
                        .edi(target)
                        .args([h.field(kind_part(body), BipedPart::SEAT_TARGET), SIGHT_RECORD.at(body), Frame::DIRECTION.at(sp)])
                );
                // The horizontal distance, kept above the epsilon.
                f.ld(h.read_u32(Frame::TARGET_POINT.at(sp)));
                f.op_mem(arith_op::SUB, h.read_u32(Frame::SIGHT_FROM.at(sp)));
                f.ld(h.read_u32(component(sp, Frame::TARGET_POINT, 1)));
                f.op_mem(arith_op::SUB, h.read_u32(component(sp, Frame::SIGHT_FROM, 1)));
                f.ld_st(1);
                f.op_pop(arith_op::MUL, 2);
                f.ld_st(0);
                f.op_st(arith_op::MUL, 0, 1);
                f.op_pop(arith_op::ADD, 2);
                f.xch(1);
                f.sqrt();
                f.store_st(1, true);
                let d = f.store(true);
                h.set_field(sp, Frame::DISTANCE, d);
                f.ld(h.read_u32(ZERO));
                f.ld(d);
                let above = f.above();
                f.drop_top();
                h.write_u32(Frame::CLEARANCE.at(sp), if above { d } else { 0 });
                h.set_field(sp, Frame::FOUND, 1);
            }
        }
    }
    // The target's header must be a biped (type 0) in state 2.
    let mut reach = false;
    if aimed {
        let th = header_address(table, target);
        let kind = h.read_u8(ObjectHeader::KIND.at(th));
        if (1u32 << (kind & 31)) & 1 != 0 {
            let tb = h.read_u32(ObjectHeader::BODY.at(th));
            reach = h.field(kind_part(tb), BipedPart::STATE) == 2;
        }
    }
    if reach {
        sweep_toward(h, x, f, sp, object, out, body).await;
    }

    // `f7f`: nothing found, and the body's `+3f9` byte clear: the default
    // reach along the second vector.
    if h.field(sp, Frame::FOUND) == 0 && h.field(body, NO_DEFAULT_REACH) == 0 {
        let zero = h.read_u32(at::ZERO_VECTOR);
        let c = h.f32_at(at::SIGHT_REACH);
        x.r[1] = h.f32_at(Frame::FACING.at(sp));
        x.mul(1, c);
        x.add(1, h.f32_at(Frame::POSITION.at(sp)));
        h.put_f32(Frame::AIM_POINT.at(sp), x.r[1]);
        x.r[1] = h.f32_at(component(sp, Frame::FACING, 1));
        x.mul(1, c);
        x.add(1, h.f32_at(component(sp, Frame::POSITION, 1)));
        h.put_f32(component(sp, Frame::AIM_POINT, 1), x.r[1]);
        x.r[1] = h.f32_at(component(sp, Frame::FACING, 2));
        h.put_f32(DEFAULT_REACH.at(body), c);
        x.mul(1, c);
        x.add(1, h.f32_at(component(sp, Frame::POSITION, 2)));
        h.set_field(sp, Frame::CLEARANCE, c);
        copy3!(zero, Frame::LOOK.at(sp));
        h.put_f32(component(sp, Frame::AIM_POINT, 2), x.r[1]);
        h.set_field(sp, Frame::FOUND, 1);
    }
    let found = h.field(sp, Frame::FOUND);
    movement_block::state6(h, out, Frame::LOOK.at(sp), u32::from(found), h.read_u32(Frame::CLEARANCE.at(sp)), Frame::AIM_POINT.at(sp));
}

/// `dcbe8` to `dcf76`: the sight's two sweeps from the unit's position
/// toward the target, then the output's height by the seat clearance.
#[allow(clippy::too_many_lines)]
async fn sweep_toward<H: Callout>(h: &mut H, x: &mut Xmm, _f: &mut Fpu, sp: u32, object: u32, out: u32, body: u32) {
    macro_rules! call {
        ($what:expr, $c:expr) => {{
            let c = x.pass($c, &[3, 4, 5, 6, 7]);
            let r = h.call($what, c).await;
            x.adopt(&r, &[3, 4, 5, 6, 7]);
            r
        }};
    }
    macro_rules! copy3 {
        ($from:expr, $to:expr) => {{
            let (from, to) = ($from, $to);
            for i in 0..3 {
                let v = h.read_u32(from.wrapping_add(i * 4));
                h.write_u32(to.wrapping_add(i * 4), v);
            }
        }};
    }
    let table = header_data(h);
    let sweep = Frame::SWEEP.at(sp);
    // This object's body and definition, read again through the header.
    let own = h.read_u32(ObjectHeader::BODY.at(table.wrapping_add(h.field(sp, Frame::HEADER_OFFSET))));
    let def2 = h.definition(h.read_u32(ObjectCore::DEFINITION.at(own)));
    call!("movement own position b9dd0", GuestCall::new(a::POSITION).eax(object).esi(Frame::SEAT_POSITION.at(sp)).ebx(body).edi(own));
    let forced = super::post::crouch_at(h, h.body(guest_layout::Datum(object))).is_some();
    x.r[1] = 0.0;
    if !forced {
        x.r[1] = h.field(kind_part(own), UnitPart::CROUCH);
    }
    // The position's height lifted by the definition's blend of `+218` and
    // `+21c` over the body's `+a0`.
    x.r[0] = h.f32_at(ONE);
    x.r[2] = h.field(def2, Bipd::CROUCHING_CAMERA_HEIGHT);
    let (ecx, edx) = (h.read_u32(Frame::SEAT_POSITION.at(sp)), h.read_u32(component(sp, Frame::SEAT_POSITION, 1)));
    let t = x.r[1];
    x.sub(0, t);
    x.mul(0, h.field(def2, Bipd::STANDING_CAMERA_HEIGHT));
    x.mul(2, t);
    let m = x.r[2];
    x.add(0, m);
    x.mul(0, h.field(own, ObjectCore::SCALE));
    x.add(0, h.f32_at(component(sp, Frame::SEAT_POSITION, 2)));
    h.put_f32(component(sp, Frame::SEAT_POSITION, 2), x.r[0]);
    let eax = h.read_u32(component(sp, Frame::SEAT_POSITION, 2));
    h.write_u32(Frame::LIFTED.at(sp), ecx);
    h.write_u32(component(sp, Frame::LIFTED, 1), edx);
    h.write_u32(component(sp, Frame::LIFTED, 2), eax);
    copy3!(UnitPart::AIM.at(kind_part(own)), Frame::SWEEP_DIRECTION.at(sp));
    h.set_field(sweep, SweepRecord::MARK, 0xffff);
    // `11d090` leaves `edx` (the out vector) alone: `df380`'s last word.
    call!("movement reference 11d090", GuestCall::new(a::REFERENCE).ecx(Frame::SWEEP_DIRECTION.at(sp)).edx(Frame::SWEEP_MID.at(sp)).ebx(body).esi(object));
    call!("movement seat aim df380", GuestCall::new(a::SEAT_AIM).eax(object).args([Frame::LIFTED.at(sp), Frame::SWEEP_DIRECTION.at(sp), Frame::SWEEP_MID.at(sp)]));
    // The direction from the position to the lifted one, normalised.
    for i in 0..3 {
        x.r[0] = h.f32_at(component(sp, Frame::LIFTED, i));
        x.sub(0, h.f32_at(component(sp, Frame::SEAT_POSITION, i)));
        h.put_f32(component(sp, Frame::DIRECTION, i), x.r[0]);
    }
    let length = f32::from_bits(call!("movement normalise 30bf0", GuestCall::new(a::NORMALIZE).eax(Frame::DIRECTION.at(sp))).xmm0 as u32);
    if x.cmp(length, h.f32_at(ZERO)).ja() {
        let k = h.f32_at(at::SWEEP_REACH);
        for i in 0..3 {
            x.r[1] = h.f32_at(component(sp, Frame::DIRECTION, i));
            x.mul(1, k);
            h.put_f32(component(sp, Frame::SWEEP_DIRECTION, i), x.r[1]);
        }
        let hit = call!(
            "movement sweep 1697c0",
            GuestCall::new(a::SWEEP).ebx(body).args([SWEEP_FLAGS, Frame::SEAT_POSITION.at(sp), Frame::SWEEP_DIRECTION.at(sp), NONE, NONE, sweep])
        )
        .eax as u8
            != 0;
        if hit {
            x.r[0] = h.field(sweep, SweepRecord::FRACTION);
            x.mul(0, h.f32_at(at::SWEEP_FRACTION));
            for i in 0..3 {
                x.r[1] = h.f32_at(component(sp, Frame::SWEEP_DIRECTION, i));
                let m = x.r[0];
                x.mul(1, m);
                x.add(1, h.f32_at(component(sp, Frame::SEAT_POSITION, i)));
                h.put_f32(component(sp, Frame::SWEEP_MID, i), x.r[1]);
            }
        } else {
            copy3!(SweepRecord::POINT.at(sweep), Frame::SWEEP_MID.at(sp));
        }
        let hit = call!(
            "movement second sweep 1697c0",
            GuestCall::new(a::SWEEP).ebx(body).args([SWEEP_FLAGS, Frame::SWEEP_MID.at(sp), Frame::DIRECTION.at(sp), NONE, NONE, sweep])
        )
        .eax as u8
            != 0;
        let mut moved = false;
        if hit {
            // Registers as retail holds them.
            x.r[1] = h.f32_at(Frame::SWEEP_MID.at(sp));
            x.r[2] = h.f32_at(SweepRecord::POINT.at(sweep));
            x.r[6] = h.f32_at(component(sp, Frame::SWEEP_MID, 1));
            x.r[7] = h.f32_at(component(sp, Frame::SWEEP_MID, 2));
            x.r[4] = h.f32_at(Frame::LIFTED.at(sp));
            x.r[3] = h.f32_at(component(sweep, SweepRecord::POINT, 1));
            x.r[0] = h.f32_at(component(sweep, SweepRecord::POINT, 2));
            x.r[5] = h.f32_at(component(sp, Frame::LIFTED, 1));
            let (e, y, z) = (x.r[1], x.r[6], x.r[7]);
            x.sub(2, e);
            x.sub(4, e);
            x.r[1] = h.f32_at(component(sp, Frame::LIFTED, 2));
            x.sub(1, z);
            x.sub(0, z);
            x.r[7] = h.f32_at(component(sp, Frame::DIRECTION, 1));
            x.sub(3, y);
            x.sub(5, y);
            x.r[6] = h.f32_at(component(sp, Frame::DIRECTION, 2));
            let (f7, f6) = (x.r[7], x.r[6]);
            x.mul(0, f6);
            x.mul(3, f7);
            let m = x.r[3];
            x.add(0, m);
            x.r[3] = h.f32_at(Frame::DIRECTION.at(sp));
            x.mul(1, f6);
            let f3 = x.r[3];
            x.mul(2, f3);
            let m = x.r[2];
            x.add(0, m);
            x.r[2] = h.f32_at(at::SWEEP_CLEARANCE);
            x.mul(5, f7);
            let m = x.r[5];
            x.add(1, m);
            x.mul(4, f3);
            let m = x.r[4];
            x.add(1, m);
            let eps = x.r[2];
            x.add(1, eps);
            if x.cmp(x.r[1], x.r[0]).ja() {
                moved = true;
                x.r[0] = h.f32_at(SweepRecord::POINT.at(sweep));
                x.mul(3, eps);
                let m = x.r[3];
                x.sub(0, m);
                h.put_f32(Frame::SEAT_POSITION.at(sp), x.r[0]);
                x.r[0] = h.f32_at(component(sweep, SweepRecord::POINT, 1));
                x.mul(7, eps);
                let m = x.r[7];
                x.sub(0, m);
                h.put_f32(component(sp, Frame::SEAT_POSITION, 1), x.r[0]);
                x.r[0] = h.f32_at(component(sweep, SweepRecord::POINT, 2));
                x.mul(6, eps);
                let m = x.r[6];
                x.sub(0, m);
                h.put_f32(component(sp, Frame::SEAT_POSITION, 2), x.r[0]);
            }
        }
        if !moved {
            copy3!(Frame::LIFTED.at(sp), Frame::SEAT_POSITION.at(sp));
        }
    }
    // The clearance: the output's height lowered by the larger of the
    // seat's reach and its floor.
    call!(
        "movement seat clearance df5f0",
        GuestCall::new(a::SEAT_CLEARANCE).eax(h.field(kind_part(body), BipedPart::SEAT_TARGET)).ecx(Frame::SWEEP_DIRECTION.at(sp)).ebx(body).args([Frame::SEAT_REACH.at(sp), Frame::SEAT_FLOOR.at(sp)])
    );
    x.r[0] = h.field(sp, Frame::SEAT_FLOOR);
    x.mul(0, h.f32_at(at::CLEARANCE_SCALE));
    x.r[1] = h.field(sp, Frame::SEAT_REACH);
    if !x.cmp(x.r[0], x.r[1]).ja() {
        x.r[0] = x.r[1];
    }
    x.mul(0, h.f32_at(at::CLEARANCE_BASE));
    x.r[1] = h.f32_at(component(sp, Frame::SEAT_POSITION, 2));
    x.sub(1, h.f32_at(out.wrapping_add(0xf0)));
    x.add(0, h.f32_at(component(sp, Frame::SWEEP_DIRECTION, 2)));
    let m = x.r[1];
    x.sub(0, m);
    x.r[1] = h.f32_at(component(sp, Frame::AIM_POINT, 2));
    let m = x.r[0];
    x.sub(1, m);
    h.put_f32(component(sp, Frame::AIM_POINT, 2), x.r[1]);
}
