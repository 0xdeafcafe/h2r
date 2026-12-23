//! `104c12..1053e2`: the projectiles of one marker (docs/engine/sim-bridge/
//! lifted-to-rust-map.md, "Weapon fire"). The count is the record's
//! projectiles per shot, times the weapon's queued shots for the first
//! barrel (which then fires the second barrel's projectile), times one more
//! than the barrel state's extra shots; each projectile then:
//!
//! | Step | Does |
//! |---|---|
//! | placement | `b7930` fills the [`Placement`] from the projectile tag, the owner and the owner's block at [`Frame::OWNER_PLAYER`]; the point and direction go to its position and forward; a root with a player sets its flag bit 2 |
//! | tracer | when the barrel state's firing fraction is zero, or its rounds since a tracer reach the record's rounds between tracers, the projectile is a tracer and the count restarts |
//! | lerp | with the aim angle zero: `(hi - lo) * error + lo` for the record's error angle and dual error angle pairs, by the charge |
//! | spread | a cone (`146320`) unless the record's fixed spread and the weapon's shot flag bit 6 are set; with the record's same direction the first direction is kept for the rest; the up axis from the smallest component; `1055b0` turns the direction by the pattern |
//! | velocity | the direction scaled by the speed, plus the support velocity's part perpendicular to it, plus the aim's excess over the projectile's initial velocity |
//! | object | `b7b40` creates it; the damage scale, the shot word, the target and node, the flags, the enrolment (`a7870`), the source tag, `fa100`, and for a notified shot attached to a parent the node's point (`b8c00`, `141590`, `142570`) |

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::{Proj, Weap, WeapBarrels};
use x87::abi::arith_op;

use super::{Frame, PLACEMENT, Placement, R, call, is_zero, record_flag, word_at};
use crate::callout::Callout;
use crate::damage::guest::{IMAGE_EPSILON, IMAGE_ONE, IMAGE_ZERO};
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::projectile_hit::fpu::Fpu;
use crate::projectile_part::ProjectilePart;
use crate::unit_part::UnitPart;
use crate::weapon::part::{BarrelState, WeaponPart};
use crate::weapon_fire::{NONE, callee, fan, leaves, shots, spread};

/// The projectile definition's flags, the first dword after the object's
/// `0xbc` bytes (no generated field names it); bit 5 lets a notified shot
/// follow its parent's node.
const PROJECTILE_FLAGS: u32 = 0xbc;

/// The projectile body's fields the spawn writes that
/// [`ProjectilePart`] does not name, by body offset.
mod projectile_body {
    /// The target's node, beside `ProjectilePart::TARGET`.
    pub const TARGET_NODE: u32 = 0x148;
    /// The object the projectile is attached to, and its node word.
    pub const PARENT: u32 = 0x150;
    pub const PARENT_NODE: u32 = 0x154;
    /// The damage scale: `1 - charge + charge * dual_wield_damage_scale`.
    pub const DAMAGE_SCALE: u32 = 0x188;
    /// The weapon's tag, the projectile's source.
    pub const SOURCE_TAG: u32 = 0x1a4;
    /// The shot record's low word.
    pub const SHOT_WORD: u32 = 0x1a8;
}

/// [`ProjectilePart::FLAGS`] bits the spawn sets and tests.
mod projectile_flag {
    /// Cleared for a projectile that is not a tracer.
    pub const TRACER: u32 = 1 << 1;
    /// Set when the shot has an aim above zero.
    pub const AIMED: u32 = 1 << 8;
    /// Both needed for a notified shot to follow its parent's node.
    pub const ATTACHED: u32 = 1 << 11;
    pub const FOLLOWS_NODE: u32 = 1 << 13;
}

/// A row of `probe.weapon`'s `commands` for the shot of `weapon`: the typed
/// kernel calls the projectile step directly, so no hook sees a projectile
/// launched (or refused) and the probe's `projectiles` stay empty.
fn trace(weapon: u32, what: impl FnOnce() -> String) {
    crate::steps::trace("weapon", weapon, what);
}

/// The projectiles of the marker: the count, then each.
pub async fn run<H: Callout>(h: &mut H, s: u32, r: &mut R, weapon: u32, barrel_arg: u32) {
    let rec = h.field(s, Frame::RECORD);
    let state = h.field(s, Frame::BARREL_STATE);
    let mut tag = h.field(rec, WeapBarrels::PROJECTILE).0;
    let mut per = u32::from(h.field(rec, WeapBarrels::PROJECTILES_PER_SHOT) as u16);
    if barrel_arg as u16 == 0 {
        let wb = h.field(s, Frame::WEAPON_BODY);
        let queued = h.field(kind_part(wb), WeaponPart::QUEUED_SHOTS);
        if queued > 0 {
            let def = h.field(s, Frame::DEFINITION);
            tag = h.field(h.field(def, Weap::BARRELS).wrapping_add(WeapBarrels::SIZE), WeapBarrels::PROJECTILE).0;
            per = u32::from((per as u16).wrapping_mul(queued as u16));
            h.set_field(kind_part(wb), WeaponPart::QUEUED_SHOTS, 0);
        }
    }
    let extra = h.field(state, BarrelState::EXTRA_SHOTS);
    h.set_field(s, Frame::PROJECTILE_TAG, tag);
    h.set_field(s, Frame::PROJECTILES, per);
    if extra != 0 {
        per = (u32::from(extra) + 1).wrapping_mul(per);
        h.set_field(s, Frame::PROJECTILES, per);
        h.set_field(state, BarrelState::EXTRA_SHOTS, 0);
    }
    if tag == NONE {
        trace(weapon, || "barrel names no projectile: nothing is launched".into());
        return;
    }
    // A projectile with a conical spread is `yaw * pitch` rays for each of the barrel's.
    if let Some(fan) = fan::of(h, tag) {
        per = per.wrapping_mul(fan.count());
        h.set_field(s, Frame::PROJECTILES, per);
    }
    let owner = leaves::owner(h, Datum(weapon)).await;
    h.set_field(s, Frame::SPAWN_OWNER, owner);
    h.set_field(s, Frame::PROJECTILE, 0);
    if (h.read_u16(Frame::PROJECTILES.at(s)) as i16) <= 0 {
        trace(weapon, || format!("projectile {tag:#x}: the shot's count is {per}, nothing is launched"));
        return;
    }
    loop {
        shot(h, s, r, weapon).await;
        let j = h.field(s, Frame::PROJECTILE).wrapping_add(1);
        h.set_field(s, Frame::PROJECTILE, j);
        // `cmp ax, [esp+20h]; jl`: words, signed.
        if (j as u16 as i16) >= (h.read_u16(Frame::PROJECTILES.at(s)) as i16) {
            break;
        }
    }
}

/// One projectile, `104cc0..1053ce`.
async fn shot<H: Callout>(h: &mut H, s: u32, r: &mut R, weapon: u32) {
    let placement = s.wrapping_add(PLACEMENT);
    let rec = h.field(s, Frame::RECORD);
    let state = h.field(s, Frame::BARREL_STATE);
    let wb = h.field(s, Frame::WEAPON_BODY);
    let owner = h.field(s, Frame::SPAWN_OWNER);
    h.set_field(s, Frame::TRACER, 0);
    let team = if owner != NONE {
        let ob = h.body(Datum(owner));
        h.set_field(s, Frame::PLACEMENT_OWNER, owner);
        let player = h.field(kind_part(ob), UnitPart::PLAYER).0;
        h.set_field(s, Frame::OWNER_PLAYER, player);
        h.field(kind_part(ob), UnitPart::TEAM) as u16
    } else {
        h.set_field(s, Frame::PLACEMENT_OWNER, NONE);
        h.set_field(s, Frame::OWNER_PLAYER, NONE);
        0xffff
    };
    // `push edx` (the owner block) is in flight: retail's `+b4` is `OWNER_TEAM`, its `+a4` `PROJECTILE_TAG`.
    h.set_field(s, Frame::OWNER_TEAM, team);
    let tag = h.field(s, Frame::PROJECTILE_TAG);
    let c = GuestCall::new(call::PLACEMENT_INIT).eax(tag).ecx(owner).edx(Frame::OWNER_PLAYER.at(s)).esi(placement).args([tag, owner, Frame::OWNER_PLAYER.at(s)]);
    h.call("barrel fire placement b7930", c).await;
    for k in 0..3 {
        let p = h.read_u32(word_at(s, Frame::POINT, k));
        h.write_u32(word_at(placement, Placement::POSITION, k), p);
        let d = h.read_u32(word_at(s, Frame::DIRECTION, k));
        h.write_u32(word_at(placement, Placement::FORWARD, k), d);
    }
    if h.field(s, Frame::HAS_PLAYER) != 0 {
        let f = h.field(placement, Placement::FLAGS);
        h.set_field(placement, Placement::FLAGS, f | 4);
    }

    // `104d8c`: the shot counter.
    r.x0 = h.field(state, BarrelState::FIRING);
    r.x7 = 0.0;
    let reset = |h: &mut H| {
        h.set_field(s, Frame::TRACER, 1);
        h.set_field(state, BarrelState::ROUNDS_SINCE_TRACER, 0);
    };
    if is_zero(r.x0) {
        reset(h);
    } else {
        let limit = h.field(rec, WeapBarrels::ROUNDS_BETWEEN_TRACERS) as u16;
        let n = h.field(state, BarrelState::ROUNDS_SINCE_TRACER);
        h.set_field(state, BarrelState::ROUNDS_SINCE_TRACER, n.wrapping_add(1));
        if (n as i16) >= (limit as i16) {
            reset(h);
        }
    }

    // `104dbe`: the aim angle, from the record's pair of ranges by the charge.
    r.x0 = h.field(s, Frame::AIM_ANGLE);
    if !is_zero(r.x0) {
        r.x3 = h.field(s, Frame::CHARGE);
    } else {
        r.x0 = h.element(rec, WeapBarrels::ERROR_ANGLE, 0);
        r.x5 = h.field(state, BarrelState::ERROR);
        if is_zero(r.x0) {
            r.x0 = h.field(rec, WeapBarrels::DUAL_ERROR_ANGLE_MIN);
        }
        r.x1 = h.element(rec, WeapBarrels::ERROR_ANGLE, 1);
        r.x4 = if is_zero(r.x1) { h.field(rec, WeapBarrels::DUAL_ERROR_ANGLE_MAX) } else { h.element(rec, WeapBarrels::ERROR_ANGLE, 1) };
        r.x3 = h.field(s, Frame::CHARGE); // 00104e0a movss xmm3,[esp+58h]
        r.x2 = h.f32_at(IMAGE_ONE); // 00104e10 movss xmm2,[45DBC0h]
        r.x1 = h.field(rec, WeapBarrels::DUAL_ERROR_ANGLE_MIN); // 00104e18 movss xmm1,[ebp+74h]
        r.x0 *= r.x3; // 00104e1d mulss xmm0,xmm3
        r.x2 -= r.x3; // 00104e21 subss xmm2,xmm3
        r.x1 *= r.x2; // 00104e25 mulss xmm1,xmm2
        r.x1 += r.x0; // 00104e29 addss xmm1,xmm0
        r.x0 = h.field(rec, WeapBarrels::DUAL_ERROR_ANGLE_MAX); // 00104e2d movss xmm0,[ebp+78h]
        r.x0 *= r.x2; // 00104e32 mulss xmm0,xmm2
        r.x4 *= r.x3; // 00104e36 mulss xmm4,xmm3
        r.x0 += r.x4; // 00104e3a addss xmm0,xmm4
        r.x0 -= r.x1; // 00104e3e subss xmm0,xmm1
        r.x0 *= r.x5; // 00104e42 mulss xmm0,xmm5
        r.x0 += r.x1; // 00104e46 addss xmm0,xmm1
        h.set_field(s, Frame::AIM_ANGLE, r.x0); // 00104e4a movss [esp+54h],xmm0
    }

    // `104e58`: the cone.
    let flags = h.field(rec, WeapBarrels::FLAGS);
    if !(flags & record_flag::FIXED_SPREAD != 0 && (h.field(kind_part(wb), WeaponPart::SHOT_FLAGS) >> 6) & 1 != 0) {
        let hi = h.read_u32(Frame::AIM_ANGLE.at(s));
        r.x0 = h.f32_at(IMAGE_ONE);
        r.x1 = h.field(rec, WeapBarrels::MINIMUM_ERROR);
        let seed = h.read_u32(call::RANDOM_STATE);
        r.x0 -= r.x3;
        r.x0 *= h.field(rec, WeapBarrels::DUAL_MINIMUM_ERROR);
        r.x1 *= r.x3;
        r.x0 += r.x1;
        let out = word_at(placement, Placement::FORWARD, 0);
        let c = GuestCall::new(call::CONE).eax(out).ecx(out).edi(seed).args([r.x0.to_bits(), hi]);
        h.call("barrel fire cone 146320", c).await;
        r.x7 = 0.0;
    }
    if flags & record_flag::SAME_DIRECTION != 0 {
        // The first projectile's direction is kept for the rest.
        let (from, to) = if h.read_u16(Frame::PROJECTILE.at(s)) == 0 { (word_at(placement, Placement::FORWARD, 0), Frame::FIRST_DIRECTION.at(s)) } else { (Frame::FIRST_DIRECTION.at(s), word_at(placement, Placement::FORWARD, 0)) };
        for k in 0..3 {
            let v = h.read_u32(from.wrapping_add(4 * k));
            h.write_u32(to.wrapping_add(4 * k), v);
        }
    }

    // `104f1d`: an axis perpendicular to the direction, from its smallest component.
    let ax = h.f32_at(word_at(placement, Placement::FORWARD, 0)).abs();
    h.set_field(s, Frame::ABS_X, ax);
    let ay = h.f32_at(word_at(placement, Placement::FORWARD, 1)).abs();
    h.set_field(s, Frame::SCRATCH_FLOAT, ay);
    let az = h.f32_at(word_at(placement, Placement::FORWARD, 2)).abs();
    h.set_field(s, Frame::ABS_Z, az);
    r.x0 = az;
    if ay >= ax && az >= ax {
        r.x0 = h.f32_at(word_at(placement, Placement::FORWARD, 2));
        r.x1 = r.x7 - h.f32_at(word_at(placement, Placement::FORWARD, 1));
        r.x3 = r.x7;
    } else {
        // `comiss xmm0, [18]`: the third against the second.
        let lower = !(az >= ay);
        r.x0 = r.x7;
        if lower {
            r.x3 = h.f32_at(word_at(placement, Placement::FORWARD, 1));
            r.x0 -= h.f32_at(word_at(placement, Placement::FORWARD, 0));
            r.x1 = r.x7;
        } else {
            r.x1 = h.f32_at(word_at(placement, Placement::FORWARD, 0));
            r.x3 = r.x7;
            r.x3 -= h.f32_at(word_at(placement, Placement::FORWARD, 2));
        }
    }
    let mut fp = Fpu::new();
    h.put_f32(word_at(placement, Placement::UP, 0), r.x3);
    fp.ld(h.read_u32(word_at(placement, Placement::UP, 0)));
    fp.op_mem(arith_op::MUL, h.read_u32(word_at(placement, Placement::UP, 0)));
    h.put_f32(word_at(placement, Placement::UP, 2), r.x1);
    fp.ld(h.read_u32(word_at(placement, Placement::UP, 2)));
    h.put_f32(word_at(placement, Placement::UP, 1), r.x0);
    fp.op_mem(arith_op::MUL, h.read_u32(word_at(placement, Placement::UP, 2)));
    fp.faddp();
    fp.ld(h.read_u32(word_at(placement, Placement::UP, 1)));
    fp.op_mem(arith_op::MUL, h.read_u32(word_at(placement, Placement::UP, 1)));
    fp.faddp();
    fp.sqrt();
    h.write_u32(Frame::SCRATCH_FLOAT.at(s), fp.store(false));
    fp.abs();
    fp.ld(h.read_u32(IMAGE_EPSILON));
    // `fcomip st, st(1); fstp st(0); ja`: the smallest length that counts is above this one.
    let tiny = fp.above();
    fp.drop_top();
    if !tiny {
        r.x2 = h.f32_at(IMAGE_ONE);
        r.x2 /= h.field(s, Frame::SCRATCH_FLOAT);
        r.x4 = r.x2;
        r.x4 *= r.x3;
        r.x0 *= r.x2;
        r.x1 *= r.x2;
        h.put_f32(word_at(placement, Placement::UP, 0), r.x4);
        h.put_f32(word_at(placement, Placement::UP, 1), r.x0);
        h.put_f32(word_at(placement, Placement::UP, 2), r.x1);
    }

    // `105044`: the pattern turns the direction about the axis.
    let count = h.field(s, Frame::PROJECTILES);
    let scale = h.field(rec, WeapBarrels::DISTRIBUTION_ANGLE);
    let mode = h.field(rec, WeapBarrels::DISTRIBUTION_FUNCTION);
    let index = h.field(s, Frame::PROJECTILE);
    // The barrel's pattern steps by its own projectile, the fan by the ray within it.
    let fan = fan::of(h, tag);
    let rays = fan.map_or(1, |f| f.count());
    spread::rotate(h, word_at(placement, Placement::FORWARD, 0), word_at(placement, Placement::UP, 0), index / rays, mode, scale, (count / rays) as u8);
    if let Some(f) = fan {
        fan::turn_at(h, word_at(placement, Placement::FORWARD, 0), &f, index % rays);
    }

    // `10506b`: the velocity.
    r.x0 = h.field(s, Frame::SPEED); // 0010506b movss xmm0,[esp+8Ch]
    r.x3 = h.f32_at(word_at(placement, Placement::FORWARD, 1)); // 00105074 movss xmm3,[esp+130h]
    r.x4 = h.f32_at(word_at(placement, Placement::FORWARD, 2)); // 0010507d movss xmm4,[esp+134h]
    // TODO mov al,[esp+27h]
    // TODO test al,al
    r.x1 = h.f32_at(word_at(placement, Placement::FORWARD, 0)); // 0010508c movss xmm1,[esp+12Ch]
    r.x2 = r.x3; // 00105095 movaps xmm2,xmm3
    r.x5 = r.x4; // 00105098 movaps xmm5,xmm4
    r.x1 *= r.x0; // 0010509b mulss xmm1,xmm0
    r.x2 *= r.x0; // 0010509f mulss xmm2,xmm0
    r.x5 *= r.x0; // 001050a3 mulss xmm5,xmm0
    h.put_f32(word_at(placement, Placement::VELOCITY, 0), r.x1); // 001050a7 movss [esp+144h],xmm1
    h.put_f32(word_at(placement, Placement::VELOCITY, 1), r.x2); // 001050b0 movss [esp+148h],xmm2
    h.put_f32(word_at(placement, Placement::VELOCITY, 2), r.x5); // 001050b9 movss [esp+14Ch],xmm5
    if h.field(s, Frame::SUPPORTED) != 0 {
        r.x6 = h.f32_at(word_at(placement, Placement::FORWARD, 0)); // 001050c8 movss xmm6,[esp+12Ch]
        r.x2 = h.f32_at(word_at(s, Frame::SUPPORT_VELOCITY, 2)); // 001050d1 movss xmm2,[esp+0F4h]
        r.x1 = r.x2; // 001050da movaps xmm1,xmm2
        r.x1 *= r.x4; // 001050dd mulss xmm1,xmm4
        r.x0 = r.x6; // 001050e1 movaps xmm0,xmm6
        r.x0 *= h.f32_at(word_at(s, Frame::SUPPORT_VELOCITY, 0)); // 001050e4 mulss xmm0,[esp+0ECh]
        r.x0 += r.x1; // 001050ed addss xmm0,xmm1
        r.x1 = h.f32_at(word_at(s, Frame::SUPPORT_VELOCITY, 1)); // 001050f1 movss xmm1,[esp+0F0h]
        r.x5 = r.x1; // 001050fa movaps xmm5,xmm1
        r.x5 *= r.x3; // 001050fd mulss xmm5,xmm3
        r.x0 += r.x5; // 00105101 addss xmm0,xmm5
        r.x5 = r.x0; // 00105105 movaps xmm5,xmm0
        r.x5 *= r.x6; // 00105108 mulss xmm5,xmm6
        r.x6 = r.x3; // 0010510c movaps xmm6,xmm3
        r.x6 *= r.x0; // 0010510f mulss xmm6,xmm0
        r.x7 = r.x4; // 00105113 movaps xmm7,xmm4
        r.x7 *= r.x0; // 00105116 mulss xmm7,xmm0
        r.x0 = h.f32_at(word_at(s, Frame::SUPPORT_VELOCITY, 0)); // 0010511a movss xmm0,[esp+0ECh]
        r.x2 -= r.x7; // 00105123 subss xmm2,xmm7
        r.x2 += h.f32_at(word_at(placement, Placement::VELOCITY, 2)); // 00105127 addss xmm2,[esp+14Ch]
        r.x7 = 0.0; // 00105130 xorps xmm7,xmm7
        r.x0 -= r.x5; // 00105133 subss xmm0,xmm5
        r.x0 += h.f32_at(word_at(placement, Placement::VELOCITY, 0)); // 00105137 addss xmm0,[esp+144h]
        r.x1 -= r.x6; // 00105140 subss xmm1,xmm6
        r.x1 += h.f32_at(word_at(placement, Placement::VELOCITY, 1)); // 00105144 addss xmm1,[esp+148h]
        h.put_f32(word_at(placement, Placement::VELOCITY, 2), r.x2); // 0010514d movss [esp+14Ch],xmm2
        r.x5 = r.x2; // 00105156 movaps xmm5,xmm2
        h.put_f32(word_at(placement, Placement::VELOCITY, 1), r.x1); // 00105159 movss [esp+148h],xmm1
        r.x2 = r.x1; // 00105162 movaps xmm2,xmm1
        h.put_f32(word_at(placement, Placement::VELOCITY, 0), r.x0); // 00105165 movss [esp+144h],xmm0
        r.x1 = r.x0; // 0010516e movaps xmm1,xmm0
    }
    r.x0 = h.field(s, Frame::AIM);
    if r.x0 > r.x7 {
        let def = h.definition(h.field(rec, WeapBarrels::PROJECTILE).0);
        r.x6 = h.field(def, Proj::INITIAL_VELOCITY);
        if r.x6 > r.x0 {
            r.x0 -= r.x6; // 001051a1 subss xmm0,xmm6
            r.x6 = r.x0; // 001051a5 movaps xmm6,xmm0
            r.x6 *= h.f32_at(word_at(placement, Placement::FORWARD, 0)); // 001051a8 mulss xmm6,[esp+12Ch]
            r.x3 *= r.x0; // 001051b1 mulss xmm3,xmm0
            r.x4 *= r.x0; // 001051b5 mulss xmm4,xmm0
            r.x6 += r.x1; // 001051b9 addss xmm6,xmm1
            r.x3 += r.x2; // 001051bd addss xmm3,xmm2
            r.x4 += r.x5; // 001051c1 addss xmm4,xmm5
            h.put_f32(word_at(placement, Placement::VELOCITY, 0), r.x6); // 001051c5 movss [esp+144h],xmm6
            h.put_f32(word_at(placement, Placement::VELOCITY, 1), r.x3); // 001051ce movss [esp+148h],xmm3
            h.put_f32(word_at(placement, Placement::VELOCITY, 2), r.x4); // 001051d7 movss [esp+14Ch],xmm4
        }
    }

    // `1051e0`: the object.
    if h.field(s, Frame::MAKES_OBJECTS) == 0 {
        trace(weapon, || format!("projectile {tag:#x}: the mode makes no object for this barrel"));
        return;
    }
    let handle = h.call("barrel fire create b7b40", GuestCall::new(call::OBJECT_CREATE).args([placement])).await.eax;
    h.set_field(s, Frame::PROJECTILE_OBJECT, handle);
    if handle == NONE {
        trace(weapon, || format!("projectile {tag:#x}: object creation (b7b40) refused"));
        return;
    }
    trace(weapon, || format!("projectile {handle:#x} of {tag:#x} created"));
    let nb = h.body(Datum(handle));
    let shot_word = h.read_u16(Frame::SHOT_RECORD.at(s));
    r.x1 = h.field(rec, WeapBarrels::DUAL_WIELD_DAMAGE_SCALE);
    r.x0 = h.field(s, Frame::CHARGE);
    r.x2 = h.f32_at(IMAGE_ONE);
    r.x1 *= r.x0;
    r.x2 -= r.x0;
    r.x0 = h.field(s, Frame::AIM);
    r.x1 += r.x2;
    h.put_f32(nb.wrapping_add(projectile_body::DAMAGE_SCALE), r.x1);
    h.write_u16(nb.wrapping_add(projectile_body::SHOT_WORD), shot_word);
    if r.x0 > h.f32_at(IMAGE_ZERO) {
        let f = h.field(kind_part(nb), ProjectilePart::FLAGS);
        h.set_field(kind_part(nb), ProjectilePart::FLAGS, f | projectile_flag::AIMED);
    }
    let target = h.field(s, Frame::TARGET);
    h.set_field(kind_part(nb), ProjectilePart::TARGET, Datum(target));
    let node = h.read_u32(Frame::TARGET_NODE.at(s));
    h.write_u32(nb.wrapping_add(projectile_body::TARGET_NODE), node);
    if h.field(s, Frame::TRACER) == 0 {
        let f = h.field(kind_part(nb), ProjectilePart::FLAGS);
        h.set_field(kind_part(nb), ProjectilePart::FLAGS, f & !projectile_flag::TRACER);
    }
    if h.field(s, Frame::ENROLL) != 0 {
        h.call("barrel fire notify a7870", GuestCall::new(call::OBJECT_ENROLL).args([handle])).await;
    }
    let source = h.read_u32(wb);
    h.write_u32(nb.wrapping_add(projectile_body::SOURCE_TAG), source);
    // The call pushes its return address.
    shots::barrel_projectile(h, handle, s.wrapping_sub(4)).await;

    // `1052ca`: a notified projectile attached to a parent follows its node's point.
    if h.field(s, Frame::NOTIFY) == 0 || h.field(rec, WeapBarrels::PREDICTION_TYPE) != 2 {
        return;
    }
    let f = h.field(kind_part(nb), ProjectilePart::FLAGS);
    if f & projectile_flag::ATTACHED == 0 {
        return;
    }
    let def = h.definition(h.read_u32(nb));
    if (h.read_u32(def.wrapping_add(PROJECTILE_FLAGS)) >> 5) & 1 == 0 || f & projectile_flag::FOLLOWS_NODE == 0 {
        return;
    }
    let parent = h.read_u32(nb.wrapping_add(projectile_body::PARENT));
    if h.field(h.body(Datum(parent)), ObjectCore::ENTITY) == NONE {
        return;
    }
    h.set_field(s, Frame::NODE_COUNT, 0);
    let nodes = h.call("barrel fire nodes b8c00", GuestCall::new(call::NODE_TABLE).eax(parent).args([Frame::NODE_COUNT.at(s)])).await.eax;
    let bx = h.read_u16(nb.wrapping_add(projectile_body::PARENT_NODE));
    h.set_field(s, Frame::NODES, nodes);
    if (bx as i16) < 0 {
        return;
    }
    let index = i32::from(bx as i16);
    if index >= h.field(s, Frame::NODE_COUNT) as i32 {
        return;
    }
    h.call("barrel fire position b9dd0", GuestCall::new(callee::WORLD_POSITION).eax(handle).esi(Frame::NODE_POSITION.at(s))).await;
    let matrix = nodes.wrapping_add((index as u32).wrapping_mul(0x34));
    h.call("barrel fire matrix 141590", GuestCall::new(call::NODE_MATRIX).eax(Frame::NODE_MATRIX.at(s)).ecx(matrix)).await;
    let c = GuestCall::new(call::NODE_POINT).eax(Frame::NODE_POSITION.at(s)).edx(Frame::NOTICE_POINT.at(s)).args([Frame::NODE_MATRIX.at(s)]);
    h.call("barrel fire point 142570", c).await;
    // `bx` over the high half the register held, the dword at `TARGET_NODE`.
    let high = h.read_u32(Frame::TARGET_NODE.at(s)) & 0xffff_0000;
    h.set_field(s, Frame::NOTICE_NODE, high | u32::from(bx));
    h.set_field(s, Frame::NOTICE_OBJECT, parent);
}

#[cfg(test)]
mod trace_tests {
    use super::trace;

    #[test]
    fn a_launch_row_reaches_the_capture_under_the_weapon() {
        const WHO: u32 = 0x7e57_0a01;
        crate::steps::trace_begin();
        trace(WHO, || "projectile 0x1 of 0x2 created".into());
        let rows: Vec<_> = crate::steps::trace_take().into_iter().filter(|t| t.object == WHO).collect();
        crate::steps::trace_end();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].source, "weapon");
        assert!(rows[0].what.contains("created"));
    }
}
