//! One hit on a Halo 3 biped: the amount, then the shield, then the body
//! (docs/rewrites/notes/2026-12-06-h3-bipeds-research.md, "Damage"):
//! `0x8233a1f0`, `0x823396b8`, `0x82339050` under the apply `0x820f43c8`.
//!
//! Every operation rounds to `f32`. The one place the note names a fused
//! operation with its operands is the amount's blend, which uses
//! [`f32::mul_add`]; the other fused sites are not located (docs/rewrites/h3-bipeds.md,
//! "Not verified").

use sim_objects::damage_steps::{Applied, Strike, Vitals};

use super::numbers::{Effect, Info, Table};

/// The body's floor when it cannot die (`0x8202490c`).
pub const BODY_FLOOR: f32 = 0.0001;

/// The shared stream's next word and the draw it gives in `[0, 1)`
/// (`x = x * 0x19660d + 0x3c6ef35f`, then `(x >> 16) / 65536`).
pub fn draw(state: u32) -> (u32, f32) {
    let x = state.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    (x, (x >> 16) as f32 / 65536.0)
}

/// The damage amount (`0x8233a1f0`): the blend of the lower bound and the
/// upper bound (a pick between the two bounds by `draw` when they differ)
/// by the record's `scale`, plus the record's `bonus`, times its
/// `multiplier`.
pub fn amount(effect: &Effect, scale: f32, draw: f32, bonus: f32, multiplier: f32) -> f32 {
    let [low, high] = effect.upper_bound;
    let upper = if low == high { low } else { draw.mul_add(high - low, low) };
    let blend = scale.mul_add(upper, (1.0 - scale) * effect.lower_bound);
    (blend + bonus) * multiplier
}

/// Ticks from seconds, rounded as the XEX does: `int(x + 0.5)`.
fn ticks_of(seconds: f32, ticks: f32, rate: f32) -> u16 {
    let t = if rate > 0.0 { ticks * seconds / rate } else { ticks * seconds };
    (t + 0.5) as u16
}

/// What the shield step leaves.
struct Shielded {
    shield: f32,
    stun: u16,
    /// What the shield did not stop.
    remaining: f32,
    depleted: bool,
}

/// `0x823396b8`: the shield takes `remaining`.
fn shield(info: &Info, effect: &Effect, table: &Table, s: &Strike, vitals: Vitals, remaining: f32) -> Shielded {
    let held = Shielded { shield: vitals.shield, stun: vitals.shield_stun, remaining, depleted: false };
    let before = vitals.shield.max(0.0);
    if !(before > 0.0 && info.maximum_shield_vitality > 0.0) {
        return held;
    }
    let spill = remaining.max(0.0);
    let maximum = (info.maximum_shield_vitality * s.scales.shield).max(before);
    let mut k = table.modifier(effect.general, effect.specific, info.shield_material);
    if !effect.ignores_damage_resistance() {
        k *= 1.0 / s.scales.resistance;
    }
    let points = k * spill;
    let mut shield = vitals.shield - points / maximum;
    let mut left = 0.0;
    let mut depleted = false;
    if shield < 0.0 {
        if k > 0.0 {
            left = (1.0 / k) * (-shield * maximum);
        }
        shield = 0.0;
        depleted = true;
    }
    let stunned = points > info.shield_minimum_stun_damage || (depleted && left > 0.0) || effect.emp();
    let stun = if stunned { ticks_of(info.shield_stun_time, s.ticks, s.scales.recharge_rate) } else { vitals.shield_stun };
    Shielded { shield, stun, remaining: left, depleted }
}

/// What the body step leaves.
struct Bodied {
    body: f32,
    stun: u16,
    killed: bool,
}

/// `0x82339050`: the body takes `remaining`.
fn body(info: &Info, effect: &Effect, table: &Table, s: &Strike, vitals: Vitals, remaining: f32) -> Bodied {
    let held = Bodied { body: vitals.body, stun: vitals.body_stun, killed: false };
    let maximum = info.maximum_vitality * s.scales.body;
    if !(remaining > 0.0 && maximum > 0.0) {
        return held;
    }
    let armour = if s.body_armour == u32::MAX { info.indirect_material } else { s.body_armour };
    let mut points = remaining;
    if !effect.ignores_damage_resistance() {
        points /= s.scales.resistance;
    }
    points *= table.modifier(effect.general, effect.specific, armour);
    let mut body = vitals.body - points / maximum;
    if s.cannot_die && body * maximum <= 0.0 {
        body = BODY_FLOOR;
    }
    let killed = body * maximum <= 0.0;
    if killed {
        body = 0.0;
    }
    let stun = if points > info.minimum_stun_damage { ticks_of(info.stun_time, s.ticks, 1.0) } else { vitals.body_stun };
    Bodied { body, stun, killed }
}

/// One hit (`0x820f43c8`): the shield takes the amount unless the effect
/// skips it, and the body takes what the shield did not stop unless the
/// effect only hurts shields.
pub fn apply(info: &Info, effect: &Effect, table: &Table, s: &Strike, vitals: Vitals) -> Applied {
    let mut out = vitals;
    let mut remaining = s.amount;
    let mut shield_removed = 0.0;
    let mut depleted = false;
    if s.hits_shield && !effect.skips_shields() {
        let r = shield(info, effect, table, s, vitals, remaining);
        shield_removed = vitals.shield.max(0.0) - r.shield.max(0.0);
        (out.shield, out.shield_stun, remaining, depleted) = (r.shield, r.stun, r.remaining, r.depleted);
    }
    let mut body_removed = 0.0;
    let mut killed = false;
    if s.hits_body && !effect.only_hurts_shields() {
        let r = body(info, effect, table, s, vitals, remaining);
        body_removed = vitals.body - r.body;
        (out.body, out.body_stun, killed) = (r.body, r.stun, r.killed);
    }
    Applied { vitals: out, shield_removed, body_removed, shield_depleted: depleted, killed }
}
