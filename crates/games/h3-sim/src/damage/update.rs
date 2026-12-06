//! One tick of a Halo 3 biped's shield and body (`0x820dd9f0`, the body of
//! `0x820dd9e0`; docs/rewrites/notes/2026-12-06-h3-bipeds-research.md,
//! "Damage"): the stun countdowns, the shield's recharge, the overshield's
//! charge and decay, and the body's regrowth. The sections, the pending
//! kill and the effects around them are the host's.
//!
//! One site is fused (`0x820de594`, [`section_decay`]); the shield's and the
//! body's steps are plain `f32` operations.
//!
//! Constants: the shield's ceiling is one, and a game-mode-2 player's shield
//! vitality trait in its place; the overshield's ceiling is twice the
//! ceiling plus one (`0x820de094`); the overshield charges at the ceiling's
//! double over twice the ticks per second and decays over [`DECAY_SECONDS`].

use sim_objects::damage_steps::{Phase, Recharged, Tick, Vitals};

use super::numbers::Info;

/// The seconds an overshield takes to decay (`0x82029fc8`).
pub const DECAY_SECONDS: f32 = 90.0;
/// The section level's scale (`0x82000a2c`).
const LEVEL_SCALE: f32 = 255.0;

/// A damage section's level after one tick of regrowth (`0x820de594`):
/// `int(dt * rate * 255 + 0.5)` comes off the byte, to zero.
pub fn section_decay(level: u8, dt: f32, rate: f32) -> u8 {
    let step = (dt * rate).mul_add(LEVEL_SCALE, 0.5) as i32;
    if i32::from(level) > step { (i32::from(level) - step) as u8 } else { 0 }
}

/// One tick for `vitals`.
pub fn update(info: &Info, tick: &Tick, vitals: Vitals) -> Recharged {
    let mut v = vitals;
    let mut out = Recharged {
        vitals,
        shield: Phase::Idle,
        body: Phase::Idle,
        recharge_effect: false,
        overshield: tick.overshield,
        charging: tick.charging,
        body_charging: tick.body_charging,
    };
    let scales = &tick.scales;
    let block = scales.block;

    // The shield.
    let (cap, over) = match scales.shield_cap {
        Some(cap) => (cap, cap * 2.0),
        None => (1.0, 2.0),
    };
    let trait_rate = scales.recharge_rate.unwrap_or(1.0);
    let draining = tick.mode2 && scales.recharge_rate.is_some_and(|r| r < 0.0);
    if !tick.dead && !tick.locked && 0.0 < info.maximum_shield_vitality {
        if !tick.overshield {
            let now = v.shield;
            if now <= cap || !tick.mode2 {
                if tick.charging || now < cap || draining {
                    if v.shield_stun == 0 {
                        let rate = block.map_or(info.shield_recharge_velocity, |b| b.shield_recharge_velocity);
                        let gain = scales.recharge * ((rate * trait_rate) * tick.dt);
                        if 0.0 < gain && !tick.charging && (now == 0.0 || !info.shield_recharge_plays_only_when_empty()) {
                            out.recharge_effect = true;
                        }
                        let next = now + gain;
                        v.shield = next;
                        if next < cap {
                            out.shield = Phase::Charging;
                            out.charging = 0.0 < gain;
                            if gain <= 0.0 && next < 0.0 {
                                v.shield = 0.0;
                            }
                        } else {
                            v.shield = cap;
                            out.shield = Phase::Done;
                            out.charging = tick.stun_holds && tick.hold_charge;
                        }
                    } else {
                        out.shield = Phase::Stunned;
                        if !tick.stun_holds && v.shield_stun as i16 != 0x7fff {
                            v.shield_stun -= 1;
                        }
                        out.charging = false;
                    }
                } else {
                    out.charging = false;
                }
            } else {
                // Above the ceiling in game mode 2: the overshield decays.
                out.charging = false;
                let decay = over / (tick.ticks * DECAY_SECONDS);
                v.shield = if decay <= now - cap { now - decay } else { cap };
                out.shield = Phase::Draining;
            }
        } else {
            out.shield = Phase::Overcharging;
            let ceiling = over + 1.0;
            let next = over / (tick.ticks * 2.0) + v.shield;
            if next < ceiling {
                v.shield = next;
                out.charging = true;
            } else {
                v.shield = ceiling;
                out.overshield = false;
                out.charging = false;
            }
        }
    }

    // The body.
    if 0.0 < info.maximum_vitality && !(tick.dead && !info.health_regrows_while_dead()) {
        let (ceiling, rate) =
            block.map_or((info.recharge_fraction, info.health_recharge_velocity), |b| (b.recharge_fraction, b.health_recharge_velocity));
        if ceiling > v.body && 0.0 < rate {
            if v.body_stun == 0 {
                let gain = scales.recharge * (tick.dt * rate);
                out.body_charging = true;
                let next = v.body + gain;
                v.body = next;
                if next <= ceiling {
                    out.body = Phase::Charging;
                } else {
                    v.body = ceiling;
                    out.body_charging = false;
                    out.body = Phase::Done;
                }
            } else {
                out.body = Phase::Stunned;
                if !tick.stun_holds {
                    v.body_stun -= 1;
                }
            }
        }
    }
    out.vitals = v;
    out
}
