//! The biped's movement step `e24f0` as a typed kernel
//! (docs/engine/sim-objects/object-update-bodies-units.md, "Slice 7a bodies"), written
//! from `h2 disasm`: the decisions are Rust, and every guest callee stays one
//! [`Callout`] with the registers and stack arguments retail sets.
//!
//! `e24f0 (stack: object, record, out)`; `ret 0xc`; `al` is whether the step
//! ran (the early exit keeps the byte `ddfb0` answered; the full step
//! answers 1). The record is the update's three-word request, `out` the
//! movement output block `dc5c0` filled. The step runs in this order:
//!
//! | Part | Does |
//! |---|---|
//! | gate | `ddfb0` (a landed or held unit); with the body's `+c1` bit 0 set the settle `b9b90`; a body set to idle with the part's and the aim's bits gives up here |
//! | physics | `1e55d0` over the out block into a frame block; its vectors go to the body `+70`, `+7c` and the out block `+f4`; `1e5af0` and `e2e90` take the movement state and the record |
//! | step word | the record's `+4` word of `0400000c` with the body's `+34a` byte of 1: the `+3a8` counter against the tick, the part's animation word through `1cb970` and `1ce1e0`; the answer of `dd300` goes to `+3a9` |
//! | part | the part's links and the body's state byte (`+3dc`): the aim vectors by `141710`, `1427f0` and `1cd8a0`, or `1cdb00` |
//! | state | the block's flag bit 2 picks `e6f90` or the state 6 gates, then `e5930`; the crouch counter `+3aa` walks to zero |
//! | request | the body's `+134` bit 23 follows the flags (`1c3770`); with the crouch forced, the counter is set from the definition's `+268` and `+26c` |
//! | pose | by the body's `+c0` bit 6: the output position and velocity handed to `1c4b00`, or a position integrated from the block's vector, its bounds, `b87b0`, `b58c0`, `1c4a80`, `b8600` and `bba20` |
//! | tail | the body's `+3a4` ramp: down, or up to 1, by the body's `+148` flags |
//!
//! The frame is retail's, kept in guest memory below the entry's `ESP`
//! ([`Frame`]): a callee handed a pointer into it (the block, the vectors,
//! the word `1cb970` answers) reads and writes it. `sp` below is retail's
//! `ESP` after the prologue (`sub esp, 0xd0` and four pushes), so a retail
//! `[esp + x]` with no pushes pending is `sp + x`.

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};
use sim_tags::generated::layout::Bipd;

use super::post::{crouch_at, landing_at};
use crate::biped_leaves::{KindIds, animation_kind};
use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ONE, SMALL, ZERO};
use crate::fields::{Fields, kind_part};
use crate::kinds::biped::{BipedPart, LATCH};
use crate::object_core::{ObjectCore, header_offset, slot_body};
use crate::scenery::AnimationBlock;
use crate::unit_part::UnitPart;
use crate::xmm::Xmm;

/// Bytes of the frame below the entry's `ESP`: `0xd0` of locals, the four
/// saved registers.
pub const FRAME_BYTES: u32 = 0xe0;

/// The guest functions the step calls (those the other biped kernels also
/// call are named there: `b9b90`, `1c3770`, `1c4b00`,
/// `bba20`, `b58c0`, `1e5af0`).
pub mod callee {
    /// `b9b90`: settles a held body with the early mover latched.
    pub const SETTLE: u32 = 0x000b_9b90;
    /// `1e55d0`: the character physics over the out block into
    /// [`super::PhysicsBlock`].
    pub const PHYSICS: u32 = 0x001e_55d0;
    /// `1e5af0`: turns the out block by the body's forward and up.
    pub const MOVE_VECTORS: u32 = 0x001e_5af0;
    /// `b75a0`: takes the block's vector (states 4 and 5).
    pub const BLOCK_VECTOR: u32 = 0x000b_75a0;
    /// `1cb970`: finds an animation by key into `esi`.
    pub const ANIMATION_FIND: u32 = 0x001c_b970;
    /// `1ce1e0`: starts the animation found.
    pub const ANIMATION_START: u32 = 0x001c_e1e0;
    /// `141710`: a matrix from the body's up and forward into `ecx`.
    pub const AIM_CROSS: u32 = 0x0014_1710;
    /// `1427f0`: a point (`eax`) through the matrix (`ecx`) into `edx`.
    pub const AIM_BASIS: u32 = 0x0014_27f0;
    /// `1cd8a0`: hands the transformed point to the animation manager.
    pub const AIM_APPLY: u32 = 0x001c_d8a0;
    /// `1cdb00`: hands the throttle to the animation manager.
    pub const PART_APPLY: u32 = 0x001c_db00;
    /// `e6f90`: state 4's finish.
    pub const STATE4_FINISH: u32 = 0x000e_6f90;
    /// `e5930`: the movement state's timer.
    pub const STATE_TIMER: u32 = 0x000e_5930;
    /// `1c3770`: asks for the unit's crouch request.
    pub const REQUEST: u32 = 0x001c_3770;
    /// `dd7d0`: the crouch rate, in `xmm0`.
    pub const CROUCH_RATE: u32 = 0x000d_d7d0;
    /// `b87b0`: checks the object's pose before the position is stored.
    pub const POSE_CHECK: u32 = 0x000b_87b0;
    /// `b58c0`: posts an event on a replication entity.
    pub const ENTITY_EVENT: u32 = 0x000b_58c0;
    /// `1c4a80`: updates the object's root.
    pub const ROOT_UPDATE: u32 = 0x001c_4a80;
    /// `b8600`: settles the root, for a body with header flag bit 8.
    pub const ROOT_SETTLE: u32 = 0x000b_8600;
    /// `bba20`: wakes the object.
    pub const WAKE: u32 = 0x000b_ba20;
    /// `1c4b00`: clamps the object's velocity.
    pub const CLAMP_VELOCITY: u32 = 0x001c_4b00;
}
use callee as a;

/// The globals and image constants the step reads.
pub mod global {
    /// The object table's pointer; rows of 12 bytes at `[+44]`.
    pub const OBJECTS: u32 = guest_layout::points::OBJECTS.base;
    /// The physics records' pointer: rows of `0xa0` bytes at `[+44]`.
    pub const PHYSICS_RECORDS: u32 = 0x0051_e9b8;
    /// The game clock's pointer: `+2` the ticks a second, `+4` seconds per tick.
    pub const TICK: u32 = 0x0051_0c54;
    /// The game mode's record: `+8` the mode.
    pub const MODE_RECORD: u32 = 0x004e_6948;
    /// The zero vector's pointer.
    pub const ZERO_VECTOR: u32 = 0x0046_87a4;
    /// The seconds the step word holds before its animation starts.
    pub const COUNT_LIMIT: u32 = 0x0045_dc68;
    /// The crouch counter's tick scale.
    pub const CROUCH_SCALE: u32 = 0x0044_07b8;
    /// The crouch counter's rounding.
    pub const CROUCH_BASE: u32 = 0x0045_dbbc;
    /// The world bounds an integrated position must lie within.
    pub const BOUND_LOW: u32 = 0x0045_e4ac;
    pub const BOUND_HIGH: u32 = 0x0045_dffc;
    /// The ramp's rate up and down by the control flags.
    pub const RAMP_RATE: u32 = 0x0045_dc10;
    /// The ramp's floor going down.
    pub const RAMP_FLOOR: u32 = 0x0045_dbcc;
    /// The ramp's rate toward zero.
    pub const RAMP_DOWN: u32 = 0x0045_dbfc;
    /// The physics constants record; gravity is its first float.
    pub const PHYSICS_CONSTANTS: u32 = 0x0051_e9c4;
}
use global as at;

const NONE: u32 = u32::MAX;
/// The record's step word: the first of the animation words `dd300` sorts.
const STEP_WORD: u32 = 0x0400_000c;
/// The animation key `1cb970` is asked for twice.
const ANIMATION_KEY: u32 = 0x0700_0101;
/// The animation name that gives the step up at once.
const PART_SKIP_WORD: u32 = 0x0e00_00c2;
/// The animation manager's current animation name (`+7c` of it).
const ANIMATION_NAME: u32 = 0x7c;

guest_layout::layout! {
    /// The step's frame (`sp`, retail's `ESP` after the prologue).
    pub struct Frame: 0xe0 {
        /// Whether the unit is held (`ddfb0`): the byte the early exit
        /// answers.
        HELD held @ 0x13: u8,
        /// Then whether the crouch is forced.
        CROUCH_FORCED crouch_forced @ 0x13: u8,
        /// The object's offset in the object table.
        HEADER_OFFSET header_offset @ 0x14: u32,
        /// The integrated position; the aim's point before the matrix.
        POSITION position @ 0x18: [f32; 3],
        /// The animation [`callee::ANIMATION_FIND`] answers.
        FOUND_ANIMATION found_animation @ 0x24: u32,
        /// Its index half, all ones when none was found.
        FOUND_INDEX found_index @ 0x26: u16,
        /// Whether the body moves or is held, for the velocity clamp.
        MOVING moving @ 0x24: u8,
        /// The animation manager.
        ANIMATION animation @ 0x28: u32,
        /// The definition.
        DEFINITION definition @ 0x2c: u32,
        /// The physics block ([`PhysicsBlock`]).
        BLOCK block @ 0x30: [u32; 28],
        /// The point [`callee::AIM_BASIS`] puts through the matrix.
        AIM_POINT aim_point @ 0xa0: [f32; 3],
        /// The matrix [`callee::AIM_CROSS`] builds (`0x34` bytes).
        BASIS basis @ 0xac: [u32; 13],
    }
}

guest_layout::layout! {
    /// The block [`callee::PHYSICS`] fills, in [`Frame`].
    pub struct PhysicsBlock: 0x70 {
        /// Bit 0 the biped falls, bit 1 lets the crouch request clear, bit 2
        /// runs the state's finish and timer.
        FLAGS flags @ 0x00: u8,
        /// The movement kind and its byte `e2e90` turns into the record's
        /// animation names.
        KIND kind @ 0x04: u32,
        KIND_BYTE kind_byte @ 0x08: u32,
        /// The velocity; the third word gets the crouch rate.
        VELOCITY velocity @ 0x0c: [f32; 3],
        /// The body's new forward and up.
        FORWARD forward @ 0x18: [f32; 3],
        UP up @ 0x24: [f32; 3],
        /// Whether states 4 and 5 hand [`Self::VECTOR`] on.
        HAS_VECTOR has_vector @ 0x54: u8,
        VECTOR vector @ 0x58: [f32; 3],
        /// The offset taken off the position in state 1.
        OFFSET offset @ 0x64: [f32; 3],
    }
}

/// Float `k` of the three-float field `f` of the structure at `base`.
fn component(base: u32, f: Off<[f32; 3]>, k: u32) -> u32 {
    f.at(base).wrapping_add(4 * k)
}

/// `ddfb0`: movement keeps a held unit active even at rest. State 3
/// checks only the unit, state 6 always moves, and `+34b` vetoes both.
fn held_at(h: &impl GuestMem, body: u32) -> bool {
    if h.field(kind_part(body), BipedPart::STATE3_FLAG) != 0 {
        return false;
    }
    let unit = h.field(body, ObjectCore::PHYSICS);
    let held = unit != NONE && {
        let table = h.read_u32(h.read_u32(at::PHYSICS_RECORDS).wrapping_add(0x44));
        let row = table.wrapping_add((unit & 0xffff) * 160);
        let view = h.read_u32(row.wrapping_add(0x70));
        h.read_u8(view.wrapping_add(0x44)) != 0 && h.read_u32(row.wrapping_add(4)) & (1 << 18) == 0
    };
    match h.read_u8(BipedPart::STATE.at(kind_part(body))) {
        3 => held,
        4..=6 => true,
        _ => {
            // de022..de056 sums f32 squares in x87's 53-bit mode. Even
            // the smallest and largest f32 squares fit f64. The jbe also
            // succeeds for an unordered comparison.
            let [x, y, z] = [0x1b0, 0x1b4, 0x1b8].map(|at| f64::from(h.f32_at(body.wrapping_add(at))));
            let length_squared = (x * x + y * y) + z * z;
            !(f64::from(h.f32_at(SMALL)) > length_squared.abs()) || held || landing_at(h, body)
        }
    }
}

/// The animation request half of `e24f0`, for a biped a registered step
/// moves (docs/games/h3/bipeds.md, "The engine host"): the character
/// physics `1e55d0` over the out block into a frame block, whose words `+4`
/// and `+8` (the movement kind and its byte) `e2e90` turns into the record's
/// animation names, as `e24f0` does. The block's vectors are not handed to
/// the body: the registered step has moved it, and nothing moves twice.
/// `out` is the block `dc5c0` filled and `1e5af0` turned.
pub async fn animation_request<H: Callout>(h: &mut H, entry: u32, object: u32, record: u32, out: u32) {
    let sp = entry.wrapping_sub(FRAME_BYTES);
    h.enter(sp);
    let block = Frame::BLOCK.at(sp);
    let header_off = header_offset(object);
    let body = slot_body(h, header_off);
    let state_at = BipedPart::STATE.at(kind_part(body));
    h.call("animation request physics 1e55d0", GuestCall::new(a::PHYSICS).eax(block).args([state_at, out])).await;
    let (kind, byte) = (h.field(block, PhysicsBlock::KIND), h.field(block, PhysicsBlock::KIND_BYTE));
    // `e2e90` (`movement_callees::state_record`) below its three pushed words.
    let mut x = Xmm::new();
    let at = sp.wrapping_sub(16);
    super::movement_callees::state_record(h, at, object, record, record.wrapping_add(4), kind, byte, record.wrapping_add(8), &mut x).await;
}

/// `e24f0 (object, record, out)`; the `al` it answers.
#[allow(clippy::too_many_lines)]
pub async fn movement_step<H: Callout>(h: &mut H, entry: u32, object: u32, record: u32, out: u32, ids: &KindIds) -> u8 {
    let sp = entry.wrapping_sub(FRAME_BYTES);
    h.enter(sp);
    let block = Frame::BLOCK.at(sp);
    let mut x = Xmm::new();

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
    // `body.3a4` stored, then `to` when `jb` is not taken.
    macro_rules! ramp_store {
        ($body:expr, $first:expr, $second:expr, $jb:expr) => {{
            h.set_field(kind_part($body), BipedPart::RAMP, $first);
            if !$jb {
                h.set_field(kind_part($body), BipedPart::RAMP, $second);
            }
        }};
    }

    // The body, its definition, the animation manager and the aim byte.
    let header_off = header_offset(object);
    let body = slot_body(h, header_off);
    h.set_field(sp, Frame::HEADER_OFFSET, header_off);
    let animation_off = h.field(body, ObjectCore::ANIMATION_MANAGER) as i32 as u32;
    let aim_off = h.field(kind_part(body), UnitPart::CHANNELS_OFFSET) as i32 as u32;
    let def = h.definition(h.read_u32(body));
    let b348 = h.field(kind_part(body), BipedPart::FLAGS);
    h.set_field(kind_part(body), BipedPart::FLAGS, b348 & 0xef);
    let animation = body.wrapping_add(animation_off);
    let aim = body.wrapping_add(aim_off);
    h.set_field(sp, Frame::DEFINITION, def);
    h.set_field(sp, Frame::ANIMATION, animation);
    h.set_field(sp, Frame::HELD, 0);

    // The gate: held, then the settle, then the idle give-up.
    let held = held_at(h, body);
    let mut gated = true;
    if held {
        let c1 = h.field(body, LATCH) & 1 != 0;
        h.set_field(sp, Frame::HELD, 1);
        if !c1 {
            gated = false;
        } else {
            call!("movement step settle b9b90", GuestCall::new(a::SETTLE).edx(0).args([object]));
        }
    }
    if gated {
        let c1 = h.field(body, LATCH) & 1 != 0;
        let idle = (h.read_u8(ObjectCore::DAMAGE_FLAGS.at(body)) >> 2) & 1 != 0;
        if c1 && idle {
            if h.read_u8(animation.wrapping_add(0x6c)) & 1 != 0 {
                return h.field(sp, Frame::HELD);
            }
            if (h.read_u8(aim) >> 2) & 1 != 0 {
                return h.field(sp, Frame::HELD);
            }
        }
    }

    // The physics block and what it hands the body and the out block.
    let state_at = BipedPart::STATE.at(kind_part(body));
    // A game's factor on the world's gravity for its biped (the gravity
    // seam): the character physics reads the physics constants' gravity
    // (`[[51e9c4]]`, in `1ec690` at `1ece19`), so the scaled value stands
    // in that word for this one call and the world's is put back after.
    let factor = crate::gravity::factor(h.read_u32(body));
    let gravity = (factor != 1.0).then(|| {
        let cell = h.read_u32(at::PHYSICS_CONSTANTS);
        let world = h.read_u32(cell);
        h.write_u32(cell, crate::gravity::apply(f32::from_bits(world), factor).to_bits());
        (cell, world)
    });
    call!("movement step physics 1e55d0", GuestCall::new(a::PHYSICS).eax(block).args([state_at, out]));
    if let Some((cell, world)) = gravity {
        h.write_u32(cell, world);
    }
    let (v0, v1, v2) = (h.read_u32(PhysicsBlock::FORWARD.at(block)), h.read_u32(component(block, PhysicsBlock::FORWARD, 1)), h.read_u32(component(block, PhysicsBlock::FORWARD, 2)));
    h.write_u32(ObjectCore::FORWARD.at(body), v0);
    h.write_u32(component(body, ObjectCore::FORWARD, 1), v1);
    h.write_u32(component(body, ObjectCore::FORWARD, 2), v2);
    h.write_u32(out.wrapping_add(0xf4), v0);
    h.write_u32(out.wrapping_add(0xf8), v1);
    h.write_u32(out.wrapping_add(0xfc), v2);
    copy3!(PhysicsBlock::UP.at(block), ObjectCore::UP.at(body));
    call!(
        "movement step vectors 1e5af0",
        GuestCall::new(a::MOVE_VECTORS).eax(out).ecx(ObjectCore::UP.at(body)).edx(state_at).args([ObjectCore::FORWARD.at(body)])
    );
    let (w34, w38) = (h.field(block, PhysicsBlock::KIND), h.field(block, PhysicsBlock::KIND_BYTE));
    // `e2e90` (`movement_callees::state_record`) below its three pushed words.
    super::movement_callees::state_record(h, sp.wrapping_sub(16), object, record, record.wrapping_add(4), w34, w38, record.wrapping_add(8), &mut x).await;

    // States 4 and 5 hand the block's vector to `b75a0`.
    let state = h.read_u8(state_at);
    if (state == 4 || state == 5) && h.field(block, PhysicsBlock::HAS_VECTOR) != 0 {
        call!("movement step block vector b75a0", GuestCall::new(a::BLOCK_VECTOR).eax(PhysicsBlock::VECTOR.at(block)).ecx(0).edx(0).args([object, 0, 0]));
    }

    // The step word: the `+3a8` counter against the tick.
    let word = h.read_u32(record.wrapping_add(4));
    if word == STEP_WORD && h.field(kind_part(body), BipedPart::ANIMATION_KIND) == 1 {
        if h.field(kind_part(body), BipedPart::STEP_KIND) != 0 {
            h.set_field(kind_part(body), BipedPart::STEP_COUNT, 0);
        } else {
            let n = h.field(kind_part(body), BipedPart::STEP_COUNT).wrapping_add(1);
            h.set_field(kind_part(body), BipedPart::STEP_COUNT, n);
        }
        let count = h.field(kind_part(body), BipedPart::STEP_COUNT);
        let tick = h.read_u32(at::TICK);
        x.r[1] = h.f32_at(at::COUNT_LIMIT);
        x.r[0] = f32::from(count);
        x.mul(0, h.f32_at(tick.wrapping_add(4)));
        if x.cmp(x.r[1], x.r[0]).ja() {
            let name = h.read_u32(animation.wrapping_add(ANIMATION_NAME));
            h.write_u32(record.wrapping_add(4), name);
            call!(
                "movement step animation find 1cb970",
                GuestCall::new(a::ANIMATION_FIND).eax(animation).edx(STEP_WORD).esi(Frame::FOUND_ANIMATION.at(sp)).args([ANIMATION_KEY, ANIMATION_KEY])
            );
            if h.field(sp, Frame::FOUND_INDEX) != 0xffff {
                let found = h.field(sp, Frame::FOUND_ANIMATION);
                call!("movement step animation start 1ce1e0", GuestCall::new(a::ANIMATION_START).eax(animation).args([found]));
            }
        }
    }
    // e26fb classifies the original word (EBX) even if the animation
    // search replaced the record word. Reuse the update's image operands.
    let kind = animation_kind(word as i32, ids);
    h.set_field(kind_part(body), BipedPart::STEP_KIND, kind);

    // The part: skipped by its links and words, then by the body's byte.
    let mut skip = h.field(animation, AnimationBlock::STATE) == NONE
        || h.field(animation, AnimationBlock::TAG) == NONE
        || h.field(animation, AnimationBlock::INDEX) == 0xffff
        || h.read_u32(animation.wrapping_add(ANIMATION_NAME)) == PART_SKIP_WORD;
    if !skip && object != NONE && h.field(body, ObjectCore::SLEEP_TIMER) != 0 {
        skip = true;
    }
    if !skip {
        if (h.field(def, Bipd::PHYSICS_FLAGS) >> 2) & 1 != 0 {
            copy3!(PhysicsBlock::VELOCITY.at(block), Frame::POSITION.at(sp));
            if h.read_u8(state_at) == 1 {
                for i in 0..3 {
                    x.r[0] = h.f32_at(component(sp, Frame::POSITION, i));
                    x.sub(0, h.f32_at(component(block, PhysicsBlock::OFFSET, i)));
                    h.put_f32(component(sp, Frame::POSITION, i), x.r[0]);
                }
            }
            call!(
                "movement step aim cross 141710",
                GuestCall::new(a::AIM_CROSS).eax(ObjectCore::UP.at(body)).ecx(Frame::BASIS.at(sp)).edx(ObjectCore::FORWARD.at(body))
            );
            call!("movement step aim basis 1427f0", GuestCall::new(a::AIM_BASIS).eax(Frame::POSITION.at(sp)).ecx(Frame::BASIS.at(sp)).edx(Frame::AIM_POINT.at(sp)));
            call!("movement step aim apply 1cd8a0", GuestCall::new(a::AIM_APPLY).eax(object).esi(animation).args([Frame::AIM_POINT.at(sp)]));
        } else {
            call!("movement step animation apply 1cdb00", GuestCall::new(a::PART_APPLY).eax(animation).args([object, UnitPart::THROTTLE.at(kind_part(body))]));
        }
    }

    // The block's flag bit 2: the state's finish, then the timer.
    if h.read_u8(block) & 4 != 0 {
        let st = h.read_u8(state_at);
        let mut timer = true;
        if st == 4 {
            call!("movement step state 4 finish e6f90", GuestCall::new(a::STATE4_FINISH).eax(object));
        } else if st == 6 {
            let off = h.field(kind_part(body), UnitPart::RECORD_OFFSET) as i32 as u32;
            let e = body.wrapping_add(off);
            let link = h.read_u32(e.wrapping_add(0x2c));
            // A linked part that is not past its count leaves the timer.
            if link != NONE && (h.read_u8(e.wrapping_add(0x32)) as i8) <= (h.read_u8(e.wrapping_add(0x33)) as i8) {
                timer = false;
            } else if let Some(bits) = crouch_at(h, h.body(Datum(object))) {
                // e285b forwards e0dc0's shifted flags to `e0c70`
                // (`movement_callees::crouch_walk`).
                super::movement_callees::crouch_walk(h, sp.wrapping_sub(4), bits, object, &mut x).await;
            }
        }
        if timer {
            call!("movement step state timer e5930", GuestCall::new(a::STATE_TIMER).eax(object));
        }
    }

    // The crouch counter walks to zero unless the crouch is forced.
    let count = h.field(kind_part(body), BipedPart::CROUCH_COUNT);
    if count != 0 && crouch_at(h, h.body(Datum(object))).is_none() {
        let step = if (count as i8) <= 0 { 1u8 } else { 0xff };
        h.set_field(kind_part(body), BipedPart::CROUCH_COUNT, step.wrapping_add(count));
    }

    // The body's `+134` bit 23 follows the block's flags and the body's.
    let bit23 = (h.field(kind_part(body), UnitPart::FLAGS) >> 23) & 1 != 0;
    let flag1 = (h.read_u8(block) >> 1) & 1 != 0;
    let flag0 = h.read_u8(UnitPart::CONTROL_FLAGS.at(kind_part(body))) & 1 != 0;
    let forced = u8::from(crouch_at(h, body).is_some());
    h.set_field(sp, Frame::CROUCH_FORCED, forced);
    if h.read_u8(state_at) != 4 && forced == 0 {
        let flags = h.field(kind_part(body), UnitPart::FLAGS);
        let next = if !bit23 {
            flag0.then_some(flags | 0x0080_0000)
        } else if !flag0 && flag1 {
            Some(flags & 0xff7f_ffff)
        } else {
            None
        };
        if let Some(v) = next {
            h.set_field(kind_part(body), UnitPart::FLAGS, v);
            call!("movement step request 1c3770", GuestCall::new(a::REQUEST).args([object, 0]));
        }
    }

    // The forced crouch sets the counter from the definition's `+268`/`+26c`.
    if (h.read_u16(BipedPart::FLAGS.at(kind_part(body))) >> 14) & 1 == 0
        && h.field(sp, Frame::CROUCH_FORCED) != 0
        && (h.field(kind_part(body), UnitPart::FLAGS) >> 23) & 1 == 0
    {
        x.r[0] = h.field(def, Bipd::HEIGHT_STANDING);
        x.sub(0, h.field(def, Bipd::HEIGHT_CROUCHING));
        x.r[1] = 0.0;
        let m = x.r[0];
        x.sub(1, m);
        let tick = h.read_u32(at::TICK);
        x.r[0] = h.f32_at(tick.wrapping_add(4));
        x.mul(0, h.f32_at(at::CROUCH_SCALE));
        let m = x.r[0];
        x.div(1, m);
        x.add(1, h.f32_at(at::CROUCH_BASE));
        let counter = Xmm::cvtt(x.r[1]) as u8;
        call!("movement step request 1c3770", GuestCall::new(a::REQUEST).args([object, 0]));
        let b349 = h.field(kind_part(body), BipedPart::MARKS);
        h.set_field(kind_part(body), BipedPart::MARKS, b349 | 0x20);
        h.set_field(kind_part(body), BipedPart::CROUCH_COUNT, counter);
        let b349 = h.field(kind_part(body), BipedPart::MARKS);
        h.set_field(kind_part(body), BipedPart::MARKS, b349 | 0x40);
    }

    // The crouch rate scales the third velocity word.
    let r = call!("movement step crouch rate dd7d0", GuestCall::new(a::CROUCH_RATE).eax(object));
    x.r[0] = f32::from_bits(r.xmm0 as u32);
    let bit = ((h.field(kind_part(body), UnitPart::FLAGS) >> 23) & 1) as u8;
    h.write_u8(record.wrapping_add(9), bit);
    x.r[1] = x.r[0];
    let mut scaled = false;
    if (h.field(def, Bipd::PHYSICS_FLAGS) >> 1) & 1 == 0 {
        let gate = landing_at(h, h.body(Datum(object)));
        scaled = gate || h.field(sp, Frame::CROUCH_FORCED) != 0;
    }
    if scaled {
        let tick = h.read_u32(at::TICK);
        let rate = h.read_u16(tick.wrapping_add(2)) as i16 as i32;
        x.r[3] = h.field(def, Bipd::HEIGHT_STANDING);
        x.sub(3, h.field(def, Bipd::HEIGHT_CROUCHING));
        x.r[0] = rate as f32;
        let m = x.r[0];
        x.mul(3, m);
        let m = x.r[1];
        x.mul(3, m);
        x.add(3, h.f32_at(component(block, PhysicsBlock::VELOCITY, 2)));
        h.put_f32(component(block, PhysicsBlock::VELOCITY, 2), x.r[3]);
    } else {
        x.r[3] = h.f32_at(component(block, PhysicsBlock::VELOCITY, 2));
    }

    // The pose flags, then by the body's `+c0` bit 6.
    let block0 = h.read_u8(block);
    let b349 = h.field(kind_part(body), BipedPart::MARKS);
    h.set_field(kind_part(body), BipedPart::MARKS, b349 | 8);
    let b348 = h.field(kind_part(body), BipedPart::FLAGS);
    h.set_field(kind_part(body), BipedPart::FLAGS, if block0 & 1 != 0 { b348 | 2 } else { b348 & 0xfd });

    if (h.field(body, ObjectCore::PHYSICS_FLAGS) >> 6) & 1 != 0 {
        // A unit whose flag word has bit 11 goes straight to the ramp.
        let unit = h.field(body, ObjectCore::PHYSICS) & 0xffff;
        let units = h.read_u32(h.read_u32(at::PHYSICS_RECORDS).wrapping_add(0x44));
        let unit_word = h.read_u32(units.wrapping_add(unit.wrapping_mul(160)).wrapping_add(4));
        if (unit_word >> 11) & 1 == 0 {
            let mut moving = false;
            if h.field(kind_part(body), BipedPart::STATE3_FLAG) == 0 {
                x.r[2] = h.f32_at(out.wrapping_add(0x138));
                x.r[1] = h.f32_at(out.wrapping_add(0x13c));
                x.r[0] = h.f32_at(out.wrapping_add(0x140));
                x.r[3] = x.r[2];
                let m = x.r[2];
                x.mul(3, m);
                x.r[2] = x.r[1];
                let m = x.r[1];
                x.mul(2, m);
                x.r[1] = x.r[0];
                let m = x.r[2];
                x.add(3, m);
                let m = x.r[0];
                x.mul(1, m);
                let m = x.r[1];
                x.add(3, m);
                let zero = h.f32_at(ZERO);
                let sum = x.r[3];
                moving = x.cmp(sum, zero).ja();
            }
            let held = held_at(h, h.body(Datum(object)));
            h.set_field(sp, Frame::MOVING, u8::from(held || moving));
            copy3!(PhysicsBlock::VELOCITY.at(block), ObjectCore::VELOCITY.at(body));
            let flag = h.read_u32(Frame::MOVING.at(sp));
            call!("movement step clamp velocity 1c4b00", GuestCall::new(a::CLAMP_VELOCITY).eax(object).ebx(PhysicsBlock::VELOCITY.at(block)).args([0, flag]));
        }
    } else {
        // The position integrated from the block's velocity.
        let tick = h.read_u32(at::TICK);
        x.r[0] = h.f32_at(tick.wrapping_add(4));
        // e2b5c reloads EDI from the header. EBP still addresses the
        // original body for the integration below.
        let mut edi = slot_body(h, header_off);
        let b4 = h.read_u32(edi.wrapping_add(4));
        let bl = (b4 >> 8) & 1 != 0;
        x.r[1] = h.f32_at(PhysicsBlock::VELOCITY.at(block));
        x.r[2] = h.f32_at(component(block, PhysicsBlock::VELOCITY, 1));
        let t = x.r[0];
        x.mul(1, t);
        x.add(1, h.f32_at(ObjectCore::POSITION.at(body)));
        x.mul(2, t);
        x.add(2, h.f32_at(component(body, ObjectCore::POSITION, 1)));
        let m = x.r[3];
        x.mul(0, m);
        x.add(0, h.f32_at(component(body, ObjectCore::POSITION, 2)));
        h.put_f32(Frame::POSITION.at(sp), x.r[1]);
        h.put_f32(component(sp, Frame::POSITION, 1), x.r[2]);
        h.put_f32(component(sp, Frame::POSITION, 2), x.r[0]);
        if bl {
            call!("movement step pose check b87b0", GuestCall::new(a::POSE_CHECK).args([object]));
            x.r[0] = h.f32_at(component(sp, Frame::POSITION, 2));
            x.r[2] = h.f32_at(component(sp, Frame::POSITION, 1));
            x.r[1] = h.f32_at(Frame::POSITION.at(sp));
        }
        let mut store = true;
        if h.field(edi, ObjectCore::PARENT).0 == NONE {
            // The position inside the bounds on every axis, else nothing is stored.
            x.r[4] = h.f32_at(at::BOUND_LOW);
            x.r[3] = h.f32_at(at::BOUND_HIGH);
            let (lo, hi) = (x.r[4], x.r[3]);
            let (p0, p1, p2) = (x.r[1], x.r[2], x.r[0]);
            if x.cmp(p0, lo).jb()
                || x.cmp(hi, p0).jb()
                || x.cmp(p1, lo).jb()
                || x.cmp(hi, p1).jb()
                || x.cmp(p2, lo).jb()
                || x.cmp(hi, p2).jb()
            {
                store = false;
            }
        }
        if store {
            edi = ObjectCore::POSITION.at(edi);
            copy3!(Frame::POSITION.at(sp), edi);
            let current = slot_body(h, header_off);
            let entity = h.field(current, ObjectCore::ENTITY);
            if entity != NONE {
                call!("movement step entity event b58c0", GuestCall::new(a::ENTITY_EVENT).args([entity, 2]));
            }
        }
        let update = call!("movement step root update 1c4a80", GuestCall::new(a::ROOT_UPDATE).eax(object).args([0, 0]));
        if bl {
            call!("movement step root settle b8600", GuestCall::new(a::ROOT_SETTLE).eax(update.eax).edi(edi).args([object, 0]));
        }
        call!("movement step wake bba20", GuestCall::new(a::WAKE).eax(object));
        let zero = h.read_u32(at::ZERO_VECTOR);
        if zero != 0 {
            copy3!(zero, ObjectCore::VELOCITY.at(body));
        }
        call!("movement step clamp velocity 1c4b00", GuestCall::new(a::CLAMP_VELOCITY).eax(object).ebx(zero).args([0, 0]));
    }

    // The `+3a4` ramp, by the body's `+2c4`, the game mode and the flags.
    x.r[0] = h.field(kind_part(body), UnitPart::CROUCH);
    x.r[1] = 0.0;
    let (a0, a1) = (x.r[0], x.r[1]);
    let order = x.ucmp(a0, a1);
    let mode = h.read_u32(at::MODE_RECORD);
    let ramp = if order.jp() || h.read_u32(mode.wrapping_add(8)) == 2 {
        Ramp::Toward
    } else {
        let flags = h.field(kind_part(body), UnitPart::CONTROL_FLAGS);
        if flags & 0x80 != 0 {
            Ramp::Down
        } else if (flags >> 8) & 1 != 0 {
            Ramp::Up
        } else {
            Ramp::Toward
        }
    };
    let tick = h.read_u32(at::TICK);
    let rate = h.f32_at(tick.wrapping_add(4));
    let current = h.field(kind_part(body), BipedPart::RAMP);
    match ramp {
        Ramp::Down => {
            x.r[1] = rate;
            let k = h.f32_at(at::RAMP_RATE);
            x.mul(1, k);
            x.r[0] = current;
            let m = x.r[1];
            x.sub(0, m);
            x.r[1] = h.f32_at(at::RAMP_FLOOR);
            let (lo, v) = (x.r[1], x.r[0]);
            let jb = x.cmp(lo, v).jb();
            ramp_store!(body, v, lo, jb);
        }
        Ramp::Up => {
            x.r[0] = rate;
            let k = h.f32_at(at::RAMP_RATE);
            x.mul(0, k);
            x.r[1] = h.f32_at(ONE);
            x.add(0, current);
            let (v, hi) = (x.r[0], x.r[1]);
            let jb = x.cmp(v, hi).jb();
            ramp_store!(body, v, hi, jb);
        }
        Ramp::Toward => {
            // `xmm1` is zero.
            x.r[0] = current;
            let zero = x.r[1];
            if x.cmp(current, zero).ja() {
                x.r[2] = rate;
                let k = h.f32_at(at::RAMP_DOWN);
                x.mul(2, k);
                let m = x.r[2];
                x.sub(0, m);
                let v = x.r[0];
                let jb = x.cmp(zero, v).jb();
                ramp_store!(body, v, zero, jb);
            } else if x.cmp(zero, current).ja() {
                x.r[0] = rate;
                let k = h.f32_at(at::RAMP_DOWN);
                x.mul(0, k);
                x.add(0, current);
                let v = x.r[0];
                let jb = x.cmp(v, zero).jb();
                ramp_store!(body, v, zero, jb);
            }
        }
    }
    1
}

/// Which way the `+3a4` ramp runs.
enum Ramp {
    /// Down by the rate to the floor.
    Down,
    /// Up by the rate to 1.
    Up,
    /// Toward zero from either side.
    Toward,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::damage::guest::fake::Mem;

    #[test]
    fn held_uses_the_unit_in_state_three_and_the_veto_in_every_state() {
        let mut h = Mem::new();
        let body = Mem::slot_body(1);
        h.write_u8(body + 0x3dc, 3);
        h.put_f32(body + 0x1b0, 1.0);
        h.write_u32(body + 0xb4, NONE);
        assert!(!held_at(&h, body));
        h.write_u32(body + 0xb4, 0xe200_0002);
        h.write_u32(at::PHYSICS_RECORDS, 0x1000);
        h.write_u32(0x1044, 0x2000);
        let row = 0x2000 + 2 * 160;
        h.write_u32(row + 0x70, 0x3000);
        h.write_u8(0x3044, 1);
        assert!(held_at(&h, body));
        h.write_u32(row + 4, 1 << 18);
        assert!(!held_at(&h, body));
        h.write_u8(body + 0x3dc, 6);
        assert!(held_at(&h, body));
        h.write_u8(body + 0x34b, 1);
        assert!(!held_at(&h, body));
    }

    #[test]
    fn throttle_compares_before_rounding_to_single_precision() {
        let mut h = Mem::new();
        let body = Mem::slot_body(1);
        h.write_u32(body + 0xb4, NONE);
        // 0.01f squared rounds to SMALL in f32 but is below it in x87.
        h.put_f32(body + 0x1b0, 0.01);
        assert!(!held_at(&h, body));
        h.put_f32(body + 0x1b4, 0.00001);
        assert!(held_at(&h, body));
        h.put_f32(body + 0x1b4, f32::NAN);
        assert!(held_at(&h, body));
    }

    #[test]
    fn crouch_walk_receives_the_whole_shifted_flag_word() {
        let mut h = Mem::new();
        let body = Mem::slot_body(1);
        h.write_u8(body + 0x3dc, 6);
        h.write_u8(body + 0x3f8, 1);
        h.write_u16(body + 0x348, 0xe000);
        assert_eq!(crouch_at(&h, body), Some(7));
        h.write_u16(body + 0x348, 0xc000);
        assert_eq!(crouch_at(&h, body), None);
    }
}
