//! The biped's ground probe `e30c0` (docs/engine/sim-world-design.md, slice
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
use crate::biped_leaves::seconds_to_ticks;
use guest_layout::points;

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

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// `e30c0 (object: ebx)`.
pub async fn ground_probe<H: BipedHost>(host: &mut H, object: u32) {
    let b = host.body(object);
    let count = stuck_count(host, object, b).await;
    host.write8(at(b, 0x3ab), count as u8);
    let time = host.read32(points::GAME_TIME.base);
    let ticks_per_second = i32::from(host.read16(at(time, 2)) as i16);
    if i32::from(host.read8(at(b, 0x3ab))) < ticks_per_second {
        return;
    }
    let last = host.read32(at(b, 0x38c));
    let stamp = if last.wrapping_sub(1) != 0 {
        true
    } else {
        let due = ticks_per_second as f32 * f(host, K_45DBBC) + last as i32 as f32;
        let now = host.read32(at(time, 8)) as i32 as f32;
        now > due
    };
    if stamp {
        let now = host.read32(at(time, 8));
        host.write32(at(b, 0x38c), now);
        host.stuck_report(object).await;
    }
}

/// The counter `e30c0` stores at body `+3ab`.
async fn stuck_count<H: BipedHost>(host: &mut H, object: u32, b: u32) -> u32 {
    if (host.read8(at(b, 0x348)) >> 7) & 1 != 0 || host.read8(at(b, 0x3dc)) != 1 || (host.read32(at(b, 0x134)) >> 9) & 1 != 0 {
        return 0;
    }
    let d = host.tag_data(host.read32(b));
    if (host.read32(at(d, 0x1f0)) >> 2) & 1 != 0 {
        return 0;
    }
    if host.read32(at(b, 0x12c)) == NONE {
        return 0;
    }
    let block = host.read16(at(b, 0x12a)) as i16 as i32 as u32;
    if host.read32(at(at(b, block), 0x7c)) == host.read32(PROBE_NAME) {
        return 0;
    }
    let wait = seconds_to_ticks(rate(host), f(host, PROBE_SECONDS));
    if i32::from(host.read8(at(b, 0x399)) as i8) <= wait {
        return 0;
    }
    let matg = host.read32(host.read32(points::GLOBALS_TAG.base).wrapping_add(0x144));

    let position = host.frame(16);
    let delta = host.frame(16);
    let hit_record = host.frame(0x80);
    let hit_position = host.frame(16);
    let velocity = host.frame(16);
    host.world_position(object, position).await;
    let down = host.read32(DOWN);
    let (above, reach) = (f(host, K_45DD30), f(host, K_45DBFC));
    for i in 0..3u32 {
        let d = f(host, at(down, 4 * i));
        let p = f(host, at(position, 4 * i));
        host.write32(at(position, 4 * i), (p - d * above).to_bits());
        host.write32(at(delta, 4 * i), (d * reach).to_bits());
    }
    host.write16(at(hit_record, 0x24), 0xffff);
    let flags = host.read32(if ground_flag(host, object) { PROBE_FLAGS_A } else { PROBE_FLAGS_B });
    if host.collision_query(flags, position, delta, hit_record).await {
        let hit_z = f(host, at(hit_record, 0x10));
        host.world_position(object, hit_position).await;
        host.velocity_at(object, velocity).await;
        let vz = f(host, at(velocity, 8));
        if vz > f(host, K_45DBD8) {
            return 0;
        }
        let actor = host.read32(at(b, 0x12c));
        let speed = if actor == NONE { f(host, at(matg, 0x64)) } else { f32::from_bits(host.actor_speed(actor).await) };
        let gravity = f(host, host.read32(GRAVITY));
        let fall = (f(host, at(hit_position, 8)) - hit_z) * gravity * f(host, K_45DC0C);
        let fast = speed * f(host, K_43FF08);
        if fast * fast > fall + vz * vz {
            return 0;
        }
    }
    (u32::from(host.read8(at(b, 0x3ab))) + 1).min(0xfe)
}
