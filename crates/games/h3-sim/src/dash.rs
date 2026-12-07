//! Halo 3's melee lunge (docs/games/h3/bipeds.md, "Stun, impulse and the
//! lunge"; the owner's pick 6a: Halo 3's own dash, not a Halo 2 stand-in),
//! read from the disassembly
//! (docs/games/h3/notes/2026-12-06-h3-bipeds-stun-impulse-dash.md).
//!
//! Only [`lunge`] is here: the dash speed (`0x822f4910`, [`speed`]) on a
//! landed melee strike, through `WeaponStep::lunge`
//! (`sim_bridge::sim_melee`). Halo 3's own tracker and steering (physics
//! mode 6) are not ported (owner, 2026-12-07: close enough, not exact): the
//! melee lunge is Halo 2's (its facing and the motion the melee animation
//! carries, which reaches the biped through the step's root-motion path;
//! **S**: not run in the game by this lane), with Halo 3's numbers in the
//! converted tags. The dash's start, tick budget, end test and end limit
//! were formulas nothing called, and are deleted.

use crate::ground::{DT, Vec3, length, length_squared, normalise};

/// The dash ends when the target is beyond this distance (`0x82024264`);
/// [`lunge`] reaches no further.
pub const END_DISTANCE: f32 = 5.0;
/// The dash speed's floor (`0x8203aa78`).
pub const SPEED_FLOOR: f32 = 0.001;

/// The speed cap `0x820e83c0`: a vector longer than `max` (its squared
/// length compared with `max²`) is scaled to `max`. `true` when it was.
/// The ground step's carried velocity uses it.
pub fn cap_speed(v: &mut Vec3, max: f32) -> bool {
    let squared = length_squared(*v);
    if squared > max * max {
        let k = max / squared.sqrt();
        *v = v.map(|c| c * k);
        true
    } else {
        false
    }
}

/// The dash speed (`0x822f4910`): `distance` to the target, the delay `n`
/// and whether the dash is forced. Unforced it starts counting a distance
/// beyond 0.1, forced beyond 0.15; a delay above 1 spreads twice that
/// excess over it. The result is `max(that, 1.5 × distance)`, floored at
/// [`SPEED_FLOOR`] and at most `12 × dt`.
pub fn speed(distance: f32, n: i32, forced: bool) -> f32 {
    let threshold = if forced { 0.15 } else { 0.1 };
    let ceiling = DT * 12.0;
    let direct = distance * 1.5;
    let mut spread = 0.0;
    if n > 1 && distance > threshold {
        spread = ((distance - threshold) * 2.0) / ((n - 1) as f32);
    }
    if direct > spread {
        spread = direct;
    }
    let floored = if spread > SPEED_FLOOR { spread } else { SPEED_FLOOR };
    if floored < ceiling { floored } else { ceiling }
}

/// `h3_secondary_flags` bit 2, `non_lunge_melee_dash_disabled`: a strike that
/// is not a lunge's kind does not dash.
pub const NON_LUNGE_DASH_DISABLED: u32 = 1 << 2;

/// A melee strike's dash, as the lunge the port runs (docs/games/h3/bipeds.md,
/// "Stun, impulse and the lunge"): the striker's horizontal velocity is set
/// toward the target at the dash speed ([`speed`], the unforced start with no
/// delay) when the target is within [`END_DISTANCE`], the retail dash's end
/// distance and the only range the disassembly gives (the converted `weap`
/// carries no lunge range, so the range is **D**). `offset` is the target's
/// position less the striker's, `velocity` the striker's (units a second,
/// kept in its vertical part); `lunging` is the strike's kind and `flags` the
/// weapon's `h3_secondary_flags`. `None` when nothing dashes: the target is
/// out of range or on the striker, or a plain strike with the dash disabled.
/// Halo 3's tracker and steering are not ported; this is one velocity, not
/// the steered mode 6.
pub fn lunge(offset: Vec3, velocity: Vec3, lunging: bool, flags: u32) -> Option<Vec3> {
    if !lunging && flags & NON_LUNGE_DASH_DISABLED != 0 {
        return None;
    }
    let mut dir = [offset[0], offset[1], 0.0];
    let distance = normalise(&mut dir);
    if distance == 0.0 || length(offset) > END_DISTANCE {
        return None;
    }
    let per_second = speed(distance, 0, false) / DT;
    Some([dir[0] * per_second, dir[1] * per_second, velocity[2]])
}
