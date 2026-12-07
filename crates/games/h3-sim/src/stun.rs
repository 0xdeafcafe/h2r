//! Halo 3's stun: the biped's own stun task, the movement damping it
//! gives, and the stun a player's hit adds (docs/games/h3/bipeds.md,
//! "Stun, impulse and the lunge"), read from the disassembly
//! (docs/games/h3/notes/2026-12-06-h3-bipeds-stun-impulse-dash.md).
//!
//! | Piece | Address |
//! |---|---|
//! | the `biped_stun` task's entry: the tick count and its jitter | `0x82395740` |
//! | the count's countdown, once a tick | `0x820e5950` (the byte `object +0x492`) |
//! | the stun fraction the ground input damps by | `0x8236df68` (`0x8236dff8..0x8236e074`, `0x8236e28c`), `0x820e6e60` (`0x820e6ef0`) |
//! | a player's hit stun: the term `+0x390` and the ticks `+0x394` | the damage aftermath, `0x82326710..0x82326840` ([`crate::hit`]) |
//! | the hit stun's countdown, once a tick | `0x82323978` ([`decay`], in the unit update `0x820d7830`) |
//! | the dead mode's exit after a stun | `0x823892b0..0x82389398` ([`leaves_dead`]) |
//!
//! Two different stuns share the word: the biped's task count (`+0x492`,
//! [`start`], [`count_down`], [`fraction`]; `H3Object::stun_ticks`), and a
//! player's movement stun (the term `+0x390` and its ticks `+0x394`, which
//! the speed scale and the jump penalty read: [`hit`]). The shield and
//! body stun ticks are Halo 2's own (`+0x104`, `+0x106`), which Halo 2's
//! damage sets from the converted `hlmt` stun times.
//!
//! Single precision, one rounding per operation as Xenon's FPU does it;
//! each `mul_add` is a site the disassembly fuses (decision 4a).
#![allow(clippy::disallowed_methods, reason = "the XEX fuses; decision 4a")]

use crate::air::ticks_of;
use crate::ground::DT;

/// `bipd` `flags` (the converted layout) bit 10: Halo 3's `biped_flags` bit
/// 9, `stunned_by_emp_damage` (the converter maps bits 0, 2, 8, 9, 10 to
/// Halo 2's 0, 2, 9, 10, 11).
pub const STUNNED_BY_EMP: u32 = 1 << 10;

/// `bipd` `flags` (the converted layout) bit 11: Halo 3's `biped_flags` bit
/// 10, `dead_physics_when_stunned` (`0x82395814`, `0x310(bipd)`).
pub const DEAD_PHYSICS_WHEN_STUNNED: u32 = 1 << 11;

/// The count is a byte: it stops at this (`0x823957c4`).
pub const MAX_TICKS: i32 = 0xff;

/// The linear congruential step of the shared random stream
/// (`0x823958xx`: `x × 0x19660d + 0x3c6ef35f`), the one the damage amount
/// draws with too.
pub fn next_seed(seed: u32) -> u32 {
    seed.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f)
}

/// What starting `biped_stun` does (`0x82395740`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Start {
    /// The count to store in `object +0x492`.
    pub ticks: u8,
    /// The motor goes to its dead mode (index 2, `0x8236d508`) and the
    /// object's fixed-velocity flag clears (`0x820e2f78`): the stunned
    /// body falls under physics. Needs a count above 1, the definition's
    /// `dead_physics_when_stunned` and a physics mode other than the dead
    /// one (3).
    pub dead_physics: bool,
    /// The random stream's word after the task (unchanged when the count
    /// was not jittered).
    pub seed: u32,
}

/// The task's entry: the count is `trunc(stun_duration × ticks_per_second +
/// 0.5)` (fused, `0x823957b4`), at most 255. A count above 1 on a biped
/// with `dead_physics_when_stunned` that is not already in the dead
/// physics mode takes a jitter of the stream, added to the count as a byte
/// (the sum wraps): `((seed >> 16) × (count >> 1)) >> 16`, on the stream
/// after one step ([`next_seed`]).
pub fn start(stun_duration: f32, dead_physics_when_stunned: bool, physics_dead: bool, seed: u32) -> Start {
    let t = ticks_of(stun_duration);
    let mut ticks = if t < MAX_TICKS { t as u8 } else { 0xff };
    let mut seed = seed;
    let dead_physics = ticks > 1 && dead_physics_when_stunned && !physics_dead;
    if dead_physics {
        let half = i32::from(ticks >> 1);
        if half > 0 {
            seed = next_seed(seed);
            let product = ((seed >> 16) as i32).wrapping_mul(half);
            ticks = ticks.wrapping_add(((product as u32) >> 16) as u8);
        }
    }
    Start { ticks, dead_physics, seed }
}

/// One tick of the countdown (`0x820e5950`): a nonzero count loses one.
pub fn count_down(ticks: u16) -> u16 {
    ticks.saturating_sub(1)
}

/// The stun fraction the ground input carries (`0x8236e074`, not fused):
/// `dt × count / stun_duration`, which is 0 for no count (0 over a
/// duration of 0 is NaN, which no compare passes).
pub fn fraction(ticks: u16, stun_duration: f32) -> f32 {
    (DT * f32::from(ticks as u8)) / stun_duration
}

/// The lateral damping the ground solve takes (`in +0x9c`, flag bit 5 set
/// when the fraction is above 0, `0x8236e28c`): `None` when it is not.
pub fn damping(ticks: u16, stun_duration: f32) -> Option<f32> {
    let f = fraction(ticks, stun_duration);
    (f > 0.0).then_some(f)
}

/// A player's movement stun: the term (`object +0x390`, 0 to 1) the speed
/// scale and the jump penalty read, and the ticks it holds (`+0x394`, a
/// halfword).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hit {
    pub term: f32,
    pub ticks: i16,
}

/// The numbers a hit's stun reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitNumbers {
    /// The `jpt!`'s `stun` and `maximum_stun` (`+0x34`, `+0x38`; Halo 2's
    /// own fields), `stun_time` (`+0x3c`), seconds.
    pub stun: f32,
    pub maximum_stun: f32,
    pub stun_time: f32,
    /// The globals' `player_information` stun time bounds, seconds
    /// (`+0x40`, `+0x44` of the block the game reads; the converted
    /// `matg` extension's `h3_minimum_stun_time`, `h3_maximum_stun_time`).
    pub minimum_time: f32,
    pub maximum_time: f32,
    /// The game time's ticks per second (a halfword at `+4`).
    pub ticks_per_second: i16,
}

impl HitNumbers {
    /// The numbers of a hit by `effect`, with the globals' stun time
    /// bounds and the game's ticks per second.
    pub fn of(effect: &sim_tags::generated::Jpt, minimum_time: f32, maximum_time: f32, ticks_per_second: i16) -> Self {
        HitNumbers {
            stun: effect.stun,
            maximum_stun: effect.maximum_stun,
            stun_time: effect.stun_time,
            minimum_time,
            maximum_time,
            ticks_per_second,
        }
    }
}

/// A player's hit adds to its movement stun (`0x82326710..0x82326840`).
/// `scale` is the aftermath record's `+0x30` (`dd +0x5c × dd +0x54`, built
/// at `0x82339c80`). It runs only for a unit with a player, a `jpt!`
/// whose `stun` is above 0, and a game of mode 2; otherwise `None`.
///
/// The term gains `scale × stun` while it is below `scale × maximum_stun`
/// (the cap is clamped to 0 to 1, a negative gain to 0) and is then cut to
/// the cap. The ticks rise to the minimum, gain `stun_time` in ticks, and
/// are cut to the maximum (each a seconds-to-ticks of a fused `+ 0.5`,
/// truncated and held in a halfword).
pub fn hit(state: Hit, n: &HitNumbers, scale: f32, player: bool, multiplayer: bool) -> Option<Hit> {
    if !player || !(n.stun > 0.0) || !multiplayer {
        return None;
    }
    let mut gain = scale * n.stun;
    let mut cap = n.maximum_stun * scale;
    if !(gain >= 0.0) {
        gain = 0.0;
    }
    if !(cap >= 0.0) {
        cap = 0.0;
    } else if !(cap < 1.0) {
        cap = 1.0;
    }
    let mut term = state.term;
    if term < cap {
        term += gain;
        if term > cap {
            term = cap;
        }
    }
    let tps = f32::from(n.ticks_per_second);
    let halfword = |seconds: f32| seconds.mul_add(tps, 0.5) as i32 as i16;
    let add = halfword(n.stun_time);
    let minimum = halfword(n.minimum_time);
    let maximum = halfword(n.maximum_time);
    let mut ticks = state.ticks;
    if ticks < minimum {
        ticks = minimum;
    }
    ticks = ticks.wrapping_add(add);
    if ticks > maximum {
        ticks = maximum;
    }
    Some(Hit { term, ticks })
}

/// One tick of a player's hit stun (`0x82323978`, in the unit update
/// `0x820d7830`): the ticks (`+0x394`) above 0 lose one, and when they reach
/// 0 the term (`+0x390`) is cleared to 0. Ticks at or below 0 are left, and
/// so is the term.
pub fn decay(state: Hit) -> Hit {
    if state.ticks <= 0 {
        return state;
    }
    let ticks = state.ticks - 1;
    Hit { term: if ticks == 0 { 0.0 } else { state.term }, ticks }
}

/// Whether a biped that `biped_stun` put in its dead mode gets up this tick
/// (`0x823892b0..0x82389398`, the dead mode's update): the count is exactly
/// 1, the physics mode is the dead one, the definition has
/// `dead_physics_when_stunned` and the object is not dead. The mode then
/// returns to its home mode (`0x8236d598`: the ground mode for a biped
/// without the definition's flying flag), after the get-up animation `0xe2`
/// (`0x82355e10`).
pub fn leaves_dead(count: u16, physics_dead: bool, dead_physics_when_stunned: bool, dead: bool) -> bool {
    count == 1 && physics_dead && dead_physics_when_stunned && !dead
}
