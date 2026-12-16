//! World, the one picture of the level (docs/apps/studio/frame.md, "One
//! World"): always the game's own picture, while editing (the simulation
//! at rest) and while playing. Studio draws no picture of the level: until
//! the game's first frame here the pane is empty under one quiet line, and
//! the gizmos, markers and labels are drawn over the game's picture. The
//! Cinematics stage alone draws Studio's overlays with no game, still with
//! no picture of the level (`ui::level_editors::Stage::Studio`).
//!
//! `Source::Draft` is left only for `world.source` (tests): no picture,
//! under a card that says so. With no game on this level the World says
//! why; a Halo 1 map read from its source names the way to a live view
//! ([`Halo1Way`]). **Bring the game here** is offered only
//! for a game Studio started (the game's `rights.stop`).
use serde_json::{Value, json};

use scenario_edit::layout::{self, Role};

use super::App;
use super::places::{self, Place};

/// What the World is asked to draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    /// The game's frames: the World at all times.
    #[default]
    Game,
    /// No picture (`world.source` for tests): a card says so.
    Draft,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::Game => "game",
            Source::Draft => "draft",
        }
    }

    pub fn parse(text: &str) -> Option<Source> {
        match text {
            "game" => Some(Source::Game),
            "draft" => Some(Source::Draft),
            _ => None,
        }
    }
}

/// Where the paired game is, against the level Here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GameAt {
    /// No game is paired.
    Nowhere,
    /// A game on the level shown as Here.
    Here,
    /// A game on another level (or with Here undecided), by its map.
    Elsewhere(String),
}

/// What the World draws, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub source: Source,
    /// Why the Draft is shown when the Game was asked for.
    pub why: Option<String>,
    /// Whether **Bring the game here** is offered.
    pub bring: bool,
}

/// What the World shows for `asked` with the game at `at`. `own` is whether
/// Studio started the game, which is what may bring it to this level.
/// Asked for the game, it is the game on this level; with none here the
/// Draft stays, with why.
pub fn shown(asked: Source, at: &GameAt, own: bool) -> Shown {
    let draft = |why: Option<String>, bring: bool| Shown { source: Source::Draft, why, bring };
    match (asked, at) {
        (Source::Draft, _) => draft(None, false),
        (Source::Game, GameAt::Here) => Shown { source: Source::Game, why: None, bring: false },
        (Source::Game, GameAt::Nowhere) => draft(Some(NO_GAME.to_owned()), false),
        (Source::Game, GameAt::Elsewhere(map)) => draft(Some(format!("The live view is on {map}")), own),
    }
}

/// Why the game's picture is still: no game runs.
pub const NO_GAME: &str = "The game is not running";

/// The way to a live view of a Halo 1 map read from its source
/// (docs/apps/studio/frame-world.md, "A Halo 1 map read from its source").
/// The game runs no Halo 1 map: it plays the level imported into the tag
/// store (`halo1_<map>`, `app::store_levels`), so the World offers that
/// level, or its import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Halo1Way {
    /// The store holds the level: **Open imported level** opens it, and the
    /// live view starts on it.
    Open,
    /// A conversion runs: **Show Imports** shows it.
    Importing,
    /// A source of the content folder holds the map: **Import Halo 1**.
    Import,
    /// No source of the content folder holds it: the card says where the
    /// disc goes, with no button.
    NoSource,
}

impl Halo1Way {
    pub fn name(&self) -> &'static str {
        match self {
            Halo1Way::Open => "open",
            Halo1Way::Importing => "importing",
            Halo1Way::Import => "import",
            Halo1Way::NoSource => "no_source",
        }
    }
}

/// The World's state in the frame.
#[derive(Debug, Default)]
pub struct World {
    pub asked: Source,
    /// The picture as last drawn: the pane's pixels against the frame's
    /// (`view.stats`' `picture`).
    pub drawn: Option<crate::play::pane_size::Drawn>,
}

impl super::App {
    /// Where the paired game is against the level Here.
    pub fn game_at(&self) -> GameAt {
        let Some(map) = self.pairing.published.as_ref().and_then(|p| p["map"].as_str()) else {
            return GameAt::Nowhere;
        };
        match crate::play::pair::map_match(self, Some(map)) {
            agent_proto::discover::MapMatch::Same => GameAt::Here,
            _ => GameAt::Elsewhere(map.to_owned()),
        }
    }

    /// Start a test in the preview that booted with simulation held.
    /// Rendering options leave simulation in its current state.
    pub fn world_release(&mut self) {
        if std::mem::take(&mut self.pairing.held) {
            self.pairing.figure = None;
            self.pairing.requests.push(crate::play::pair::Request::Resume);
        }
    }

    /// The open Halo 1 map's lower-case stem and the way to its live view;
    /// `None` with no Halo 1 map open.
    pub fn halo1_way(&self) -> Option<(String, Halo1Way)> {
        use h1_store::key::Game;
        let stem = self.loaded_halo1()?.to_ascii_lowercase();
        let way = if self.store_holds(Game::Halo1, &stem) {
            Halo1Way::Open
        } else if self.content_progress().is_some_and(|p| p.finished.is_none()) {
            Halo1Way::Importing
        } else if self
            .imports_sources(Game::Halo1)
            .iter()
            .any(|s| s.maps.iter().any(|m| m.eq_ignore_ascii_case(&stem)))
        {
            Halo1Way::Import
        } else {
            Halo1Way::NoSource
        };
        Some((stem, way))
    }

    /// What the World draws now. With no game here, the reason is the
    /// game's own when it ended or did not start (`play::exit`).
    pub fn world_shown(&self) -> Shown {
        let mut s = shown(self.frame.world.asked, &self.game_at(), self.pairing.resolver.may_stop().is_ok());
        if let Some(name) = self.loaded_halo1() {
            s.why = Some(format!("Halo 1 {name} is read from its source: the live view plays the imported level"));
            return s;
        }
        if self.frame.world.asked == Source::Game && self.game_at() == GameAt::Nowhere {
            if let Some(why) = self.pairing.start_failure.clone().or_else(|| self.pairing.exited.as_ref().map(|e| e.why.clone())) {
                s.why = Some(why);
            }
        }
        s
    }

    /// The World's state as `world.get` answers it.
    pub fn world_json(&self) -> Value {
        let s = self.world_shown();
        json!({
            "asked": self.frame.world.asked.name(),
            "source": s.source.name(),
            "why": s.why,
            "bring": s.bring,
            "here": places::here_map(self),
            "halo1": self.halo1_way().map(|(map, way)| json!({"map": map, "way": way.name()})),
            "game": match self.game_at() {
                GameAt::Nowhere => Value::Null,
                GameAt::Here => json!({"map": self.pairing.published.as_ref().and_then(|p| p["map"].as_str()), "on_here": true}),
                GameAt::Elsewhere(m) => json!({"map": m, "on_here": false}),
            },
        })
    }
}

impl App {
    /// The World's gizmo was let go after a move: the selected placement's
    /// position is written as `world.move` writes it, a `set` patch over the
    /// level Here in the write target. The Index not built yet leaves the
    /// edit to the session alone.
    pub fn world_drag_ended(&mut self) {
        use studio_proto::code;
        let Some((kind, index)) = self.session.selected() else { return };
        let Some(transform) = self.session.selected_transform() else { return };
        let Some(map) = places::here_map(self) else { return };
        let Some(place) = self.session.scenario().and_then(|s| {
            places::places(&map, s)
                .into_iter()
                .find(|p| p.kind == kind && p.index == index)
        }) else {
            return;
        };
        let address = place.address().to_string();
        match crate::api::world_move(self, &address, transform.position) {
            Ok(_) => {}
            Err(e) if e.code == code::NOT_YET => {}
            Err(e) => self.info(format!("{address} is not written as a patch: {}", e.message)),
        }
    }
}

/// The tag field path a gizmo move of `place` writes: the placement's element
/// in the scenario's list, and the position field its block defines (through
/// the `placement` struct for object placements). `None` when the block has
/// no position.
pub fn position_path(place: &Place) -> Option<String> {
    let field = layout::block(place.kind).role(Role::Position)?;
    let head = if layout::is_object_placement(place.kind) { "placement." } else { "" };
    Some(format!("{}[{}].{head}{}", place.kind.name(), place.index, field.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_world_asks_for_the_game_by_default() {
        assert_eq!(World::default().asked, Source::Game);
    }

    /// Asked for the game, the World is the game on this level; with none
    /// here Studio's own frame stays and says why.
    #[test]
    fn the_game_asked_for_shows_only_when_it_is_here() {
        let g = shown(Source::Game, &GameAt::Here, true);
        assert_eq!((g.source, g.why, g.bring), (Source::Game, None, false));
        let none = shown(Source::Game, &GameAt::Nowhere, false);
        assert_eq!((none.source, none.bring), (Source::Draft, false));
        assert_eq!(none.why.as_deref(), Some(NO_GAME));
    }

    #[test]
    fn a_game_elsewhere_keeps_the_draft_and_is_brought_only_when_studios() {
        let there = GameAt::Elsewhere("ascension".into());
        let own = shown(Source::Game, &there, true);
        assert_eq!((own.source, own.bring), (Source::Draft, true));
        assert_eq!(own.why.as_deref(), Some("The live view is on ascension"));
        assert!(!shown(Source::Game, &there, false).bring, "a game ick did not start is not moved");
    }

    #[test]
    fn the_draft_asked_for_is_the_draft_with_nothing_to_say() {
        let d = shown(Source::Draft, &GameAt::Here, true);
        assert_eq!((d.source, d.why, d.bring), (Source::Draft, None, false));
        assert_eq!(Source::parse("draft"), Some(Source::Draft));
        assert_eq!(Source::parse("x"), None);
    }
}
