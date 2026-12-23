//! The biped's seat update `e3380` and seat exit `e3700` as typed kernels
//! (docs/engine/sim-world/sim-world-design.md, slice K3), transcribed from
//! the disassembly. Every guest callee stays one [`Callout`] with the
//! registers and stack arguments retail sets; the frames are retail's, so a
//! callee handed a pointer into one reads what retail wrote there.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | [`seat_update`] (`e3380`) | stack: object; `ret 4` | none |
//! | [`seat_exit`] (`e3700`) | `eax` object | none |
//!
//! `e3380` acts for a biped riding a parent whose definition has `+bc`
//! bit 6, with a seat target (`+12c`) and an animation block (`+12a`) not
//! playing `0e0000c3`. At most once a seat interval (`+244` four seconds
//! back, the parent's `+34c` above a second, `+38c` half a second back) it
//! stamps the tick in `+38c`, casts a ray down from the biped's position
//! (`1697c0`, the ground probe's flags by the surface test `ddf60`, inline)
//! and, on a miss, a second one along the parent's velocity less gravity;
//! then it raises event `54`, `55` or `56` on the seat target (`1fb7e0`).
//!
//! `e3700` measures the biped's vertical speed (`ba1d0`, less the crouch
//! height `dd8e0` and the support's `109e00`, or the vehicle parent's), and
//! a biped in state 1 falling faster than the globals' falling element's
//! `+5c` takes the distance damage (`+28`: `d6660`, `d66d0`, `d7b80`) and,
//! outside game mode 2, is deleted (`b8540`) unless it is a player's or
//! `a7670` keeps it. With the classic jetpack cheat on, a player's biped
//! skips both after the speed is measured, as the original debug build's
//! `cheat_jetpack` made it.
//!
//! `A` below is `ESP` after the saved registers ([`UpdateFrame`],
//! [`ExitFrame`]), and a retail `[esp + x]` there is `A + x` (less each
//! argument pushed since).

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};
use sim_tags::generated::layout::Vehi;

use crate::callout::{Callout, bit};
use crate::fields::{Fields, kind_part};
use crate::kinds::biped::BipedPart;
use crate::object_core::ObjectCore;
use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;
use crate::unit_part::UnitPart;

const NONE: u32 = u32::MAX;

/// Bytes of `e3380`'s frame below the entry's `ESP`: `0x84` of locals and
/// four saved registers.
pub const UPDATE_FRAME_BYTES: u32 = 0x94;
/// Bytes of `e3700`'s frame: `0x9c` of locals and four saved registers.
pub const EXIT_FRAME_BYTES: u32 = 0xac;

/// The guest functions.
pub mod callee {
    /// `b9dd0`: an object's world position into `esi`.
    pub const WORLD_POSITION: u32 = 0x000b_9dd0;
    /// `1697c0`: casts a ray into a ray record.
    pub const SWEEP: u32 = 0x0016_97c0;
    /// `30bf0`: normalises the vector at `eax`; `xmm0` is its length.
    pub const NORMALIZE: u32 = 0x0003_0bf0;
    /// `24590`: the length of the vector at `eax`, in `st(0)`.
    pub const LENGTH: u32 = 0x0002_4590;
    /// `1fb7e0`: raises an event (`eax`) on an actor (`ecx`).
    pub const SEAT_EVENT: u32 = 0x001f_b7e0;
    /// `ba1d0`: the root's velocity into `ecx`.
    pub const ROOT_VELOCITY: u32 = 0x000b_a1d0;
    /// `dd8e0`: the crouch height's rate into the stack word; `al` whether
    /// there is one.
    pub const CROUCH_HEIGHT: u32 = 0x000d_d8e0;
    /// `109e00`: the support's velocity into the vector; `al` whether there
    /// is one.
    pub const SUPPORT_VELOCITY: u32 = 0x0010_9e00;
    /// `155b60`: drops the unit's player.
    pub const PLAYER_DROP: u32 = 0x0015_5b60;
    /// `d6660`: starts a damage packet from an effect.
    pub const DAMAGE_INIT: u32 = 0x000d_6660;
    /// `d66d0`: the damage's owner into the packet.
    pub const DAMAGE_OWNER: u32 = 0x000d_66d0;
    /// `d7b80`: sends the damage packet to the object.
    pub const DAMAGE_SEND: u32 = 0x000d_7b80;
    /// `a7670`: whether the object is kept from deletion.
    pub const KEEP: u32 = 0x000a_7670;
    /// `b8540`: deletes the object.
    pub const DELETE: u32 = 0x000b_8540;
}
use callee::*;

/// The guest globals and image constants.
pub mod global {
    /// The game time record's pointer: `+2` the ticks a second (`i16`),
    /// `+8` the tick.
    pub const TIME: u32 = 0x0051_0c54;
    /// The structure's pointer; its `+2c` is the surface flags (8 bytes each).
    pub const STRUCTURE: u32 = 0x004e_0340;
    /// The pointer to the down vector the seat ray runs along.
    pub const DOWN_VECTOR: u32 = 0x0046_87bc;
    /// The pointer to the world's gravity (a float).
    pub const GRAVITY: u32 = 0x0051_e9c4;
    /// The game globals tag's pointer; its `+144` is the falling element.
    pub const GLOBALS: u32 = 0x004e_034c;
    /// The game-mode record's pointer; its dword `+8` is the mode.
    pub const MODE_RECORD: u32 = 0x004e_6948;
    /// `0.5`, the ray's start lift, its length, the parent velocity's
    /// scale, the zero length, the hit height above which the seat is
    /// clear, the parent speed and length bounds.
    pub const K_HALF: u32 = 0x0045_dbbc;
    pub const K_LIFT: u32 = 0x0045_dd30;
    pub const K_REACH: u32 = 0x0045_dc18;
    pub const K_SCALE: u32 = 0x0045_dc0c;
    pub const K_ZERO: u32 = 0x0045_dbd8;
    pub const K_CLEAR: u32 = 0x0044_ae90;
    pub const K_SPEED: u32 = 0x0044_ae8c;
    pub const K_LENGTH: u32 = 0x0041_23ec;
}
use global::*;

/// The animation `e3380` leaves the seat alone in (block `+7c`).
const SEATED_NAME: u32 = 0x0e00_00c3;
/// The animation manager's current animation name (`+7c` of it).
const ANIMATION_NAME: u32 = 0x7c;
/// The ray flags of the ground probe, by `ddf60`'s answer.
const RAY_SURFACE: u32 = 0x0080_0001;
const RAY_GROUND: u32 = 0x0084_000d;
/// The events `e3380` raises on the seat target.
const EVENT_BLOCKED: u32 = 0x54;
const EVENT_SLOW: u32 = 0x55;
const EVENT_CLEAR: u32 = 0x56;
/// Definition `+bc`: the unit's flags; bit 6 lets a rider's seat update run.
const UNIT_FLAGS: Off<u32> = Off::new(0xbc);
/// Definition `+1f0`: the biped's flags; bit 2 exempts it from the fall.
const BIPED_FLAGS: Off<u32> = Off::new(0x1f0);
/// Parent body `+34c`: a vehicle's byte the seat update needs above a
/// second's ticks.
const PARENT_SEAT_TICKS: Off<u8> = Off::new(0x34c);
/// Parent body `+94`: the vector whose length bounds the slow event.
const PARENT_SPIN: u32 = 0x94;
/// A falling element's damage effect (`+28`) and its speed (`+5c`).
const ELEMENT_EFFECT: u32 = 0x28;
const ELEMENT_SPEED: u32 = 0x5c;

guest_layout::layout! {
    /// `e3380`'s frame at `A`.
    pub struct UpdateFrame: 0x94 {
        /// The ray's start: the position lifted against the direction.
        START start @ 0x10: [f32; 3],
        /// The parent's body, kept over the rays.
        PARENT parent @ 0x1c: u32,
        /// The ray's vector.
        REACH reach @ 0x20: [f32; 3],
        /// The parent's velocity less gravity, normalised.
        DIRECTION direction @ 0x2c: [f32; 3],
        /// The ray record ([`RayRecord`]).
        RAY ray @ 0x38: [u32; 12],
    }
}

guest_layout::layout! {
    /// The record [`callee::SWEEP`] fills, in [`UpdateFrame`].
    pub struct RayRecord: 0x30 {
        /// A word set to all ones before the ray.
        MARK mark @ 0x24: u16,
        /// The hit's point; its height above [`global::K_CLEAR`] clears the
        /// seat.
        HIT_POINT hit_point @ 0x28: [f32; 3],
    }
}

guest_layout::layout! {
    /// `e3700`'s frame at `A`.
    pub struct ExitFrame: 0xac {
        /// The globals' falling element.
        ELEMENT element @ 0x10: u32,
        /// The root's velocity, then the support's.
        VELOCITY velocity @ 0x14: [f32; 3],
        /// The crouch height's rate.
        CROUCH crouch @ 0x20: f32,
        /// The damage packet ([`DamagePacket`]).
        PACKET packet @ 0x24: [u32; 34],
    }
}

guest_layout::layout! {
    /// The damage packet in [`ExitFrame`] the damage callees fill.
    pub struct DamagePacket: 0x88 {
        /// Flags: bit 2 set before the owner.
        FLAGS flags @ 0x04: u32,
        /// The owner [`callee::DAMAGE_OWNER`] fills.
        OWNER owner @ 0x08: u32,
        /// A word set to all ones.
        MARK mark @ 0x7c: u16,
        /// A byte set to 1.
        MARKED marked @ 0x84: u8,
    }
}

/// Float `k` of the three-float field `f` of the structure at `base`.
fn component(base: u32, f: Off<[f32; 3]>, k: u32) -> u32 {
    f.at(base).wrapping_add(4 * k)
}

/// `ddf60 (object: eax) -> al`, inline: with no contact structure
/// (`ground_structure`) and no contact object (`ground_object`), bit 0 of
/// the flags of the surface `ground_surface` names.
pub fn ground_flag<H: Callout>(h: &H, object: u32) -> bool {
    let part = kind_part(h.body(Datum(object)));
    if h.field(part, BipedPart::GROUND_STRUCTURE) != NONE {
        return false;
    }
    let surface = h.field(part, BipedPart::GROUND_SURFACE);
    if surface == NONE || h.field(part, BipedPart::GROUND_OBJECT) != NONE {
        return false;
    }
    let flags = h.read_u32(h.read_u32(STRUCTURE).wrapping_add(0x2c));
    h.read_u8(flags.wrapping_add(surface.wrapping_mul(8)).wrapping_add(4)) & 1 != 0
}

/// The ray `1697c0` from [`UpdateFrame::START`] along
/// [`UpdateFrame::REACH`] into [`UpdateFrame::RAY`], with the flags
/// `ddf60` picks; whether it hit.
async fn seat_ray<H: Callout>(h: &mut H, a: u32, object: u32) -> bool {
    let ray = UpdateFrame::RAY.at(a);
    h.set_field(ray, RayRecord::MARK, 0xffff);
    let flags = if ground_flag(h, object) { RAY_SURFACE } else { RAY_GROUND };
    let g = GuestCall::new(SWEEP).args([flags, UpdateFrame::START.at(a), UpdateFrame::REACH.at(a), NONE, NONE, ray]);
    h.call("biped seat ray 1697c0", g).await.eax as u8 != 0
}

/// `e3380 (object: stack 0)`; `entry` is the callee's `ESP` at its first
/// instruction.
pub async fn seat_update<H: Callout>(h: &mut H, entry: u32, object: u32) {
    // `sub esp, 84h`, `ebp`, `edi`, and past the gates `ebx` and `esi`.
    let a = entry.wrapping_sub(UPDATE_FRAME_BYTES);
    h.enter(a);
    let ray = UpdateFrame::RAY.at(a);

    let body = h.body(Datum(object));
    // The parent is read whatever it is (`+14` as a slot).
    let parent = h.body(Datum(h.field(body, ObjectCore::PARENT).0));
    let gate = h.field(h.definition(h.read_u32(parent)), UNIT_FLAGS);
    // Stored before `ebx` and `esi` are pushed: `[esp + 14]` is `A + 1c`.
    h.set_field(a, UpdateFrame::PARENT, parent);
    if !bit(gate, 6) || h.field(kind_part(body), UnitPart::ACTOR).0 == NONE {
        return;
    }
    let block = body.wrapping_add(h.field(body, ObjectCore::ANIMATION_MANAGER) as u32);
    if h.read_u32(block.wrapping_add(ANIMATION_NAME)) == SEATED_NAME {
        return;
    }
    let time = h.read_u32(TIME);
    let tick = h.read_u32(time.wrapping_add(8));
    let rate = h.read_u16(time.wrapping_add(2)) as i16 as i32;
    let since = tick.wrapping_sub(h.field(kind_part(body), UnitPart::CONTROL_STAMP)) as i32;
    if since <= rate.wrapping_mul(4) || i32::from(h.field(parent, PARENT_SEAT_TICKS)) <= rate {
        return;
    }
    let mut s = Sse::new();
    let last = h.field(kind_part(body), BipedPart::STUCK_STAMP);
    if last != NONE {
        let half = s.mul(rate as f32, h.f32_at(K_HALF));
        let due = s.add(half, last as i32 as f32);
        if !s.above(tick as i32 as f32, due) {
            return;
        }
    }
    h.set_field(kind_part(body), BipedPart::STUCK_STAMP, tick);

    // The first ray: down from the position lifted by `[45dd30]`.
    let mut blocked = false;
    h.call("biped seat position b9dd0", GuestCall::new(WORLD_POSITION).eax(object).esi(UpdateFrame::START.at(a))).await;
    let down = h.read_u32(DOWN_VECTOR);
    let lift = h.f32_at(K_LIFT);
    let t = s.mul(h.f32_at(down), lift);
    let x = s.sub(h.f32_at(UpdateFrame::START.at(a)), t);
    let t = s.mul(h.f32_at(down.wrapping_add(4)), lift);
    h.put_f32(UpdateFrame::START.at(a), x);
    let y = s.sub(h.f32_at(component(a, UpdateFrame::START, 1)), t);
    let t = s.mul(h.f32_at(down.wrapping_add(8)), lift);
    let z = s.sub(h.f32_at(component(a, UpdateFrame::START, 2)), t);
    h.put_f32(component(a, UpdateFrame::START, 2), z);
    let reach = h.f32_at(K_REACH);
    let v = s.mul(h.f32_at(down), reach);
    h.put_f32(UpdateFrame::REACH.at(a), v);
    let v = s.mul(h.f32_at(down.wrapping_add(4)), reach);
    h.put_f32(component(a, UpdateFrame::REACH, 1), v);
    let v = s.mul(h.f32_at(down.wrapping_add(8)), reach);
    h.put_f32(component(a, UpdateFrame::START, 1), y);
    h.put_f32(component(a, UpdateFrame::REACH, 2), v);
    let hit = seat_ray(h, a, object).await;
    let mut parent = h.field(a, UpdateFrame::PARENT);
    if !hit {
        // The second ray: along the parent's velocity less gravity.
        let scale = h.f32_at(K_SCALE);
        let gravity = h.f32_at(h.read_u32(GRAVITY));
        let v = s.mul(h.f32_at(ObjectCore::VELOCITY.at(parent)), scale);
        h.put_f32(UpdateFrame::DIRECTION.at(a), v);
        let v = s.mul(h.f32_at(component(parent, ObjectCore::VELOCITY, 1)), scale);
        h.put_f32(component(a, UpdateFrame::DIRECTION, 1), v);
        let v = s.mul(h.f32_at(component(parent, ObjectCore::VELOCITY, 2)), scale);
        let g = s.mul(gravity, scale);
        let v = s.sub(v, g);
        blocked = true;
        h.put_f32(component(a, UpdateFrame::DIRECTION, 2), v);
        let length = h.call("biped seat normalise 30bf0", GuestCall::new(NORMALIZE).eax(UpdateFrame::DIRECTION.at(a))).await.xmm0 as u32;
        if s.above(f32::from_bits(length), h.f32_at(K_ZERO)) {
            h.call("biped seat position b9dd0", GuestCall::new(WORLD_POSITION).eax(object).esi(UpdateFrame::START.at(a))).await;
            let lift = h.f32_at(K_LIFT);
            let d0 = h.f32_at(UpdateFrame::DIRECTION.at(a));
            let (p0, p1) = (h.f32_at(UpdateFrame::START.at(a)), h.f32_at(component(a, UpdateFrame::START, 1)));
            let t = s.mul(d0, lift);
            h.put_f32(UpdateFrame::START.at(a), s.sub(p0, t));
            let d1 = h.f32_at(component(a, UpdateFrame::DIRECTION, 1));
            let t = s.mul(d1, lift);
            let y = s.sub(p1, t);
            let d2 = h.f32_at(component(a, UpdateFrame::DIRECTION, 2));
            h.put_f32(component(a, UpdateFrame::START, 1), y);
            let t = s.mul(d2, lift);
            let z = s.sub(h.f32_at(component(a, UpdateFrame::START, 2)), t);
            h.put_f32(component(a, UpdateFrame::START, 2), z);
            let reach = h.f32_at(K_REACH);
            let (v0, v1, v2) = (s.mul(d0, reach), s.mul(d1, reach), s.mul(d2, reach));
            h.put_f32(UpdateFrame::REACH.at(a), v0);
            h.put_f32(component(a, UpdateFrame::REACH, 1), v1);
            h.put_f32(component(a, UpdateFrame::REACH, 2), v2);
            if seat_ray(h, a, object).await {
                let (hz, hx, hy) = (h.read_u32(component(ray, RayRecord::HIT_POINT, 2)), h.read_u32(RayRecord::HIT_POINT.at(ray)), h.read_u32(component(ray, RayRecord::HIT_POINT, 1)));
                h.write_u32(component(a, UpdateFrame::REACH, 2), hz);
                let clear = s.above(h.f32_at(component(a, UpdateFrame::REACH, 2)), h.f32_at(K_CLEAR));
                h.write_u32(UpdateFrame::REACH.at(a), hx);
                h.write_u32(component(a, UpdateFrame::REACH, 1), hy);
                if clear {
                    blocked = false;
                }
            }
            parent = h.field(a, UpdateFrame::PARENT);
        }
    }

    let target = h.field(kind_part(body), UnitPart::ACTOR).0;
    if target == NONE {
        return;
    }
    let event = if blocked {
        EVENT_BLOCKED
    } else if s.above(h.f32_at(component(parent, ObjectCore::UP, 2)), h.f32_at(K_SPEED)) {
        let r = h.call("biped seat length 24590", GuestCall::new(LENGTH).eax(parent.wrapping_add(PARENT_SPIN))).await;
        let length = r.st0.unwrap_or_else(|| panic!("biped seat update: 24590 left no st(0)"));
        // `fld [4123ec]; fcomip st, st(1); fstp st(0)`: `ja`.
        let mut f = Fpu::new();
        f.ld_f80(length);
        f.ld(h.read_u32(K_LENGTH));
        let short = f.above();
        f.drop_top();
        if short { EVENT_SLOW } else { EVENT_CLEAR }
    } else {
        EVENT_CLEAR
    };
    let g = GuestCall::new(SEAT_EVENT).eax(event).ecx(target).edx(0).args([NONE, NONE]);
    h.call("biped seat event 1fb7e0", g).await;
}

/// `e3700 (object: eax)`; `entry` is the callee's `ESP` at its first
/// instruction. `jetpack` is the classic jetpack cheat in force for the
/// tick (`sim_game::cheats`): a player's biped then takes no falling
/// damage. The check sits where the original debug build makes it, after
/// the speed is measured, so the guest calls before it still run.
pub async fn seat_exit<H: Callout>(h: &mut H, entry: u32, object: u32, jetpack: bool) {
    // `sub esp, 9ch`, then `ebx`, `ebp`, `esi` and `edi`.
    let a = entry.wrapping_sub(EXIT_FRAME_BYTES);
    h.enter(a);

    let globals = h.read_u32(GLOBALS);
    let body = h.body(Datum(object));
    let flags = h.field(kind_part(body), UnitPart::FLAGS);
    let element = h.read_u32(globals.wrapping_add(0x144));
    h.set_field(a, ExitFrame::ELEMENT, element);
    let exempt = bit(flags, 9)
        || bit(h.field(h.definition(h.read_u32(body)), BIPED_FLAGS), 2)
        || bit(u32::from(h.read_u8(ObjectCore::DAMAGE_FLAGS.at(body))), 7);
    if h.read_u32(h.read_u32(MODE_RECORD).wrapping_add(8)) == 2 {
        return;
    }
    let velocity = || GuestCall::new(ROOT_VELOCITY).eax(object).ecx(ExitFrame::VELOCITY.at(a)).args([0]);
    let g = velocity();
    h.call("biped seat exit velocity ba1d0", g).await;
    let mut s = Sse::new();
    let mut speed = h.f32_at(component(a, ExitFrame::VELOCITY, 2));
    if bit(u32::from(h.read_u16(BipedPart::FLAGS.at(kind_part(body)))), 11) {
        let g = GuestCall::new(CROUCH_HEIGHT).edi(object).args([ExitFrame::CROUCH.at(a)]);
        if h.call("biped seat exit crouch dd8e0", g).await.eax as u8 != 0 {
            speed = s.sub(speed, h.field(a, ExitFrame::CROUCH));
        }
    }
    let g = GuestCall::new(SUPPORT_VELOCITY).args([object, ExitFrame::VELOCITY.at(a), 0]);
    if h.call("biped seat exit support 109e00", g).await.eax as u8 != 0 {
        speed = s.sub(speed, h.f32_at(component(a, ExitFrame::VELOCITY, 2)));
    }
    if !exempt {
        let parent = h.field(body, ObjectCore::PARENT).0;
        if parent != NONE {
            let pbody = h.body(Datum(parent));
            let kind = h.field(pbody, ObjectCore::BODY_KIND);
            // `shl edx, cl; test dl, 2`: a vehicle.
            if (1u32 << (kind & 31)) & 2 != 0 {
                if !bit(h.field(h.definition(h.read_u32(pbody)), Vehi::VEHICLE_FLAGS), 6) {
                    return;
                }
                let g = velocity();
                h.call("biped seat exit velocity ba1d0", g).await;
                speed = h.f32_at(component(a, ExitFrame::VELOCITY, 2));
            }
        }
    }
    if jetpack && h.field(kind_part(body), UnitPart::PLAYER).0 != NONE {
        return;
    }
    if h.field(kind_part(body), BipedPart::STATE) != 1 {
        return;
    }
    let element = h.field(a, ExitFrame::ELEMENT);
    let limit = s.sub(0.0, h.f32_at(element.wrapping_add(ELEMENT_SPEED)));
    if !s.above(limit, speed) {
        return;
    }
    if !exempt && !bit(u32::from(h.read_u8(ObjectCore::DAMAGE_FLAGS.at(body))), 2) {
        let b = h.field(kind_part(body), BipedPart::MARKS) | 0x80;
        h.set_field(kind_part(body), BipedPart::MARKS, b);
        if h.field(kind_part(body), UnitPart::PLAYER).0 != NONE {
            h.call("biped seat exit player 155b60", GuestCall::new(PLAYER_DROP).eax(object)).await;
        }
        // The packet at `A + 24`: its `+4` flags, `+8` owner, `+7c` and `+84`.
        let packet = ExitFrame::PACKET.at(a);
        let effect = h.read_u32(element.wrapping_add(ELEMENT_EFFECT));
        h.set_field(packet, DamagePacket::MARK, 0xffff);
        h.call("biped seat exit damage d6660", GuestCall::new(DAMAGE_INIT).edx(packet).args([effect])).await;
        let word = h.field(packet, DamagePacket::FLAGS) | 4;
        h.set_field(packet, DamagePacket::MARKED, 1);
        h.set_field(packet, DamagePacket::FLAGS, word);
        let r = h.call("biped seat exit damage d66d0", GuestCall::new(DAMAGE_OWNER).args([object, DamagePacket::OWNER.at(packet)])).await;
        let g = GuestCall::new(DAMAGE_SEND).eax(r.eax).ecx(packet).ebx(word).esi(body).edi(object).args([
            packet, object, NONE, NONE, NONE, 0,
        ]);
        h.call("biped seat exit damage d7b80", g).await;
    }
    if h.read_u32(h.read_u32(MODE_RECORD).wrapping_add(8)) == 2
        || !bit(h.field(body, ObjectCore::BODY_FLAGS), 18)
        || h.field(kind_part(body), UnitPart::PLAYER).0 != NONE
    {
        return;
    }
    if h.call("biped seat exit keep a7670", GuestCall::new(KEEP).eax(object)).await.eax as u8 != 0 {
        return;
    }
    h.call("biped seat exit delete b8540", GuestCall::new(DELETE).args([object])).await;
}
