//! World, the one picture of the level (docs/apps/studio/frame.md, "One
//! World"): Studio's own Draft render by default; the game's own frames
//! only when the live view is asked for and a game is on this level. Both carry the same gizmos, and a place or a
//! move through either writes the same level-scoped patch.
//!
//! The source is what is asked for (`Source`); what is shown follows from
//! where the game is ([`shown`]). A game on another level, or none, shows
//! the Draft and says why; **Bring the game here** is offered only for a game
//! Studio started (the game's `rights.stop`).
use serde_json::{Value, json};

use scenario_edit::layout::{self, Role};

use super::App;
use super::places::{self, Place};

/// What the World is asked to draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    /// The paired game's frames, when it is on this level. Asked for only by
    /// the explicit **Live view (starts a game)** toggle, a test or `world.source`.
    Game,
    /// Studio's own render of the level.
    #[default]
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
pub fn shown(asked: Source, at: &GameAt, own: bool) -> Shown {
    let draft = |why: Option<String>, bring: bool| Shown { source: Source::Draft, why, bring };
    match (asked, at) {
        (Source::Draft, _) => draft(None, false),
        (Source::Game, GameAt::Here) => Shown { source: Source::Game, why: None, bring: false },
        (Source::Game, GameAt::Nowhere) => draft(None, false),
        (Source::Game, GameAt::Elsewhere(map)) => draft(Some(format!("The live view is on {map}")), own),
    }
}

/// The World's state in the frame.
#[derive(Debug, Default)]
pub struct World {
    pub asked: Source,
}

impl super::App {
    /// Where the paired game is against the level Here.
    pub fn game_at(&self) -> GameAt {
        let Some(map) = self.pairing.published.as_ref().and_then(|p| p["map"].as_str()) else {
            return GameAt::Nowhere;
        };
        match places::here_map(self) {
            Some(here) if here == map => GameAt::Here,
            _ => GameAt::Elsewhere(map.to_owned()),
        }
    }

    /// The live view was switched on for the open level (the explicit
    /// **Live view (starts a game)** toggle): with no session, ask for
    /// Studio's own game on that level, once; and when that game was
    /// started this way for another level, restart it on this one
    /// (docs/apps/studio/game-view.md, "The one session"). A game started
    /// any other way, or someone else's, is left alone. Nothing calls this
    /// on opening a map or changing tabs.
    pub fn world_live_wanted(&mut self) {
        let Some(map) = self.session.map_name().map(str::to_owned) else { return };
        if self.pairing.auto_live.as_deref() == Some(map.as_str()) {
            return;
        }
        let link = self.pairing.link.clone();
        let paired = link.as_ref().is_some_and(|l| l.paired);
        let own = link.as_ref().is_some_and(|l| l.own.is_some());
        let ours = self.pairing.auto_live.is_some();
        // An explicit test keeps its level while the editor opens other tabs.
        if (paired && !own) || (own && (!ours || !self.pairing.held)) {
            return;
        }
        self.world_live_restart();
    }

    /// Start the live view of the open level again, held: **Start again**
    /// after a failure, and the follow when Studio's own engine left the
    /// level for its main menu (`Play::follow_open_map`). One start per
    /// call; nothing calls it again on its own after a start that fails.
    pub fn world_live_restart(&mut self) {
        let Some(map) = self.session.map_name().map(str::to_owned) else { return };
        self.pairing.auto_live = Some(map);
        self.pairing.hold_next = true;
        self.pairing.start_failure = None;
        self.pairing.requests.push(crate::play::pair::Request::StartPreview);
    }

    /// Start a test in the preview that booted with simulation held.
    /// Rendering options leave simulation in its current state.
    pub fn world_release(&mut self) {
        if std::mem::take(&mut self.pairing.held) {
            self.pairing.requests.push(crate::play::pair::Request::Resume);
        }
    }

    /// What the World draws now.
    pub fn world_shown(&self) -> Shown {
        shown(self.frame.world.asked, &self.game_at(), self.pairing.resolver.may_stop().is_ok())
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
            "game": match self.game_at() {
                GameAt::Nowhere => Value::Null,
                GameAt::Here => json!({"map": places::here_map(self), "on_here": true}),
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
    fn the_world_asks_for_the_draft_by_default() {
        assert_eq!(World::default().asked, Source::Draft);
    }

    #[test]
    fn the_game_shows_only_on_its_level() {
        let g = shown(Source::Game, &GameAt::Here, true);
        assert_eq!((g.source, g.why, g.bring), (Source::Game, None, false));
        let none = shown(Source::Game, &GameAt::Nowhere, false);
        assert_eq!((none.source, none.bring), (Source::Draft, false));
        assert_eq!(none.why, None, "no game is not a reason to say anything");
    }

    #[test]
    fn a_game_elsewhere_shows_the_draft_and_is_brought_only_when_studios() {
        let there = GameAt::Elsewhere("ascension".into());
        let own = shown(Source::Game, &there, true);
        assert_eq!((own.source, own.bring), (Source::Draft, true));
        assert_eq!(own.why.as_deref(), Some("The live view is on ascension"));
        assert!(!shown(Source::Game, &there, false).bring, "a game Studio did not start is not moved");
    }

    #[test]
    fn the_draft_asked_for_is_the_draft_with_nothing_to_say() {
        let d = shown(Source::Draft, &GameAt::Here, true);
        assert_eq!((d.source, d.why, d.bring), (Source::Draft, None, false));
        assert_eq!(Source::parse("draft"), Some(Source::Draft));
        assert_eq!(Source::parse("x"), None);
    }
}
