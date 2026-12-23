//! The biped's facing update `e01d0`, as a typed kernel
//! (docs/engine/sim-objects/object-update-bodies-units.md, "Slice 7a bodies"),
//! written from `h2 disasm`. The frame is retail's ([`Frame`]), so a callee
//! handed a pointer into it (the vectors, the matrix) reads what retail
//! wrote there, and every guest callee is one [`Callout`] with the
//! registers and stack arguments retail sets, `xmm3..xmm7` as retail holds
//! them. Every SSE ([`Xmm`]) and x87 ([`Fpu`]) operation runs in retail's
//! order.
//!
//! `e01d0 (stack: object, record)`; `ret 8`; `al` is the byte retail
//! answers. `record` is the three words the caller keeps (the movement
//! step's request). By the movement state (`BipedPart::STATE`):
//!
//! | State | Does |
//! |---|---|
//! | 3 | nothing; answers 0 |
//! | 6, 5 | the seat aim only |
//! | 2 | zeroes `state2_scale` while the timer block runs, else [`callee::STATE2_FACING`] |
//! | other | turns the facing toward the desired facing, unless the animation mode is the one that holds it |
//!
//! Then, with a seat target in state 6, the seat aim: the
//! sight frame toward the target, the held weapon's gates and the aim
//! turned toward the sight within the turn rate; it answers 1, as it does
//! when a gate stops it.
//!
//! The registers each callee is handed are retail's, including the words a
//! path leaves in them: `esi` holds the animation manager, the animation
//! name (when the facing is near the desired one) or the orientation
//! matrix's address when the seat aim's callees take it, and `ecx` and
//! `edx` the words the turn last loaded.

use guest_layout::{DatumArray, ObjectHeader, Off};
use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::Bipd;
use x87::abi::arith_op;

use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::kinds::biped::{BipedPart, tail};
use crate::object_core::{ObjectCore, header_data};
use crate::projectile_hit::fpu::Fpu;
use crate::unit_part::UnitPart;
use crate::xmm::Xmm;

const NONE: u32 = u32::MAX;

/// Bytes of the frame below the entry's `ESP`: the locals, the saved
/// registers and the deepest stack arguments.
pub const FRAME_BYTES: u32 = 0x98;
/// Retail's `ESP` after `sub esp, 78h`, below the entry's: [`Frame`]'s
/// base.
const LOCALS: u32 = 0x78;
/// The saved registers below the entry's `ESP` (`ebx`, `ebp`, `esi`,
/// `edi`), and the stack argument words below them, the first pushed
/// first.
const SAVED: [u32; 4] = [0x7c, 0x80, 0x84, 0x88];
const PUSHED: [u32; 4] = [0x8c, 0x90, 0x94, 0x98];

/// The guest functions.
pub mod callee {
    /// `2b400`: normalises the vector at `eax` (the desired facing with its
    /// height zeroed); `xmm0` is its length.
    pub const NORMALIZE_FLAT: u32 = 0x0002_b400;
    /// `30bf0`: normalises the vector at `eax`; `xmm0` is its length.
    pub const NORMALIZE: u32 = 0x0003_0bf0;
    /// `bf5d0 (eax object)`: `al` gates the node turn of a unit with a
    /// player.
    pub const NODE_TURN_GATE: u32 = 0x000b_f5d0;
    /// `cbd50 (eax unit, cx slot)`: the unit's weapon in the slot.
    pub const SLOT_WEAPON: u32 = 0x000c_bd50;
    /// `e5d50 (eax object; target, from, out)`: the sight frame toward the
    /// target into `out`.
    pub const SIGHT_FRAME: u32 = 0x000e_5d50;
    /// `e63b0 (ecx vector, dl byte)`: `al` whether the seat aim goes on.
    pub const SEAT_AIM_TEST: u32 = 0x000e_63b0;
    /// `1012c0 (ecx weapon)`: the byte [`SEAT_AIM_TEST`] takes in `dl`.
    pub const WEAPON_AIM_BYTE: u32 = 0x0010_12c0;
    /// `11d090 (ecx from, edx to)`: the reference vector.
    pub const REFERENCE: u32 = 0x0011_d090;
    /// `11dbb0 (edx nodes; orientation, nodes)`: applies the orientation to
    /// a block of node orientations.
    pub const NODE_APPLY: u32 = 0x0011_dbb0;
    /// `1417b0 (ecx facing, edx forward; matrix)`: the turn's matrix.
    pub const TURN_MATRIX: u32 = 0x0014_17b0;
    /// `142360 (eax out, esi matrix)`: the matrix as an orientation.
    pub const MATRIX_ORIENTATION: u32 = 0x0014_2360;
    /// `1faf80 (stack: rates, throttle, threshold, scale)`: state 2's facing.
    pub const STATE2_FACING: u32 = 0x001f_af80;
}
use callee::*;

/// The guest globals and image constants.
pub mod global {
    /// The object table's pointer; rows of 12 bytes at `[+44]`.
    pub const OBJECTS: u32 = guest_layout::points::OBJECTS.base;
    /// The tag table's pointer; rows of 16 bytes, the definition at `+8`.
    pub const TAG_ENTRIES: u32 = guest_layout::points::TAG_ENTRIES.base;
    /// The game clock's pointer; `+4` is seconds per tick.
    pub const TICK: u32 = 0x0051_0c54;
    /// The pointer to the up a turn that cannot normalise resets to.
    pub const RESET_UP: u32 = 0x0046_87b0;
    /// The facing threshold with the control flags' bit 3 set.
    pub const HELD_THRESHOLD: u32 = 0x0045_e0dc;
    /// `0.0`, `1.0` and the small value added to the threshold.
    pub const ZERO: u32 = 0x0045_dbd8;
    pub const ONE: u32 = 0x0045_dbc0;
    pub const SMALL: u32 = 0x0045_dbdc;
    /// The facing's dot below which the animation name picks the side.
    pub const NEAR: u32 = 0x0045_e3a4;
    /// The dot above which the node turn runs.
    pub const NODE_TURN_DOT: u32 = 0x0045_dc9c;
    /// The seat aim's turn rate, radians a second.
    pub const SEAT_TURN_RATE: u32 = 0x0045_e3a0;
}
use global::*;

/// The animation mode that holds the facing, and the one that marks the
/// mode byte.
const HOLD_MODE: u32 = 0x0600_0084;
const MARK_MODE: u32 = 0x0700_0039;
/// The animation names that pick the turn's side, and the record words the
/// side writes.
const TURN_LEFT: u32 = 0x0a00_000f;
const TURN_RIGHT: u32 = 0x0900_000e;
/// The animation manager's mode (`+70`) and name (`+7c`).
const ANIMATION_MODE: u32 = 0x70;
const ANIMATION_NAME: u32 = 0x7c;
/// Definition `+bc`: the unit's flags; bit 20 keeps the side out of the
/// record.
const UNIT_FLAGS: Off<u32> = Off::new(0xbc);
/// Definition `+1f0`: the biped's flags; bit 0 always turns.
const BIPED_FLAGS: Off<u8> = Off::new(0x1f0);
/// Body `+3ec`: state 2's timer, signed.
const STATE2_TIMER: Off<u32> = Off::new(0x3ec);
/// Body `+10c`: the node orientations' size in bytes (`0x20` each);
/// `+10e` and `+112` the offsets of the two blocks the turn applies to.
const ORIENTATIONS_SIZE: Off<i16> = Off::new(0x10c);
const ORIENTATIONS: Off<i16> = Off::new(0x10e);
const OTHER_ORIENTATIONS: Off<i16> = Off::new(0x112);
/// Body `+444`: the record the seat's sight frame starts from.
const SEAT_SIGHT_FROM: u32 = 0x444;

guest_layout::layout! {
    /// The update's frame: retail's `ESP` after `sub esp, 78h`.
    pub struct Frame: 0x78 {
        /// The answer when the seat aim does not run: 0 in state 3, else 1.
        ANSWER answer @ 0x01: u8,
        /// Whether the animation mode is [`MARK_MODE`].
        MARKED marked @ 0x02: u8,
        /// The definition's physics flags bit 3: the turn is about the up.
        ABOUT_UP about_up @ 0x03: u8,
        /// The turn's sine, negated for a left turn.
        SINE sine @ 0x04: f32,
        /// The definition.
        DEFINITION definition @ 0x08: u32,
        /// State 2's threshold.
        THRESHOLD threshold @ 0x08: f32,
        /// The turn's cosine.
        COSINE cosine @ 0x08: f32,
        /// The seat aim's turn this tick, then its cosine.
        SEAT_TURN seat_turn @ 0x08: f32,
        /// The turned facing.
        FACING facing @ 0x0c: [f32; 3],
        /// The seat aim's sight frame (yaw and pitch limits first).
        SIGHT sight @ 0x0c: [f32; 3],
        /// The desired facing, flattened and normalised; the axis the turn
        /// turns about.
        TARGET target @ 0x18: [f32; 3],
        /// The orientation [`callee::MATRIX_ORIENTATION`] fills.
        ORIENTATION orientation @ 0x24: [u32; 8],
        /// The matrix [`callee::TURN_MATRIX`] fills (`0x34` bytes).
        MATRIX matrix @ 0x44: [u32; 13],
    }
}

/// The addresses of the three floats of the field `f` of the structure at
/// `base`.
fn words(base: u32, f: Off<[f32; 3]>) -> [u32; 3] {
    let at = f.at(base);
    [at, at.wrapping_add(4), at.wrapping_add(8)]
}

/// `e01d0`; `entry` is the callee's `ESP` at its first instruction.
#[allow(clippy::too_many_lines)]
pub async fn facing_update<H: Callout>(h: &mut H, entry: u32, object: u32, record: u32) -> u8 {
    h.enter(entry.wrapping_sub(FRAME_BYTES));
    let fr = entry.wrapping_sub(LOCALS);
    let mut x = Xmm::new();
    let mut f = Fpu::new();
    // A guest call keeping `xmm3..xmm7` as retail's callee leaves them;
    // `xmm0` takes its answer. The value is `eax`.
    macro_rules! call {
        ($what:expr, $c:expr) => {{
            let c = x.pass($c, &[3, 4, 5, 6, 7]);
            let r = h.call($what, c).await;
            x.adopt(&r, &[3, 4, 5, 6, 7]);
            x.r[0] = f32::from_bits(r.xmm0 as u32);
            r.eax
        }};
    }
    // Pushes the stack argument words, the first pushed first.
    macro_rules! push {
        ($($v:expr),+) => {{
            for (k, v) in [$($v),+].into_iter().enumerate() {
                h.write_u32(entry.wrapping_sub(PUSHED[k]), v);
            }
        }};
    }
    // The callee's `n` stack arguments, read back from the top.
    macro_rules! stack {
        ($n:literal) => {{
            let mut args = [0u32; $n];
            for (k, v) in args.iter_mut().enumerate() {
                *v = h.read_u32(entry.wrapping_sub(PUSHED[$n - 1 - k]));
            }
            args
        }};
    }
    // The saved registers read back on the way out.
    macro_rules! restore {
        () => {{
            for at in [SAVED[3], SAVED[2], SAVED[1], SAVED[0]] {
                let _ = h.read_u32(entry.wrapping_sub(at));
            }
        }};
    }

    // The saved `ebx` and `ebp` (the kernel has no caller registers: 0).
    let header_offset = crate::object_core::header_offset(object);
    h.write_u32(entry.wrapping_sub(SAVED[0]), 0);
    h.write_u32(entry.wrapping_sub(SAVED[1]), 0);
    let objects = header_data(h);
    let tags = h.read_u32(TAG_ENTRIES);
    h.write_u32(entry.wrapping_sub(SAVED[2]), 0);
    h.write_u32(entry.wrapping_sub(SAVED[3]), 0);
    let body = h.read_u32(ObjectHeader::BODY.at(objects.wrapping_add(header_offset)));
    let part = kind_part(body);
    let tag = h.read_u32(ObjectCore::DEFINITION.at(body));
    let animation_offset = h.field(body, ObjectCore::ANIMATION_MANAGER) as i32 as u32;
    let tag_row = (tag & 0xffff) << 4;
    let def = h.read_u32(tag_row.wrapping_add(tags).wrapping_add(8));
    let state = h.field(part, BipedPart::STATE);
    let animation = animation_offset.wrapping_add(body);
    h.set_field(fr, Frame::DEFINITION, def);
    h.set_field(fr, Frame::ANSWER, 0);

    let forward = words(body, ObjectCore::FORWARD);
    let up = words(body, ObjectCore::UP);
    let desired = words(part, UnitPart::DESIRED_FACING);
    let target = words(fr, Frame::TARGET);
    let facing = words(fr, Frame::FACING);
    // Retail's `esi`, `ecx` and `edx` as the facing turn leaves them for
    // the seat aim's callees.
    let mut esi = animation;
    'facing: {
        if state == 3 {
            break 'facing;
        }
        h.set_field(fr, Frame::ANSWER, 1);
        if state == 6 {
            break 'facing;
        }
        if state == 2 {
            if h.field(body, STATE2_TIMER) as i32 > 0 {
                x.r[0] = 0.0;
                h.put_f32(BipedPart::STATE2_SCALE.at(part), x.r[0]);
                break 'facing;
            }
            let held = h.read_u8(UnitPart::CONTROL_FLAGS.at(part)) & 8 != 0;
            x.r[0] = h.f32_at(HELD_THRESHOLD);
            if !held {
                x.r[0] = h.field(def, Bipd::COSINE_STATIONARY_TURNING_THRESHOLD);
            }
            h.set_field(fr, Frame::THRESHOLD, x.r[0]);
            let threshold = h.read_u32(Frame::THRESHOLD.at(fr));
            let scale = BipedPart::STATE2_SCALE.at(part);
            let throttle = UnitPart::THROTTLE.at(part);
            let rates = Bipd::BANK_ANGLE.at(def);
            push!(scale, threshold, throttle, rates);
            call!(
                "biped facing state 2 1faf80",
                GuestCall::new(STATE2_FACING)
                    .eax(object)
                    .ecx(rates)
                    .edx(throttle)
                    .ebx(desired[0])
                    .esi(esi)
                    .edi(body)
                    .args(stack!(4))
            );
            break 'facing;
        }
        if state == 5 {
            break 'facing;
        }
        // The desired facing as the turn's axis (`target`), and the dot
        // products the turn compares.
        let name = h.read_u32(animation.wrapping_add(ANIMATION_MODE));
        h.set_field(fr, Frame::MARKED, 0);
        if name == HOLD_MODE {
            break 'facing;
        }
        if name == MARK_MODE {
            h.set_field(fr, Frame::MARKED, 1);
        }
        let shifted = h.field(def, Bipd::PHYSICS_FLAGS) >> 3;
        let mut ecx = (shifted & !0xff) | (shifted & 1);
        let mut edx = tag_row;
        h.set_field(fr, Frame::ABOUT_UP, ecx as u8);
        if ecx as u8 != 0 {
            // `e02de`: the cross of the desired facing and the up, crossed
            // with the up again, normalised.
            x.r[1] = h.f32_at(desired[1]);
            x.mul(1, h.f32_at(up[2]));
            x.r[0] = h.f32_at(up[1]);
            x.mul(0, h.f32_at(desired[2]));
            x.r[2] = h.f32_at(desired[2]);
            x.mul(2, h.f32_at(up[0]));
            x.r[3] = h.f32_at(up[1]);
            x.mul(3, h.f32_at(desired[0]));
            x.sub(0, x.r[1]);
            x.r[1] = h.f32_at(desired[0]);
            x.mul(1, h.f32_at(up[2]));
            x.sub(1, x.r[2]);
            x.r[2] = h.f32_at(desired[1]);
            x.mul(2, h.f32_at(up[0]));
            x.sub(2, x.r[3]);
            x.r[4] = x.r[2];
            x.mul(4, h.f32_at(up[1]));
            x.r[3] = x.r[1];
            x.mul(3, h.f32_at(up[2]));
            x.sub(3, x.r[4]);
            h.put_f32(target[0], x.r[3]);
            x.r[3] = h.f32_at(up[0]);
            x.mul(3, x.r[2]);
            x.r[2] = x.r[0];
            x.mul(2, h.f32_at(up[2]));
            x.mul(0, h.f32_at(up[1]));
            x.sub(3, x.r[2]);
            x.r[2] = h.f32_at(up[0]);
            x.mul(2, x.r[1]);
            x.sub(0, x.r[2]);
            h.put_f32(target[1], x.r[3]);
            h.put_f32(target[2], x.r[0]);
            call!(
                "biped facing normalise 30bf0",
                GuestCall::new(NORMALIZE)
                    .eax(target[0])
                    .ecx(ecx)
                    .edx(edx)
                    .esi(esi)
                    .edi(body)
            );
            x.r[5] = 0.0;
            if !x.ucmp(x.r[0], x.r[5]).jp() {
                // A zero length: the forward instead.
                ecx = h.read_u32(forward[0]);
                edx = h.read_u32(forward[1]);
                let z = h.read_u32(forward[2]);
                h.write_u32(target[0], ecx);
                h.write_u32(target[1], edx);
                h.write_u32(target[2], z);
            }
            x.r[7] = h.f32_at(target[1]);
            x.r[4] = h.f32_at(target[2]);
            x.r[6] = h.f32_at(target[0]);
            x.r[3] = h.f32_at(forward[0]);
            x.r[0] = x.r[7];
            x.mul(0, h.f32_at(forward[2]));
            x.r[1] = x.r[4];
            x.mul(1, h.f32_at(forward[1]));
            x.sub(0, x.r[1]);
            x.mul(0, h.f32_at(up[0]));
            x.r[1] = x.r[6];
            x.mul(1, h.f32_at(forward[2]));
            x.mul(3, x.r[4]);
            x.sub(3, x.r[1]);
            x.r[1] = h.f32_at(forward[0]);
            x.mul(1, x.r[7]);
            x.r[2] = x.r[6];
            x.mul(2, h.f32_at(forward[1]));
            x.sub(2, x.r[1]);
            x.r[1] = h.f32_at(up[2]);
            x.mul(1, x.r[2]);
            x.r[2] = h.f32_at(up[1]);
            x.mul(2, x.r[3]);
            x.add(1, x.r[2]);
            x.r[2] = h.f32_at(forward[2]);
            x.add(1, x.r[0]);
            x.r[0] = h.f32_at(forward[1]);
            x.mul(0, x.r[7]);
            x.mul(2, x.r[4]);
            x.add(0, x.r[2]);
        } else {
            // `e045b`: the desired facing with its height zeroed,
            // normalised.
            x.r[0] = 0.0;
            edx = h.read_u32(desired[0]);
            let y = h.read_u32(desired[1]);
            ecx = h.read_u32(desired[2]);
            h.write_u32(target[1], y);
            h.write_u32(target[2], ecx);
            h.write_u32(target[0], edx);
            h.put_f32(target[2], x.r[0]);
            call!(
                "biped facing normalise flat 2b400",
                GuestCall::new(NORMALIZE_FLAT)
                    .eax(target[0])
                    .ecx(ecx)
                    .edx(edx)
                    .esi(esi)
                    .edi(body)
            );
            if !x.ucmp(x.r[0], h.f32_at(ZERO)).jp() {
                // A zero length: the forward instead.
                let x0 = h.read_u32(forward[0]);
                ecx = h.read_u32(forward[1]);
                edx = h.read_u32(forward[2]);
                h.write_u32(target[0], x0);
                h.write_u32(target[1], ecx);
                h.write_u32(target[2], edx);
            }
            x.r[7] = h.f32_at(target[1]);
            x.r[1] = h.f32_at(forward[1]);
            x.r[6] = h.f32_at(target[0]);
            x.r[0] = h.f32_at(forward[0]);
            x.r[5] = 0.0;
            x.mul(0, x.r[7]);
            x.mul(1, x.r[6]);
            x.sub(1, x.r[0]);
            x.r[0] = h.f32_at(forward[1]);
            x.mul(0, x.r[7]);
        }
        // `e04dc`: which side the desired facing lies on (`al`), and the
        // dot with the forward (`xmm0`).
        let left = x.cmp(x.r[1], x.r[5]).ja();
        x.r[2] = h.f32_at(forward[0]);
        x.mul(2, x.r[6]);
        x.add(0, x.r[2]);
        let mut al = u8::from(left);
        x.r[1] = h.f32_at(NEAR);
        if x.cmp(x.r[1], x.r[0]).ja() {
            // Nearly behind: the animation name picks the side.
            esi = h.read_u32(animation.wrapping_add(ANIMATION_NAME));
            if esi == TURN_LEFT {
                al = 1;
            } else if esi == TURN_RIGHT {
                al = 0;
            }
        }
        let kind = h.field(part, BipedPart::ANIMATION_KIND);
        let def = h.field(fr, Frame::DEFINITION);
        edx = def;
        if kind != 1 && h.field(def, BIPED_FLAGS) & 1 == 0 {
            // No turn: within the threshold of the desired facing, the
            // record names the side.
            if kind != 0 || h.field(fr, Frame::MARKED) != 0 {
                break 'facing;
            }
            if (h.field(part, UnitPart::FLAGS) >> 11) & 1 != 0 {
                break 'facing;
            }
            let held = h.read_u8(UnitPart::CONTROL_FLAGS.at(part)) & 8 != 0;
            x.r[1] = h.f32_at(HELD_THRESHOLD);
            if !held {
                x.r[1] = h.field(def, Bipd::COSINE_STATIONARY_TURNING_THRESHOLD);
                x.add(1, h.f32_at(SMALL));
            }
            if x.cmp(x.r[1], x.r[0]).jb() {
                break 'facing;
            }
            if (h.field(def, UNIT_FLAGS) >> 20) & 1 != 0 {
                break 'facing;
            }
            h.write_u32(
                record.wrapping_add(4),
                if al != 0 { TURN_LEFT } else { TURN_RIGHT },
            );
            break 'facing;
        }

        // `e05b4`: the turn this tick, the definition's turning speed over
        // the tick, about `target`.
        let cosine = Frame::COSINE.at(fr);
        let sine = Frame::SINE.at(fr);
        let tick = h.read_u32(TICK);
        f.ld(h.read_u32(tick.wrapping_add(4)));
        f.op_mem(
            arith_op::MUL,
            h.read_u32(Bipd::MOVING_TURNING_SPEED.at(edx)),
        );
        let x0 = h.read_u32(forward[0]);
        h.write_u32(facing[0], x0);
        f.ld_st(0);
        ecx = h.read_u32(forward[1]);
        f.cos();
        edx = h.read_u32(forward[2]);
        h.write_u32(facing[1], ecx);
        h.write_u32(facing[2], edx);
        h.write_u32(cosine, f.store(true));
        f.sin();
        h.write_u32(sine, f.store(true));
        if al != 0 {
            x.r[1] = x.r[5];
            x.sub(1, h.f32_at(sine));
            h.put_f32(sine, x.r[1]);
        } else {
            x.r[1] = h.f32_at(sine);
        }
        let about_up = h.field(fr, Frame::ABOUT_UP);
        ecx = (ecx & !0xff) | u32::from(about_up);
        if about_up != 0 {
            // `e060e`: the forward turned about the axis (Rodrigues), and
            // the up crossed back from it.
            x.r[1] = h.f32_at(facing[1]);
            x.r[2] = h.f32_at(facing[2]);
            x.r[4] = h.f32_at(up[0]);
            x.r[6] = h.f32_at(cosine);
            x.r[5] = h.f32_at(up[0]);
            x.r[7] = h.f32_at(up[0]);
            x.r[3] = x.r[2];
            x.mul(3, h.f32_at(up[2]));
            x.mul(5, x.r[2]);
            x.r[0] = x.r[1];
            x.mul(0, h.f32_at(up[1]));
            x.add(0, x.r[3]);
            x.r[3] = h.f32_at(facing[0]);
            x.mul(4, x.r[3]);
            x.add(0, x.r[4]);
            x.r[4] = h.f32_at(ONE);
            x.sub(4, x.r[6]);
            x.mul(0, x.r[4]);
            x.mul(7, x.r[1]);
            x.r[4] = x.r[3];
            x.mul(4, h.f32_at(up[2]));
            x.sub(5, x.r[4]);
            x.r[4] = x.r[3];
            x.mul(4, h.f32_at(up[1]));
            x.sub(4, x.r[7]);
            x.mul(3, x.r[6]);
            x.r[6] = h.f32_at(up[0]);
            x.mul(6, x.r[0]);
            x.add(3, x.r[6]);
            x.r[6] = x.r[2];
            x.mul(6, h.f32_at(up[1]));
            x.mul(2, h.f32_at(cosine));
            x.r[7] = x.r[1];
            x.mul(7, h.f32_at(up[2]));
            x.mul(1, h.f32_at(cosine));
            x.sub(7, x.r[6]);
            x.r[6] = h.f32_at(sine);
            x.mul(7, x.r[6]);
            x.sub(3, x.r[7]);
            x.r[7] = x.r[0];
            x.mul(0, h.f32_at(up[2]));
            x.mul(7, h.f32_at(up[1]));
            x.add(2, x.r[0]);
            x.mul(5, x.r[6]);
            x.mul(4, x.r[6]);
            x.r[6] = h.f32_at(target[0]);
            x.sub(2, x.r[4]);
            x.r[0] = x.r[2];
            x.add(1, x.r[7]);
            x.r[7] = h.f32_at(target[1]);
            x.sub(1, x.r[5]);
            x.r[5] = h.f32_at(target[2]);
            h.put_f32(facing[2], x.r[2]);
            x.mul(2, x.r[6]);
            x.mul(0, x.r[7]);
            x.r[4] = x.r[1];
            x.mul(4, x.r[5]);
            x.sub(0, x.r[4]);
            x.mul(0, h.f32_at(up[0]));
            x.r[4] = x.r[3];
            x.mul(4, x.r[5]);
            x.sub(4, x.r[2]);
            x.r[5] = x.r[1];
            x.mul(5, x.r[6]);
            x.r[2] = x.r[3];
            x.mul(2, x.r[7]);
            x.sub(5, x.r[2]);
            x.r[2] = h.f32_at(up[2]);
            x.mul(2, x.r[5]);
            x.r[5] = h.f32_at(up[1]);
            x.mul(5, x.r[4]);
            x.add(2, x.r[5]);
            h.put_f32(facing[0], x.r[3]);
            h.put_f32(facing[1], x.r[1]);
            x.add(2, x.r[0]);
        } else {
            // `e077b`: the forward turned in the plane.
            x.r[0] = h.f32_at(facing[1]);
            x.r[3] = h.f32_at(facing[0]);
            x.r[4] = h.f32_at(cosine);
            x.r[2] = x.r[0];
            x.r[5] = x.r[3];
            x.mul(0, x.r[1]);
            x.mul(2, x.r[4]);
            x.mul(5, x.r[1]);
            x.add(2, x.r[5]);
            x.mul(3, x.r[4]);
            x.sub(3, x.r[0]);
            x.r[1] = x.r[2];
            x.r[0] = x.r[3];
            x.mul(2, x.r[6]);
            x.mul(0, x.r[7]);
            h.put_f32(facing[0], x.r[3]);
            h.put_f32(facing[1], x.r[1]);
            x.sub(2, x.r[0]);
        }
        // `e07c9`: a turn past the desired facing stops at it.
        x.r[0] = 0.0;
        let past = if al != 0 {
            x.cmp(x.r[0], x.r[2]).ja()
        } else {
            x.cmp(x.r[2], x.r[0]).ja()
        };
        if past {
            if about_up == 0 {
                // `e08ce`: the up resets.
                let reset = h.read_u32(RESET_UP);
                edx = h.read_u32(reset);
                h.write_u32(up[0], edx);
                edx = h.read_u32(reset.wrapping_add(4));
                h.write_u32(up[1], edx);
                ecx = h.read_u32(reset.wrapping_add(8));
                h.put_f32(facing[0], x.r[6]);
                h.put_f32(facing[1], x.r[7]);
                h.write_u32(up[2], ecx);
                h.put_f32(facing[2], x.r[0]);
            } else {
                // `e07eb`: the up as the cross of the axis and the up.
                x.r[0] = h.f32_at(target[2]);
                x.r[1] = h.f32_at(up[1]);
                x.r[2] = h.f32_at(up[2]);
                x.mul(1, x.r[0]);
                x.mul(2, x.r[7]);
                x.sub(1, x.r[2]);
                x.r[2] = h.f32_at(up[0]);
                h.put_f32(target[0], x.r[1]);
                x.r[1] = h.f32_at(up[2]);
                x.mul(2, x.r[0]);
                x.r[0] = h.f32_at(up[0]);
                x.mul(1, x.r[6]);
                x.sub(1, x.r[2]);
                h.put_f32(target[1], x.r[1]);
                x.r[1] = h.f32_at(up[1]);
                x.mul(0, x.r[7]);
                x.mul(1, x.r[6]);
                x.sub(0, x.r[1]);
                h.put_f32(target[2], x.r[0]);
                call!(
                    "biped facing normalise 30bf0",
                    GuestCall::new(NORMALIZE)
                        .eax(target[0])
                        .ecx(ecx)
                        .edx(edx)
                        .ebx(forward[0])
                        .esi(esi)
                        .edi(body)
                );
                if x.cmp(x.r[0], h.f32_at(ZERO)).ja() {
                    x.r[0] = h.f32_at(target[2]);
                    x.r[1] = h.f32_at(target[1]);
                    x.r[3] = x.r[0];
                    x.mul(3, h.f32_at(up[1]));
                    x.r[2] = x.r[1];
                    x.mul(2, h.f32_at(up[2]));
                    x.sub(2, x.r[3]);
                    h.put_f32(facing[0], x.r[2]);
                    x.r[2] = h.f32_at(up[0]);
                    x.mul(2, x.r[0]);
                    x.r[0] = h.f32_at(target[0]);
                    x.r[3] = x.r[0];
                    x.mul(3, h.f32_at(up[2]));
                    x.mul(0, h.f32_at(up[1]));
                    x.sub(2, x.r[3]);
                    h.put_f32(facing[1], x.r[2]);
                    x.r[2] = h.f32_at(up[0]);
                    x.mul(2, x.r[1]);
                    x.sub(0, x.r[2]);
                    h.put_f32(facing[2], x.r[0]);
                }
            }
            call!(
                "biped facing normalise 30bf0",
                GuestCall::new(NORMALIZE)
                    .eax(facing[0])
                    .ecx(ecx)
                    .edx(edx)
                    .ebx(forward[0])
                    .esi(esi)
                    .edi(body)
            );
            x.r[3] = h.f32_at(facing[0]);
            x.r[1] = h.f32_at(facing[1]);
        }

        // `e090e`: a unit with a player turns its node orientations with
        // the facing.
        if h.field(part, UnitPart::PLAYER).0 != NONE {
            let gate = call!(
                "biped facing node turn gate bf5d0",
                GuestCall::new(NODE_TURN_GATE)
                    .eax(object)
                    .ecx(ecx)
                    .edx(edx)
                    .ebx(forward[0])
                    .esi(esi)
                    .edi(body)
            );
            if gate as u8 != 0 {
                x.r[0] = h.f32_at(forward[1]);
                x.mul(0, x.r[1]);
                x.r[1] = h.f32_at(forward[0]);
                x.mul(1, x.r[3]);
                x.add(0, x.r[1]);
                x.r[1] = h.f32_at(NODE_TURN_DOT);
                if x.cmp(x.r[1], x.r[0]).ja() {
                    let matrix = Frame::MATRIX.at(fr);
                    let orientation = Frame::ORIENTATION.at(fr);
                    push!(matrix);
                    call!(
                        "biped facing turn matrix 1417b0",
                        GuestCall::new(TURN_MATRIX)
                            .eax(gate)
                            .ecx(facing[0])
                            .edx(forward[0])
                            .ebx(forward[0])
                            .esi(esi)
                            .edi(body)
                            .args(stack!(1))
                    );
                    esi = matrix;
                    call!(
                        "biped facing matrix orientation 142360",
                        GuestCall::new(MATRIX_ORIENTATION)
                            .eax(orientation)
                            .ecx(facing[0])
                            .edx(forward[0])
                            .ebx(forward[0])
                            .esi(esi)
                            .edi(body)
                    );
                    let count = h.field(body, ORIENTATIONS_SIZE) as i32 as u32;
                    let other = h.field(body, OTHER_ORIENTATIONS) as i32 as u32;
                    let own = h.field(body, ORIENTATIONS) as i32 as u32;
                    let count = count >> 5;
                    let other = other.wrapping_add(body);
                    esi = own.wrapping_add(body);
                    if count as i32 > 0 {
                        push!(other, orientation);
                        let r = call!(
                            "biped facing node apply 11dbb0",
                            GuestCall::new(NODE_APPLY)
                                .eax(count)
                                .ecx(orientation)
                                .edx(other)
                                .ebx(forward[0])
                                .esi(esi)
                                .edi(body)
                                .args(stack!(2))
                        );
                        push!(esi, orientation);
                        call!(
                            "biped facing node apply 11dbb0",
                            GuestCall::new(NODE_APPLY)
                                .eax(r)
                                .ecx(orientation)
                                .edx(esi)
                                .ebx(forward[0])
                                .esi(esi)
                                .edi(body)
                                .args(stack!(2))
                        );
                    }
                }
            }
        }
        // `e09a2`: the turned facing is the forward.
        let turned = [
            h.read_u32(facing[0]),
            h.read_u32(facing[1]),
            h.read_u32(facing[2]),
        ];
        for (to, v) in forward.into_iter().zip(turned) {
            h.write_u32(to, v);
        }
    }

    // `e09b6`: the seat aim, for a biped in state 6 with a seat target.
    let seat_target = h.field(part, BipedPart::SEAT_TARGET);
    if seat_target == NONE || h.field(part, BipedPart::STATE) != 6 {
        let answer = h.field(fr, Frame::ANSWER);
        restore!();
        return answer;
    }
    let turn = Frame::SEAT_TURN.at(fr);
    let sine = Frame::SINE.at(fr);
    let tick = h.read_u32(TICK);
    x.r[0] = h.f32_at(tick.wrapping_add(4));
    x.mul(0, h.f32_at(SEAT_TURN_RATE));
    let sight_from = body.wrapping_add(SEAT_SIGHT_FROM);
    push!(target[0], sight_from, seat_target);
    h.put_f32(turn, x.r[0]);
    call!(
        "biped facing seat sight e5d50",
        GuestCall::new(SIGHT_FRAME)
            .eax(object)
            .ecx(sight_from)
            .edx(target[0])
            .ebx(object)
            .esi(esi)
            .edi(body)
            .args(stack!(3))
    );
    // The held weapon's aim byte gates the sight toward the target.
    let table = h.read_u32(OBJECTS);
    let data = h.read_u32(DatumArray::DATA.at(table));
    let own = h.read_u32(ObjectHeader::BODY.at(data.wrapping_add(header_offset)));
    let slot = h.field(kind_part(own), UnitPart::WEAPON_INDEX) as i32 as u32;
    let mut edx = (table & 0xffff_0000) | (slot & 0xffff);
    let weapon = if slot as u16 == 0xffff {
        NONE
    } else {
        h.element(
            kind_part(own),
            UnitPart::WEAPONS,
            slot as u16 as i16 as i32 as u32,
        )
        .0
    };
    let byte = call!(
        "biped facing weapon aim byte 1012c0",
        GuestCall::new(WEAPON_AIM_BYTE)
            .eax(own)
            .ecx(weapon)
            .edx(edx)
            .ebx(object)
            .esi(esi)
            .edi(body)
    );
    edx = (edx & !0xff) | (byte & 0xff);
    let go = call!(
        "biped facing seat aim test e63b0",
        GuestCall::new(SEAT_AIM_TEST)
            .eax(byte)
            .ecx(target[0])
            .edx(edx)
            .ebx(object)
            .esi(esi)
            .edi(body)
    );
    if go as u8 == 0 {
        restore!();
        return 1;
    }

    // `e0a46`: the sight from the aim, gated by the slot's weapon.
    let seat_target = h.field(part, BipedPart::SEAT_TARGET);
    let sight = words(fr, Frame::SIGHT);
    let aim = words(part, UnitPart::AIM);
    push!(sight[0], aim[0], seat_target);
    let esi = aim[0];
    call!(
        "biped facing aim sight e5d50",
        GuestCall::new(SIGHT_FRAME)
            .eax(object)
            .ecx(target[0])
            .edx(sight[0])
            .ebx(object)
            .esi(esi)
            .edi(body)
            .args(stack!(3))
    );
    let table = h.read_u32(OBJECTS);
    let data = h.read_u32(DatumArray::DATA.at(table));
    let own = h.read_u32(ObjectHeader::BODY.at(data.wrapping_add(header_offset)));
    let slot = h.field(kind_part(own), UnitPart::WEAPON_INDEX) as i32 as u32;
    let cx = (table & 0xffff_0000) | (slot & 0xffff);
    let weapon = call!(
        "biped facing slot weapon cbd50",
        GuestCall::new(SLOT_WEAPON)
            .eax(object)
            .ecx(cx)
            .edx(data)
            .ebx(object)
            .esi(esi)
            .edi(body)
    );
    let byte = call!(
        "biped facing weapon aim byte 1012c0",
        GuestCall::new(WEAPON_AIM_BYTE)
            .eax(weapon)
            .ecx(weapon)
            .edx(data)
            .ebx(object)
            .esi(esi)
            .edi(body)
    );
    let edx = (data & !0xff) | (byte & 0xff);
    let go = call!(
        "biped facing seat aim test e63b0",
        GuestCall::new(SEAT_AIM_TEST)
            .eax(byte)
            .ecx(sight[0])
            .edx(edx)
            .ebx(object)
            .esi(esi)
            .edi(body)
    );
    if go as u8 == 0 {
        restore!();
        return 1;
    }

    // `e0a96`: the turn clamped to the sight's yaw limits (`sight[0]`),
    // then the aim turned toward the target by it.
    x.r[0] = 0.0;
    x.r[7] = h.f32_at(turn);
    x.sub(0, x.r[7]);
    x.r[6] = x.r[0];
    x.r[0] = h.f32_at(sight[0]);
    if x.cmp(x.r[6], x.r[0]).ja() {
        h.put_f32(turn, x.r[6]);
    } else {
        let below = x.cmp(x.r[0], x.r[7]).ja();
        h.put_f32(turn, x.r[7]);
        if !below {
            h.put_f32(turn, x.r[0]);
        }
    }
    call!(
        "biped facing reference 11d090",
        GuestCall::new(REFERENCE)
            .eax(go)
            .ecx(aim[0])
            .edx(target[0])
            .ebx(object)
            .esi(esi)
            .edi(body)
    );
    f.ld(h.read_u32(turn));
    f.sin();
    x.r[0] = h.f32_at(aim[2]);
    x.r[2] = h.f32_at(target[1]);
    x.r[3] = h.f32_at(aim[1]);
    x.r[1] = h.f32_at(target[2]);
    x.r[4] = h.f32_at(target[0]);
    x.mul(3, x.r[1]);
    x.mul(1, h.f32_at(aim[0]));
    x.mul(0, x.r[2]);
    x.mul(2, h.f32_at(aim[0]));
    x.sub(0, x.r[3]);
    x.r[3] = h.f32_at(aim[2]);
    x.mul(3, x.r[4]);
    x.sub(1, x.r[3]);
    x.r[3] = x.r[1];
    x.r[1] = h.f32_at(aim[1]);
    x.mul(1, x.r[4]);
    x.sub(1, x.r[2]);
    h.write_u32(sine, f.store(true));
    f.ld(h.read_u32(turn));
    x.r[4] = h.f32_at(sine);
    f.cos();
    x.mul(0, x.r[4]);
    x.mul(3, x.r[4]);
    x.mul(1, x.r[4]);
    h.write_u32(turn, f.store(true));
    x.r[2] = h.f32_at(turn);
    x.r[5] = x.r[2];
    x.mul(5, h.f32_at(aim[0]));
    x.add(5, x.r[0]);
    x.r[0] = h.f32_at(aim[1]);
    x.mul(0, x.r[2]);
    x.add(0, x.r[3]);
    h.put_f32(aim[1], x.r[0]);
    x.r[0] = h.f32_at(aim[2]);
    x.mul(0, x.r[2]);
    x.add(0, x.r[1]);
    h.put_f32(aim[0], x.r[5]);
    h.put_f32(aim[2], x.r[0]);
    if h.field(body, tail::CROUCH_FORCED) != 0 {
        // The forced crouch turns it again within the pitch limit
        // (`sight[1]`), on the x87.
        x.r[0] = h.f32_at(sight[1]);
        if x.cmp(x.r[6], x.r[0]).ja() {
            h.put_f32(turn, x.r[6]);
        } else {
            let below = x.cmp(x.r[0], x.r[7]).ja();
            h.put_f32(turn, x.r[7]);
            if !below {
                h.put_f32(turn, x.r[0]);
            }
        }
        f.ld(h.read_u32(turn));
        f.sin();
        f.ld(h.read_u32(turn));
        f.cos();
        f.ld_st(0);
        f.op_mem(arith_op::MUL, h.read_u32(aim[0]));
        f.ld(h.read_u32(target[0]));
        f.op_st(arith_op::MUL, 0, 3);
        f.faddp();
        h.write_u32(aim[0], f.store(true));
        f.ld_st(0);
        f.op_mem(arith_op::MUL, h.read_u32(aim[1]));
        f.ld(h.read_u32(target[1]));
        f.op_st(arith_op::MUL, 0, 3);
        f.faddp();
        h.write_u32(aim[1], f.store(true));
        f.op_mem(arith_op::MUL, h.read_u32(aim[2]));
        f.ld(h.read_u32(target[2]));
        f.op_st(arith_op::MUL, 0, 2);
        f.faddp();
        h.write_u32(aim[2], f.store(true));
        f.store_st(0, true);
    }
    // `e0be9`: the aim is the desired aim, the look, the desired look and
    // the desired facing, each word as retail moves it.
    for to in [
        UnitPart::DESIRED_AIM,
        UnitPart::LOOK,
        UnitPart::DESIRED_LOOK,
    ] {
        let to = words(part, to);
        let a = h.read_u32(aim[0]);
        h.write_u32(to[0], a);
        let b = h.read_u32(aim[1]);
        let c = h.read_u32(aim[2]);
        h.write_u32(to[1], b);
        h.write_u32(to[2], c);
    }
    let a = h.read_u32(aim[0]);
    let b = h.read_u32(aim[1]);
    h.write_u32(desired[0], a);
    let c = h.read_u32(aim[2]);
    h.write_u32(desired[1], b);
    h.write_u32(desired[2], c);
    let flags = h.field(part, BipedPart::FLAGS);
    h.set_field(part, BipedPart::FLAGS, flags | 0x20);
    restore!();
    1
}
