//! World, the one picture of the level (docs/apps/studio/frame.md, "One
//! World"): the game's own frames in the Render view and while Play runs,
//! Studio's Draft in the Edit view. Both carry the same gizmos, and a place
//! or a move through either writes the same level-scoped patch.
//!
//! The source asked for (`Source`) follows the World's view alone
//! ([`Source::of_view`], [`App::set_world_view`]) and Play; nothing else
//! writes it. A mode that needs Studio's own frame (block-out, the BSP's
//! geometry) moves the view picker to Edit and back when it ends
//! ([`App::world_mode_sync`]). Asked for the game, the World shows the game
//! wherever it is ([`shown`]): with no game on this level it keeps the
//! game's last frame and says why, never the Draft. **Bring the game here**
//! is offered only for a game Studio started (the game's `rights.stop`).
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
    /// What the World view asks for: Render the running game's picture
    /// (when Studio boots one, `live`), Edit Studio's own frame.
    /// With `live_world` off (tests, `game.settings`) there is no game to
    /// show and Render draws Studio's frame.
    pub fn of_view(view: super::world_view::WorldView, live: bool) -> Source {
        match view {
            super::world_view::WorldView::Render if live => Source::Game,
            _ => Source::Draft,
        }
    }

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
/// Asked for the game, it is the game whatever happened to it: its last
/// frame and why no new one comes, never the Draft in its place.
pub fn shown(asked: Source, at: &GameAt, own: bool) -> Shown {
    let game = |why: Option<String>, bring: bool| Shown { source: Source::Game, why, bring };
    match (asked, at) {
        (Source::Draft, _) => Shown { source: Source::Draft, why: None, bring: false },
        (Source::Game, GameAt::Here) => game(None, false),
        (Source::Game, GameAt::Nowhere) => game(Some(NO_GAME.to_owned()), false),
        (Source::Game, GameAt::Elsewhere(map)) => game(Some(format!("The live view is on {map}")), own),
    }
}

/// Why the game's picture is still: no game runs.
pub const NO_GAME: &str = "The game is not running";

/// The World's state in the frame.
#[derive(Debug, Default)]
pub struct World {
    pub asked: Source,
    /// The view before a mode that needs Studio's own frame moved the
    /// picker to Edit ([`App::world_mode_sync`]); given back when it ends.
    pub before_mode: Option<WorldView>,
    /// The picture as last drawn: the pane's pixels against the frame's
    /// (`view.stats`' `picture`).
    pub drawn: Option<crate::play::pane_size::Drawn>,
}

use super::world_view::WorldView;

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
            self.pairing.requests.push(crate::play::pair::Request::Resume);
        }
    }

    /// What the World draws now. With no game here, the reason is the
    /// game's own when it ended or did not start (`play::exit`).
    pub fn world_shown(&self) -> Shown {
        let mut s = shown(self.frame.world.asked, &self.game_at(), self.pairing.resolver.may_stop().is_ok());
        if s.source == Source::Game && self.game_at() == GameAt::Nowhere {
            if let Some(why) = self.pairing.start_failure.clone().or_else(|| self.pairing.exited.as_ref().map(|e| e.why.clone())) {
                s.why = Some(why);
            }
        }
        s
    }

    /// Chooses the World's view: the picker, the source it asks for
    /// ([`Source::of_view`]; Play's game stays while the input is
    /// captured) and, for Render outside Play, the Editor camera, so the
    /// camera moves the game's picture.
    pub fn set_world_view(&mut self, view: WorldView) {
        self.world_view = view;
        if !self.pairing.input.captured() {
            self.frame.world.asked = Source::of_view(view, self.pairing.live_world);
        }
        if view == WorldView::Render {
            self.pairing.view.editor_at_rest(self.pairing.play_state);
        }
    }

    /// Whether the World is the game's picture and nothing else: the
    /// Render view with the live view on. It then shows the game, or the
    /// game's last frame and why, never Studio's own frame.
    pub fn render_is_the_game(&self) -> bool {
        self.world_view == WorldView::Render && self.pairing.live_world
    }

    /// Whether a mode that draws in Studio's own frame is on: block-out
    /// (its drafts) or the BSP's geometry (its edits before they are saved).
    pub fn world_needs_own_frame(&self) -> bool {
        self.blockout.on || self.areas.mode == super::bsp_areas::AreaMode::Geometry
    }

    /// Once a frame and after each action: a mode that needs Studio's own
    /// frame moves the picker to Edit, remembering the view it had; when
    /// the mode ends that view comes back, unless the owner chose another
    /// meanwhile. Choosing Render during the mode shows the game.
    pub fn world_mode_sync(&mut self) {
        match (self.world_needs_own_frame(), self.frame.world.before_mode) {
            (true, None) => {
                self.frame.world.before_mode = Some(self.world_view);
                if self.world_view != WorldView::Edit {
                    self.set_world_view(WorldView::Edit);
                }
            }
            (false, Some(before)) => {
                self.frame.world.before_mode = None;
                if self.world_view == WorldView::Edit && before != WorldView::Edit {
                    self.set_world_view(before);
                }
            }
            _ => {}
        }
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

    /// Asked for the game, the World is the game wherever it is: with none
    /// here it keeps the game's last frame and says why, never the Draft.
    #[test]
    fn the_game_asked_for_is_never_the_draft() {
        let g = shown(Source::Game, &GameAt::Here, true);
        assert_eq!((g.source, g.why, g.bring), (Source::Game, None, false));
        let none = shown(Source::Game, &GameAt::Nowhere, false);
        assert_eq!((none.source, none.bring), (Source::Game, false));
        assert_eq!(none.why.as_deref(), Some(NO_GAME));
    }

    #[test]
    fn a_game_elsewhere_stays_the_game_and_is_brought_only_when_studios() {
        let there = GameAt::Elsewhere("ascension".into());
        let own = shown(Source::Game, &there, true);
        assert_eq!((own.source, own.bring), (Source::Game, true));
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

    /// Block-out and the BSP's geometry move the picker to Edit (Studio's
    /// frame) and give the view back when they end; Render chosen during
    /// the mode shows the game and stays. Nothing but the view writes the
    /// source.
    #[test]
    fn a_mode_on_studios_frame_moves_the_picker_and_gives_it_back() {
        use crate::app::bsp_areas::{AreaAction, AreaMode};
        use crate::app::{Action, App};
        let mut app = App::new();
        app.pairing.live_world = true;
        app.dispatch(Action::SetWorldView(WorldView::Render));
        assert_eq!(app.frame.world.asked, Source::Game);

        app.blockout.on = true;
        app.world_mode_sync();
        assert_eq!((app.world_view, app.frame.world.asked), (WorldView::Edit, Source::Draft));
        app.blockout.on = false;
        app.world_mode_sync();
        assert_eq!((app.world_view, app.frame.world.asked), (WorldView::Render, Source::Game));
        assert!(app.render_is_the_game());

        app.dispatch(Action::Area(AreaAction::Mode(AreaMode::Geometry)));
        assert_eq!(app.world_view, WorldView::Edit);
        // Render during the mode: the game, kept when the mode ends.
        app.dispatch(Action::SetWorldView(WorldView::Render));
        assert_eq!((app.world_view, app.frame.world.asked), (WorldView::Render, Source::Game));
        app.dispatch(Action::Area(AreaAction::Mode(AreaMode::Objects)));
        assert_eq!((app.world_view, app.frame.world.asked), (WorldView::Render, Source::Game));

        // Edit before the mode stays Edit after it.
        app.dispatch(Action::SetWorldView(WorldView::Edit));
        app.blockout.on = true;
        app.world_mode_sync();
        app.blockout.on = false;
        app.world_mode_sync();
        assert_eq!(app.world_view, WorldView::Edit);
    }
}
