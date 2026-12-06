//! One hit on a Halo 3 biped, from the XEX (`0x820f43c8` and its callees;
//! docs/rewrites/notes/2026-12-06-h3-bipeds-research.md, "Damage"): the
//! amount `0x8233a1f0`, the shield `0x823396b8`, the body `0x82339060` (the
//! routine the stub at `0x82339050` saves registers for) with its points
//! `0x823394d0`, and the table `0x820f5770`.
//!
//! Every operation rounds to `f32` as the XEX's single-precision ops do.
//! Five sites are fused, and use [`f32::mul_add`] or [`f64::mul_add`]
//! (docs/rewrites/h3-bipeds.md, choice 4):
//!
//! | Address | Site |
//! |---|---|
//! | `0x8233a278` | the amount's draw: `fmadds (draw * spread) * (high - low) + low` |
//! | `0x8233a2a0` | the amount's blend: `fmadds (1 - share) * lower + share * value` |
//! | `0x82339ab8` | the shield's overflow: `fmadds 1/k * (-shield * max) + remaining` |
//! | `0x82339c4c` | the shield stun's ticks: `fmadd ticks * time + 0.5` (double) |
//! | `0x823393ec` | the body stun's ticks: `fmadd ticks * time + 0.5` (double) |
//!
//! Halo 2's amount (`d9b60`) differs in three ways: its draw and blend are x87
//! (53-bit) and unfused, it has no spike bump (`+0x74` of the effect, added
//! when the record's byte `+0x68` is set), and its pass-through byte is
//! `+0x68` where Halo 3's is `+0x69`. The owner's modifier (`0x820f4f78`),
//! the relation or difficulty scale (`0x8220a038`, `0x8221a048`) and the
//! `0x820a15c0` zero come after, and are the host's.

use sim_objects::damage_steps::{AmountIn, AmountOut, Applied, Strike, Vitals};

use super::numbers::{Effect, Info, Table};

/// The body's floor when it cannot die, and the least resistance trait and
/// shield overflow that count (`0x8202490c`).
pub const BODY_FLOOR: f32 = 0.0001;
/// The greatest resistance trait that divides (`0x820336f0`): at or above
/// it the factor is zero.
const MAX_RESISTANCE: f32 = 1000.0;

/// The draw's scale (`0x82000b34`, `0x37800080`): a hair above `2^-16`.
fn spread() -> f32 {
    f32::from_bits(0x3780_0080)
}

/// The amount of a record (`0x8233a1f0`, to the multiplier): a value from
/// the upper bounds (the first, or a pick between the two off the shared
/// stream when they differ), blended with the lower bound by the share,
/// plus the spike bump when asked, times the multiplier.
pub fn amount(effect: &Effect, input: &AmountIn) -> AmountOut {
    let [low, high] = effect.upper_bound;
    let mut seed = input.seed;
    let mut value = low;
    if low != high {
        seed = seed.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
        let draw = (seed >> 16) as f32 * spread();
        value = draw.mul_add(high - low, low);
    }
    let held = input.share * value;
    let mut blended = (1.0 - input.share).mul_add(effect.lower_bound, held);
    if input.bump {
        blended = effect.spike_bump + blended;
    }
    AmountOut { amount: input.multiplier * blended, seed }
}

/// The damage resistance trait's factor (`0x823396b8`, `0x823394d0`):
/// `1 / trait` for a trait above [`BODY_FLOOR`] and below 1000, zero at or
/// above 1000, and one otherwise or when the effect ignores resistance.
fn resistance(effect: &Effect, trait_: Option<f32>) -> f32 {
    match trait_ {
        Some(r) if !effect.ignores_damage_resistance() && BODY_FLOOR < r => {
            if r < MAX_RESISTANCE {
                1.0 / r
            } else {
                0.0
            }
        }
        _ => 1.0,
    }
}

/// The stun in ticks (`0x82339c4c`, `0x823393ec`): `int(ticks * time + 0.5)`
/// in double precision, stored as a short.
fn stun_ticks(ticks: f32, seconds: f32) -> u16 {
    f64::from(ticks).mul_add(f64::from(seconds), 0.5) as i32 as u16
}

/// What the shield step leaves.
struct Shielded {
    shield: f32,
    stun: u16,
    /// What is left of the amount for the body.
    remaining: f32,
    /// What the shield took, as a fraction of its maximum.
    removed: f32,
    depleted: bool,
}

/// `0x823396b8`: the shield takes `s.amount`.
fn shield(info: &Info, effect: &Effect, table: &Table, s: &Strike, vitals: Vitals) -> Shielded {
    let rem = s.amount;
    // The shield is clamped to zero whatever follows.
    let now = if vitals.shield > 0.0 { vitals.shield } else { 0.0 };
    let mut out = Shielded { shield: now, stun: vitals.shield_stun, remaining: 0.0, removed: 0.0, depleted: false };
    if s.shield_locked {
        return out;
    }
    out.remaining = rem;
    if s.invulnerable {
        return out;
    }

    let spill = if now == 0.0 {
        0.0
    } else if 0.0 < rem {
        rem
    } else {
        0.0
    };
    let difficulty = if effect.falling() { 1.0 } else { s.scales.shield };
    let max = difficulty * info.maximum_shield_vitality;
    let span = if max < now { now } else { max };
    let inverse = if 0.0 < span { 1.0 / span } else { 0.0 };
    let mut left = rem;
    if !s.pass_through {
        left = left - spill;
    }
    let mut k = resistance(effect, s.scales.resistance);
    if 0.0 < spill {
        if let Some(m) = table.material_named(info.shield_material) {
            k = table.modifier(s.alt_table, [effect.general, effect.specific], [m.general, m.specific]) * k;
        }
    }
    let points = k * spill;
    let removed = inverse * points;
    let mut shield = now - removed;
    out.removed = removed;
    if shield <= 0.0 {
        if shield < 0.0 {
            let overflow = -shield * max;
            if 0.0 < overflow && BODY_FLOOR < k {
                left = (1.0 / k).mul_add(overflow, left);
            }
            shield = 0.0;
        }
        out.depleted = !s.shield_down;
    }
    out.shield = shield;

    let stunned = info.shield_minimum_stun_damage < points
        || (shield == 0.0 && BODY_FLOOR < left)
        || (effect.emp() && s.pass_through);
    if stunned && vitals.shield_stun as i16 != 0x7fff {
        let mut seconds = s.scales.block.map_or(info.shield_stun_time, |b| b.shield_stun_time);
        if let Some(r) = s.scales.recharge_rate.filter(|r| 0.0 < *r) {
            seconds = seconds / r;
        }
        out.stun = stun_ticks(s.ticks, seconds);
    }
    out.remaining = left;
    out
}

/// What the body step leaves.
struct Bodied {
    body: f32,
    stun: u16,
    killed: bool,
    /// What the hit asked of the body, and what the body lost, as fractions
    /// of its maximum.
    hit: f32,
    removed: f32,
    remaining: f32,
}

/// `0x823394d0`: the points the body takes of `remaining`.
fn body_points(info: &Info, effect: &Effect, table: &Table, s: &Strike, remaining: f32) -> f32 {
    let mut amount = remaining;
    let factor = resistance(effect, s.scales.resistance);
    if s.scales.immune && !effect.ignores_damage_resistance() {
        amount = 0.0;
    }
    if s.invulnerable {
        amount = 0.0;
    }
    if info.only_damaged_by_explosives() && !effect.detonates_explosives() {
        amount = 0.0;
    }
    let material = if s.material == -1 { table.material_named(info.indirect_material) } else { table.material(s.material) };
    match material {
        Some(m) if !s.no_table => {
            let k = table.modifier(s.alt_table, [effect.general, effect.specific], [m.general, m.specific]);
            factor * (k * amount)
        }
        _ => factor * amount,
    }
}

/// `0x82339060`: the body takes `remaining`.
fn body(info: &Info, effect: &Effect, table: &Table, s: &Strike, vitals: Vitals, remaining: f32) -> Bodied {
    let mut out = Bodied { body: vitals.body, stun: vitals.body_stun, killed: false, hit: 0.0, removed: 0.0, remaining };
    let mut points = body_points(info, effect, table, s, remaining);
    if 0.0 < points {
        let difficulty = if effect.falling() { 1.0 } else { s.scales.body };
        let max = difficulty * info.maximum_vitality;
        let inverse = if 0.0 < max { 1.0 / max } else { 0.0 };
        out.hit = inverse * points;
        if s.section.is_some_and(|section| section.absorbs_body_damage) {
            points = 0.0;
        }
        out.removed = points * inverse;
        let mut now = vitals.body - out.removed;
        if (info.cannot_die_from_damage() || s.cannot_die) && now < BODY_FLOOR {
            now = BODY_FLOOR;
        }
        out.body = now;
    }
    if info.minimum_stun_damage < points {
        let seconds = s.scales.block.map_or(info.stun_time, |b| b.body_stun_time);
        out.stun = stun_ticks(s.ticks, seconds);
    }
    if !s.no_kill {
        let max = s.scales.body * info.maximum_vitality;
        out.killed = max * out.body <= 0.0;
    }
    out.remaining = remaining - points;
    out
}

/// One hit (`0x820f43c8`, one victim of the chain): the shield takes the
/// amount unless the effect skips it, and the body takes what is left
/// unless the effect only hurts shields. Both are the caller's gates as
/// well (`hits_shield`, `hits_body`).
pub fn apply(info: &Info, effect: &Effect, table: &Table, s: &Strike, vitals: Vitals) -> Applied {
    let mut out = vitals;
    let mut remaining = s.amount;
    let mut shield_removed = 0.0;
    let mut depleted = false;
    if s.hits_shield && !effect.skips_shields() && 0.0 < info.maximum_shield_vitality {
        let r = shield(info, effect, table, s, vitals);
        (out.shield, out.shield_stun, remaining, shield_removed, depleted) = (r.shield, r.stun, r.remaining, r.removed, r.depleted);
    }
    let (mut body_hit, mut body_removed, mut killed) = (0.0, 0.0, false);
    if s.hits_body && !effect.only_hurts_shields() {
        let r = body(info, effect, table, s, vitals, remaining);
        (out.body, out.body_stun, killed, body_hit, body_removed, remaining) = (r.body, r.stun, r.killed, r.hit, r.removed, r.remaining);
    }
    Applied {
        vitals: out,
        shield_removed,
        body_hit,
        body_removed,
        remaining,
        shield_depleted: depleted,
        shield_lock: depleted && info.shield_depletion_is_permanent(),
        killed,
    }
}
