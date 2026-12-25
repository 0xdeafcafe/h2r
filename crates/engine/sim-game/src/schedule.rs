//! Order of work for one game tick. Hosts and local games use the same
//! schedule. A player with no local view needs no first-person or HUD work.

use Phase::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Phase {
    PlayersBefore,
    InputRandomness,
    Ai,
    RecordedAnimations,
    SoundHistory,
    MatchRules,
    Results,
    Scripts,
    ClusterVisibility,
    ObjectsBeforePhysics,
    Physics,
    ObjectsAfterPhysics,
    FinaliseObjects,
    PhysicsActivity,
    Effects,
    Lights,
    RoundEnd,
    PlayersAfter,
    Timers,
    GameOver,
    EndFade,
    Checkpoint,
    Clock,
    FirstPerson,
    ScreenShake,
    Hud,
    Countdown,
}

/// The order is part of replay determinism. In particular, object creation
/// and deletion must finish before effects and lights consume the world.
pub const TICK: [Phase; 27] = [
    PlayersBefore,
    InputRandomness,
    Ai,
    RecordedAnimations,
    SoundHistory,
    MatchRules,
    Results,
    Scripts,
    ClusterVisibility,
    ObjectsBeforePhysics,
    Physics,
    ObjectsAfterPhysics,
    FinaliseObjects,
    PhysicsActivity,
    Effects,
    Lights,
    RoundEnd,
    PlayersAfter,
    Timers,
    GameOver,
    EndFade,
    Checkpoint,
    Clock,
    FirstPerson,
    ScreenShake,
    Hud,
    Countdown,
];

impl Phase {
    /// These steps run only for local views and use a separate random stream.
    /// Screen shake updates player state even when no view is being drawn.
    pub const fn is_local(self) -> bool {
        matches!(self, FirstPerson | Hud | Countdown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn each_phase_runs_once() {
        let mut seen = HashSet::new();
        for phase in TICK {
            assert!(seen.insert(phase), "duplicate phase {phase:?}");
        }
    }

    #[test]
    fn headless_ticks_still_advance_screen_shake() {
        let mut phases = TICK.into_iter().filter(|phase| !phase.is_local());
        assert_eq!(phases.next_back(), Some(ScreenShake));
        assert_eq!(phases.next_back(), Some(Clock));
        assert_eq!(phases.count(), 22);
    }

    #[test]
    fn effects_and_lights_see_the_completed_physics_step() {
        let start = TICK.iter().position(|&phase| phase == ObjectsBeforePhysics).unwrap();
        assert!(TICK[start..].starts_with(&[
            ObjectsBeforePhysics,
            Physics,
            ObjectsAfterPhysics,
            FinaliseObjects,
            PhysicsActivity,
            Effects,
            Lights,
        ]));
    }
}
