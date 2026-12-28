//! The biped's ground probe `e30c0` (docs/engine/sim-world/sim-world-design.md, slice
//! K3), the post update's third step.
//!
//! The stuck counter at body `+3ab` is zero unless the biped is in state 1
//! with body `+348` bit 7 and `+134` bit 9 clear, definition `+1f0` bit 2
//! clear, an actor (`+12c`), an animation name (the block at `+12a`, word
//! `+7c`) other than the image's and the counter `+399` past the ticks of
//! the image's seconds. Then a collision query goes down from the position:
//! it starts the down vector times `[45dd30]` above it and ends the down
//! vector times `[45dbfc]` below the start, with the flags of the image's
//! (one pair, by the ground surface test `ddf60`). A miss counts the biped
//! as stuck; a hit does unless the root velocity's `z` is above zero or the
//! actor's speed (`1e20b0`, or the matg record's `+64`) times `[43ff08]`,
//! squared, exceeds the fall from the position to the hit point (times the
//! gravity and `[45dc0c]`) plus the velocity's `z` squared. Stuck, the
//! counter counts up to `fe`, otherwise it is zero.
//!
//! At a second's ticks of the counter: unless the tick count at `+38c` is
//! recent (it is 1 and the tick is within a second of `[45dbbc]` seconds),
//! it is stamped with the game's tick count and `114b60` reports.
//!
//! The image's immediates (an animation name, a time and two collision flag
//! words) and constants are read from it.

use super::{BipedHost, K_45DBBC, K_45DBD8, NONE, f, ground_flag, rate};
use crate::anim_channels::block;
use crate::biped::{core, object_definition, part, set_part, unit};
use crate::biped_leaves::seconds_to_ticks;
use crate::projectile_hit::CollisionRecord;
use crate::{BipedPart, ObjectCore, UnitPart};
use guest_layout::game::GameTime;
use guest_layout::points;
use sim_tags::generated::layout::{Bipd, Matg, MatgFallingDamage};

const K_45DD30: u32 = 0x0045_dd30;
const K_45DBFC: u32 = 0x0045_dbfc;
const K_43FF08: u32 = 0x0043_ff08;
const K_45DC0C: u32 = 0x0045_dc0c;
/// Holds a pointer to the down vector.
const DOWN: u32 = 0x0046_87bc;
/// Holds the gravity record (`[[51e9c4]]` its first float).
const GRAVITY: u32 = 0x0051_e9c4;
/// The `imm32` of `cmp dword [eax+edi+7c], imm32` at `e314a` (an animation
/// name, a string ID).
const PROBE_NAME: u32 = 0x000e_314e;
/// The `imm32` of `push imm32` at `e3158` (a time in seconds).
const PROBE_SECONDS: u32 = 0x000e_3159;
/// The `imm32`s of the two `push imm32` at `e3236` and `e323d` (the
/// collision query's flags, the first when `ddf60` answers).
const PROBE_FLAGS_A: u32 = 0x000e_3237;
const PROBE_FLAGS_B: u32 = 0x000e_323e;

/// The first falling damage record. The probe keeps this address across
/// the collision query and only reads the velocity if the actor went away.
pub(super) fn falling_damage(host: &impl BipedHost) -> MatgFallingDamage {
    let globals = Matg::at(host.read32(points::GLOBALS_TAG.base));
    MatgFallingDamage::at(host.read32(globals.addr_of(Matg::FALLING_DAMAGE)))
}

/// `e30c0 (object: ebx)`.
pub async fn ground_probe<H: BipedHost>(host: &mut H, object: u32) {
    let count = stuck_count(host, object).await;
    set_part(host, object, BipedPart::STUCK_COUNT, count as u8);
    let time = GameTime::at(host.read32(points::GAME_TIME.base));
    let ticks_per_second = i32::from(host.read16(time.addr_of(GameTime::TICK_RATE)) as i16);
    if i32::from(part(host, object, BipedPart::STUCK_COUNT)) < ticks_per_second {
        return;
    }
    let last = part(host, object, BipedPart::STUCK_STAMP);
    let stamp = if last.wrapping_sub(1) != 0 {
        true
    } else {
        let due = ticks_per_second as f32 * f(host, K_45DBBC) + last as i32 as f32;
        let now = host.read32(time.addr_of(GameTime::TICK)) as i32 as f32;
        now > due
    };
    if stamp {
        let now = host.read32(time.addr_of(GameTime::TICK));
        set_part(host, object, BipedPart::STUCK_STAMP, now);
        host.stuck_report(object).await;
    }
}

/// The counter `e30c0` stores at body `+3ab`.
async fn stuck_count<H: BipedHost>(host: &mut H, object: u32) -> u32 {
    if (part(host, object, BipedPart::FLAGS) >> 7) & 1 != 0
        || part(host, object, BipedPart::STATE) != 1
        || (unit(host, object, UnitPart::FLAGS) >> 9) & 1 != 0
    {
        return 0;
    }
    let definition = object_definition::<Bipd>(host, object);
    if (host.read32(definition.addr_of(Bipd::BIPD_FLAGS)) >> 2) & 1 != 0 {
        return 0;
    }
    if unit(host, object, UnitPart::ACTOR).raw() == NONE {
        return 0;
    }
    let at_block = usize::try_from(core(host, object, ObjectCore::ANIMATION_MANAGER))
        .unwrap_or_else(|_| panic!("biped ground probe: the biped has no animation block"));
    if host.rec(object).body_u32(at_block + block::NAME_B) == host.read32(PROBE_NAME) {
        return 0;
    }
    let wait = seconds_to_ticks(rate(host), f(host, PROBE_SECONDS));
    if i32::from(part(host, object, BipedPart::AIRBORNE_TICKS)) <= wait {
        return 0;
    }
    let damage = falling_damage(host);

    let position = host.frame(16);
    let delta = host.frame(16);
    let hit = CollisionRecord::at(host.frame(0x80));
    let hit_position = host.frame(16);
    let velocity = host.frame(16);
    host.world_position(object, position).await;
    let down = host.read32(DOWN);
    let (above, reach) = (f(host, K_45DD30), f(host, K_45DBFC));
    for i in 0..3u32 {
        let d = f(host, down.wrapping_add(4 * i));
        let p = f(host, position.wrapping_add(4 * i));
        host.write32(position.wrapping_add(4 * i), (p - d * above).to_bits());
        host.write32(delta.wrapping_add(4 * i), (d * reach).to_bits());
    }
    host.write16(hit.addr_of(CollisionRecord::MATERIAL), 0xffff);
    let flags = host.read32(if ground_flag(host, object) { PROBE_FLAGS_A } else { PROBE_FLAGS_B });
    if host.collision_query(flags, position, delta, hit.addr).await {
        let hit_z = f(host, hit.addr_of(CollisionRecord::POSITION).wrapping_add(8));
        host.world_position(object, hit_position).await;
        host.velocity_at(object, velocity).await;
        let vz = f(host, velocity.wrapping_add(8));
        if vz > f(host, K_45DBD8) {
            return 0;
        }
        let actor = unit(host, object, UnitPart::ACTOR).raw();
        let speed = if actor == NONE {
            f(host, damage.addr_of(MatgFallingDamage::HARMFUL_FALLING_VELOCITY).wrapping_add(4))
        } else {
            f32::from_bits(host.actor_speed(actor).await)
        };
        let gravity = crate::gravity::scaled(f(host, host.read32(GRAVITY)), core(host, object, ObjectCore::DEFINITION).raw());
        let fall = (f(host, hit_position.wrapping_add(8)) - hit_z) * gravity * f(host, K_45DC0C);
        let fast = speed * f(host, K_43FF08);
        if fast * fast > fall + vz * vz {
            return 0;
        }
    }
    (u32::from(part(host, object, BipedPart::STUCK_COUNT)) + 1).min(0xfe)
}

#[cfg(test)]
mod tests {
    use super::super::super::fake::{Fake, block_on};
    use super::*;

    /// The game time record at `8000`: `rate` ticks a second, tick 77.
    fn timed(rate: u16) -> Fake {
        let mut f = Fake::default();
        f.put(points::GAME_TIME.base, 0x8000);
        f.write16(0x8002, rate);
        f.put(0x8008, 77);
        f
    }

    #[test]
    fn a_biped_not_in_state_1_is_not_stuck_and_reports_nothing() {
        let mut f = timed(2);
        let o = f.biped();
        set_part(&mut f, o, BipedPart::STATE, 2);
        set_part(&mut f, o, BipedPart::STUCK_COUNT, 9);
        block_on(ground_probe(&mut f, o));
        assert_eq!(part(&f, o, BipedPart::STUCK_COUNT), 0, "the counter is cleared");
        assert!(f.log.is_empty());
    }

    #[test]
    fn a_counter_at_a_seconds_ticks_stamps_the_tick_and_reports_once() {
        // A rate of zero makes any counter a second's worth.
        let mut f = timed(0);
        let o = f.biped();
        set_part(&mut f, o, BipedPart::STATE, 2);
        block_on(ground_probe(&mut f, o));
        assert_eq!(part(&f, o, BipedPart::STUCK_STAMP), 77);
        assert_eq!(f.log, [format!("stuck_report({o:#x})")]);
    }
}
