//! The callees of `0x4b9d0`'s writeback ([`super::drive::writeback`]) that
//! answer the move's ground (**E**):
//!
//! | Routine | What |
//! |---|---|
//! | [`landing`] `0x47520` | a landing at least the soft speed: the action word (0 soft, 1 hard) and the action's length, scaled by how hard it was |
//! | [`stand`] `0x4b330` | on the ground and free: the landing counter, and a held jump after five ticks (`0x4b170`) |
//! | [`bump`] `0x4b720` | the object stood on: its bump (`0x149b60`), the counter, the bump possession cheat |
//! | [`fall`] `0x4b820` | falling damage past the harmful depth, the terminal fall, the removal of a biped below the world |
//!
//! The host's parts are [`Stages`] calls.

use super::drive::{TICK, Tag};
use super::{Biped, Definition, Globals, Stages, flag, jump};
use crate::physics::{ld, st};

/// `0x1f0aa8`: ticks a second.
const TICKS: f64 = 30.0;
/// `0x4b75d`: the bump counter's wait (-15).
pub const BUMP_WAIT: i8 = -15;
/// `0x4c4bc`: the ticks a riding unit is kept.
pub const RIDE_TICKS: i8 = 60;
/// The unit flag (`+0x1b4` bit 12, **S**) that spares falling damage.
pub const UNIT_NO_FALL_DAMAGE: u32 = 1 << 12;
/// The `bipd +0x2f4` flag bit 7 (**S**) that spares falling damage.
pub const BIPD_NO_FALL_DAMAGE: u32 = 1 << 7;

/// `0x1d150` (`_ftol`): the register truncated to a 64-bit integer; its low
/// byte. An out-of-range or NaN value is the integer indefinite.
fn ftol_byte(x: f64) -> u8 {
    let t = if x.is_finite() && x.abs() < 9.2e18 { x.trunc() as i64 } else { i64::MIN };
    t as u8
}

/// `0x47520` (**E**, `eax` the handle, stack: the depth; `ret 4`): a
/// landing of `depth` (a tick's speed into the ground): under the soft
/// speed (`bipd +0x3dc` a tick) nothing; under the hard speed (`+0x3e0`)
/// a soft landing over the soft time (`+0x3d4`), else a hard one over the
/// hard time (`+0x3d8`) scaled toward the hard maximum (`+0x3e4`). The
/// action word `+0x460` takes 0 or 1, `+0x428` 0 and `+0x429` the length
/// in ticks.
pub fn landing(b: &mut Biped, tag: &Tag, depth: f32) {
    let k = ld(TICK);
    let [soft_time, hard_time, soft, hard, hardest] = tag.landing;
    let soft = st(ld(soft) * k);
    let hard = st(ld(hard) * k);
    let d = ld(depth);
    if d < ld(soft) {
        return;
    }
    let (num, den, time, word) = if !(d < ld(hard)) {
        // `0x475a9`: the depth over the hard span, not less the hard speed.
        (d, ld(hardest) * k - ld(hard), hard_time, 1u16)
    } else {
        (d - ld(soft), ld(hard) - ld(soft), soft_time, 0u16)
    };
    let scale = st(ld(time) * TICKS);
    if !(den > 0.0) {
        return;
    }
    let mut r = num / den;
    if r < 0.0 {
        r = 0.0;
    } else if r > 1.0 {
        r = 1.0;
    }
    b.state.action = word;
    b.frame.action_ticks = [0, ftol_byte(ld(scale) * r)];
}

/// `0x4b330` (**E**, `edx` the handle, stack: the requests; `ret 4`): a
/// biped on the ground with no action counts its landing ticks to 127,
/// and jumps (`0x4b170`) when the jump is held after five.
pub fn stand(b: &mut Biped, def: &Definition, globals: &Globals, stages: &mut dyn Stages) {
    if b.state.flags & flag::AIRBORNE != 0 || b.state.action == 1 {
        return;
    }
    if (b.state.landing as i8) < 0x7f {
        b.state.landing = b.state.landing.wrapping_add(1);
    }
    if b.frame.control_flags & 2 != 0 && (b.state.landing as i8) > 5 {
        jump::jump(b, def, globals, stages);
    }
}

/// `0x4b720` (**E**, `ecx` the handle, `eax` the object, stack: the
/// velocity; `ret 4`): the object under the feet. While the counter
/// `+0x458` waits (negative) it counts up with no object and restarts the
/// wait on one. Otherwise the object is bumped (`0x149b60`); for a biped
/// with no player only when its actor counts it (`0x119150`). A new object
/// starts the count; the same one counts, and past three ticks, under the
/// bump possession cheat, the player takes it (`0xf8920`, `0xf4c90`) and the
/// count waits.
pub fn bump(b: &mut Biped, object: u32, velocity: [f32; 3], globals: &Globals, stages: &mut dyn Stages) {
    let t = b.frame.bump_ticks;
    if t < 0 {
        b.frame.bump_ticks = if object == u32::MAX { t.wrapping_add(1) } else { BUMP_WAIT };
        return;
    }
    if object == u32::MAX {
        return;
    }
    stages.bumped(b, object, velocity);
    if b.frame.player == u32::MAX && !stages.actor_bumps(b) {
        return;
    }
    if b.frame.bump_object != object {
        b.frame.bump_object = object;
        b.frame.bump_ticks = 0;
        return;
    }
    let n = t.wrapping_add(1);
    b.frame.bump_ticks = n;
    if n > 3 {
        if globals.bump_possession {
            stages.possess(b, object);
        }
        b.frame.bump_ticks = BUMP_WAIT;
    }
}

/// `0x4b820` (**E**, stack: the handle, the depth; `ret 8`): a landing
/// past the globals' harmful depth hurts (scaled to the whole depth, 0 to
/// 1) unless the unit or the `bipd` is spared; with none, a biped that is
/// not flying and falls past the terminal speed takes the distance damage
/// (not when spared or limp), and one outside the world with no player is
/// removed.
pub fn fall(b: &mut Biped, def: &Definition, globals: &Globals, depth: f32, stages: &mut dyn Stages) {
    let spared = b.frame.unit_flags & UNIT_NO_FALL_DAMAGE != 0 || def.flags & BIPD_NO_FALL_DAMAGE != 0;
    if globals.no_player_falling_damage && b.frame.player != u32::MAX {
        return;
    }
    let Some(g) = globals.falling else {
        return;
    };
    let d = ld(depth);
    let low = ld(g.harmful[0]);
    if d > low {
        if spared {
            return;
        }
        let r = (d - low) / (ld(g.harmful[1]) - low);
        let scale = if r < 0.0 {
            0.0
        } else {
            let r = st(r);
            if r > 1.0 { 1.0 } else { r }
        };
        stages.falling_damage(b, scale);
        return;
    }
    // `0x4b94c`.
    if def.flags & super::definition_flag::FLYING != 0 {
        return;
    }
    if !(-ld(g.terminal) > ld(b.frame.velocity[2])) {
        return;
    }
    if !spared && !b.frame.limp {
        stages.terminal_damage(b);
    }
    if !globals.no_kill_below && b.frame.outside && b.frame.player == u32::MAX {
        stages.remove(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::biped::{Gaps, Frame, Falling};
    use crate::state::BipedState;

    fn tag() -> Tag {
        // Soft time 0.5 s, hard time 1 s, soft speed 3, hard speed 6, hardest 12
        // (a second's).
        Tag { landing: [0.5, 1.0, 3.0, 6.0, 12.0], ..Tag::default() }
    }

    fn biped() -> Biped {
        Biped { frame: Frame::default(), state: BipedState::default() }
    }

    #[test]
    fn a_landing_under_the_soft_speed_is_none_and_a_hard_one_sets_the_action() {
        let mut b = biped();
        landing(&mut b, &tag(), 0.05);
        assert_eq!((b.state.action, b.frame.action_ticks), (u16::MAX, [0, 0]));
        landing(&mut b, &tag(), 0.15);
        assert_eq!(b.state.action, 0);
        assert!(b.frame.action_ticks[1] > 0 && b.frame.action_ticks[1] <= 15);
        landing(&mut b, &tag(), 0.5);
        assert_eq!((b.state.action, b.frame.action_ticks[1]), (1, 30));
    }

    #[test]
    fn the_same_object_underfoot_counts_then_waits() {
        let mut b = biped();
        b.frame.player = 0;
        let g = Globals::default();
        bump(&mut b, 9, [0.0; 3], &g, &mut Gaps);
        assert_eq!((b.frame.bump_object, b.frame.bump_ticks), (9, 0));
        for _ in 0..4 {
            bump(&mut b, 9, [0.0; 3], &g, &mut Gaps);
        }
        assert_eq!(b.frame.bump_ticks, BUMP_WAIT);
        bump(&mut b, u32::MAX, [0.0; 3], &g, &mut Gaps);
        assert_eq!(b.frame.bump_ticks, BUMP_WAIT + 1);
    }

    struct Hurt(Vec<f32>);
    impl Stages for Hurt {
        fn seated(&mut self, _: &mut Biped, _: &Definition, _: &mut super::super::Requests) -> Result<(), &'static str> {
            Ok(())
        }
        fn physics(&mut self, _: &mut Biped, _: &Definition, _: &mut super::super::Requests, _: &mut dyn crate::world::World) -> Result<(), &'static str> {
            Ok(())
        }
        fn after(&mut self, _: &mut Biped, _: &Definition, _: &mut super::super::Requests) -> Result<(), &'static str> {
            Ok(())
        }
        fn animation(&mut self, _: &mut Biped, _: &super::super::Requests) -> Result<bool, &'static str> {
            Ok(false)
        }
        fn actor_jump(&mut self, _: u32, _: f32, _: bool, _: &mut [f32; 3]) {}
        fn jump_effect(&mut self, _: u16) {}
        fn contact_effect(&mut self, _: u16, _: u16) {}
        fn ragdoll(&mut self, _: &Biped) {}
        fn melee_start(&mut self, _: &Biped) -> Option<[u8; 2]> {
            None
        }
        fn melee_strike(&mut self, _: &Biped) {}
        fn actor_fall(&mut self, _: &Biped, _: u32) {}
        fn remove(&mut self, _: &Biped) {}
        fn vehicle_callout(&mut self, _: &Biped, _: u32) {}
        fn exit_seat(&mut self, _: &Biped) {}
        fn eject(&mut self, _: &Biped) {}
        fn falling_damage(&mut self, _: &Biped, scale: f32) {
            self.0.push(scale);
        }
    }

    #[test]
    fn a_fall_past_the_harmful_depth_hurts_by_how_far_past() {
        let mut b = biped();
        let def = Definition { flags: 0, unit_flags: 0, moving_turning_speed: 0.0, stationary_turning: 0.0, jump_velocity: 0.0, flight: [0.0; 4], angular_maximum: [0.0; 2] };
        let g = Globals { falling: Some(Falling { terminal: 2.0, harmful: [0.2, 0.4] }), ..Globals::default() };
        let mut h = Hurt(Vec::new());
        fall(&mut b, &def, &g, 0.1, &mut h);
        fall(&mut b, &def, &g, 0.3, &mut h);
        fall(&mut b, &def, &g, 0.9, &mut h);
        assert_eq!(h.0.len(), 2);
        assert!((h.0[0] - 0.5).abs() < 1e-5);
        assert_eq!(h.0[1], 1.0);
    }
}
