//! The Game panel and the controls shared with the bar and Game menu.

mod lab;
mod launch_options;
mod level;
mod loading;
mod recovery;
pub(super) mod possession;
mod toasts;
mod vr_bench;
mod vr_perf;
mod vr_editor;
mod vr_inspector;
mod vr_scene;

/// What the frame shots set on the VR workspace.
#[cfg(test)]
pub(crate) mod vr_shots {
    pub(crate) use super::vr_editor::{Tab, View, show};
    pub(crate) use super::vr_inspector::open_test_pose;
}

use std::path::PathBuf;

use agent_proto::debug::View;
use dear_imgui_rs::{Key, Ui, WindowKey};

use crate::app::App;
use crate::app::world::Source;
use crate::play::mode::Mode;
use crate::play::pair::Request;
use crate::play::{self, LinkState, LinkView, Play, Spawn, launch, phase_label};
use crate::app::panel_state::Panel;
use crate::ui::states;
use crate::theme::{self, ButtonKind, icon};
use crate::viewport::{Gpu, ViewportView};

use super::game_view::GameViewUi;

const LINK_POPUP: &str = "##game-link-popup";
const MODE_POPUP: &str = "Start mode";
const LAUNCH_POPUP: &str = "Launch";
/// The footer's hint over the World with no tool armed.
const WORLD_HINT: &str = "RMB look and fly · Alt+LMB orbit · MMB drag pan, click pie · Shift+A add · G R S transform";

/// What the Walk here split button's list offers: the click's own walk, or
/// a walk with the Superbounce assist, readout and guide on
/// (`Pairing::superbounce`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WalkPick {
    Plain,
    Superbounce,
    Simulate,
}

impl WalkPick {
    /// The `Pairing::superbounce` flag this pick walks with.
    pub(crate) fn superbounce(self) -> bool {
        self == Self::Superbounce
    }
}

/// The ▾ list of the Walk here split button, `on` marking the one in
/// effect.
fn walk_rows(on: bool) -> Vec<super::controls::MenuRow<WalkPick>> {
    use super::controls::MenuItem;
    vec![
        MenuItem::new(WalkPick::Plain, "walk-here-plain", icon::PLAY, "Walk here", "A Spartan at the camera's spot")
            .current(!on)
            .row(),
        MenuItem::new(
            WalkPick::Superbounce,
            "walk-here-superbounce",
            icon::PLAY,
            "Walk here with Superbounce",
            "The assist, readout and guide on at the spot",
        )
        .current(on)
        .row(),
        MenuItem::new(
            WalkPick::Simulate,
            "simulate-here",
            icon::PLAY,
            "Simulate",
            "Run the level with the free camera. Edit freezes it again.",
        ).row(),
    ]
}

/// **Launch**'s rows for `search` (by name, any case): every mode but the
/// map's default, which is no normal game of its own.
pub(crate) fn launch_entries(search: &str) -> Vec<crate::play::mode::Entry> {
    let needle = search.trim().to_lowercase();
    crate::play::mode::Mode::catalogue()
        .into_iter()
        .filter(|e| e.mode != crate::play::mode::Mode::Default)
        .filter(|e| needle.is_empty() || e.label.to_lowercase().contains(&needle) || e.group.to_lowercase().contains(&needle))
        .collect()
}

/// **Launch**'s words on the World's strip, beside the primary **Walk
/// here**: what it starts. A campaign mission starts at once; any other
/// level opens the game type picker first.
pub(crate) fn launch_label(campaign: bool) -> &'static str {
    if campaign { "Launch mission" } else { "Launch round\u{2026}" }
}

/// The World's line while the game asked for in Play is not
/// shown: why it ended or did not start, the restart under way, or the
/// level being prepared (`PlayUi::world_note`).
pub(crate) fn render_wait_line(app: &App, restarting: bool, level: &str) -> String {
    if let Some(why) = &app.pairing.start_failure {
        return why.clone();
    }
    match (&app.pairing.exited, restarting) {
        (Some(e), true) => format!("{}. Restarting\u{2026}", e.why.trim_end_matches('.')),
        _ => play::preparing(level),
    }
}

/// The World's card for a view with no level the game can run
/// (`PlayUi::world_note`): its glyph, words and the one action, as
/// (label, id).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NoLevelCard {
    pub glyph: &'static str,
    pub title: String,
    pub hint: String,
    pub action: Option<(&'static str, &'static str)>,
}

/// The card for an open Halo 1 map read from its source and the way to
/// its live view (`App::halo1_way`), or for a view with neither
/// (docs/apps/studio/frame-world.md, "A Halo 1 map read from its source").
pub(crate) fn no_level_card(way: Option<&(String, crate::app::world::Halo1Way)>) -> NoLevelCard {
    use crate::app::world::Halo1Way;
    let Some((stem, way)) = way else {
        return NoLevelCard {
            glyph: icon::MAP,
            title: "No level to show".into(),
            hint: "This view holds no level the game can run. Open a level to see it here.".into(),
            action: None,
        };
    };
    let name = crate::app::imports_titles::title_of(h1_store::key::Game::Halo1, stem);
    let card = |title: String, hint: &str, action| NoLevelCard { glyph: icon::DISC, title, hint: hint.into(), action };
    match way {
        Halo1Way::Open => card(
            format!("{name}: read only"),
            "Halo 1 maps are read from the disc here. The live view plays the imported level, where the map edits too.",
            Some(("Open imported level", "world-h1-open")),
        ),
        Halo1Way::Importing => card(
            format!("{name}: importing"),
            "The live view plays the imported level. Open it from here when the import ends.",
            Some(("Show Imports", "world-h1-imports")),
        ),
        Halo1Way::Import => card(
            format!("{name}: read only"),
            "Halo 1 maps are read from the disc here. Import Halo 1 to see this map in the live view and edit it.",
            Some(("Import Halo 1", "world-h1-import")),
        ),
        Halo1Way::NoSource => card(
            format!("{name}: read only"),
            "The live view plays imported Halo 1 levels. Put the Halo 1 disc in the content folder to import it.",
            None,
        ),
    }
}

/// The card's action for the open Halo 1 map: open its imported level,
/// show the import under way, or start the import.
fn follow_halo1_way(app: &mut App, stem: &str, way: &crate::app::world::Halo1Way) {
    use crate::app::world::Halo1Way;
    use h1_store::key::Game;
    match way {
        Halo1Way::Open => app.dispatch(crate::app::Action::OpenStoreLevel { game: Game::Halo1, map: stem.to_owned() }),
        Halo1Way::Importing => app.imports_show(true, Some(Game::Halo1)),
        Halo1Way::Import => match app.imports_convert(Game::Halo1, None, Some(stem), false) {
            Ok(_) => app.imports_show(true, Some(Game::Halo1)),
            Err(why) => app.error(why),
        },
        Halo1Way::NoSource => {}
    }
}

pub struct PlayUi {
    pub play: Play,
    step_ticks: i32,
    /// The mode picker's file box (`play::mode`).
    mode_file: String,
    pub game_view: GameViewUi,
    /// The renderer's own picture of the level (`play::level_view`).
    pub level_view: GameViewUi,
    /// **Details** is open over it.
    level_details: bool,
    level_game: bool,
    preview_kind: Option<(u64, map::CacheType)>,
    /// **Launch**'s game type search.
    launch_search: String,
    /// **Launch**'s saved game variants (label and file), read when it opens.
    launch_saved: Option<Vec<(String, PathBuf)>>,
    /// The World source last taken up from or written to `App::frame`.
    world_seen: Source,
    /// The VR workspace's scene picker: its search and tab.
    vr_picker: super::chain_row::LevelPicker,
    /// **Pair over lab**'s fields.
    lab: lab::LabPair,
    /// Native file dialogs (**Locate h2...**). Off in
    /// headless renders and tests.
    pub dialogs: bool,
    /// Open the game link menu on the next frame: a page's **Pair a
    /// game...** (`Fix::PairGame`) asks for it from outside the bar.
    pub open_link_menu: bool,
    pub(super) director_requested: bool,
}

impl Default for PlayUi {
    fn default() -> Self {
        Self {
            play: Play::discovering(),
            step_ticks: 1,
            mode_file: String::new(),
            game_view: GameViewUi::default(),
            level_view: GameViewUi::default(),
            level_details: false,
            level_game: false,
            preview_kind: None,
            launch_search: String::new(),
            launch_saved: None,
            world_seen: Source::Draft,
            vr_picker: Default::default(),
            lab: Default::default(),
            dialogs: true,
            open_link_menu: false,
            director_requested: false,
        }
    }
}

/// The keyboard state the game's keys read (`PlayUi::shortcuts`).
#[derive(Clone, Copy, Debug, Default)]
struct Held {
    /// A text field has the keys.
    typing: bool,
    /// A menu or a dialog is open.
    popup: bool,
    shift: bool,
    alt: bool,
    /// Cmd or Ctrl.
    cmd: bool,
}

/// What a press of the game's keys asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlayKey {
    /// Switch Edit and Play; `here` puts the Spartan at the camera.
    Mode { here: bool },
    Play,
    Stop,
}

/// The one request a press of P or F5 makes, or none. Shift+P is the
/// level's Place list (`app::shortcuts`), so Spartan to camera is
/// Shift+Alt+P: one press, one meaning. Tab is not used: the model, mesh
/// and block-out editors take it for their own Edit mode.
fn play_key(held: Held, p: bool, f5: bool) -> Option<PlayKey> {
    if held.typing || held.popup || held.cmd {
        return None;
    }
    if p {
        return match (held.shift, held.alt) {
            (false, false) => Some(PlayKey::Mode { here: false }),
            (true, true) => Some(PlayKey::Mode { here: true }),
            _ => None,
        };
    }
    if f5 && !held.alt {
        return Some(if held.shift { PlayKey::Stop } else { PlayKey::Play });
    }
    None
}

impl PlayUi {
    pub fn update(&mut self, app: &mut App) {
        self.play.update(app);
        app.poll_simulation();
    }

    /// The game's keys (`app::shortcuts`, the Play rows): F5 plays,
    /// Shift+F5 stops the game this editor started, P switches Edit and
    /// Play (`play::mode_switch`) and Shift+Alt+P resumes with the Spartan
    /// at the camera. None runs while a text field has the keys or a menu
    /// or a dialog is open: the dialog owns the keyboard, as it does for
    /// the shell's level rows.
    pub fn shortcuts(&mut self, ui: &Ui, app: &App) {
        let io = ui.io();
        let held = Held {
            typing: io.want_text_input(),
            popup: ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP),
            shift: io.key_shift(),
            alt: io.key_alt(),
            cmd: io.key_ctrl() || io.key_super(),
        };
        let p = ui.is_key_pressed_with_repeat(Key::P, false);
        let f5 = ui.is_key_pressed_with_repeat(Key::F5, false);
        match play_key(held, p, f5) {
            Some(PlayKey::Mode { here }) => {
                let view = self.play.displayed_link(app);
                let at_rest = app.pairing.held
                    && view.paired
                    && view.own.is_some()
                    && matches!(app.game_at(), crate::app::world::GameAt::Here);
                if self.play.can_pause_sim(app) || self.play.sim_paused() || at_rest {
                    let want_play = !self.play.is_playing(app);
                    self.play.request(Request::Mode { play: want_play, here: here && want_play });
                }
            }
            Some(PlayKey::Play) => self.play.request(Request::Play),
            Some(PlayKey::Stop) => self.play.request(Request::Stop),
            None => {}
        }
    }

    /// The game's menu, over the status bar with its lower right corner at
    /// `anchor`, and the question a playtest asks.
    pub(super) fn session_menu(&mut self, ui: &Ui, app: &mut App, view: &LinkView, clicked: bool, anchor: [f32; 2]) {
        let clicked = clicked || std::mem::take(&mut self.open_link_menu);
        self.link_popup(ui, app, view, clicked, anchor);
        const ASK: &str = "Playtest";
        if app.pairing.prompt.is_some() && !ui.is_popup_open(ASK) {
            ui.open_popup(ASK);
        }
        if let Some(_modal) = super::controls::auto_dialog(ui, ASK, None) {
            let Some(prompt) = app.pairing.prompt.clone() else {
                ui.close_current_popup();
                return;
            };
            let (message, yes, no, alternative) = match prompt.ask {
                play::playtest::Ask::Send => (
                    "Send your edits to the live view?", "Send edits".into(), "Cancel".into(), "cancel",
                ),
                play::playtest::Ask::Load => (
                    "The engine is running another map.",
                    format!("Load {} in the live view", app.loaded_map().unwrap_or("map")),
                    format!("Open {} here", self.play.map().unwrap_or("map")),
                    "open",
                ),
            };
            ui.text(message);
            let choice = if super::controls::primary_action_off(ui, &yes, "play-confirm", None) {
                Some(prompt.ask.name())
            } else {
                ui.same_line();
                super::controls::action(ui, &no, "play-other").then_some(alternative)
            };
            if let Some(choice) = choice {
                self.play.request(Request::PlayAnswer(prompt, choice.into()));
                ui.close_current_popup();
            }
        }
    }

    fn link_popup(&mut self, ui: &Ui, app: &mut App, view: &LinkView, clicked: bool, anchor: [f32; 2]) {
        if clicked {
            ui.open_popup(LINK_POPUP);
        }
        if ui.is_popup_open(LINK_POPUP) {
            super::controls::popup_anchor::next_over_right(anchor);
        }
        let Some(_popup) = super::controls::popup_anchor::begin_placed(ui, LINK_POPUP) else {
            return;
        };
        use super::controls::{MenuItem, MenuRow};
        #[derive(Clone, Copy)]
        enum Session {
            Director,
            Stop,
            Pause,
            Resume,
            Step,
            Aim,
            MovePicture,
        }
        let held = app.pairing.held;
        let mut rows: Vec<MenuRow<Session>> = Vec::new();
        // The session's own controls first: End and Pause or Resume.
        if view.can_stop {
            let (title, explain) = if held {
                ("Stop preview", "Let go of the held preview and close the live view")
            } else {
                ("End", "Stop the game and go back to editing")
            };
            rows.push(MenuItem::new(Session::Stop, "session-stop", icon::STOP, title, explain).row());
        }
        if !held && view.controls.can_toggle_pause(view.paused) {
            rows.push(if view.paused {
                MenuItem::new(Session::Resume, "session-resume", icon::PLAY, "Resume", "Let the game run on from here").row()
            } else {
                MenuItem::new(Session::Pause, "session-pause", icon::FOCUS, "Pause", "Freeze the game to look around and edit").row()
            });
        }
        let first_others = rows.len();
        rows.push(MenuItem::new(Session::Director, "session-director", icon::CROSSHAIR, "Director",
            "Open manual controls. Incursion starts automatically in the game.").row());
        // Offer the move once World has a frame. A detached window can
        // always be brought back, including during a reconnect.
        if app.game_window.hosted() && (app.game_window.popped() || self.show_engine_picture(app)) {
            let (glyph, label, hint) = if app.game_window.popped() {
                (icon::UNDO, "Snap back", "Return the game picture to World")
            } else {
                (icon::MAXIMIZE, "Move game to window", "Keep the game in view while you edit another tab")
            };
            rows.push(MenuItem::new(Session::MovePicture, "session-window", glyph, label, hint).row());
        }
        if view.step.refusal().is_none() {
            rows.push(
                MenuItem::new(Session::Step, "session-step", icon::SKIP_FORWARD, "Step simulation", "Run a few ticks, then pause again").row(),
            );
        }
        // An engine build that cannot stream live objects has no aim row to grey.
        if view.paired && view.can_sample {
            let can_aim = crate::play::Play::can_aim_select(app);
            rows.push(
                MenuItem::new(Session::Aim, "session-aim", icon::CROSSHAIR, "Select what the player aims at", "A click in the live view picks what the crosshair is on")
                    .checked(app.pairing.selection.enabled)
                    .off((!can_aim).then_some("Waits for the live view of this scenario"))
                    .row(),
            );
        }
        // A rule between the session's controls and the other items.
        if first_others > 0 && first_others < rows.len() {
            rows.insert(first_others, MenuRow::Rule);
        }
        match super::controls::rich_rows(ui, &rows, false) {
            Some(Session::Director) => {
                self.director_requested = true;
                ui.close_current_popup();
            }
            Some(Session::Stop) => {
                app.pairing.input.request_release();
                self.play.request(Request::Stop);
            }
            Some(Session::Pause) => self.play.request(Request::Pause),
            Some(Session::Resume) => self.play.request(Request::Resume),
            Some(Session::Step) => self.step_by(app.pairing.inspect.step_ticks()),
            Some(Session::MovePicture) => {
                if let Err(why) = app.game_window.toggle() {
                    app.error(why);
                }
            }
            Some(Session::Aim) => {
                let enabled = app.pairing.selection.enabled;
                if let Err(why) = crate::play::Play::set_aim_select(app, !enabled) {
                    app.error(why);
                }
            }
            None => {}
        }
        if view.paired {
            self.edit_switch(ui, view);
        }

        match &view.state {
            LinkState::Connecting | LinkState::Reconnecting { .. } | LinkState::Waiting { .. } if ButtonKind::Ghost.draw(ui, "Cancel") => {
                self.play.request(Request::Unpair);
                ui.close_current_popup();
            }
            LinkState::OtherMap { game, .. } if ButtonKind::Secondary.draw(ui, format!("Open {game}")) => {
                self.play.open_game_map(app);
                ui.close_current_popup();
            }
            _ => {}
        }
        self.game_pairing(ui, app, view);

        for note in view.notes.iter() {
            ui.text_wrapped(&note.line);
            if let Some(tip) = &note.tip
                && ui.is_item_hovered()
            {
                ui.tooltip_text(tip);
            }
            if note.kind == play::notes::NoteKind::Timeout && ButtonKind::Secondary.draw(ui, "Retry") {
                self.play.retry_presence();
            }
        }
    }

    pub fn edit_switch(&mut self, ui: &Ui, view: &LinkView) {
        let _disabled = theme::off_if(ui, !view.state.can_edit(), "Needs a game running with the level ready");
        let on = self.play.live_edits;
        if super::controls::switch(ui, "Send edits to game", "edit-switch", on) {
            self.play.request(Request::Edit(!on));
        }
        ui.set_item_tooltip(if on {
            "Return to View mode"
        } else {
            "Send tag and placement edits to the live view"
        });
    }

    pub fn step(&mut self) {
        self.play.request(Request::Step(self.step_ticks as u64));
    }

    /// Step the strip's size of ticks (`play::inspect::STEPS`).
    pub fn step_by(&mut self, ticks: u64) {
        self.play.request(Request::Step(ticks));
    }

    /// The World draws the game's picture (`World`'s Game source asked).
    /// Popped out, the Game window comes to the front instead: F5 and
    /// Play go to the surface showing the picture.
    pub(super) fn focus_level_game(&mut self, app: &mut App) {
        self.level_game = true;
        app.frame.world.asked = Source::Game;
        self.world_seen = Source::Game;
        app.game_window.raise();
    }

    /// **Walk here**: the Spartan at `at` (else the camera's position)
    /// in the game at rest, its simulation mounted; the World shows his view.
    pub(super) fn walk_here(&mut self, app: &mut App, at: Option<scenario_edit::geometry::Vec3>) {
        use crate::app::bsp_areas::{AreaAction, AreaMode};
        if app.areas.mode == AreaMode::Geometry {
            app.dispatch(crate::app::Action::Area(AreaAction::Mode(AreaMode::Objects)));
        }
        self.focus_level_game(app);
        app.pairing.start_failure = None;
        self.play.request(Request::WalkHere(at));
    }

    /// The Edit/Play switch from the bar: a walk (no Spartan yet, or Spartan
    /// to camera) goes the Walk here way, the rest is `Request::Mode`.
    pub(super) fn switch_mode(&mut self, app: &mut App, want_play: bool, here: bool) {
        if self.play.mode_switch(app, want_play, here) == play::mode_switch::Switch::Walk {
            self.walk_here(app, None);
        } else {
            self.play.request(Request::Mode { play: want_play, here });
        }
    }

    /// A pick of the Walk here split button's list: walk with or without
    /// Superbounce, which stays the choice for the next click and G.
    pub(super) fn walk_pick(&mut self, app: &mut App, pick: WalkPick, at: Option<scenario_edit::geometry::Vec3>) {
        if pick == WalkPick::Simulate {
            self.play.request(Request::Simulate);
            return;
        }
        app.pairing.superbounce = pick.superbounce();
        self.walk_here(app, at);
    }

    /// **Launch**: a fresh start of the level as a normal game in
    /// `variant` (a multiplayer game type's text; none for a campaign
    /// mission from its start), on the Spartan's camera.
    fn launch(&mut self, app: &mut App, variant: Option<String>) {
        self.launch_as(app, Request::Launch(variant));
    }

    /// Whether the open level is a campaign mission.
    pub(super) fn campaign(&mut self, app: &App) -> bool {
        let revision = app.session.world_rev();
        if self.preview_kind.is_none_or(|(seen, _)| seen != revision) {
            let kind = app.session.source().and_then(|source| source.open().ok())
                .map_or(map::CacheType::Unknown(u32::MAX), |source| source.header().cache_type);
            self.preview_kind = Some((revision, kind));
        }
        self.preview_kind.is_some_and(|(_, kind)| kind == map::CacheType::Campaign)
    }

    /// **Launch** from the toolbar: a mission from its start, any other
    /// level in the game type picked beside Play.
    pub(super) fn launch_chosen(&mut self, app: &mut App) {
        let Some(document) = app.session.map_name().map(str::to_owned) else { return };
        if self.campaign(app) {
            self.launch(app, None);
            return;
        }
        match app.pairing.modes.launch_mode(&document).variant_text() {
            Ok(text) => self.launch(app, text),
            Err(why) => app.error(format!("Launch: {why}")),
        }
    }

    /// The World shows the level's game, and `start` is asked for.
    fn launch_as(&mut self, app: &mut App, start: Request) {
        use crate::app::bsp_areas::{AreaAction, AreaMode};
        if app.areas.mode == AreaMode::Geometry {
            app.dispatch(crate::app::Action::Area(AreaAction::Mode(AreaMode::Objects)));
        }
        self.focus_level_game(app);
        self.play.request(start);
    }

    /// F5: Walk here with a game at rest on the level or on its way there,
    /// else Play.
    pub(super) fn play_shortcut(&mut self, app: &mut App) {
        let view = self.play.displayed_link(app);
        let held = app.pairing.held && view.paired && matches!(app.game_at(), crate::app::world::GameAt::Here);
        if held || view.play_waits {
            self.walk_here(app, None);
        } else {
            app.pairing.hold_next = false;
            self.play.request(Request::Play);
        }
    }

    /// The VR editor owns its test scene and uses the same game link as the scenario.
    pub(super) fn vr_lens(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, fonts: &theme::Fonts, pictures: &mut super::map_list::MapListUi) {
        self.vr_workspace(ui, app, gpu, fonts, pictures);
    }

    #[cfg(test)]
    pub(super) fn level_game_visible(&self) -> bool {
        self.level_game
    }

    /// Keep a menu, a different level, a load or a stale frame out of the
    /// scenario canvas: the game's picture shows only from its first frame
    /// in the level (`play::world_cut`); until then the canvas keeps
    /// Studio's waiting line (docs/apps/studio/game-view.md, "No loading screens").
    pub(super) fn show_engine_picture(&self, app: &App) -> bool {
        self.level_game
            && !app.game_window.popped()
            && matches!(app.game_at(), crate::app::world::GameAt::Here)
            && self.play.displayed_link(app).paired
            && app
                .pairing
                .picture
                .as_ref()
                .and_then(|p| p.frame())
                .is_some_and(|f| self.play.world_cut.shows(f.present))
    }

    /// Both World and the cinematic stage show the same editor game.
    pub(super) fn prepare_world(&mut self, app: &mut App) {
        let asked = app.frame.world.asked;
        if asked != self.world_seen {
            self.world_seen = asked;
            self.level_game = asked == Source::Game;
            // Popped out, the Game window holds the input, not the dock.
            if !self.level_game && !app.game_window.popped() {
                app.pairing.input.request_release();
            }
        }
    }

    /// The strip may wrap. Measure below it, even before we have a frame.
    pub(super) fn size_world(&mut self, ui: &Ui, app: &App) {
        let (_, px) = super::game_view::pane(ui, app);
        self.play.world_size = Some(px.map(|side| side.clamp(64, 8192)));
    }

    pub(super) fn preview_header(&mut self, ui: &Ui, app: &mut App) {
        self.prepare_world(app);
        if app.session.map_name().is_none() {
            return;
        }
        lighting_chip(ui, app);
        {
            let _scope = ui.push_id("world-play");
            super::play_setup::button(ui, app);
        }
        super::controls::same_line_if_fits(ui, "Play");
        let campaign = self.campaign(app);
        let view = self.play.displayed_link(app);
        let on_scenario = matches!(app.game_at(), crate::app::world::GameAt::Here);
        let held = app.pairing.held && on_scenario && view.paired;
        let running = !held && on_scenario && view.can_stop
            && view.own.as_ref().is_some_and(|own| own.running);
        if running {
            // One button: Edit while the Spartan plays, Play while he is
            // frozen (Shift+click: Spartan to camera).
            if self.play.can_pause_sim(app) || self.play.sim_paused() {
                let playing = self.play.is_playing(app);
                if super::controls::ghost(ui, if playing { "Edit" } else { "Play" }, "mode-scenario-test") {
                    let here = ui.io().key_shift();
                    self.switch_mode(app, !playing, here);
                }
                ui.set_item_tooltip(if playing {
                    "Freeze your character and fly the camera (P)"
                } else {
                    "Resume from this tick (P), or move your character to the camera (Shift+click, Shift+Alt+P)"
                });
            }
            if self.play.sim_paused() {
                ui.same_line();
                if super::controls::ghost(ui, "Simulate", "simulate-paused") {
                    self.play.request(Request::Simulate);
                }
                ui.set_item_tooltip("Resume the level with the free camera");
            }
            possession::menu(ui, app, self.play.is_playing(app));
            if app.pairing.walkthrough {
                ui.same_line();
                super::controls::readout(ui, "Campaign walkthrough", None);
            }
            return;
        }
        let not_ready = if view.game_never { play::pair::GAME_NEVER } else { "Wait until the live view of the level is ready" };
        let walk_off = (!held && !view.play_waits).then_some(not_ready);
        if super::controls::primary_action_off(ui, "Walk here", "walk-here", walk_off) {
            self.walk_here(app, None);
        }
        ui.set_item_tooltip(if app.pairing.superbounce {
            "A Spartan at the camera's spot, Superbounce on; G walks at the cursor"
        } else {
            "A Spartan at the camera's spot; G over the World walks at the cursor"
        });
        // Run the level from the editor camera or take control of a player.
        ui.same_line_with_spacing(0.0, 2.0);
        let walk_picked = {
            let _off = theme::off(ui, walk_off);
            super::controls::menu(ui, "", "walk-here-menu", "Walk here or simulate")
                .and_then(|_list| super::controls::rich_rows(ui, &walk_rows(app.pairing.superbounce), false))
        };
        if let Some(pick) = walk_picked {
            self.walk_pick(app, pick, None);
        }
        // One primary start (Walk here); Launch is the named alternative,
        // a secondary button that says what it starts.
        let launch_label = launch_label(campaign);
        super::controls::same_line_if_fits(ui, launch_label);
        let launch_off = (view.game_never || (!view.can_play && !held)).then_some(not_ready);
        if super::controls::action_off(ui, launch_label, "launch-level", launch_off) {
            if campaign {
                self.launch(app, None);
            } else {
                self.launch_search.clear();
                self.launch_saved = None;
                ui.open_popup(LAUNCH_POPUP);
            }
        }
        ui.set_item_tooltip(if campaign {
            "Start the mission from its start as a normal game"
        } else {
            "Start a round as a normal game in a game type you pick"
        });
        self.launch_picker(ui, app);
    }

    /// **Launch** searches rules by name and marks the last choice.
    fn launch_picker(&mut self, ui: &Ui, app: &mut App) {
        let Some(document) = app.session.map_name().map(str::to_owned) else { return };
        let mut open = true;
        let Some(_modal) = super::controls::auto_dialog(ui, LAUNCH_POPUP, Some(&mut open)) else { return };
        let current = app.pairing.modes.launch_mode(&document);
        theme::search(ui, "##launch-search", "Search rules and saved variants", &mut self.launch_search, 320.0);
        let entries = launch_entries(&self.launch_search);
        // The game variants saved in the game-variants folder, by name or
        // file: what Game variants' Save says Launch reads.
        let needle = self.launch_search.trim().to_lowercase();
        let all = self.launch_saved.get_or_insert_with(|| {
            app.variants_files_typed()
                .into_iter()
                .map(|(name, path, _)| {
                    let file = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                    (format!("{name}  \u{b7}  {file}"), path)
                })
                .collect()
        });
        let saved: Vec<(String, PathBuf)> =
            all.iter().filter(|(label, _)| needle.is_empty() || label.to_lowercase().contains(&needle)).cloned().collect();
        let mut chosen = None;
        let mut forge = false;
        let rows = entries.len() + saved.len() + 6;
        theme::bounded_list(ui, "##launch-types", 320.0, ui.text_line_height_with_spacing(), rows, 18, || {
            forge = launch_options::forge_row(ui, app, &self.launch_search);
            for entry in &entries {
                if crate::ui::controls::option_row(ui, format!("{}##{}", entry.label, entry.mode.id()), entry.mode == current) {
                    chosen = Some(entry.mode.clone());
                }
            }
            if !saved.is_empty() {
                ui.text_disabled("Saved game variants");
            }
            for (label, path) in &saved {
                let mode = Mode::Variant(path.clone());
                if crate::ui::controls::option_row(ui, format!("{label}##launch-saved-{}", path.display()), mode == current) {
                    chosen = Some(mode);
                }
            }
            if entries.is_empty() && saved.is_empty() {
                ui.text_disabled("No matching rules or saved variant");
            }
        });
        ui.separator();
        launch_options::bots_picker(ui, &mut self.play);
        if ui.is_key_pressed(dear_imgui_rs::Key::Escape) {
            ui.close_current_popup();
        }
        if forge {
            ui.close_current_popup();
            self.launch_as(app, Request::StartOwnForge);
        } else if let Some(mode) = chosen {
            ui.close_current_popup();
            match mode.variant_text() {
                Ok(text) => {
                    app.pairing.modes.set(&document, mode);
                    self.launch(app, text);
                }
                Err(why) => app.error(format!("Launch: {why}")),
            }
        }
    }

    pub(super) fn level_game(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        viewport: &mut ViewportView,
        hint: &mut Option<String>,
        cancel: bool,
        actions: &mut Vec<crate::app::Action>,
    ) {
        // One home per control (docs/apps/studio/frame.md, "One World"):
        // Shading and Lighting are in View, the camera in Camera, and the
        // game's details in the Jobs drawer (`PlayUi::game_details`).
        // Walk here and Launch are on the strip; a click on the Spartan's
        // picture takes control and Escape gives it back.
        self.game_view.draw(ui, app, gpu, viewport, &self.play, cancel, actions);
        self.walk_key(ui, app, ui.is_window_hovered());
        if app.pairing.input.captured() && let Some(keys) = app.pairing.possession.input_hint() {
            *hint = Some(keys);
        } else if viewport.hovered() || viewport.looking() {
            *hint = Some(viewport.tool_hint().unwrap_or_else(|| WORLD_HINT.into()));
        } else if let Some(armed) = viewport.tool_hint() && ui.is_window_hovered() {
            *hint = Some(armed);
        }
    }

    /// The game's details, in the Jobs drawer beside the edits waiting for
    /// it: what Play starts in, the game's own overlays, the session, bots,
    /// player and VR bench.
    fn game_details(&mut self, ui: &Ui, app: &mut App) {
        let view = self.play.displayed_link(app);
        if view.own.is_none() && !view.paired {
            return;
        }
        if !theme::fold(ui, "Game", false) {
            return;
        }
        self.mode_picker(ui, app);
        if view.own.as_ref().is_some_and(|own| own.editor) {
            overlay_menu(ui, app);
        }
        self.details(ui, app, &view);
    }

    fn details(&mut self, ui: &Ui, app: &mut App, view: &LinkView) {
        if let Some(report) = &app.preview.report {
            theme::section(ui, "Preview");
            let state = report["state"].as_str().unwrap_or("running");
            let what = report["what"].as_str().unwrap_or("Preview");
            ui.text(format!("{what} · {state}"));
            if let Some(why) = report["why"].as_str() {
                ui.text_wrapped(why);
            }
            if let Some(warnings) = report["warnings"].as_array() {
                for warning in warnings.iter().filter_map(serde_json::Value::as_str) {
                    ui.text_wrapped(warning);
                }
            }
        }
        theme::section(ui, "Session");
        self.session(ui, app, view);
        theme::section(ui, "Bots");
        launch_options::bots_picker(ui, &mut self.play);
        theme::section(ui, "Player");
        self.player(ui, app, view);
        if view.paired {
            theme::section(ui, "VR bench");
            self.vr_bench(ui);
        }
        if theme::fold(ui, "Advanced", false) {
            self.advanced(ui, app);
        }
    }

    /// **Start** and the mode it starts in: the picker's button opens a
    /// select dialog on top of the panel (`play::mode`).
    pub(super) fn mode_picker(&mut self, ui: &Ui, app: &mut App) {
        let Some(document) = app.session.map_name().map(str::to_owned) else {
            return;
        };
        let mode = app.pairing.modes.get(&document);
        if ButtonKind::Secondary.draw(ui, format!("{}##start mode", mode.label())) {
            ui.open_popup(MODE_POPUP);
        }
        ui.set_item_tooltip("Choose rules or a variant file");
        let mut open = true;
        let Some(_modal) = super::controls::auto_dialog(ui, MODE_POPUP, Some(&mut open)) else {
            return;
        };
        let mut chosen = None;
        let entries = Mode::catalogue();
        theme::bounded_list(ui, "##start-modes", 320.0, ui.text_line_height_with_spacing(), entries.len() + 4, 18, || {
            let mut group = "";
            for entry in &entries {
                if entry.group != group {
                    group = entry.group;
                    ui.text_disabled(group);
                }
                if crate::ui::controls::option_row(ui, format!("{}##{}", entry.label, entry.mode.id()), entry.mode == mode) {
                    chosen = Some(entry.mode.clone());
                }
            }
        });
        ui.separator();
        ui.set_next_item_width(320.0);
        ui.input_text("##start-mode-file", &mut self.mode_file)
            .hint("a .h2variant or .rules file")
            .build();
        let path = self.mode_file.trim();
        let disabled = theme::off_if(ui, path.is_empty(), "Type a .h2variant or .rules file first");
        if ButtonKind::Primary.draw(ui, "Use file") {
            chosen = Some(if path.to_ascii_lowercase().ends_with(".rules") {
                Mode::Script(path.to_owned())
            } else {
                Mode::Variant(path.into())
            });
        }
        disabled.end();
        if ui.is_key_pressed(dear_imgui_rs::Key::Escape) {
            ui.close_current_popup();
        }
        if let Some(chosen) = chosen {
            app.pairing.modes.set(&document, chosen);
            ui.close_current_popup();
        }
    }

    fn session(&mut self, ui: &Ui, app: &mut App, view: &LinkView) {
        if super::controls::ghost(ui, "Director", "session-director-panel") {
            self.director_requested = true;
        }
        if view.paired {
            self.edit_switch(ui, view);
        }
        let p = &self.play;
        if view.paired {
            if let Some(at) = p.status.as_ref().map(|s| &s.at) {
                let kind = p
                    .session
                    .map_or("Waiting for session kind", play::session_label);
                ui.text(format!(
                    "{} · {} · tick {} · {kind}",
                    at.map.as_deref().unwrap_or("No map yet"),
                    phase_label(at.phase, at.paused),
                    at.tick.unwrap_or(at.ticks),
                ));
            }
            if let Some(stream) = &app.pairing.mirror {
                let meta = stream.status(app.pairing.latest || view.paused);
                if let (Some(fps), Some(ms)) = (meta["fps"].as_f64(), meta["delay_ms"].as_f64()) {
                    let counts = app.pairing.counters.as_ref().map_or_else(String::new, |c| {
                        format!(" · {} dropped, {} skipped", c["dropped"], c["skipped"])
                    });
                    ui.text(format!("{fps:.0} Hz · {ms:.0} ms delay{counts}"));
                }
                if let Some(error) = stream.error() {
                    ui.text_colored(theme::WARN, error);
                } else if !view.paused && app.pairing.shown.as_ref().is_some_and(|s| s.stale) {
                    ui.text_disabled("Waiting for live frames");
                }
            }
            let mut live = app.layers.marked(scenario_edit::layers::LayerId::Live);
            if theme::checkbox(ui, "Show live objects in the viewport", &mut live) {
                let mut layers = app.layers.clone();
                layers.set_mark(scenario_edit::layers::LayerId::Live, live);
                app.dispatch(crate::app::Action::SetLayers(layers));
            }
            theme::checkbox(ui, "Latest (no interpolation)", &mut app.pairing.latest);
            if !p.reload.is_empty() {
                ui.text_colored(theme::WARN, format!("Needs Play again: {:?}", p.reload));
            }
            self.grip(ui, app);
        }
        // The script editor's last reload into this game (ui::rules).
        if let Some((tone, line)) = app.rules.reload_line() {
            ui.text_colored(theme::reload_colour(tone), line);
        }
    }

    /// The grip inspector: the equipped weapon's contact, root-local
    /// centimetres, drawn in the game as it is dragged
    /// (docs/apps/studio/game-view.md, "The grip edit").
    fn grip(&mut self, ui: &Ui, app: &mut App) {
        use play::grip::{CM_PER_UNIT, Outcome};
        ui.separator();
        ui.text("Grip");
        if !self.play.grip.is_open() {
            if ButtonKind::Secondary.draw(ui, "Open the shotgun grip") {
                self.play.request(Request::Grip(play::pair::GripOp::Open(None)));
            }
            return;
        }
        ui.text_disabled(self.play.grip.weapon().unwrap_or_default());
        let mut cm = self.play.grip.contact_cm();
        let (mut changed, mut active, mut done) = (false, false, false);
        for (i, axis) in ["Forward", "Left", "Up"].into_iter().enumerate() {
            ui.set_next_item_width(220.0);
            changed |= ui.slider_config(format!("{axis} (cm)##grip-{i}"), -80.0, 80.0).build(&mut cm[i]);
            active |= ui.is_item_active();
            done |= ui.is_item_deactivated_after_edit();
        }
        if active {
            self.play.grip_begin_drag();
        }
        if changed {
            self.play.grip_drag(app, cm.map(|c| c / CM_PER_UNIT));
        }
        if done {
            self.play.grip_end_drag(app);
        }
        {
            let _disabled = theme::off_if(ui, !self.play.grip.can_undo(), "Nothing to undo");
            if ButtonKind::Secondary.draw(ui, "Undo##grip") {
                self.play.grip_undo(app);
            }
        }
        ui.same_line();
        {
            let _disabled = theme::off_if(ui, !self.play.grip.dirty(), "No change to save");
            if ButtonKind::Primary.draw(ui, "Save##grip") {
                self.play.request(Request::Grip(play::pair::GripOp::Save));
            }
        }
        match self.play.grip.outcome() {
            Outcome::Local(why) => ui.text_disabled(format!("Not sent: {why}")),
            Outcome::Sent => ui.text_disabled("Sent"),
            Outcome::Applied(generation) => ui.text(format!("In the game: generation {generation}")),
            Outcome::Refused(why) => ui.text_colored(theme::WARN, why),
        }
    }

    fn player(&mut self, ui: &Ui, app: &mut App, view: &LinkView) {
        if view.paired {
            super::controls::action_group(ui, |row| {
                if row.button(&format!("{} Go to player", icon::CROSSHAIR), ButtonKind::Secondary) {
                    self.play.go_to_player(app);
                }
                if row.button(&format!("{} Teleport player here", icon::MOVE), ButtonKind::Secondary) {
                    self.play.teleport_to_camera(app);
                }
                ui.set_item_tooltip("Move to the ground under the camera focus, or under the cursor (T)");
            });
        }
        if let Some(_combo) = theme::combo(ui, "Spawn", self.play.spawn_choice(app).label(), 180.0) {
            for spawn in Spawn::ALL {
                if ui
                    .selectable_config(spawn.label())
                    .selected(spawn == self.play.spawn_choice(app))
                    .build()
                {
                    app.pairing.spawn = Some(spawn);
                }
            }
        }
        ui.set_item_tooltip("Where Play starts the player");
    }

    fn advanced(&mut self, ui: &Ui, app: &mut App) {
        let p = &mut self.play;
        let found = launch::find_h2(Some(PathBuf::from(p.h2_path.trim())).as_deref());
        ui.set_next_item_width(-1.0);
        let named = ui
            .input_text("##h2-binary", &mut p.h2_path)
            .hint(found.map_or_else(
                || "h2 binary".into(),
                |path| format!("h2: {}", path.display()),
            ))
            .build();
        if named {
            app.rebuild.use_found();
        }
        ui.set_item_tooltip(
            "The h2 binary Play runs; empty finds the one beside the editor or on the PATH",
        );
        if let Some(log) = &p.log_path {
            ui.text_wrapped(format!("Launch log: {}", log.display()));
            if let Some(cmd) = &p.last_command {
                ui.set_item_tooltip(cmd);
            }
        }
        ui.set_next_item_width(100.0);
        ui.input_int("Step ticks", &mut self.step_ticks);
        self.step_ticks = self.step_ticks.clamp(1, 600);
    }

    /// The World and the cinematic stage share one launch status and
    /// one way to resume. The settings API and this command both enable
    /// the regular at-rest launch path (`Play::drive_rest`).
    fn world_note(&mut self, ui: &Ui, app: &mut App, [x, y, w, h]: [f32; 4]) {
        use super::controls::{EmptyAction, empty_card};

        // Every state draws a card, a loading line or the game's picture:
        // the World is never blank (docs/apps/studio/frame-world.md, "One World").
        let card = |glyph: &str, title: &str, hint: &str, cmd: Option<EmptyAction<'_>>| {
            let back = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x, y]);
            let clicked = empty_card(ui, [w, h], glyph, title, hint, cmd);
            ui.set_cursor_screen_pos(back);
            clicked
        };
        if app.frame.world.asked == Source::Draft {
            // `world.source draft` (tests): no picture, said so.
            let cmd = EmptyAction { label: "Show the game", id: "world-show-game", off: None };
            if card(icon::EYE, "The World is set to draft", "world.source asked for no picture of the level.", Some(cmd)) {
                app.frame.world.asked = Source::Game;
            }
            return;
        }
        if self.show_engine_picture(app) {
            // A still picture says why when the game stops answering.
            if let Some(busy) = &app.pairing.busy {
                recovery::busy(ui, [x, y, w, h], &busy.line());
            }
            return;
        }
        let Some(level) = app.session.map_name() else {
            // A Halo 1 map read from its source: the game cannot run it, so
            // the card names the level it can, or its import.
            let way = app.halo1_way();
            let shown = no_level_card(way.as_ref());
            let cmd = shown.action.map(|(label, id)| EmptyAction { label, id, off: None });
            if card(shown.glyph, &shown.title, &shown.hint, cmd)
                && let Some((stem, way)) = way
            {
                follow_halo1_way(app, &stem, &way);
            }
            return;
        };
        let link = self.play.displayed_link(app);
        let failed = app.pairing.start_failure.is_some();
        if !failed && link.paired && app.game_window.popped() {
            let cmd = EmptyAction { label: "Snap back", id: "world-snap-back", off: None };
            if card(icon::EYE, "Live World is in another window", "Bring the picture back into this pane.", Some(cmd))
                && let Err(why) = app.game_window.request(crate::app::game_window::Placement::Docked)
            {
                app.error(why);
            }
            return;
        }
        if !failed && self.play.game_load().is_none() && let LinkState::OtherMap { game, .. } = &link.state {
            // Follow the same path as Open in the session menu. Opening
            // the paired level in Studio leaves the running game alone.
            let cmd = EmptyAction { label: "Open in ick", id: "world-open-game-map", off: None };
            let title = format!("Live view of {game}");
            if card(icon::MAP, &title, "Open the running game's level to see its picture and edit it.", Some(cmd)) {
                self.play.open_game_map(app);
            }
            return;
        }
        // The renderer's picture of the level is moments away: a game
        // starting behind it has nothing to say yet.
        if app.pairing.level_view.coming(app.session.world_rev())
            && matches!(app.pairing.recovery, play::recovery::Recovery::None | play::recovery::Recovery::Starting(_))
        {
            loading::draw(ui, [x, y, w, h], &format!("Drawing {level}\u{2026}"));
            return;
        }
        // Starting, lost, restarting or gone: the loading and recovery
        // screen (`play::recovery`), set by `Play::publish` this frame.
        if !matches!(app.pairing.recovery, play::recovery::Recovery::None) {
            self.recovery_card(ui, app, &link, [x, y, w, h]);
            return;
        }
        let idle = !app.pairing.wants_game(app.session.world_rev()) && app.pairing.play_state == play::warm::PlayState::Idle
            && !link.paired && !link.can_stop && !self.play.restarting();
        if !failed && !idle {
            // The game starting, loading or about to present: one quiet
            // line, and why when it ended or stopped answering.
            let line = match &link.state {
                LinkState::Reconnecting { .. } | LinkState::Waiting { .. } if app.pairing.exited.is_none() => link.text.clone(),
                _ => render_wait_line(app, self.play.restarting(), level),
            };
            loading::draw(ui, [x, y, w, h], &line);
            return;
        }
        // No h2, or one older than Studio: locating one is the one way out.
        let failure = app.pairing.start_failure.as_deref();
        let older = failure.filter(|why| why.contains(play::h2_settings::OLDER_MARK)).map(recovery::older_sentence);
        let missing = older.is_some() || failure.is_some_and(|why| why.contains(play::launch::NO_H2_MARK));
        let (glyph, title, hint, label, id) = if missing {
            (
                theme::icon::ALERT,
                "Live World couldn't start",
                older.unwrap_or("ick can't find the game (h2). Locate it to start the live view."),
                "Locate h2\u{2026}",
                "world-locate-h2",
            )
        } else if let Some(why) = app.pairing.start_failure.as_deref() {
            (theme::icon::ALERT, "Live World couldn't start", why, "Restart", "render-retry")
        } else {
            // Nothing draws the level: the renderer's process says why.
            let hint = app.pairing.level_view.failure().unwrap_or("Preview this level without running the simulation.");
            (theme::icon::MAP, "Live World is off", hint, "Enable Live World", "enable-live-world")
        };
        // Enabling it is the setting itself: "never" does not refuse it.
        let off = Some(&Request::StartOwn)
            .filter(|_| !link.game_never)
            .and_then(|start| start.refusal(&link))
            .or_else(|| app.pairing.resolver.may_replace_map().err())
            .or_else(|| (link.paired || link.can_stop).then_some("Stop the running game first"));
        if card(glyph, title, hint, Some(EmptyAction { label, id, off })) {
            if missing && !self.locate_h2(app) {
                return;
            }
            app.pairing.set_game_start(play::pair::GameStart::Background);
            self.play.retry_rest(app);
        }
    }

    /// The recovery screen over `rect`, and what is asked of it.
    fn recovery_card(&mut self, ui: &Ui, app: &mut App, link: &LinkView, rect: [f32; 4]) {
        let shown = app.pairing.recovery.clone();
        let run = app.pairing.run.clone();
        let busy = app.pairing.busy.as_ref().map(play::recovery::Busy::short);
        let screen = recovery::Screen {
            recovery: &shown,
            phase: app.pairing.phase,
            run: &run,
            map: app.session.map_name(),
            retry_off: self.retry_off(app, link),
            reload_off: app.pairing.resolver.may_replace_map().err(),
            own_game: link.can_stop,
            busy: busy.as_deref(),
        };
        if let Some(act) = recovery::draw(ui, rect, &screen) {
            self.recover(app, act);
        }
    }

    fn retry_off(&self, app: &App, link: &LinkView) -> Option<&'static str> {
        recovery::retry_off(
            app.pairing.phase,
            Request::StartOwn.refusal(link),
            app.pairing.resolver.may_replace_map().err(),
            link.paired || link.can_stop,
        )
    }

    /// Why `act` cannot run now.
    fn recover_off(&self, app: &App, link: &LinkView, act: recovery::Act) -> Option<&'static str> {
        recovery::phase_off(app.pairing.phase, act).or_else(|| match act {
            recovery::Act::Retry => self.retry_off(app, link),
            recovery::Act::Reload => app.pairing.resolver.may_replace_map().err(),
            recovery::Act::Reconnect | recovery::Act::Stop | recovery::Act::LocateH2 => None,
        })
    }

    fn recover(&mut self, app: &mut App, act: recovery::Act) {
        let now = std::time::Instant::now();
        match act {
            recovery::Act::Retry => self.play.retry_world(app, now),
            recovery::Act::Reconnect => self.play.reconnect_now(app, now),
            recovery::Act::Reload => self.play.reload_world(app, now),
            recovery::Act::Stop => self.play.stop_world(app),
            // The Game panel's h2 path (Advanced), then the start again.
            recovery::Act::LocateH2 => {
                if self.locate_h2(app) {
                    self.play.retry_world(app, now);
                }
            }
        }
    }

    /// **Locate h2...**: the `h2` picked in the system's open
    /// window becomes the one Play runs (the Game panel's Advanced field).
    /// Answers whether one was picked. Without native dialogs the field is
    /// named instead.
    fn locate_h2(&mut self, app: &mut App) -> bool {
        if !self.dialogs {
            app.error("name the h2 binary under Advanced in the Game panel");
            return false;
        }
        let Some(path) = crate::ui::file_dialog::FileDialog::new().set_title("Locate h2").pick_file() else {
            return false;
        };
        self.play.h2_path = path.display().to_string();
        app.rebuild.use_found();
        true
    }

    pub fn overlay(&mut self, ui: &Ui, app: &mut App, rect: Option<[f32; 4]>) {
        let Some([x, y, w, h]) = rect else { return };
        if app.loads.busy() {
            return;
        }
        self.world_note(ui, app, [x, y, w, h]);
        toasts::draw(ui, &self.play, [x, y, w, h]);
        let m = ui.io().mouse_pos();
        let inside = m[0] >= x && m[0] < x + w && m[1] >= y && m[1] < y + h;
        self.walk_key(ui, app, inside && ui.is_window_hovered());
        let p = &self.play;
        if !p.is_paired() {
            return;
        }
        if inside
            && ui.is_window_hovered()
            && !ui.io().want_text_input()
            && !ui.io().key_ctrl()
            && !ui.io().key_super()
            && ui.is_key_pressed_with_repeat(Key::T, false)
        {
            match Play::cursor_destination(app) {
                Some(q) => self.play.player_here(app, q, ui.io().key_shift()),
                None => self.play.game_refusal(app, "no ground under the cursor to teleport to"),
            }
        }
    }

    /// G over the World: **Walk here** at the point under the cursor (else
    /// the camera's spot), while the level's game is at rest or on its way
    /// there and nothing is selected to grab.
    fn walk_key(&mut self, ui: &Ui, app: &mut App, over: bool) {
        let held = app.pairing.held && matches!(app.game_at(), crate::app::world::GameAt::Here);
        // G is the mesh tool's grab while a model is in edit mode, and
        // the World's Grab while a placement is selected.
        let editing_mesh = app.modeling.session.active.is_some();
        let grab = app.session.selected_transform().is_some();
        if over
            && !editing_mesh
            && !grab
            && !app.pairing.input.captured()
            && !ui.io().want_text_input()
            && !ui.io().key_ctrl()
            && !ui.io().key_super()
            && ui.is_key_pressed_with_repeat(Key::G, false)
            && (held || self.play.displayed_link(app).play_waits)
        {
            let at = Play::cursor_destination(app);
            self.walk_here(app, at);
        }
    }
}

/// The World's "Lighting out of date" chip, up once edits settle, hidden
/// while a game is played and back after Stop (`Auto::ask_up`): **Bake** starts them, Esc or the
/// close mark drops the ask and bakes nothing.
fn lighting_chip(ui: &Ui, app: &mut App) {
    if !app.light_bake.auto.ask_up(crate::app::light_bake_auto::now_ms()) {
        return;
    }
    super::controls::readout(ui, crate::app::light_bake_auto::ASK_WORDS, None);
    ui.same_line();
    if super::controls::ghost(ui, "Bake", "lighting-ask-bake") {
        app.light_bake_ask_accept();
    }
    ui.set_item_tooltip("Bake the lighting now");
    ui.same_line();
    let esc = !ui.io().want_text_input() && ui.is_key_pressed(Key::Escape);
    if super::controls::ghost(ui, icon::CLOSE, "lighting-ask-dismiss") || esc {
        app.light_bake_ask_dismiss();
    }
    ui.set_item_tooltip("Leave it; nothing bakes until you ask (Esc)");
    // The strip goes on beside the chip, not on a row of its own.
    super::controls::same_line_if_fits(ui, "Setup: Map native");
}

/// The panel toolbar's overlays on the editor-mode game's picture: each
/// `debug.view` kind and the selection (`play::overlays`).
fn overlay_menu(ui: &Ui, app: &mut App) {
    let overlays = &mut app.pairing.overlays;
    let count = overlays.on().count() + usize::from(overlays.selection());
    if let Some(_combo) = theme::combo(ui, "##Game overlays", &format!("Overlays ({count})"), 124.0) {
        let mut selection = overlays.selection();
        if theme::checkbox(ui, "Selection##overlay-selection", &mut selection) {
            overlays.set_selection(selection);
        }
        ui.separator();
        for view in View::ALL {
            let mut on = overlays.is_on(view);
            if theme::checkbox(ui, &format!("{}##overlay-{}", view.label(), view.name()), &mut on) {
                overlays.set(view, on);
            }
        }
    }
    ui.set_item_tooltip("What the game draws over its picture: volumes, spawn points, flags, nav, selection");
}

impl PlayUi {
    /// The Game sync drawer (docs/apps/studio/frame-content.md, "Drawer"):
    /// the drawer's head (the mark, what waits for the game, **Send**,
    /// **Reload map**, **Respawn now**), then the game's settings, one line
    /// to the Changes page while anything is unsaved, what the game already
    /// holds and the edits waiting for it, each a section of drawer rows;
    /// one empty state when nothing waits. The unsaved edits and the
    /// packages' rows are the Changes page's (`ui/changes_page.rs`).
    pub fn patches_window(&mut self, ui: &Ui, app: &mut App, key: &WindowKey) {
        use super::controls::drawer;
        use crate::play::Apply;
        let mut action = None;
        if std::mem::take(&mut app.pairing.open_pending) {
            app.frame.drawer = Some(crate::app::frame::Drawer::Patches);
        }
        super::frame::pane(ui.window(key), dear_imgui_rs::WindowFlags::empty()).build(|| {
            let _face = theme::panel_face(ui);
            let mark = drawer::mark(app, crate::app::frame::Drawer::Patches);
            let waiting = app.pairing.pending.sorted().count();
            let has_reload = app.pairing.pending.sorted().any(crate::play::tag_sync::Effect::is_reload);
            let mut head = drawer::head(ui, "Game sync", Some(&mark));
            if waiting > 0 {
                head.summary(&[(format!("{waiting} waiting for the game"), theme::ACCENT)]);
            }
            let mut acts = Vec::new();
            let mut which = Vec::new();
            if waiting > 0 {
                acts.push(drawer::Act::button("Send", "patches-send", ButtonKind::Primary).tip("Send the waiting edits to the game"));
                which.push(Apply::Send);
                if has_reload {
                    acts.push(drawer::Act::button("Reload map", "patches-reload", ButtonKind::Secondary));
                    which.push(Apply::Reload);
                }
            }
            if self.play.can_respawn() || self.play.can_respawn_definitions(app) {
                acts.push(drawer::Act::button("Respawn now", "patches-respawn", ButtonKind::Secondary));
                which.push(Apply::Respawn);
            }
            if let Some(i) = head.actions(&acts) {
                action = Some(which.swap_remove(i));
            }
            head.end();
            if waiting > 0 && let Some(why) = self.play.edits_blocked(app) {
                states::stale_line(ui, &format!("Not sent yet: {why}"));
            }
            let move_refused = self.play.refused_move_at(std::time::Instant::now()).is_some();
            if let Some(why) = self.play.refused_move_at(std::time::Instant::now()) {
                states::failed(ui, "The player was not moved", why);
            }
            if let Some(scope) = app.pairing.peer_confirmation {
                super::controls::note(ui, &format!("Only this host will see the edits. Other machines connected: {}", scope.peers - 1), None);
                if ButtonKind::Primary.draw(ui, "Confirm host-only edits") {
                    action = Some(Apply::Confirm(scope));
                }
            }
            self.game_details(ui, app);
            let unsaved = app.unsaved_count();
            let nothing = waiting == 0 && app.pairing.journal.is_empty() && unsaved == 0;
            if nothing {
                // One empty state for the drawer. A panel state other than
                // empty (no package, a failure) says its own.
                if matches!(app.panel_state(Panel::Patches), crate::app::panel_state::State::Empty(_)) {
                    drawer::empty(
                        ui,
                        icon::LAYERS,
                        "Nothing waiting for the game",
                        "Edits waiting for the game, and what it already holds, are listed here. Saved and unsaved changes are on the Changes page.",
                        None,
                    );
                } else if !move_refused {
                    states::panel(ui, app, Panel::Patches);
                }
            } else if unsaved > 0 {
                // The unsaved edits are the Changes page's: one line to it.
                let line = format!("{} \u{2192} {}", crate::app::frame::plural(unsaved, "unsaved edit", "unsaved edits"), app.working_summary().name);
                let open_w = theme::action_width(ui, "Open Changes###sync-changes", ButtonKind::Ghost);
                let hit = drawer::Row::new("##sync-unsaved", &line).glyph(icon::SAVE, theme::WARN).trailing(drawer::trailing_width(&[open_w])).draw(ui);
                hit.trailing(ui);
                if super::controls::ghost(ui, "Open Changes", "sync-changes") || hit.clicked {
                    let target = app.write_target_name();
                    super::frame::hop(app, crate::app::graph::Address::Other { kind: "pkg".into(), rest: target });
                }
                hit.end(ui);
            }
            if !app.pairing.journal.is_empty() {
                if unsaved > 0 {
                    theme::section_gap(ui);
                }
                drawer::section(ui, "Already in the game", Some(app.pairing.journal.len()));
                for (i, c) in app.pairing.journal.iter().enumerate() {
                    let title = format!("{}  {}", c["tag"], c["path"]);
                    let holds = c["holds"].to_string();
                    drawer::Row::new(&format!("##journal-{i}"), &title).meta(&holds, theme::FAINT).draw(ui);
                }
                super::controls::action_group(ui, |row| {
                    if row.button("Adopt game baseline", ButtonKind::Secondary) {
                        action = Some(Apply::Adopt);
                    }
                    if row.button("Revert game journal", ButtonKind::Danger) {
                        action = Some(Apply::Revert);
                    }
                });
            }
            // The waiting edits, grouped under their effect's sentence.
            let mut heading = "";
            for (i, r) in app.pairing.pending.sorted().enumerate() {
                let effect = crate::play::tag_sync::Effect::of_row(r);
                let next = effect.map_or("Waiting.", |e| e.sentence());
                if heading != next {
                    if !heading.is_empty() || unsaved > 0 || !app.pairing.journal.is_empty() {
                        theme::section_gap(ui);
                    }
                    drawer::section(ui, next.trim_end_matches('.'), None);
                    heading = next;
                }
                let name = r["label"].as_str().or(r["path"].as_str()).unwrap_or("?");
                let why = r["why"].as_str().unwrap_or("");
                let id = format!("{name}##pending-{i}");
                let conflict = (r["conflict"] == true
                    && r["resolvable"] != false
                    && crate::play::tag_sync::check_conflict_path(&app.tags, r).is_ok())
                .then(|| r["at"].as_u64())
                .flatten();
                let Some(at) = conflict else {
                    drawer::Row::new(&id, name).meta(why, theme::FAINT).draw(ui);
                    continue;
                };
                let _id = ui.push_id(at as usize);
                let widths = [
                    theme::action_width(ui, "Take the game's value", ButtonKind::Secondary),
                    theme::action_width(ui, "Overwrite", ButtonKind::Danger),
                ];
                let hit = drawer::Row::new(&id, name)
                    .glyph(icon::ALERT, theme::WARN)
                    .meta(why, theme::WARN)
                    .trailing(drawer::trailing_width(&widths))
                    .draw(ui);
                hit.trailing(ui);
                if theme::button(ui, "Take the game's value", ButtonKind::Secondary) {
                    action = Some(Apply::Take(at as u32));
                }
                ui.same_line_with_spacing(0.0, drawer::GAP);
                if theme::button(ui, "Overwrite", ButtonKind::Danger) {
                    action = Some(Apply::Overwrite(at as u32));
                }
                hit.end(ui);
            }
        });
        const LEAVE: &str = "Unpair from the game?";
        if app.pairing.leaving && !ui.is_popup_open(LEAVE) {
            ui.open_popup(LEAVE);
        }
        if let Some(_modal) = super::controls::auto_dialog(ui, LEAVE, None) {
            if super::controls::primary_action_off(ui, "Keep the game as it is", "leave-keep", None) {
                action = Some(Apply::Keep);
            }
            if super::controls::action(ui, "Restore previous values", "leave-restore") {
                action = Some(Apply::Restore);
            }
            if action.is_some() || !app.pairing.leaving {
                ui.close_current_popup();
            }
        }
        if let Some(action) = action {
            self.play.request(Request::Apply(action));
        }
    }
}

#[cfg(test)]
mod walk_split_tests {
    use super::*;

    /// Only a walk changes the persistent Superbounce choice.
    #[test]
    fn the_walk_here_list_walks_with_or_without_superbounce() {
        use super::super::controls::MenuRow;
        let titles = |on| -> Vec<String> {
            walk_rows(on).into_iter().filter_map(|r| if let MenuRow::Item(i) = r { Some(i.title) } else { None }).collect()
        };
        assert_eq!(titles(false), ["Walk here", "Walk here with Superbounce", "Simulate"]);
        assert!(!WalkPick::Plain.superbounce() && WalkPick::Superbounce.superbounce());

        let mut app = App::new();
        let mut ui = PlayUi::default();
        assert!(!app.pairing.superbounce);
        ui.walk_pick(&mut app, WalkPick::Superbounce, Some([1.0, 2.0, 3.0]));
        assert!(app.pairing.superbounce);
        assert!(matches!(ui.play.queued_last(), Some(Request::WalkHere(Some([1.0, 2.0, 3.0])))));
        ui.walk_pick(&mut app, WalkPick::Simulate, None);
        assert!(app.pairing.superbounce);
        assert!(matches!(ui.play.queued_last(), Some(Request::Simulate)));
        ui.walk_pick(&mut app, WalkPick::Plain, None);
        assert!(!app.pairing.superbounce);
        assert!(matches!(ui.play.queued_last(), Some(Request::WalkHere(None))));
    }

    /// The bar's Edit/Play switch: with no Spartan yet (or Spartan to
    /// camera) Play walks the Walk here way; Edit with nothing playing asks
    /// the one `Mode` request.
    #[test]
    fn the_play_switch_walks_with_no_spartan_and_asks_mode_otherwise() {
        let mut app = App::new();
        let mut ui = PlayUi::default();
        ui.switch_mode(&mut app, true, false);
        assert!(matches!(ui.play.queued_last(), Some(Request::WalkHere(None))));
        ui.switch_mode(&mut app, true, true);
        assert!(matches!(ui.play.queued_last(), Some(Request::WalkHere(None))));
        ui.switch_mode(&mut app, false, false);
        assert!(matches!(ui.play.queued_last(), Some(Request::Mode { play: false, here: false })));
    }

    /// Walk here is the one primary start; Launch beside it names what it
    /// starts, and only a multiplayer level's opens a picker (…).
    #[test]
    fn launch_names_the_game_it_starts() {
        assert_eq!(launch_label(true), "Launch mission");
        assert_eq!(launch_label(false), "Launch round\u{2026}");
    }
}

#[cfg(test)]
mod play_key_tests {
    use super::{Held, PlayKey, play_key};

    /// Blind-5 ux #15 and #29: Shift+P is the Place list's alone, Spartan
    /// to camera is Shift+Alt+P, and no game key runs under a dialog or
    /// while a field has the keys.
    #[test]
    fn each_press_makes_one_request_and_none_under_a_dialog() {
        let plain = Held::default();
        let shift = Held { shift: true, ..plain };
        assert_eq!(play_key(plain, true, false), Some(PlayKey::Mode { here: false }));
        assert_eq!(play_key(shift, true, false), None, "Shift+P is Place");
        assert_eq!(play_key(Held { alt: true, ..shift }, true, false), Some(PlayKey::Mode { here: true }));
        assert_eq!(play_key(Held { alt: true, ..plain }, true, false), None, "Alt+P is the plan tool");
        assert_eq!(play_key(plain, false, true), Some(PlayKey::Play));
        assert_eq!(play_key(shift, false, true), Some(PlayKey::Stop));
        for blocked in [Held { popup: true, ..plain }, Held { typing: true, ..plain }, Held { cmd: true, ..plain }] {
            assert_eq!(play_key(blocked, true, false), None, "{blocked:?}");
            assert_eq!(play_key(blocked, false, true), None, "{blocked:?}");
            assert_eq!(play_key(Held { shift: true, ..blocked }, false, true), None, "{blocked:?}");
        }
    }
}
