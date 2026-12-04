//! What core asks of the game's modes, answered by their installs: the
//! Firefight runtime, the Superbounce mode and its verifier, and the
//! Forge's staged nav. Core names none of them
//! (docs/dev/crate-structure.md, "The `game` split"): each mode's
//! functions are put in here by `crate::registration::register_mode_hooks`,
//! next to the mode's own install, and core calls them through the
//! accessors below.
//!
//! A hook not put in is a named gap (`logging::gap!`, once), and the call
//! does nothing: no answer, an empty list, an error where the caller has a
//! result. It is never answered from another path.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};

use guest_layout::entry::Cx;
use guest_layout::memory::GuestMemory;

use crate::bounce_model::Award;
use crate::firefight_options::Source;

/// The future of [`Firefight::end_game`].
pub type EndGame<'a> = Pin<Box<dyn Future<Output = anyhow::Result<()>> + Send + 'a>>;

/// What core asks of the Firefight runtime (`crate::firefight`).
#[derive(Clone, Copy)]
pub struct Firefight {
    /// Where the match's choices come from, for a sim match that has no
    /// Game Setup page. False when the runtime is not installed.
    pub set_options: fn(Box<Source>) -> bool,
    /// The players in the game as `(roster slot, team)`; empty when the
    /// game has none or they cannot be read.
    pub players: fn(&dyn GuestMemory) -> Vec<(u8, u8)>,
    /// Ends the game through the engine's own game end.
    pub end_game: for<'a> fn(&'a Cx) -> EndGame<'a>,
}

/// What core asks of the Superbounce mode and its verifier
/// (`crate::superbounce_mode`, `crate::superbounce_verify`).
#[derive(Clone, Copy)]
pub struct Superbounce {
    /// Keeps every award for [`Superbounce::take_awards`], or stops.
    pub collect_awards: fn(bool),
    /// The awards made since the last take, oldest first.
    pub take_awards: fn() -> Vec<Award>,
    /// Keeps the loaded `hudg`'s waypoint bottom inset clear of the mode's
    /// readout, each tick, while the mode's HUD is up.
    pub keep_waypoint_inset: fn(&mut dyn GuestMemory),
    /// The verifier's own guest-calls queue, once the agent gave it one.
    pub verify_calls: fn() -> Option<agent::sim::calls::Shared>,
}

/// What core asks of the Forge (`crate::forge_glue`).
#[derive(Clone, Copy)]
pub struct Forge {
    /// The Forge session's generated nav mesh for base map `name`, while
    /// the document is still the one it was made from.
    pub staged_nav: fn(&str) -> Option<Arc<bots::cache::MapData>>,
}

/// What core asks of the rules runtime (`crate::rules`).
#[cfg(feature = "rules")]
#[derive(Clone, Copy)]
pub struct Rules {
    /// The labelled things of the loaded game with no layout.
    pub census_things: fn(&dyn GuestMemory) -> Result<Vec<forge_doc::LabelledThing>, String>,
}

static FIREFIGHT: OnceLock<Firefight> = OnceLock::new();
static SUPERBOUNCE: OnceLock<Superbounce> = OnceLock::new();
static FORGE: OnceLock<Forge> = OnceLock::new();
#[cfg(feature = "rules")]
static RULES: OnceLock<Rules> = OnceLock::new();

/// Puts in the Firefight runtime's functions.
pub fn set_firefight(h: Firefight) {
    let _ = FIREFIGHT.set(h);
}

/// Puts in the Superbounce mode's functions.
pub fn set_superbounce(h: Superbounce) {
    let _ = SUPERBOUNCE.set(h);
}

/// Puts in the rules runtime's functions.
#[cfg(feature = "rules")]
pub fn set_rules(h: Rules) {
    let _ = RULES.set(h);
}

/// Puts in the Forge's functions.
pub fn set_forge(h: Forge) {
    let _ = FORGE.set(h);
}

/// A unit test has no install: it puts the hooks in as boot does.
#[cfg(test)]
fn installed() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(crate::register_leaf_screens);
}

/// Sets where a sim match's Firefight choices come from; false when the
/// Firefight runtime is not installed.
pub fn firefight_set_options(source: Box<Source>) -> bool {
    #[cfg(test)]
    installed();
    match FIREFIGHT.get() {
        Some(h) => (h.set_options)(source),
        None => logging::gap!(false, "no Firefight hooks registered (the Firefight install)"),
    }
}

/// The players in the game as `(roster slot, team)`.
pub fn firefight_players(m: &dyn GuestMemory) -> Vec<(u8, u8)> {
    #[cfg(test)]
    installed();
    match FIREFIGHT.get() {
        Some(h) => (h.players)(m),
        None => logging::gap!(Vec::new(), "no Firefight hooks registered (the Firefight install)"),
    }
}

/// Ends the game through the engine's own game end.
pub async fn firefight_end_game(cx: &Cx) -> anyhow::Result<()> {
    #[cfg(test)]
    installed();
    match FIREFIGHT.get() {
        Some(h) => (h.end_game)(cx).await,
        None => logging::gap!(
            Err(anyhow::anyhow!("no Firefight hooks registered")),
            "no Firefight hooks registered (the Firefight install)"
        ),
    }
}

fn superbounce() -> Option<&'static Superbounce> {
    #[cfg(test)]
    installed();
    SUPERBOUNCE.get().or_else(|| {
        logging::gap!(None, "no Superbounce hooks registered (the Superbounce install)")
    })
}

/// Keeps every award for [`take_awards`], or stops and drops what was kept.
pub fn collect_awards(on: bool) {
    if let Some(h) = superbounce() {
        (h.collect_awards)(on);
    }
}

/// The awards made since the last take, oldest first.
pub fn take_awards() -> Vec<Award> {
    superbounce().map_or_else(Vec::new, |h| (h.take_awards)())
}

/// Keeps the loaded `hudg`'s waypoint bottom inset clear of the Superbounce
/// readout while its HUD is up.
pub fn keep_waypoint_inset(mem: &mut dyn GuestMemory) {
    if let Some(h) = superbounce() {
        (h.keep_waypoint_inset)(mem);
    }
}

/// The verifier's guest-calls queue, once the agent gave it one.
pub fn verify_calls() -> Option<agent::sim::calls::Shared> {
    superbounce().and_then(|h| (h.verify_calls)())
}

/// The Forge's staged nav mesh for base map `name`.
pub fn staged_nav(name: &str) -> Option<Arc<bots::cache::MapData>> {
    #[cfg(test)]
    installed();
    match FORGE.get() {
        Some(h) => (h.staged_nav)(name),
        None => logging::gap!(None, "no Forge hooks registered (the Forge install)"),
    }
}

/// The labelled things of the loaded game with no layout, by the rules
/// runtime's census.
#[cfg(feature = "rules")]
pub fn census_things(m: &dyn GuestMemory) -> Result<Vec<forge_doc::LabelledThing>, String> {
    #[cfg(test)]
    installed();
    match RULES.get() {
        Some(h) => (h.census_things)(m),
        None => logging::gap!(
            Err("no rules hooks registered".to_string()),
            "no rules hooks registered (the rules install)"
        ),
    }
}
