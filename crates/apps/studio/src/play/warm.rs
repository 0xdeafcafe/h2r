//! The state of Studio's own game around Play: nothing, booting, playing, or
//! kept loaded and paused after Stop ("warm")
//! (docs/apps/studio/game-view.md, "Play and the warm game").
//!
//! The World shows Studio's own render of the level in every state but
//! `Playing`. Only a game Studio started has a state past `Idle`; a game
//! someone else started is never kept, paused or killed here.
//!
//! ```text
//! Idle --Play--> Booting --Ready--> Playing --Stop(keep)--> Warm --Play--> Playing
//!   ^              |                  |                       |
//!   +--Stop/Gone---+------------------+---Stop(no keep)-------+--MapSwitch/Gone/Pressure
//! ```

use std::time::Duration;

/// Where Studio's own game is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlayState {
    /// No game of Studio's is running.
    #[default]
    Idle,
    /// The game is starting on the open level; the World shows a thin
    /// progress line over Studio's own render.
    Booting,
    /// The game runs and its picture fills the World.
    Playing,
    /// The game stays loaded, paused: not ticking, not drawn, near-zero CPU.
    /// The World shows Studio's own render. The next Play unpauses it.
    Warm,
}

/// What changes the state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Studio's own game was started for Play.
    Launched,
    /// The game reached its level and runs (the playtest finished).
    Ready,
    /// Play pressed with a warm game, now unpaused.
    Resumed,
    /// Stop pressed; `keep` is the setting "Keep the game loaded after
    /// Stop" with a game that can be paused.
    Stop { keep: bool },
    /// The open map is no longer the game's level.
    MapSwitch,
    /// The game exited or stopped answering for good.
    Gone,
    /// The machine is short of memory, or Studio is closing.
    Release,
}

impl PlayState {
    pub fn name(self) -> &'static str {
        match self {
            PlayState::Idle => "idle",
            PlayState::Booting => "booting",
            PlayState::Playing => "playing",
            PlayState::Warm => "warm",
        }
    }

    /// The state after `event`.
    pub fn next(self, event: Event) -> PlayState {
        use PlayState::*;
        match (self, event) {
            (_, Event::Gone | Event::Release) => Idle,
            (Idle, Event::Launched) => Booting,
            // A start while one is under way, or a restart over a running
            // game: the new game boots.
            (Booting | Playing, Event::Launched) => Booting,
            (Warm, Event::Launched) => Booting,
            (Booting, Event::Ready) => Playing,
            // A game paired and played without Studio starting it keeps
            // no state.
            (Idle, Event::Ready) => Idle,
            (Warm, Event::Resumed) => Playing,
            (Playing, Event::Stop { keep: true }) => Warm,
            (Playing, Event::Stop { keep: false }) => Idle,
            // A boot that is stopped is thrown away.
            (Booting, Event::Stop { .. }) => Idle,
            (Warm, Event::Stop { .. }) => Warm,
            (Warm | Playing | Booting, Event::MapSwitch) => Idle,
            (state, _) => state,
        }
    }

    /// Whether Studio's own game is loaded (running or kept).
    pub fn loaded(self) -> bool {
        self != PlayState::Idle
    }
}

/// How often a warm game is asked to stay paused again (a pause holds for
/// `PAUSE_MAX_MS` at most) and the machine's memory is looked at.
pub const KEEP_PAUSED_EVERY: Duration = Duration::from_secs(2);
pub const PRESSURE_EVERY: Duration = Duration::from_secs(10);

/// Whether macOS's `kern.memorystatus_vm_pressure_level` (1 normal, 2
/// warning, 4 critical) says the machine is short of memory.
pub fn pressure_level_is_high(text: &str) -> bool {
    text.trim().parse::<u32>().is_ok_and(|level| level >= 2)
}

/// Reads the machine's memory pressure. `false` where it cannot be read.
pub fn memory_pressure() -> bool {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("sysctl")
            .args(["-n", "kern.memorystatus_vm_pressure_level"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .is_some_and(|o| pressure_level_is_high(&String::from_utf8_lossy(&o.stdout)))
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PlayState::*;

    fn run(start: PlayState, events: &[Event]) -> PlayState {
        events.iter().fold(start, |s, e| s.next(*e))
    }

    #[test]
    fn first_play_boots_then_plays() {
        assert_eq!(run(Idle, &[Event::Launched]), Booting);
        assert_eq!(run(Idle, &[Event::Launched, Event::Ready]), Playing);
    }

    #[test]
    fn stop_keeps_the_game_warm_and_the_next_play_unpauses_it() {
        let warm = run(Idle, &[Event::Launched, Event::Ready, Event::Stop { keep: true }]);
        assert_eq!(warm, Warm);
        assert_eq!(warm.next(Event::Resumed), Playing);
        // Stop again, play again: the same game, never a boot.
        let again = run(warm, &[Event::Resumed, Event::Stop { keep: true }, Event::Resumed]);
        assert_eq!(again, Playing);
    }

    #[test]
    fn stop_without_the_setting_ends_the_game() {
        assert_eq!(run(Playing, &[Event::Stop { keep: false }]), Idle);
    }

    #[test]
    fn stop_during_the_boot_throws_it_away() {
        assert_eq!(run(Booting, &[Event::Stop { keep: true }]), Idle);
    }

    #[test]
    fn a_map_switch_kills_the_warm_game() {
        assert_eq!(run(Warm, &[Event::MapSwitch]), Idle);
        assert_eq!(run(Playing, &[Event::MapSwitch]), Idle);
    }

    #[test]
    fn a_crash_ends_every_state() {
        for s in [Idle, Booting, Playing, Warm] {
            assert_eq!(s.next(Event::Gone), Idle, "{s:?}");
            assert_eq!(s.next(Event::Release), Idle, "{s:?}");
        }
    }

    #[test]
    fn next_play_after_a_crash_boots_fresh() {
        assert_eq!(run(Warm, &[Event::Gone, Event::Launched]), Booting);
    }

    #[test]
    fn a_game_studio_did_not_start_has_no_state() {
        assert_eq!(run(Idle, &[Event::Ready]), Idle);
    }

    #[test]
    fn names_are_the_agent_api_words() {
        let names: Vec<_> = [Idle, Booting, Playing, Warm].iter().map(|s| s.name()).collect();
        assert_eq!(names, ["idle", "booting", "playing", "warm"]);
    }

    #[test]
    fn memory_pressure_levels() {
        assert!(!pressure_level_is_high("1\n"));
        assert!(pressure_level_is_high("2\n"));
        assert!(pressure_level_is_high("4"));
        assert!(!pressure_level_is_high("x"));
    }
}
