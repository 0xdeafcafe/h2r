//! `104480..10494d` and `104937`: one marker of the shot, its point and
//! direction from the marker record, the unit's shot origin and the aim
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon fire"). `s` is
//! the frame base ([`super::FRAME`] below the entry `esp`), `i` the loop
//! index; the slots are [`Frame`]'s.
//!
//! The unit's root is found by following body `+24c` (`UnitPart::GUNNER`)
//! to its end. A root with a player aims through the player's shot aim
//! (`1a4c00`) or its shot assist target; one without aims through its
//! actor (`aim_source`, `1fddd0`).

use guest_layout::entry::GuestCall;
use guest_layout::unit::WEAPON_SLOTS;
use guest_layout::{Datum, Unit};
use sim_tags::generated::layout::WeapBarrels;

use super::{Frame, MarkerRecord, R, call, marker, record_flag, sext16, word_at};
use crate::callout::Callout;
use crate::damage::guest::IMAGE_ZERO;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::unit_part::UnitPart;
use crate::weapon::part::{BarrelState, WeaponPart};
use crate::weapon_fire::aim_source::{self, Args as AimArgs};
use crate::weapon_fire::origin::{self, callee::{CARRIER, SEGMENT_CLIP}};
use crate::weapon_fire::{NONE, eye, leaves, support};

/// The unit definition's flags, the first dword after the object's `0xbc`
/// bytes (no generated field names it); bit 3 is the origin's projection.
const UNIT_FLAGS: u32 = 0xbc;
/// The actor record's word that, at [`ACTOR_NOT_AIMING`], leaves the shot
/// unaimed.
const ACTOR_AIM_STATE: u32 = 0x6fe;
const ACTOR_NOT_AIMING: u16 = 4;
/// An actor record's size in the actors' array.
const ACTOR_SIZE: u32 = 0x888;

guest_layout::layout! {
    /// The shot assist block at [`UnitPart::SHOT_ASSIST_TARGET`].
    pub struct ShotAssist: 0x20 {
        /// The target object, none for none.
        TARGET target @ 0x00: u32,
        /// The target's node.
        NODE node @ 0x04: u16,
        /// The assist's score; a target counts above zero.
        SCORE score @ 0x1c: f32,
    }
}

/// The marker's point and direction, the unit's origin and the aim. False
/// when the marker does not fire or the aim source says there is no shot
/// (the iteration ends, `10554e`).
pub async fn locate<H: Callout>(h: &mut H, s: u32, r: &mut R, weapon: u32, barrel_arg: u32, i: u32) -> bool {
    let rec = h.field(s, Frame::RECORD);
    let state = h.field(s, Frame::BARREL_STATE);
    let count = h.field(s, Frame::MARKER_COUNT);
    // `104480`.
    let start = h.read_u32(call::VELOCITY_START);
    for k in 0..3 {
        let v = h.read_u32(start.wrapping_add(4 * k));
        h.write_u32(word_at(s, Frame::VELOCITY, k), v);
    }
    h.set_field(s, Frame::SUPPORTED, 0);
    h.set_field(s, Frame::SPEED, 0.0);
    h.set_field(s, Frame::AIM_ANGLE, 0.0);
    h.set_field(s, Frame::AIM, 0.0);
    h.set_field(s, Frame::HAS_PLAYER, 0);
    if (count as u16 as i16) > 1 && h.field(rec, WeapBarrels::FLAGS) & record_flag::ONE_MARKER != 0 {
        // Only the marker the barrel state's pick names fires: `cdq; idiv`.
        let pick = i32::from(h.field(state, BarrelState::MARKER_PICK));
        let rem = pick.wrapping_rem(i32::from(count as u16 as i16));
        if rem != i32::from(i as u16 as i16) {
            return false;
        }
    }
    // `1044f5`.
    let index = sext16(i);
    h.set_field(s, Frame::MARKER_INDEX, index);
    let off = index.wrapping_mul(super::RECORD);
    h.set_field(s, Frame::MARKER_OFFSET, off);
    let record = marker(s, off);
    for k in 0..3 {
        let p = h.read_u32(word_at(record, MarkerRecord::POINT, k));
        h.write_u32(word_at(s, Frame::POINT, k), p);
        let d = h.read_u32(word_at(record, MarkerRecord::DIRECTION, k));
        h.write_u32(word_at(s, Frame::DIRECTION, k), d);
    }
    h.set_field(s, Frame::TARGET, NONE);
    h.set_field(s, Frame::TARGET_NODE, 0xffff);
    let unit = h.field(s, Frame::UNIT);
    // `104937`: a record with no aim, or no unit, skips the aim.
    let flags = h.field(rec, WeapBarrels::FLAGS);
    if flags & record_flag::NO_AIM == 0 && unit != NONE && !with_unit(h, s, rec, weapon, barrel_arg, unit).await {
        return false;
    }
    // `10493b`: the registers the error region reads.
    let [dx, dy, dz] = h.field(s, Frame::DIRECTION);
    r.x2 = dy;
    r.x3 = dz;
    r.x5 = dx;
    true
}

/// `104556..10493b`: the unit's root and the aim. The returned flag is
/// false when the aim source answers no.
async fn with_unit<H: Callout>(h: &mut H, s: u32, rec: u32, weapon: u32, barrel_arg: u32, unit: u32) -> bool {
    h.set_field(s, Frame::UNIT_SLOT_BYTES, (unit & 0xffff).wrapping_mul(12));
    let ub = h.body(Datum(unit));
    if (h.field(ub, ObjectCore::DAMAGE_FLAGS) as u8 >> 2) & 1 != 0 {
        return true;
    }
    let udef = h.definition(h.read_u32(ub));
    let project = ((h.read_u32(udef.wrapping_add(UNIT_FLAGS)) >> 3) & 1) as u8;
    let part = kind_part(ub);
    let mut player = h.field(part, UnitPart::PLAYER).0;
    let mut actor = h.field(part, UnitPart::ACTOR).0;
    let mut assist = UnitPart::SHOT_ASSIST_TARGET.at(part);
    h.set_field(s, Frame::ACTOR, actor);
    h.set_field(s, Frame::PROJECT, project);
    h.set_field(s, Frame::AIMED, 1);
    if player != NONE {
        h.set_field(s, Frame::HAS_PLAYER, 1);
    }
    // Follow body `+24c` to its end: the root's links decide the rest.
    let first = h.field(part, UnitPart::GUNNER).0;
    let mut root = unit;
    let mut cur = first;
    while cur != NONE {
        root = cur;
        let rp = kind_part(h.body(Datum(cur)));
        actor = h.field(rp, UnitPart::ACTOR).0;
        player = h.field(rp, UnitPart::PLAYER).0;
        assist = UnitPart::SHOT_ASSIST_TARGET.at(rp);
        h.set_field(s, Frame::ACTOR, actor);
        cur = h.field(rp, UnitPart::GUNNER).0;
    }
    // An actor whose aim state is not aiming leaves the shot unaimed.
    if actor != NONE {
        let actors = h.read_u32(h.read_u32(call::ACTORS).wrapping_add(0x44));
        let record = actors.wrapping_add((actor & 0xffff).wrapping_mul(ACTOR_SIZE));
        if h.read_u16(record.wrapping_add(ACTOR_AIM_STATE)) == ACTOR_NOT_AIMING {
            h.set_field(s, Frame::AIMED, 0);
        }
    }
    if first != NONE {
        h.set_field(s, Frame::AIMED, 0);
    }
    let offset = if player != NONE { WeapBarrels::FIRST_PERSON_OFFSET.at(rec) } else { 0 };
    let a = origin::Args {
        object: root,
        velocity: Frame::VELOCITY.at(s),
        spread: offset,
        project: h.read_u32(Frame::PROJECT.at(s)) as u8,
        aim: h.read_u32(Frame::AIMED.at(s)) as u8,
        clip: 1,
    };
    // Six pushed words, then the return address.
    origin::shot_origin(h, s.wrapping_sub(28), Frame::DIRECTION.at(s), Frame::POINT.at(s), a).await;
    let ok = support::support_velocity(h, s.wrapping_sub(16), root, Frame::SUPPORT_VELOCITY.at(s), 1).await;
    h.set_field(s, Frame::SUPPORTED, u8::from(ok));
    project_velocity(h, s);
    if h.field(rec, WeapBarrels::FLAGS) & record_flag::ALL_MARKERS != 0 {
        // `104713`: the point again from the record, the eye, and a clip from the eye to it.
        let off = h.field(s, Frame::MARKER_OFFSET);
        let [x, y, z] = h.field(marker(s, off), super::words(MarkerRecord::POINT));
        h.write_u32(word_at(s, Frame::POINT, 0), x);
        h.write_u32(word_at(s, Frame::POINT, 2), z);
        h.write_u32(word_at(s, Frame::POINT, 1), y);
        let eye_at = Frame::EYE.at(s);
        eye::eye(h, s.wrapping_sub(4), eye_at, unit).await;
        let carrier = h.call("barrel fire carrier baf40", GuestCall::new(CARRIER).eax(unit)).await.eax;
        let clip_at = Frame::CLIP_POINT.at(s);
        let c = GuestCall::new(SEGMENT_CLIP).ebx(assist).esi(eye_at).edi(Frame::POINT.at(s)).edx(carrier).ecx(NONE).args([clip_at]);
        if h.call("barrel fire clip 16a7c0", c).await.eax as u8 != 0 {
            for k in 0..3 {
                let v = h.read_u32(word_at(s, Frame::CLIP_POINT, k));
                h.write_u32(word_at(s, Frame::POINT, k), v);
            }
        }
    }
    if player != NONE {
        return player_aim(h, s, rec, weapon, barrel_arg, ub, player, assist).await;
    }
    // `104890`: no player on the root, so its actor aims.
    let actor = h.field(s, Frame::ACTOR);
    if actor == NONE {
        return true;
    }
    let reference = if h.field(rec, WeapBarrels::FLAGS) & record_flag::MEAN_POINT != 0 { Frame::MEAN.at(s) } else { Frame::POINT.at(s) };
    let args = AimArgs { aim: Frame::AIM.at(s), angle: Frame::AIM_ANGLE.at(s), id: Frame::TARGET.at(s) };
    let al = aim_source::aim_source(h, s.wrapping_sub(16), actor, Frame::DIRECTION.at(s), reference, args).await;
    if al != 0
        && let Some(direction) = h.offhand_aim(actor, root, weapon).and_then(unit_direction)
        && is_left_weapon(h, root, weapon)
    {
        h.set_field(s, Frame::DIRECTION, direction);
        // The left controller supplies the direction and has no right-hand assist.
        h.set_field(s, Frame::AIM_ANGLE, 0.0);
        h.set_field(s, Frame::AIM, 0.0);
        h.set_field(s, Frame::TARGET, NONE);
        project_velocity(h, s);
        return true;
    }
    if h.field(rec, WeapBarrels::FLAGS) & record_flag::TRACKS_TARGET != 0 {
        let id = h.field(s, Frame::TARGET);
        if id != NONE {
            let header = h.header(Datum(id));
            let ty = h.read_u8(header.wrapping_add(3));
            let reset = if ty == 0 {
                h.read_u16(h.read_u32(header.wrapping_add(8)).wrapping_add(0x1fc)) == 0xffff
            } else {
                ty != 1
            };
            if reset {
                h.set_field(s, Frame::TARGET, NONE);
                h.set_field(s, Frame::TARGET_NODE, 0xffff);
            }
        }
    }
    al != 0
}

fn is_left_weapon<H: Callout>(h: &H, unit: u32, weapon: u32) -> bool {
    let body = h.body(Datum(unit));
    let slot = h.read_u8(body.wrapping_add(Unit::LEFT_WEAPON_INDEX.offset)) as i8;
    (0..WEAPON_SLOTS as i8).contains(&slot)
        && h.read_u32(body.wrapping_add(Unit::WEAPONS.offset).wrapping_add((slot as u32) * 4)) == weapon
}

/// The unit's velocity along the direction into [`Frame::SPEED`], not
/// below zero.
fn project_velocity<H: Callout>(h: &mut H, s: u32) {
    // Keep retail's operation order and its treatment of NaN.
    let [dx, dy, dz] = h.field(s, Frame::DIRECTION);
    let [vx, vy, vz] = h.field(s, Frame::VELOCITY);
    let mut speed = dx * vx;
    speed += dz * vz;
    speed += dy * vy;
    h.set_field(s, Frame::SPEED, speed);
    if 0.0 > speed {
        h.set_field(s, Frame::SPEED, 0.0);
    }
}

fn unit_direction(v: [f32; 3]) -> Option<[f32; 3]> {
    if !v.iter().all(|x| x.is_finite()) {
        return None;
    }
    let len = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    (len.is_finite() && len > 1e-6).then(|| v.map(|x| x / len))
}

/// `1047a8..104890`: the root has a player: its shot assist target, the
/// weapon's target, or the player's shot aim.
#[allow(clippy::too_many_arguments)]
async fn player_aim<H: Callout>(h: &mut H, s: u32, rec: u32, weapon: u32, barrel_arg: u32, ub: u32, player: u32, assist: u32) -> bool {
    let part = kind_part(ub);
    let slot = h.field(part, UnitPart::WEAPON_INDEX) as i16;
    let held = if slot as u16 == 0xffff {
        NONE
    } else {
        h.element(part, UnitPart::WEAPONS, i32::from(slot) as u32).0
    };
    h.set_field(s, Frame::CURRENT_WEAPON, u8::from(held == weapon));
    if h.field(rec, WeapBarrels::FLAGS) & record_flag::ASSIST_TARGET != 0
        && h.field(assist, ShotAssist::TARGET) != NONE
        && h.field(assist, ShotAssist::SCORE) > h.f32_at(IMAGE_ZERO)
    {
        let shaped = leaves::entry_shape(h, Datum(weapon), 1) as u8 != 0;
        let skip = shaped && barrel_arg as u16 == 1 && !leaves::seat_test(h, assist).await;
        if !skip {
            let id = h.field(assist, ShotAssist::TARGET);
            let node = h.field(assist, ShotAssist::NODE);
            h.set_field(s, Frame::TARGET, id);
            h.set_field(s, Frame::TARGET_NODE, node);
        }
        return true;
    }
    if h.field(rec, WeapBarrels::FLAGS) & record_flag::TRACKS_TARGET != 0 {
        let wp = kind_part(h.field(s, Frame::WEAPON_BODY));
        let target = h.field(wp, WeaponPart::TARGET);
        if target != NONE {
            let node = i32::from(h.field(wp, WeaponPart::TARGET_NODE)) as u16;
            h.set_field(s, Frame::TARGET, target);
            h.set_field(s, Frame::TARGET_NODE, node);
            return true;
        }
    }
    let hand = h.read_u32(Frame::CURRENT_WEAPON.at(s));
    let c = GuestCall::new(call::SEAT_SHOT_AIM).eax(Frame::DIRECTION.at(s)).ebx(Frame::POINT.at(s)).args([player, assist, hand]);
    h.call("barrel fire seat aim 1a4c00", c).await;
    true
}
