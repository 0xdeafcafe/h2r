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

/// Opens Theater's Films page for a controller and its profile
/// (`crate::theater_ui::Theater::open`); the rows that open it hold one.
pub type OpenFilms = Arc<dyn Fn(u32, Option<String>) + Send + Sync>;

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

pub use pogo::Style as PogoStyle;

/// One tick of a confirmed launch. The floor stays fixed while the piston
/// follows the rider. Sampling this again for another view never advances it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PogoImpact {
    pub style: PogoStyle,
    pub floor: [f32; 3],
    pub piston: Option<[f32; 3]>,
    pub strength: f32,
    pub seed: u32,
    /// Seconds since confirmation.
    pub age: f32,
}

/// What core asks of the Superbounce mode and its verifier
/// (`crate::superbounce_mode`, `crate::superbounce_verify`).
#[derive(Clone, Copy)]
pub struct Superbounce {
    pub pogo_impact: fn() -> Option<PogoImpact>,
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
    /// Whether the rules runtime is installed in this run.
    pub installed: fn() -> bool,
    /// Why the running game's start is blocked, if it is.
    pub blocked: fn() -> Option<Vec<String>>,
    /// The script blob on this machine whose hash starts with the prefix.
    pub local_blob: fn([u8; 8]) -> Option<Vec<u8>>,
    /// Whether the feature is on under the switches.
    pub enabled: fn(&hooks::Switches) -> bool,
    /// One tick of the superbounce chain, heard by a running script.
    pub bounces: fn(&dyn GuestMemory, &[crate::bounce_model::Body], &[(u8, crate::bounce_model::Physics)], &[crate::bounce_model::Award]),
    /// The loaded map's tag paths, for a script's tag reads.
    pub map_tags: fn(Option<vfs::FileSource>),
    /// A player's score, read as a script's `player_score` reads it.
    pub player_score: fn(&dyn GuestMemory, u8) -> Option<i32>,
    /// A team's score, read as a script's team score reads it.
    pub team_score: fn(&dyn GuestMemory, u8) -> Option<i32>,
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
#[cfg(any(test, feature = "testing"))]
fn installed() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(crate::register_leaf_screens);
}

/// Sets where a sim match's Firefight choices come from; false when the
/// Firefight runtime is not installed.
pub fn firefight_set_options(source: Box<Source>) -> bool {
    #[cfg(any(test, feature = "testing"))]
    installed();
    match FIREFIGHT.get() {
        Some(h) => (h.set_options)(source),
        None => logging::gap!(false, "no Firefight hooks registered (the Firefight install)"),
    }
}

/// The players in the game as `(roster slot, team)`.
pub fn firefight_players(m: &dyn GuestMemory) -> Vec<(u8, u8)> {
    #[cfg(any(test, feature = "testing"))]
    installed();
    match FIREFIGHT.get() {
        Some(h) => (h.players)(m),
        None => logging::gap!(Vec::new(), "no Firefight hooks registered (the Firefight install)"),
    }
}

/// Ends the game through the engine's own game end.
pub async fn firefight_end_game(cx: &Cx) -> anyhow::Result<()> {
    #[cfg(any(test, feature = "testing"))]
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
    #[cfg(any(test, feature = "testing"))]
    installed();
    SUPERBOUNCE.get().or_else(|| {
        logging::gap!(None, "no Superbounce hooks registered (the Superbounce install)")
    })
}

/// The local Pogo launch for the particle stage.
pub fn pogo_impact() -> Option<PogoImpact> {
    superbounce().and_then(|h| (h.pogo_impact)())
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
    #[cfg(any(test, feature = "testing"))]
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
    #[cfg(any(test, feature = "testing"))]
    installed();
    match RULES.get() {
        Some(h) => (h.census_things)(m),
        None => logging::gap!(
            Err("no rules hooks registered".to_string()),
            "no rules hooks registered (the rules install)"
        ),
    }
}

#[cfg(feature = "rules")]
fn rules() -> Option<&'static Rules> {
    #[cfg(any(test, feature = "testing"))]
    installed();
    RULES.get()
}

/// Whether the rules runtime is installed in this run: false with none.
#[cfg(feature = "rules")]
pub fn rules_installed() -> bool {
    rules().is_some_and(|h| (h.installed)())
}

/// Why the running game's start is blocked: none with no runtime.
#[cfg(feature = "rules")]
pub fn rules_blocked() -> Option<Vec<String>> {
    rules().and_then(|h| (h.blocked)())
}

/// The script blob on this machine whose hash starts with `prefix`.
#[cfg(feature = "rules")]
pub fn rules_local_blob(prefix: [u8; 8]) -> Option<Vec<u8>> {
    match rules() {
        Some(h) => (h.local_blob)(prefix),
        None => logging::gap!(None, "no rules hooks registered (the rules install)"),
    }
}

/// Whether the rules feature is on under `switches`: false with none.
#[cfg(feature = "rules")]
pub fn rules_enabled(switches: &hooks::Switches) -> bool {
    rules().is_some_and(|h| (h.enabled)(switches))
}

/// One tick of the superbounce chain, for a running script to hear.
#[cfg(feature = "rules")]
pub fn rules_bounces(
    m: &dyn GuestMemory,
    bodies: &[crate::bounce_model::Body],
    physics: &[(u8, crate::bounce_model::Physics)],
    awards: &[crate::bounce_model::Award],
) {
    if let Some(h) = rules() {
        (h.bounces)(m, bodies, physics, awards);
    }
}

/// The loaded map's tag paths, for a script's tag reads.
#[cfg(feature = "rules")]
pub fn rules_map_tags(source: Option<vfs::FileSource>) {
    if let Some(h) = rules() {
        (h.map_tags)(source);
    }
}

/// A player's score, 0 where it cannot be read.
#[cfg(feature = "rules")]
pub fn rules_player_score(m: &dyn GuestMemory, slot: u8) -> i32 {
    rules().and_then(|h| (h.player_score)(m, slot)).unwrap_or(0)
}

/// A team's score, 0 where it cannot be read.
#[cfg(feature = "rules")]
pub fn rules_team_score(m: &dyn GuestMemory, team: u8) -> i32 {
    rules().and_then(|h| (h.team_score)(m, team)).unwrap_or(0)
}
