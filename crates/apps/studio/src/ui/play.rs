//! The Game panel and the controls shared with the bar and Game menu.

mod toasts;
mod vr_bench;
mod vr_scene;

use std::path::PathBuf;

use agent_proto::debug::View;
use dear_imgui_rs::{Key, Ui, WindowKey};

use crate::app::App;
use crate::app::world::Source;
use crate::play::camera;
use crate::play::mode::Mode;
use crate::play::pair::Request;
use crate::play::{self, LinkState, LinkView, Play, Spawn, launch, phase_label};
use crate::app::panel_state::Panel;
use crate::ui::states;
use crate::theme::{self, icon};
use crate::viewport::{Gpu, ViewportView};

use super::game_view::GameViewUi;

pub(super) const LINK_POPUP: &str = "##game-link-popup";
const MODE_POPUP: &str = "Start mode";
const LEVEL_CONTROLS: &str = "level-game-controls";

/// The panel's state around [`Play`].
pub struct PlayUi {
    pub play: Play,
    step_ticks: i32,
    /// The mode picker's file box (`play::mode`).
    mode_file: String,
    pub game_view: GameViewUi,
    level_game: bool,
    preview_kind: Option<(u64, map::CacheType)>,
    campaign_walkthrough: bool,
    /// The World source last taken up from or written to `App::frame`.
    world_seen: Source,
    compare: bool,
    wipe: f32,
}

impl Default for PlayUi {
    fn default() -> Self {
        Self {
            play: Play::discovering(),
            step_ticks: 1,
            mode_file: String::new(),
            game_view: GameViewUi::default(),
            level_game: false,
            preview_kind: None,
            campaign_walkthrough: false,
            world_seen: Source::Draft,
            compare: false,
            wipe: 0.5,
        }
    }
}

impl PlayUi {
    pub fn update(&mut self, app: &mut App) {
        self.play.update(app);
    }

    /// F5 plays, Shift+F5 stops the game this editor started.
    pub fn shortcuts(&mut self, ui: &Ui) {
        if ui.io().want_text_input() || !ui.is_key_pressed_with_repeat(Key::F5, false) {
            return;
        }
        self.play.request(if ui.io().key_shift() {
            Request::Stop
        } else {
            Request::Play
        });
    }

    pub fn session_menu(&mut self, ui: &Ui, app: &mut App, view: &LinkView, clicked: bool) {
        self.link_popup(ui, app, view, clicked);
        const ASK: &str = "Playtest";
        if app.pairing.prompt.is_some() && !ui.is_popup_open(ASK) {
            ui.open_popup(ASK);
        }
        if let Some(_modal) = ui.begin_modal_popup_config(ASK).begin() {
            let Some(prompt) = app.pairing.prompt.clone() else {
                ui.close_current_popup();
                return;
            };
            let (message, yes, no, alternative) = match prompt.ask {
                play::playtest::Ask::Send => (
                    "Send your edits to this game?", "Send edits".into(), "Cancel".into(), "cancel",
                ),
                play::playtest::Ask::Load => (
                    "The game is running another map.",
                    format!("Load {} in the game", app.loaded_map().unwrap_or("map")),
                    format!("Open {} here", self.play.map().unwrap_or("map")),
                    "open",
                ),
            };
            ui.text(message);
            let choice = if ui.button(yes) {
                Some(prompt.ask.name())
            } else {
                ui.same_line();
                ui.button(no).then_some(alternative)
            };
            if let Some(choice) = choice {
                self.play.request(Request::PlayAnswer(prompt, choice.into()));
                ui.close_current_popup();
            }
        }
    }

    fn link_popup(&mut self, ui: &Ui, app: &mut App, view: &LinkView, clicked: bool) {
        // The session menu opens here in the global bar’s ID scope.
        if clicked {
            ui.open_popup(LINK_POPUP);
        }
        let Some(_popup) = ui.begin_popup(LINK_POPUP) else {
            return;
        };
        use super::controls::{MenuItem, MenuRow};
        #[derive(Clone, Copy)]
        enum Session {
            Bench,
            Patches,
            Stop,
            Pause,
            Resume,
            Step,
            Aim,
        }
        let held = app.pairing.held;
        let mut rows: Vec<MenuRow<Session>> = Vec::new();
        if view.paired {
            rows.push(
                MenuItem::new(Session::Bench, "session-bench", icon::COG, "Open the Engine bench", "The game's render passes and frame timing")
                    .row(),
            );
        }
        if let Some(summary) = view.issue_summary() {
            rows.push(
                MenuItem::new(Session::Patches, "session-patches", icon::ALERT, format!("Show patches: {summary}"), "The edits the game has not taken yet")
                    .row(),
            );
        }
        if view.can_stop {
            let (title, explain) = if held {
                ("Stop preview", "Let go of the held preview and stop the game")
            } else {
                ("End test", "Stop the game and go back to editing")
            };
            rows.push(MenuItem::new(Session::Stop, "session-stop", icon::STOP, title, explain).row());
        }
        if !held && view.controls.can_toggle_pause(view.paused) {
            rows.push(if view.paused {
                MenuItem::new(Session::Resume, "session-resume", icon::PLAY, "Resume test", "Let the game run on from here").row()
            } else {
                MenuItem::new(Session::Pause, "session-pause", icon::FOCUS, "Pause test", "Freeze the game to look around and edit").row()
            });
        }
        if !held && view.paused && view.controls.step.is_none() {
            rows.push(
                MenuItem::new(Session::Step, "session-step", icon::SKIP_FORWARD, "Step simulation", "Run a few ticks, then pause again").row(),
            );
        }
        if view.paired {
            if !rows.is_empty() {
                rows.push(MenuRow::Rule);
            }
            let can_aim = crate::play::Play::can_aim_select(app);
            rows.push(
                MenuItem::new(Session::Aim, "session-aim", icon::CROSSHAIR, "Select what the player aims at", "A click in the game picks what the crosshair is on")
                    .checked(app.pairing.selection.enabled)
                    .off((!can_aim).then_some("Needs a live sample of the open map"))
                    .row(),
            );
        }
        match super::controls::rich_rows(ui, &rows, false) {
            Some(Session::Bench) => {
                super::frame::hop(app, crate::app::graph::Address::Other { kind: "game".into(), rest: "session".into() });
            }
            Some(Session::Patches) => {
                app.pairing.open_pending = true;
                super::open_panel(app, "patches");
            }
            Some(Session::Stop) => {
                app.pairing.input.request_release();
                self.play.request(Request::Stop);
            }
            Some(Session::Pause) => self.play.request(Request::Pause),
            Some(Session::Resume) => self.play.request(Request::Resume),
            Some(Session::Step) => self.step_by(app.pairing.inspect.step_ticks()),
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
            LinkState::Connecting | LinkState::Reconnecting { .. } if ui.button("Cancel") => {
                self.play.request(Request::Unpair);
                ui.close_current_popup();
            }
            LinkState::OtherMap { game, .. } if ui.button(format!("Open {game}")) => {
                self.play.open_game_map(app);
                ui.close_current_popup();
            }
            _ => {}
        }

        for reason in &view.unavailable {
            ui.text_wrapped(reason);
        }
    }

    pub fn edit_switch(&mut self, ui: &Ui, view: &LinkView) {
        let _disabled = ui.begin_disabled_with_cond(!view.state.can_edit());
        let on = self.play.live_edits;
        if super::controls::switch(ui, "Send edits to game", "edit-switch", on) {
            self.play.request(Request::Edit(!on));
        }
        ui.set_item_tooltip(if on {
            "Return to View mode"
        } else {
            "Send tag and placement edits to the paired game"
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

    fn start_scenario_test(&mut self, app: &mut App, walkthrough: bool, held: bool) {
        use crate::app::bsp_areas::{AreaAction, AreaMode};
        if app.areas.mode == AreaMode::Geometry {
            app.dispatch(crate::app::Action::Area(AreaAction::Mode(AreaMode::Objects)));
        }
        self.focus_level_game(app);
        app.pairing.start_failure = None;
        app.pairing.hold_next = false;
        app.pairing.view.choose(camera::Mode::Player, None);
        if walkthrough {
            self.play.request(Request::StartWalkthrough);
        } else if held {
            app.world_release();
        } else {
            self.play.request(Request::StartOwn);
        }
    }

    /// The scenario's run action's name for the level open (`Run mission`,
    /// `Start round`, `Run scenario`), as the World's bar says it.
    pub(super) fn run_label(&self) -> &'static str {
        match self.preview_kind.map(|(_, kind)| kind) {
            Some(map::CacheType::Campaign) => "Run mission",
            Some(map::CacheType::Multiplayer) => "Start round",
            _ => "Run scenario",
        }
    }

    /// The Environment tool's start (`ui::light`): the scenario's run action, a
    /// held preview released.
    pub(super) fn start_from_light(&mut self, app: &mut App) {
        let view = self.play.displayed_link(app);
        let held = app.pairing.held && view.paired && matches!(app.game_at(), crate::app::world::GameAt::Here);
        self.start_scenario_test(app, false, held);
    }

    pub(super) fn play_shortcut(&mut self, app: &mut App) {
        let view = self.play.displayed_link(app);
        let held = app.pairing.held && view.paired && matches!(app.game_at(), crate::app::world::GameAt::Here);
        let walkthrough = self.campaign_walkthrough && Play::walkthrough_available(app);
        if held || (walkthrough && !view.paired && view.own.is_none()) {
            self.start_scenario_test(app, walkthrough, held);
        } else {
            app.pairing.hold_next = false;
            self.play.request(Request::Play);
        }
    }

    /// The VR editor owns its test scene and uses the same game link as the scenario.
    pub(super) fn vr_lens(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>) {
        self.vr_scene(ui, app);
        if self.play.displayed_link(app).paired {
            self.vr(ui, gpu);
        }
    }

    #[cfg(test)]
    pub(super) fn level_game_visible(&self) -> bool {
        self.level_game
    }

    /// Keep a menu, a different level, a load or a stale frame out of the
    /// scenario canvas: the game's picture shows only from its first frame
    /// in the level (`play::world_cut`); until then the canvas keeps
    /// Studio's own frame (docs/apps/studio/game-view.md, "No loading screens").
    pub(super) fn show_engine_picture(&self, app: &App) -> bool {
        self.level_game
            && !app.game_window.popped()
            && app.areas.mode != crate::app::bsp_areas::AreaMode::Geometry
            && matches!(app.game_at(), crate::app::world::GameAt::Here)
            && self.play.displayed_link(app).paired
            && app
                .pairing
                .picture
                .as_ref()
                .and_then(|p| p.frame())
                .is_some_and(|f| self.play.world_cut.shows(f.present))
    }

    /// What the canvas says while the live view of this level is on its
    /// way in and Studio's own frame stands in for it: the one quiet line
    /// `Preparing the live view of <level>…` (`play::preparing`), or
    /// `None` when none is coming, it failed, or its picture is shown.
    pub(super) fn world_loading(&self, app: &App) -> Option<String> {
        if !self.level_game
            || app.areas.mode == crate::app::bsp_areas::AreaMode::Geometry
            || app.pairing.start_failure.is_some()
            || self.show_engine_picture(app)
        {
            return None;
        }
        let map = app.session.map_name()?;
        let view = self.play.displayed_link(app);
        let starting = view.own.as_ref().is_some_and(|own| own.level == map);
        let here = view.paired && matches!(app.game_at(), crate::app::world::GameAt::Here);
        (starting || here).then(|| play::preparing(map))
    }

    pub(super) fn preview_header(&mut self, ui: &Ui, app: &mut App, world_size: [f32; 2]) {
        let asked = app.frame.world.asked;
        if asked != self.world_seen {
            self.world_seen = asked;
            self.level_game = asked == Source::Game;
            // The live view is switched on: the one place the World starts a game.
            if self.level_game && crate::play::pair::isolated().is_none() {
                app.world_live_wanted();
                if app.pairing.hold_next {
                    app.pairing.view.choose(camera::Mode::Editor, None);
                }
            }
            // Popped out, the Game window holds the input, not the dock.
            if !self.level_game && !app.game_window.popped() {
                app.pairing.input.request_release();
            }
        }
        if app.session.map_name().is_none() {
            return;
        }
        let revision = app.session.world_rev();
        if self.preview_kind.is_none_or(|(seen, _)| seen != revision) {
            let kind = app.session.source().and_then(|source| source.open().ok())
                .map_or(map::CacheType::Unknown(u32::MAX), |source| source.header().cache_type);
            self.preview_kind = Some((revision, kind));
        }
        let [w, h] = world_size;
        self.play.world_size = Some([w.clamp(64.0, 8192.0) as u32, h.clamp(64.0, 8192.0) as u32]);
        let view = self.play.displayed_link(app);
        let on_scenario = matches!(app.game_at(), crate::app::world::GameAt::Here);
        let held = app.pairing.held && on_scenario && view.paired;
        let running = !held && on_scenario && view.can_stop
            && view.own.as_ref().is_some_and(|own| own.running);
        // A start that failed, in the editor's words (`Play::follow_open_map`
        // names a level that never opened); never retried on its own.
        let failure = app.pairing.start_failure.clone();
        let campaign = self.preview_kind.is_some_and(|(_, kind)| kind == map::CacheType::Campaign);
        let walkthrough = campaign && self.campaign_walkthrough;
        if running {
            if super::controls::ghost(ui, "End test", "end-scenario-test") {
                app.pairing.input.request_release();
                self.play.request(Request::Stop);
            }
            if app.pairing.walkthrough {
                ui.same_line();
                super::controls::readout(ui, "Campaign walkthrough", None);
            }
        } else if let Some(why) = &failure {
            super::controls::readout(ui, why, None);
            super::controls::same_line_if_fits(ui, "Start again");
            if super::controls::primary_action_off(ui, "Start again", "live-view-start-again", None) {
                app.world_live_restart();
            }
        } else {
            let label = if walkthrough {
                "Start walkthrough"
            } else {
                match self.preview_kind.map(|(_, kind)| kind) {
                    Some(map::CacheType::Campaign) => "Run mission",
                    Some(map::CacheType::Multiplayer) => "Start round",
                    _ => "Run scenario",
                }
            };
            let off = (!view.can_play && !held).then_some("Wait until the live view is ready");
            if super::controls::primary_action_off(ui, label, "run-scenario", off) {
                self.start_scenario_test(app, walkthrough, held);
            }
        }
        if !running {
            // The one switch that starts a game to look at the level; the
            // default is Studio's own render.
            let mut live = app.frame.world.asked == Source::Game;
            super::controls::same_line_if_fits(ui, "Live view (starts a game)");
            if super::controls::toggle(ui, "Live view (starts a game)", "world-live-view", &mut live) {
                app.frame.world.asked = if live { Source::Game } else { Source::Draft };
            }
        }
        if campaign && !running {
            super::controls::same_line_if_fits(ui, "Test mode");
            if let Some(_menu) = super::controls::menu(ui, "Test mode", "scenario-test-mode", "Run the mission or walk through it with AI and cinematics off") {
                if ui.selectable_config("Full mission").selected(!walkthrough).build() {
                    self.campaign_walkthrough = false;
                }
                if ui.selectable_config("Campaign walkthrough").selected(walkthrough).build() {
                    self.campaign_walkthrough = true;
                }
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
    ) {
        viewport.hide_surface();
        let view = self.play.displayed_link(app);
        if self.play.engine_offered() {
            views_switch(ui, app);
            super::controls::same_line_if_fits(ui, "Lighting · Dynamic");
        }
        lighting_menu(ui, app);
        if view.own.is_some() {
            let off = ui.begin_disabled_with_cond(app.pairing.input.captured());
            super::controls::same_line_if_fits(ui, "Camera · Editor");
            camera_picker(ui, app);
            drop(off);
            super::controls::same_line_if_fits(ui, "Take control");
            capture_toggle(ui, app);
        }
        super::controls::same_line_if_fits(ui, "Controls");
        if let Some(_popup) = super::controls::menu(ui, "Controls", LEVEL_CONTROLS, "Start, stop and the game's details") {
            let height = ui.main_viewport().work_size()[1] * 0.5;
            theme::fixed_pane(ui, "##game-controls-body", [400.0, height], || {
                self.mode_picker(ui, app);
                if view.own.as_ref().is_some_and(|own| own.editor) {
                    overlay_menu(ui, app);
                }
                self.details(ui, app, &view);
                super::controls::toggle(ui, "Compare renderers", "level-compare", &mut self.compare);
            });
        }
        let header = self.picture_header(&view);
        let wipe = (self.compare && !app.pairing.input.captured() && !self.play.vr.on())
            .then_some(&mut self.wipe);
        self.game_view.draw(ui, app, &header, gpu, viewport, wipe);
        if let Some(armed) = viewport.tool_hint() && ui.is_window_hovered() {
            *hint = Some(armed);
        }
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
        bots_picker(ui, &mut self.play);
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
        if ui.button(format!("{}##start mode", mode.label())) {
            ui.open_popup(MODE_POPUP);
        }
        ui.set_item_tooltip("What the game starts in: a game type, script, variant file or Firefight");
        let Some(_modal) = ui.begin_modal_popup_config(MODE_POPUP).begin() else {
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
                if ui.selectable_config(format!("{}##{}", entry.label, entry.mode.id())).selected(entry.mode == mode).build() {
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
        let disabled = ui.begin_disabled_with_cond(path.is_empty());
        if ui.button("Use file") {
            chosen = Some(if path.to_ascii_lowercase().ends_with(".rules") {
                Mode::Script(path.to_owned())
            } else {
                Mode::Variant(path.into())
            });
        }
        disabled.end();
        ui.same_line();
        if ui.button("Close") {
            ui.close_current_popup();
        }
        if let Some(chosen) = chosen {
            app.pairing.modes.set(&document, chosen);
            ui.close_current_popup();
        }
    }

    /// The game's map and phase, and the link plate's state, above the picture.
    fn picture_header(&self, view: &LinkView) -> String {
        let at = self.play.status.as_ref().map(|s| &s.at);
        format!(
            "{} · {} · {}",
            at.and_then(|a| a.map.as_deref()).unwrap_or("No map yet"),
            at.map_or("", |a| phase_label(a.phase, a.paused)),
            view.text,
        )
    }

    fn session(&mut self, ui: &Ui, app: &mut App, view: &LinkView) {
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
            let mut live = app.layers.visible(scenario_edit::layers::LayerId::Live);
            if theme::checkbox(ui, "Show live objects in the viewport", &mut live) {
                let mut layers = app.layers.clone();
                layers.set(scenario_edit::layers::LayerId::Live, live);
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
            if ui.button("Open the shotgun grip") {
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
            let _disabled = ui.begin_disabled_with_cond(!self.play.grip.can_undo());
            if ui.button("Undo##grip") {
                self.play.grip_undo(app);
            }
        }
        ui.same_line();
        {
            let _disabled = ui.begin_disabled_with_cond(!self.play.grip.dirty());
            if ui.button("Save##grip") {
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

    /// Enable VR on the one game, the synthetic rig and the eyes it draws
    /// (docs/apps/studio/game-view.md, "Enable VR").
    fn vr(&mut self, ui: &Ui, gpu: &mut Gpu<'_>) {
        use play::pair::Request as R;
        use play::vr::VrOp;
        let on = self.play.vr.on();
        let busy = self.play.vr.busy();
        {
            let _off = ui.begin_disabled_with_cond(busy);
            if on {
                if ui.button("Disable VR##vr") {
                    self.play.request(R::Vr(VrOp::Disable));
                }
            } else if ui.button("Enable VR##vr") {
                self.play.request(R::Vr(VrOp::Enable { lan: false }));
            }
        }
        if let Some(s) = &self.play.vr.status {
            let held = if s.pose_held { "pose held" } else { "no pose" };
            ui.text_disabled(format!(
                "{} · port {} · {} · process {}",
                if s.on { "On" } else { "Off" },
                s.port.map_or("-".into(), |p| p.to_string()),
                held,
                s.pid
            ));
        }
        if !self.play.vr.usb.is_empty() {
            ui.text_disabled(&self.play.vr.usb);
        }
        if !self.play.vr.line.is_empty() {
            if self.play.vr.error {
                ui.text_colored(theme::WARN, &self.play.vr.line);
            } else {
                ui.text(&self.play.vr.line);
            }
        }
        if !on {
            return;
        }
        let mut pose = self.play.vr.pose;
        let mut changed = false;
        for (label, v, lo, hi) in [
            ("Head yaw (deg)##vr-yaw", &mut pose.yaw_deg, -180.0, 180.0),
            ("Head pitch (deg)##vr-pitch", &mut pose.pitch_deg, -80.0, 80.0),
            ("Head height (m)##vr-h", &mut pose.head[1], 0.2, 2.2),
        ] {
            ui.set_next_item_width(220.0);
            changed |= ui.slider_config(label, lo, hi).build(v);
        }
        changed |= theme::checkbox(ui, "Hands##vr-hands", &mut pose.hands);
        if changed {
            self.play.vr.pose = pose;
        }
        if ui.button("Send pose##vr") {
            self.play.request(R::Vr(VrOp::Pose {
                yaw_deg: pose.yaw_deg,
                pitch_deg: pose.pitch_deg,
                head: pose.head,
                hands: pose.hands,
            }));
        }
        ui.same_line();
        self.vr_screenshot(ui);
        self.vr_replay(ui);
        if let Some(shot) = self.play.vr.shot.as_ref()
            && let Some(tex) = self.game_view.vr_shot(shot, gpu)
        {
            let across = ui.content_region_avail()[0].max(64.0);
            let [w, h] = shot.size;
            ui.image(tex, [across, across * h as f32 / w.max(1) as f32]);
            ui.text_disabled(format!("{} {}x{}", shot.view, w, h));
            if super::controls::action(ui, "Reveal in Finder", "vr-shot-reveal") {
                self.play.vr.reveal_shot();
            }
            ui.same_line();
            if super::controls::action(ui, "Copy", "vr-shot-copy") {
                self.play.vr.copy_shot();
            }
        }
    }

    /// The Screenshot menu: a wide shot from the head's centre eye (a
    /// fisheye by default, one picture, no lens split) or the eyes as the
    /// headset draws them, and the wide shot's settings, which are kept.
    /// F12 takes a wide shot while the VR section's window has focus
    /// (docs/apps/studio/game-view.md, "Enable VR").
    fn vr_screenshot(&mut self, ui: &Ui) {
        use agent_proto_vr::Projection;
        use dear_imgui_rs::{FocusedFlags, MouseButton};
        use play::pair::Request as R;
        use play::vr::VrOp;
        let busy = self.play.vr.busy();
        let mut wide = self.play.vr.wide();
        let mut take_wide = !busy
            && !ui.io().want_text_input()
            && ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS)
            && ui.is_key_pressed_with_repeat(Key::F12, false);
        let mut eyes = None;
        {
            let _off = ui.begin_disabled_with_cond(busy);
            let menu = super::controls::menu(ui, "Screenshot", "vr-shot", "Take a picture of what the game draws for the headset (F12: a wide shot)");
            if let Some(_menu) = menu {
                take_wide |= ui.selectable(format!("Wide shot ({})##vr-shot-wide", wide.projection.name()));
                for (label, view) in [("Eyes", "eyes"), ("Left", "left"), ("Right", "right")] {
                    if ui.selectable(format!("{label}##vr-shot-{view}")) {
                        eyes = Some(view);
                    }
                }
                ui.separator();
                ui.text_disabled("Wide shot settings");
                ui.set_next_item_width(220.0);
                ui.slider_config("Field of view (deg)##vr-wide-fov", 90.0, wide.projection.max_fov_deg()).build(&mut wide.fov_deg);
                if let Some(_combo) = theme::combo(ui, "Projection", wide.projection.name(), 160.0) {
                    for p in Projection::ALL {
                        if ui.selectable_config(p.name()).selected(p == wide.projection).build() {
                            wide.projection = p;
                        }
                    }
                }
                let size = format!("{} x {}", wide.size[0], wide.size[1]);
                if let Some(_combo) = theme::combo(ui, "Size", &size, 160.0) {
                    for s in play::vr::WIDE_SIZES {
                        if ui.selectable_config(format!("{} x {}", s[0], s[1])).selected(s == wide.size).build() {
                            wide.size = s;
                        }
                    }
                }
                theme::checkbox(ui, "Level horizon##vr-wide-level", &mut wide.level);
                theme::checkbox(ui, "HUD in the picture##vr-wide-hud", &mut wide.hud);
            }
        }
        self.play.vr.set_wide(wide);
        if !ui.is_mouse_down(MouseButton::Left) {
            self.play.vr.flush_wide();
        }
        if take_wide {
            let settings = self.play.vr.wide();
            self.play.request(R::Vr(VrOp::CaptureWide(settings)));
        } else if let Some(view) = eyes {
            self.play.request(R::Vr(VrOp::Capture(view.into())));
        }
    }

    /// The owner's headset motion replayed through the game's pose path
    /// (docs/apps/studio/game-view.md, "Enable VR"): a recordings picker
    /// and a Replay action on Studio's own game.
    fn vr_replay(&mut self, ui: &Ui) {
        use play::pair::Request as R;
        use play::vr::VrOp;
        let picked = self.play.vr.picked.clone();
        let label = picked.as_deref().unwrap_or("Recordings");
        if super::controls::picker(ui, label, "vr-recordings") {
            self.play.request(R::Vr(VrOp::Recordings));
            ui.open_popup("vr-recordings-list");
        }
        if let Some(_popup) = ui.begin_popup("vr-recordings-list") {
            if self.play.vr.recordings.is_empty() {
                super::controls::readout(ui, "No recordings yet", None);
            }
            for f in self.play.vr.recordings.clone() {
                let line = format!("{}  {:.0} s  {} samples", f.name, f.span_s, f.samples);
                if ui
                    .selectable_config(format!("{line}##{}", f.name))
                    .selected(picked.as_deref() == Some(f.name.as_str()))
                    .build()
                {
                    self.play.vr.picked = Some(f.name);
                }
            }
        }
        ui.same_line();
        let off = match &picked {
            None => Some("Pick a recording first"),
            Some(_) if self.play.vr.busy() => Some("Waiting for the game"),
            _ => None,
        };
        if super::controls::action_off(ui, "Replay", "vr-replay", off)
            && let Some(file) = picked
        {
            self.play.request(R::Vr(VrOp::Replay(file)));
        }
        ui.same_line();
        if super::controls::action(ui, "Stop replay", "vr-replay-stop") {
            self.play.request(R::Vr(VrOp::ReplayStop));
        }
        if let Some(r) = &self.play.vr.replay {
            super::controls::readout(
                ui,
                &format!(
                    "Aim error: mean {:.2} deg, max {:.2} deg over {} ticks",
                    r.aim.mean_deg, r.aim.max_deg, r.aim.n
                ),
                None,
            );
        }
    }

    fn player(&mut self, ui: &Ui, app: &mut App, view: &LinkView) {
        if view.paired {
            if ui.button(format!("{} Go to player", icon::CROSSHAIR)) {
                self.play.go_to_player(app);
            }
            ui.same_line();
            if ui.button(format!("{} Teleport player here", icon::MOVE)) {
                self.play.teleport_to_camera(app);
            }
            ui.set_item_tooltip("Move to the ground under the camera focus, or under the cursor (T)");
        }
        if let Some(_combo) = theme::combo(ui, "Spawn", &self.play.spawn_choice(app).label(), 180.0) {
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

    fn advanced(&mut self, ui: &Ui, _app: &mut App) {
        let p = &mut self.play;
        let found = launch::find_h2(Some(PathBuf::from(p.h2_path.trim())).as_deref());
        ui.set_next_item_width(-1.0);
        ui.input_text("##h2-binary", &mut p.h2_path)
            .hint(found.map_or_else(
                || "h2 binary".into(),
                |path| format!("h2: {}", path.display()),
            ))
            .build();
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

    /// T over the viewport teleports the player to the point under the cursor.
    pub fn overlay(&mut self, ui: &Ui, app: &mut App, rect: Option<[f32; 4]>) {
        let Some([x, y, w, h]) = rect else { return };
        if let Some(text) = self.world_loading(app) {
            toasts::loading(ui, [x, y, w, h], &text);
        }
        toasts::draw(ui, &self.play, [x, y, w, h]);
        let view = self.play.displayed_link(app);
        if matches!(
            view.state,
            LinkState::Editing { .. } | LinkState::Blocked { .. }
        ) && w > theme::LIVE_FRAME
            && h > theme::LIVE_FRAME
        {
            let inset = theme::LIVE_FRAME * 0.5;
            ui.get_window_draw_list()
                .add_rect(
                    [x + inset, y + inset],
                    [x + w - inset, y + h - inset],
                    theme::link_colour(view.tone),
                )
                .thickness(theme::LIVE_FRAME)
                .build();
        }
        let p = &self.play;
        if !p.is_paired() {
            return;
        }
        let m = ui.io().mouse_pos();
        let inside = m[0] >= x && m[0] < x + w && m[1] >= y && m[1] < y + h;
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
}

/// The Play toggle: the panel takes the keyboard, mouse and gamepad for the
/// own game, or gives them back (`play::input`). Escape releases too.
fn capture_toggle(ui: &Ui, app: &mut App) {
    let input = &mut app.pairing.input;
    if input.captured() {
        if ui.button("Release") {
            input.request_release();
        }
        ui.set_item_tooltip("Escape also releases the keyboard, mouse and gamepad to Studio");
    } else {
        if ui.button("Take control###play-capture") {
            input.request_capture();
        }
        ui.set_item_tooltip("Play from this panel: the keyboard, mouse and gamepad go to the game");
    }
}

/// The own game's bots: how many Clankers it starts with and how well they
/// play, each picked from a list (`Play::bots`, `h2 play --editor --bots N`).
/// The choice applies at the next start; `bots.add` and `bots.remove`
/// change a running game's.
fn bots_picker(ui: &Ui, play: &mut Play) {
    use boot::editor_bots::{Difficulty, Request};
    let count = play.bots.map_or(0, |b| b.count);
    let difficulty = play.bots.map_or(Difficulty::default(), |b| b.difficulty);
    let shown = |n: u8| if n == 0 { "None".to_owned() } else { n.to_string() };
    if let Some(_combo) = theme::combo(ui, "Bots", &shown(count).as_str(), 124.0) {
        for n in 0..=15u8 {
            if ui.selectable_config(shown(n).as_str()).selected(n == count).build() {
                play.bots = Request::new(n, difficulty).ok();
            }
        }
    }
    ui.set_item_tooltip("Bots in the own game, from its next start");
    states::help(
        ui,
        "play-bots",
        "With bots, the level is hosted as a System Link lobby on this Mac only, with no player \
         of your own. Watch it with the Free or Editor camera.",
    );
    if count == 0 {
        return;
    }
    if let Some(_combo) = theme::combo(ui, "Difficulty##bots", &difficulty.label(), 124.0) {
        for d in Difficulty::ALL {
            if ui.selectable_config(d.label()).selected(d == difficulty).build() {
                play.bots = Request::new(count, d).ok();
            }
        }
    }
    ui.set_item_tooltip("How well the bots play; Mixed is Normal, Heroic and Easy in turn");
}

/// Inspection views for the same picture. `render.mode` updates the game
/// through `Play::engine_pump` (docs/apps/studio/inspect.md, "Views").
fn views_switch(ui: &Ui, app: &mut App) {
    use crate::play::engine::{Ask, PROJECTIONS};
    let mode = app.pairing.engine.mode.as_deref().unwrap_or("lit");
    let label = if mode == "lit" { "Render mode".to_owned() } else { format!("Render mode · {}", mode.replace('_', " ")) };
    let Some(_list) = super::controls::menu(ui, &label, "world-mode", "Choose how the scenario is drawn") else { return };
    let mut pick = ui.selectable_config("Lit").selected(mode == "lit").build().then_some("lit");
    for (heading, (_, modes)) in ["Geometry", "Lighting"].into_iter().zip(PROJECTIONS) {
        ui.separator();
        ui.text_disabled(heading);
        for &name in modes {
            if ui.selectable_config(name.replace('_', " ")).selected(name == mode).build() {
                pick = Some(name);
            }
        }
    }
    if let Some(name) = pick.filter(|&name| name != mode) {
        app.pairing.engine.mode = (name != "lit").then(|| name.to_owned());
        app.pairing.engine.asks.push(Ask::Mode(name.to_owned()));
    }
}

/// The panel toolbar's camera: Player, Free or Editor (`play::camera`).
/// The Lighting menu beside the views switch: Retail, Evolved and Dynamic,
/// each with its one line; each changes the game live. The choice
/// is the session's (`Engine::choose_lighting`), applied to each game
/// Studio starts.
pub(super) fn lighting_menu(ui: &Ui, app: &mut App) {
    use crate::play::engine::Lighting;
    let chosen = app.pairing.engine.lighting;
    app.pairing.engine.dynamic_wanted |= chosen == Some(Lighting::Dynamic);
    let text = chosen.map_or("Lighting".to_owned(), |l| format!("Lighting · {}", l.label()));
    if let Some(_list) = super::controls::menu(ui, &text, "world-lighting", "What kind of lighting the game draws with") {
        for l in Lighting::ALL {
            if ui.selectable_config(l.label()).selected(chosen == Some(l)).build() {
                app.pairing.engine.choose_lighting(l);
            }
            ui.same_line();
            ui.text_disabled(l.blurb());
        }
        if let Some((line, warn)) = app.pairing.engine.dynamic_line() {
            ui.separator();
            super::controls::readout(ui, &line, warn.then_some(theme::WARN));
        }
        if chosen == Some(Lighting::Dynamic) {
            theme::section(ui, "Sun");
            sun_strip(ui, app);
        }
    }
}

/// The sun controls in the viewport's Lighting menu when the choice is
/// Dynamic (docs/apps/studio/game-view.md, "Sun"): the day as a bar of sky
/// (drag the sun for the time), the ball (drag the sun round for its yaw
/// and pitch), the strength, the sweep and its speed, and Reset. Each
/// change is left on `Engine::sun`; the pump sends one `render.sun` a
/// frame.
pub(super) fn sun_strip(ui: &Ui, app: &mut App) {
    use super::controls::{self, Mark, ToolItem};
    use crate::play::sun::{DAYS, PITCH_MIN, SCALE_MAX};
    use crate::theme::tool_glyph::ToolGlyph;
    let sun = &mut app.pairing.engine.sun;
    let mut time = sun.time;
    if controls::sky_bar(ui, "sun-time", &mut time, [260.0, 44.0]) {
        sun.set_time(time);
    }
    let (mut yaw, mut pitch) = (sun.yaw.rem_euclid(360.0), sun.pitch);
    if controls::direction_ball(ui, "sun-ball", &mut yaw, &mut pitch, 84.0, PITCH_MIN) {
        sun.set_yaw(yaw);
        sun.set_pitch(pitch);
    }
    ui.same_line();
    ui.group(|| {
        let mut scale = sun.scale;
        let bar = theme::ValueBar { label: "Strength", lo: 0.0, hi: SCALE_MAX, decimals: 2, unit: "" };
        if controls::value_bar(ui, "sun-strength", &mut scale, 160.0, bar) {
            sun.set_scale(scale);
        }
        let mut sweeping = sun.sweeping;
        if controls::icon_toggle(ui, Mark::Drawn(ToolGlyph::Sweep), "sun-sweep", "Run the day round and round", &mut sweeping) {
            sun.set_sweeping(sweeping);
        }
        ui.same_line();
        let names: Vec<&str> = DAYS.iter().map(|(label, _)| *label).collect();
        let listed = sun.day.min(DAYS.len() - 1);
        let mut day = if sun.day_seconds() == DAYS[listed].1 { listed } else { usize::MAX };
        if theme::segmented(ui, "sun-day", &names, &mut day) {
            sun.choose_day(day);
        }
        ui.set_item_tooltip("How long the sweep takes for one day");
        let back = ToolItem::new(Mark::Font(theme::icon::UNDO), "sun-reset", "Back to the sky tag's own sun");
        if controls::icon_tool(ui, &back) {
            sun.reset();
        }
    });
}

fn camera_picker(ui: &Ui, app: &mut App) {
    let mode = app.pairing.view.mode();
    if let Some(_combo) = theme::combo(ui, "##Game camera", &mode.label(), 124.0) {
        for choice in camera::Mode::ALL {
            if ui.selectable_config(choice.label()).selected(choice == mode).build() {
                app.pairing.view.choose(choice, None);
            }
        }
    }
    ui.set_item_tooltip("Player: the game's view. Free: placed at the viewport's eye. Editor: follows it");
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
    pub fn patches_window(&mut self, ui: &Ui, app: &mut App, key: &WindowKey) {
        use crate::play::Apply;
        let p = &mut self.play;
        let mut action = None;
        if std::mem::take(&mut app.pairing.open_pending) {
            app.frame.drawer = Some(crate::app::frame::Drawer::Jobs);
        }
        super::frame::pane(ui.window(key), dear_imgui_rs::WindowFlags::empty()).build(|| {
            super::patches::section(ui, app);
            if !app.pairing.journal.is_empty() {
                ui.separator_with_text("Already in the game");
                for c in &app.pairing.journal {
                    ui.text(format!("{}  {}  {}", c["tag"], c["path"], c["holds"]));
                }
                if ui.button("Adopt game baseline") {
                    action = Some(Apply::Adopt);
                }
                ui.same_line();
                if ui.button("Revert game journal") {
                    action = Some(Apply::Revert);
                }
            }
            if let Some(scope) = app.pairing.peer_confirmation {
                if ui.button(format!(
                    "Confirm edits visible only on this host ({} other machines)",
                    scope.peers - 1
                )) {
                    action = Some(Apply::Confirm(scope));
                }
            }
            let move_refusal = p.refused_move_at(std::time::Instant::now());
            // The commands come before the rows they act on.
            if !app.pairing.pending.is_empty() {
                let has_reload = app
                    .pairing
                    .pending
                    .sorted()
                    .any(crate::play::tag_sync::Effect::is_reload);
                if let Some(why) = p.edits_blocked(app) {
                    states::stale_line(ui, &format!("Not sent yet: {why}"));
                }
                if ui.button("Send") {
                    action = Some(Apply::Send);
                }
                if has_reload {
                    ui.same_line();
                    if ui.button("Reload map") {
                        action = Some(Apply::Reload);
                    }
                }
            }
            if (p.can_respawn() || p.can_respawn_definitions(app)) && ui.button("Respawn now") {
                action = Some(Apply::Respawn);
            }
            if let Some(why) = move_refusal {
                states::failed(ui, "The player was not moved", why);
            }
            // Grouped under the effect sentences.
            let mut heading = "";
            for r in app.pairing.pending.sorted() {
                let effect = crate::play::tag_sync::Effect::of_row(r);
                let next = effect.map_or("Waiting.", |e| e.sentence());
                if heading != next {
                    ui.separator_with_text(next);
                    heading = next;
                }
                ui.text_wrapped(format!(
                    "{} · {}",
                    r["label"].as_str().or(r["path"].as_str()).unwrap_or("?"),
                    r["why"].as_str().unwrap_or("")
                ));
                if r["conflict"] == true && r["resolvable"] != false
                    && crate::play::tag_sync::check_conflict_path(&app.tags, r).is_ok()
                    && let Some(at) = r["at"].as_u64()
                {
                    let _id = ui.push_id(at as usize);
                    if ui.button("Take the game's value") {
                        action = Some(Apply::Take(at as u32));
                    }
                    ui.same_line();
                    if ui.button("Overwrite") {
                        action = Some(Apply::Overwrite(at as u32));
                    }
                }
            }
            if app.pairing.pending.is_empty()
                && move_refusal.is_none()
                && !matches!(app.panel_state(Panel::Patches), crate::app::panel_state::State::Empty(_))
            {
                states::panel(ui, app, Panel::Patches);
            }
        });
        const LEAVE: &str = "Unpair from the game?";
        if app.pairing.leaving && !ui.is_popup_open(LEAVE) {
            ui.open_popup(LEAVE);
        }
        if let Some(_modal) = ui.begin_modal_popup_config(LEAVE).begin() {
            if ui.button("Keep the game as it is") {
                action = Some(Apply::Keep);
            }
            if ui.button("Restore journalled fields") {
                action = Some(Apply::Restore);
            }
            if action.is_some() || !app.pairing.leaving {
                ui.close_current_popup();
            }
        }
        if let Some(action) = action {
            p.request(Request::Apply(action));
        }
    }
}
