//! Attach the current implementations and guest calling convention to the
//! game's schedule. These names are also keys in the timing ledger.

use super::{EVERY, Form, HAVOK_STEP, Run, System};
use crate::{
    game_seam::rows as game,
    players_seam::rows as players,
    tick_phases::{MemoryPhase, object_walks},
};
use sim_game::schedule::{Phase, TICK};
use sim_world::{StoreId::*, StoreSet};

pub(super) const fn systems() -> [System; TICK.len()] {
    let mut systems = [bind(TICK[0]); TICK.len()];
    let mut i = 1;
    while i < systems.len() {
        systems[i] = bind(TICK[i]);
        i += 1;
    }
    systems
}

const fn bind(phase: Phase) -> System {
    use Run::{Port, World};
    const NONE: StoreSet = StoreSet::EMPTY;
    const fn stores(ids: &[sim_world::StoreId]) -> StoreSet {
        StoreSet::of(ids)
    }

    // A row that deletes objects can also release their effects and lights.
    const DELETE: StoreSet = stores(&[Objects, Effects, Lights]);
    let (entry, name, run, reads, writes) = match phase {
        Phase::PlayersBefore => (
            0x0014_d3a0,
            "players_before",
            World(players::BEFORE),
            stores(&[Game, Objects, Input, Players]),
            stores(&[Players, Objects, Rng]),
        ),
        Phase::InputRandomness => (
            0x0013_8db0,
            "input_random",
            World(players::RANDOM),
            stores(&[Input]),
            stores(&[Rng]),
        ),
        Phase::Ai => (
            crate::ai_update::ENTRY,
            "ai",
            World(crate::ai_update::row::ROW),
            stores(&[Objects, Players, Game]),
            DELETE.union(stores(&[Ai, Rng])),
        ),
        Phase::RecordedAnimations => (
            crate::tick_phases::recording_playback::ENTRY,
            "pool_walk_4f5724",
            Port(MemoryPhase::RecordedAnimations),
            EVERY,
            EVERY,
        ),
        Phase::SoundHistory => (
            crate::tick_phases::sound_history::ENTRY,
            "periodic_sound_walk",
            Port(MemoryPhase::SoundHistory),
            stores(&[Game]),
            NONE,
        ),
        Phase::MatchRules => (
            crate::game_shared::ENTRY,
            "game_engine",
            Port(MemoryPhase::MatchRules),
            stores(&[Players, Objects, Game]),
            stores(&[Game, Players, Objects]),
        ),
        Phase::Results => (
            0x0019_5ed0,
            "stats_update",
            World(game::RESULTS),
            stores(&[Players, Game]),
            stores(&[Game]),
        ),
        Phase::Scripts => (
            crate::hs_update::ENTRY,
            "script_scheduler",
            Port(MemoryPhase::Scripts),
            EVERY,
            EVERY,
        ),
        Phase::ClusterVisibility => (
            crate::tick_phases::cluster_visibility::ENTRY,
            "cluster_visibility",
            Port(MemoryPhase::ClusterVisibility),
            NONE,
            stores(&[Players]),
        ),
        // Both object walks can wake bodies in the physics heap.
        Phase::ObjectsBeforePhysics => (
            object_walks::PRE,
            "objects_before_physics",
            World(object_walks::PRE_ROW),
            stores(&[Physics]),
            stores(&[Objects, Physics]),
        ),
        Phase::Physics => (
            HAVOK_STEP,
            "havok_step",
            World(crate::havok_shell::ROW),
            stores(&[Objects]),
            stores(&[Physics, Objects]),
        ),
        Phase::ObjectsAfterPhysics => (
            object_walks::POST,
            "objects_after_physics",
            World(object_walks::POST_ROW),
            stores(&[Physics, Players, Game]),
            DELETE.union(stores(&[Rng, Physics])),
        ),
        Phase::FinaliseObjects => (
            object_walks::FINALIZE,
            "objects_final",
            World(object_walks::FINAL_ROW),
            NONE,
            DELETE,
        ),
        Phase::PhysicsActivity => (
            crate::tick_phases::physics_activity::ENTRY,
            "game_save_update",
            Port(MemoryPhase::PhysicsActivity),
            stores(&[Players]),
            stores(&[Physics]),
        ),
        Phase::Effects => (
            super::EFFECTS,
            "effects",
            World(crate::effects_seam::rows::EFFECTS_ROW),
            stores(&[Objects, Players]),
            DELETE.union(stores(&[Rng])),
        ),
        Phase::Lights => (
            0x000c_1400,
            "lights",
            World(crate::lights_seam::rows::WALK),
            stores(&[Objects]),
            stores(&[Objects, Lights]),
        ),
        Phase::RoundEnd => (
            0x0015_ca10,
            "post_game",
            World(game::POST_GAME),
            stores(&[Game, Players, Objects]),
            DELETE.union(stores(&[Game, Players])),
        ),
        Phase::PlayersAfter => (
            0x0014_d8b0,
            "players_after",
            World(players::AFTER),
            stores(&[Objects, Game, Input, Players]),
            stores(&[Players, Objects, Rng]),
        ),
        Phase::Timers => (
            0x001d_f500,
            "state_4f55ec_update",
            World(game::TIMERS),
            NONE,
            stores(&[Game, Ai]),
        ),
        Phase::GameOver => (
            0x0013_8e40,
            "game_over_check",
            World(game::CHECK),
            stores(&[Players]),
            stores(&[Game]),
        ),
        Phase::EndFade => (
            0x0013_8eb0,
            "script_globals_step",
            World(game::FADE),
            NONE,
            stores(&[Game]),
        ),
        Phase::Checkpoint => (
            0x0022_6050,
            "game_save_policy",
            World(game::SAVE),
            EVERY,
            stores(&[Game]),
        ),
        Phase::Clock => (
            0x0013_c680,
            "time_clock_13c680",
            World(game::CLOCK),
            NONE,
            stores(&[Game]),
        ),
        Phase::FirstPerson => (
            crate::players_phases::FIRST_PERSON,
            "first_person",
            World(crate::players_phases::row::ROW),
            stores(&[Objects, Players]),
            stores(&[Players, Seats]),
        ),
        Phase::ScreenShake => (
            crate::tick_phases::screen_shake::ENTRY,
            "screen_shake_players",
            World(crate::tick_phases::screen_shake::ROW),
            stores(&[Players, Game]),
            stores(&[Seats]),
        ),
        Phase::Hud => (
            crate::players_phases::hud::ENTRY,
            "hud",
            World(crate::players_phases::hud::ROW),
            stores(&[Objects, Players]),
            stores(&[Players, Seats]),
        ),
        Phase::Countdown => (
            crate::countdown_requests::ENTRY,
            "countdown_requests",
            World(crate::countdown_requests::ROW),
            stores(&[Game]),
            stores(&[Seats]),
        ),
    };
    let form = match phase {
        Phase::PlayersBefore => Form::StackRecordEcx,
        _ => Form::EbxRecord,
    };
    System {
        step: Some(phase),
        entry,
        name,
        reads,
        writes,
        run,
        form,
    }
}
