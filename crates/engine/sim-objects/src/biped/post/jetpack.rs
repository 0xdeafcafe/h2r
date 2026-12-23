//! The classic jetpack cheat's flight: the tail the original debug build
//! runs at the end of the jump update (`e4680`, [`super::jump_update`])
//! while its `cheat_jetpack` switch is on. Retail has no such tail. It runs
//! only when the host says the cheat is on ([`BipedHost::jetpack`], the
//! tick's `sim_game::cheats`), and only for a biped with a player.
//!
//! | Controls | Airborne | Velocity |
//! |---|---|---|
//! | thrust ([`THRUST`]) | either | damped toward the aim, then pushed along it ([`thrust`]); the biped is made airborne (`e57e0`) |
//! | crouch, no thrust | yes | each component times [`SINK`] ([`sink`]) |
//! | otherwise | | untouched |
//!
//! The player rows make the thrust bit of both triggers held on foot
//! (`sim_players::jetpack`). The velocity is read with
//! `ba1d0` and set as `object_set_velocities` (`b77d0`) sets a linear
//! velocity with no angular one (`set_velocities`).
//!
//! Thrust, with `v` the velocity, `a` the unit's aim and `dt` the tick:
//!
//! ```text
//! d = max(a·v, 0)                       the speed along the aim
//! t = clamp(d * 0.025, 0, 1)
//! v = v - 0.2 * (v - a * d)             the speed off the aim loses a fifth
//! v = v + a * dt * (9 + 36t - 45t²)     no push once d reaches 40
//! ```
//!
//! The push's polynomial is x87 arithmetic (`f64` here, as under the
//! 53-bit precision the game runs), stored as an `f32`; the rest is SSE
//! single precision in the debug build's order.

use super::{BipedHost, NONE, landing_test, mark_airborne, tick_seconds, unit};
use crate::UnitPart;

/// The control flags' thrust bit, which the jetpack's two held buttons
/// become.
pub const THRUST: u32 = 0x400;
/// The control flags' crouch bit (the biped's crouch request reads it).
pub const CROUCH: u32 = 1;

/// `0.025`: the share of the speed along the aim the push's polynomial
/// takes.
const SPEED_SCALE: u32 = 0x3ccc_cccd;
/// `0.2` as the debug build stores it, one unit in the last place under
/// the nearest `f32`: the share of the speed off the aim taken a tick.
const DAMPING: u32 = 0x3e4c_cccc;
/// `-0.2` (the same mantissa): crouch's factor on every component.
pub const SINK: u32 = 0xbe4c_cccc;
/// The push's polynomial `9 + 36t - 45t²`, world units a second squared.
const LIFT: [f64; 3] = [9.0, 36.0, 45.0];
/// `[45dbdc]`: the squared speed above which `b77d0` wakes the object.
const WAKE_SPEED: u32 = 0x0045_dbdc;

/// The jetpack's tail of the jump update for `object`. The caller runs it
/// only with the cheat on.
pub async fn fly<H: BipedHost>(host: &mut H, object: u32) {
    if unit(host, object, UnitPart::PLAYER).raw() == NONE {
        return;
    }
    let flags = unit(host, object, UnitPart::CONTROL_FLAGS);
    let thrusting = flags & THRUST != 0;
    if !thrusting && (flags & CROUCH == 0 || !landing_test(host, object)) {
        return;
    }
    let v = host.root_velocity(object).await.map(f32::from_bits);
    let v = if thrusting {
        let aim = unit(host, object, UnitPart::AIM);
        let v = thrust(v, aim, tick_seconds(host));
        mark_airborne(host, object).await;
        v
    } else {
        sink(v)
    };
    set_velocities(host, object, v).await;
}

/// A tick of thrust on the velocity `v` along the unit's `aim`, `dt`
/// seconds long.
pub fn thrust(v: [f32; 3], aim: [f32; 3], dt: f32) -> [f32; 3] {
    let along = (aim[1] * v[1] + aim[2] * v[2]) + v[0] * aim[0];
    // `comiss 0, d; jbe`: a negative speed is none.
    let d = if 0.0 > along { 0.0 } else { along };
    let s = d * f32::from_bits(SPEED_SCALE);
    // Below zero none, above one one, otherwise (a NaN too) itself.
    let t = if 0.0 > s {
        0.0
    } else if s > 1.0 {
        1.0
    } else {
        s
    };
    let off = 0.0 - d;
    let k = f32::from_bits(DAMPING);
    let damped: [f32; 3] = std::array::from_fn(|i| v[i] - (aim[i] * off + v[i]) * k);
    let t = f64::from(t);
    let g = (((t * LIFT[1]) - (t * t * LIFT[2])) + LIFT[0]) * f64::from(dt);
    let g = g as f32;
    std::array::from_fn(|i| aim[i] * g + damped[i])
}

/// A tick of sinking with crouch held: every component times [`SINK`].
pub fn sink(v: [f32; 3]) -> [f32; 3] {
    v.map(|c| c * f32::from_bits(SINK))
}

/// `b77d0` with a linear velocity and no angular one: `b7740` and `1c4b00`
/// on a frame holding `v`, then, when the velocity they leave is faster
/// than [`WAKE_SPEED`], `b9b90`, `b7360` and `bba20`.
async fn set_velocities<H: BipedHost>(host: &mut H, object: u32, v: [f32; 3]) {
    let linear = host.frame(12);
    for (i, c) in v.into_iter().enumerate() {
        host.write32(linear.wrapping_add(4 * i as u32), c.to_bits());
    }
    host.set_velocity(object, linear).await;
    host.clamp_velocity(object, linear).await;
    let [x, y, z] = [0, 4, 8].map(|at| f32::from_bits(host.read32(linear.wrapping_add(at))));
    if (x * x + y * y) + z * z > f32::from_bits(host.read32(WAKE_SPEED)) {
        host.settle(object).await;
        host.wake(object).await;
        host.wake_for_post(object).await;
    }
}

#[cfg(test)]
mod tests;
