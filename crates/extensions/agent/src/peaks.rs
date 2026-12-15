//! The high-water marks `memory.state`, `memory.tags`, `world.ai` and `sim.pools` report
//! (docs/extensions/agent/agent-api-world.md, "`memory.state`"). The guest
//! keeps none: a datum array's `+0x38` is one past the highest slot in use
//! and falls again when the top slot is deleted (`0x16ba40`), and the block
//! and arena cursors only say what is taken now. So each view notes its
//! figures at every game tick (its ticker) and at every call, and answers
//! the largest seen.
//!
//! A mark belongs to one game: the map and the game start
//! (`At::map`, `At::activation`). A checkpoint revert keeps both, so a death
//! does not clear the marks; a new map or a new game does. A mark is also
//! keyed by the address it was read at, so an array made again elsewhere
//! starts a new mark.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use agent_proto::At;

/// The game a mark belongs to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Game {
    map: Option<String>,
    activation: u64,
}

impl Game {
    pub(crate) fn of(at: &At) -> Self {
        Self { map: at.map.clone(), activation: at.activation }
    }
}

/// What a mark is of: the figure, the thing measured, and the address read.
type Key = (&'static str, &'static str, u32);

/// Marks kept at once; past it the table starts again (a guard, not a
/// figure: the views note a few dozen).
const ROWS_MAX: usize = 1024;

/// The marks of one game.
#[derive(Debug)]
pub(crate) struct Peaks {
    game: Game,
    rows: BTreeMap<Key, i64>,
}

impl Default for Peaks {
    fn default() -> Self {
        Self::new()
    }
}

impl Peaks {
    pub(crate) const fn new() -> Self {
        Self { game: Game { map: None, activation: 0 }, rows: BTreeMap::new() }
    }

    /// Notes `value` and answers the mark: the largest value noted for this
    /// key in this game.
    pub(crate) fn note(&mut self, game: &Game, figure: &'static str, what: &'static str, place: u32, value: i64) -> i64 {
        if self.game != *game {
            self.game = game.clone();
            self.rows.clear();
        }
        let key = (figure, what, place);
        if self.rows.len() >= ROWS_MAX && !self.rows.contains_key(&key) {
            self.rows.clear();
        }
        let peak = self.rows.entry(key).or_insert(value);
        *peak = (*peak).max(value);
        *peak
    }
}

static PEAKS: Mutex<Peaks> = Mutex::new(Peaks::new());

/// Runs `f` on the process's marks.
pub(crate) fn with<T>(f: impl FnOnce(&mut Peaks) -> T) -> T {
    f(&mut PEAKS.lock().unwrap_or_else(PoisonError::into_inner))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(map: &str, activation: u64) -> Game {
        Game { map: Some(map.into()), activation }
    }

    #[test]
    fn a_mark_keeps_the_largest_value_until_the_game_changes() {
        let mut p = Peaks::new();
        let g = game("05b_deltatowers", 1);
        assert_eq!(p.note(&g, "live", "actors", 0x100, 3), 3);
        assert_eq!(p.note(&g, "live", "actors", 0x100, 9), 9);
        assert_eq!(p.note(&g, "live", "actors", 0x100, 4), 9);
        // Another address is another mark.
        assert_eq!(p.note(&g, "live", "actors", 0x200, 1), 1);
        // A new game start, or a new map, starts again.
        assert_eq!(p.note(&game("05b_deltatowers", 2), "live", "actors", 0x100, 2), 2);
        assert_eq!(p.note(&game("07a_highcharity", 2), "live", "actors", 0x100, 1), 1);
    }
}
