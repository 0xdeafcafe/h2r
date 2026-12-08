//! World, the one picture of the level (docs/apps/studio/frame.md, "One
//! World"): one view that edits and plays. Outside Play Studio draws the
//! level itself (the Draft) with the game's renderer; Play, Walk here and
//! Launch ask for the game (`Source::Game`), whose picture is the same
//! renderer fed by the simulation, and Stop gives the World back to
//! Studio's drawing. Both carry the same gizmos, and a place or a move
//! through either writes the same level-scoped patch.
//!
//! Only Play's starts and `world.source` write the source asked for; Stop
//! writes the Draft. A mode that needs Studio's own frame (block-out, the
//! BSP's geometry) shows the Draft while it is on
//! ([`App::world_needs_own_frame`]). With no game on this level the World
//! keeps the Draft and says why. **Bring the
//! game here** is offered only for a game Studio started (the game's
//! `rights.stop`).
use serde_json::{Value, json};

use scenario_edit::layout::{self, Role};

use super::App;
use super::places::{self, Place};

/// What the World is asked to draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    /// The game's frames: the Render view's, and Play's in either view.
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
        match places::here_map(self) {
            Some(here) if here == map => GameAt::Here,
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

    /// What the World draws now. With no game here, the reason is the
    /// game's own when it ended or did not start (`play::exit`). A mode on
    /// Studio's own frame shows the Draft.
    pub fn world_shown(&self) -> Shown {
        let mut s = shown(self.frame.world.asked, &self.game_at(), self.pairing.resolver.may_stop().is_ok());
        if s.source == Source::Game && self.world_needs_own_frame() {
            s.source = Source::Draft;
        }
        if self.frame.world.asked == Source::Game && self.game_at() == GameAt::Nowhere {
            if let Some(why) = self.pairing.start_failure.clone().or_else(|| self.pairing.exited.as_ref().map(|e| e.why.clone())) {
                s.why = Some(why);
            }
        }
        s
    }

    /// Whether a mode that draws in Studio's own frame is on: block-out
    /// (its drafts) or the BSP's geometry (its edits before they are saved).
    pub fn world_needs_own_frame(&self) -> bool {
        self.blockout.on || self.areas.mode == super::bsp_areas::AreaMode::Geometry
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
        assert!(!shown(Source::Game, &there, false).bring, "a game Studio did not start is not moved");
    }

    #[test]
    fn the_draft_asked_for_is_the_draft_with_nothing_to_say() {
        let d = shown(Source::Draft, &GameAt::Here, true);
        assert_eq!((d.source, d.why, d.bring), (Source::Draft, None, false));
        assert_eq!(Source::parse("draft"), Some(Source::Draft));
        assert_eq!(Source::parse("x"), None);
    }

    /// Block-out and the BSP's geometry show Studio's own frame while they
    /// are on; the game asked for comes back when they end. Nothing but
    /// Play, Stop and `world.source` write the source.
    #[test]
    fn a_mode_on_studios_frame_shows_the_draft_while_it_is_on() {
        use crate::app::bsp_areas::{AreaAction, AreaMode};
        use crate::app::{Action, App};
        let mut app = App::new();
        app.frame.world.asked = Source::Game;
        app.blockout.on = true;
        assert!(app.world_needs_own_frame());
        assert_eq!(app.world_shown().source, Source::Draft);
        app.blockout.on = false;
        assert!(!app.world_needs_own_frame());
        app.dispatch(Action::Area(AreaAction::Mode(AreaMode::Geometry)));
        assert!(app.world_needs_own_frame());
        app.dispatch(Action::Area(AreaAction::Mode(AreaMode::Objects)));
        assert!(!app.world_needs_own_frame());
        assert_eq!(app.frame.world.asked, Source::Game, "the mode never wrote the source");
    }
}
