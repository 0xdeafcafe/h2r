//! The damage players took lately, for the HUD's damage glow
//! (docs/engine/native-render/ui/native-hud-overlay.md, "The damage glow").
//! Halo 2's HUD keeps no hit history (its `hudg` damage marker fields are
//! never read), so the game thread publishes each [`Damage`] event to a
//! player's unit here ([`record`], at the damage report `d9640`, as the
//! event is pushed) and the HUD reads a user's hits back ([`recent`]).
//!
//! Output only, as [`crate::hud_aux`]: the simulation never reads it, so it
//! is not saved, hashed or replicated. The engine names no game.

use std::sync::{Mutex, MutexGuard};

use guest_layout::Datum;

use crate::events::Damage;

/// The hits kept, newest last; the oldest goes first.
pub const KEPT: usize = 16;

/// One hit to a player's unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// The game tick it landed at.
    pub tick: u32,
    /// The player whose unit it hit.
    pub player: Datum,
    /// The damage effect (`jpt!`).
    pub effect: Datum,
    /// The way back to where it came from, world space, unnormalised: the
    /// report's direction reversed. Zero when the report has none.
    pub from: [f32; 3],
    /// The shield took some of it (the report's shield damage is above 0).
    pub shielded: bool,
}

static HITS: Mutex<Vec<Hit>> = Mutex::new(Vec::new());

fn hits() -> MutexGuard<'static, Vec<Hit>> {
    HITS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The hit a damage event is, when it is one a HUD shows: it has a tick,
/// it hit a player's unit and it did some damage.
pub fn of(d: &Damage) -> Option<Hit> {
    let tick = d.tick?;
    if d.victim_player == Datum::NONE || !(d.body > 0.0 || d.shield > 0.0) {
        return None;
    }
    Some(Hit { tick, player: d.victim_player, effect: d.effect, from: d.direction.map(|v| -v), shielded: d.shield > 0.0 })
}

/// Publish `d` when it is a hit ([`of`]).
pub fn record(d: &Damage) {
    if let Some(hit) = of(d) {
        push(hit);
    }
}

/// Keep `hit`, dropping the oldest past [`KEPT`].
pub fn push(hit: Hit) {
    let mut all = hits();
    if all.len() >= KEPT {
        all.remove(0);
    }
    all.push(hit);
}

/// Forget every hit: a map unloads, or a test starts.
pub fn clear() {
    hits().clear();
}

/// The hits to the player in slot `index` of the players' table that
/// landed at most `within` ticks before `now`, oldest first. A hit from
/// after `now` (a clock that went back: a new map, a rewind) is left out.
pub fn recent(index: u16, now: u32, within: u32) -> Vec<Hit> {
    hits().iter().filter(|h| h.player.index() == index && h.tick <= now && now - h.tick <= within).copied().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn damage(tick: u32, player: u32, body: f32, shield: f32) -> Damage {
        Damage {
            tick: Some(tick),
            victim: Datum(0xe000_0001),
            victim_kind: 0,
            victim_player: Datum(player),
            owner_player: Datum::NONE,
            owner_object: Datum::NONE,
            owner_team: 0,
            code: 0,
            effect: Datum(0xe123_0045),
            flags: 0,
            body,
            shield,
            direction: [0.0, 0.0, 1.0],
            origin: [0.0; 3],
            position: None,
        }
    }

    #[test]
    fn a_players_hits_are_kept_with_their_side_and_shield_and_age_out() {
        clear();
        assert_eq!(of(&damage(5, u32::MAX, 0.2, 0.0)), None, "no player");
        assert_eq!(of(&damage(5, 0xec70_0002, 0.0, 0.0)), None, "no damage");
        record(&damage(10, 0xec70_0002, 0.0, 0.4));
        record(&damage(12, 0xec70_0002, 0.3, 0.0));
        record(&damage(12, 0xec71_0003, 0.3, 0.0));
        let mine = recent(2, 13, 30);
        assert_eq!(mine.len(), 2);
        assert!(mine[0].shielded && !mine[1].shielded);
        assert_eq!(mine[0].from, [0.0, 0.0, -1.0], "the direction reversed");
        assert_eq!(recent(2, 45, 30).len(), 0, "older than the window");
        assert_eq!(recent(2, 11, 30).len(), 1, "a hit after now is left out");
        for t in 0..KEPT as u32 {
            record(&damage(100 + t, 0xec71_0003, 0.1, 0.0));
        }
        assert_eq!(recent(2, 200, 1000).len(), 0, "the oldest went first");
        clear();
    }
}
