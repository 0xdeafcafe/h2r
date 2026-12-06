//! One tick of a Halo 3 biped's stun and recharge (`0x820dd9e0`,
//! docs/rewrites/notes/2026-12-06-h3-bipeds-research.md, "Damage"): each
//! stun counts down, then the shield gains by its recharge velocity and the
//! body by its health recharge velocity up to the recharge fraction.
//!
//! The shield above one (the overshield, whose decay is not traced) is left
//! as it is.

use sim_objects::damage_steps::{Phase, Recharged, Tick, Vitals};

use super::numbers::Info;

/// The shield's ceiling.
const CEILING: f32 = 1.0;

/// A stun that counts down, unless the timers hold.
fn count_down(stun: u16, holds: bool) -> u16 {
    if holds { stun } else { stun - 1 }
}

/// One tick for `vitals`.
pub fn update(info: &Info, tick: &Tick, vitals: Vitals) -> Recharged {
    let mut v = vitals;
    let shield = if !(info.maximum_shield_vitality > 0.0) || vitals.shield >= CEILING {
        Phase::Idle
    } else if vitals.shield_stun > 0 {
        v.shield_stun = count_down(vitals.shield_stun, tick.stun_holds);
        Phase::Stunned
    } else {
        let step = tick.dt * info.shield_recharge_velocity * tick.scales.recharge_rate;
        let gained = step.mul_add(tick.scales.recharge, vitals.shield);
        if gained >= CEILING {
            v.shield = CEILING;
            Phase::Done
        } else {
            v.shield = gained;
            Phase::Charging
        }
    };
    let ceiling = info.recharge_fraction;
    let body = if !(info.maximum_vitality > 0.0) || !(ceiling > vitals.body) || !(info.health_recharge_velocity > 0.0) {
        Phase::Idle
    } else if vitals.body_stun > 0 {
        v.body_stun = count_down(vitals.body_stun, tick.stun_holds);
        Phase::Stunned
    } else {
        let gained = vitals.body + tick.dt * info.health_recharge_velocity;
        if gained >= ceiling {
            v.body = ceiling;
            Phase::Done
        } else {
            v.body = gained;
            Phase::Charging
        }
    };
    Recharged { vitals: v, shield, body }
}
