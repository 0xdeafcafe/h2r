//! The Game panel and the controls shared with the bar and Game menu.

mod toasts;
mod vr_bench;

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

const LINK_POPUP: &str = "##game-link-popup";
const MODE_POPUP: &str = "Start mode";
const LEVEL_CONTROLS: &str = "level-game-controls";

/// Why **Pop out** is off: one OS window a panel is Dear ImGui's
/// multi-viewport mode, and `lib.rs` turns on docking only.
const POP_OUT_WHY: &str = "Needs one OS window a panel (Dear ImGui viewports), which this build does not turn on";

/// The Game view's **Pop out** menu item, disabled with its reason
/// beside it (docs/apps/studio/studio-redesign.md, "The shell").
pub(super) fn pop_out_item(ui: &Ui) {
    let off = ui.begin_disabled_with_cond(true);
    ui.menu_item("Pop out");
    drop(off);
    ui.text_disabled("  Needs viewports, not enabled");
    ui.set_item_tooltip(POP_OUT_WHY);
}

/// The panel's state around [`Play`].
pub struct PlayUi {
    pub play: Play,
    step_ticks: i32,
    /// The mode picker's file box (`play::mode`).
    mode_file: String,
    pub game_view: GameViewUi,
    level_game: bool,
    /// Paused by `live_pause`, so resumed by it.
    live_paused: bool,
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
            live_paused: false,
            world_seen: Source::Game,
            compare: false,
            wipe: 0.5,
        }
    }
}

impl PlayUi {
    pub fn update(&mut self, app: &mut App) {
        self.live_pause(app);
        self.play.update(app);
    }

    /// The game Studio started for the World's Live runs only while the
    /// World is on Live: off it, the game is paused, and resumed on return
    /// (docs/apps/studio/game-view.md, "The one session"). A game started
    /// any other way is never paused for this.
    fn live_pause(&mut self, app: &App) {
        let view = app.pairing.link.clone();
        let running = view
            .as_ref()
            .is_some_and(|l| l.own.as_ref().is_some_and(|o| o.running && o.editor));
        if app.pairing.auto_live.is_none() || !running {
            self.live_paused = false;
            return;
        }
        let paused = view.is_some_and(|l| l.paused);
        if !self.level_game && !self.live_paused && !paused {
            self.live_paused = true;
            self.play.request(Request::Pause);
        } else if self.level_game && self.live_paused {
            self.live_paused = false;
            if paused {
                self.play.request(Request::Resume);
            }
        }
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

    pub fn bar_pill(&mut self, ui: &Ui, app: &mut App, view: &LinkView, clicked: bool) {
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
        // The pill is a menu (docs/apps/studio/frame.md, "Controls"): a
        // click opens this list, never acts by itself.
        if clicked {
            ui.open_popup(LINK_POPUP);
        }
        let Some(_popup) = ui.begin_popup(LINK_POPUP) else {
            return;
        };
        if view.paired && ui.menu_item("Open the Engine bench") {
            super::frame::hop(app, crate::app::graph::Address::Other { kind: "game".into(), rest: "session".into() });
            ui.close_current_popup();
        }
        if let Some(summary) = view.issue_summary()
            && ui.menu_item(format!("Show patches: {summary}"))
        {
            app.pairing.open_pending = true;
            super::open_panel(app, "patches");
            ui.close_current_popup();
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
        if super::controls::switch(ui, "Edit", "edit-switch", on) {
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
    pub(super) fn focus_level_game(&mut self, app: &mut App) {
        self.level_game = true;
        app.frame.world.asked = Source::Game;
        self.world_seen = Source::Game;
    }

    /// The VR poses lens of a weapon's Bench: enable VR on the one game,
    /// the synthetic rig and the eyes (docs/apps/studio/game-view.md,
    /// "Enable VR"), the game's picture in Here.
    pub(super) fn vr_lens(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>) {
        if !self.level_game {
            self.focus_level_game(app);
        }
        if self.play.displayed_link(app).paired {
            self.vr(ui, gpu);
        } else {
            ui.text_wrapped("Start a game (the game pill) to send poses and capture the VR eyes.");
        }
    }

    pub(super) fn level_game_visible(&self) -> bool {
        self.level_game
    }

    /// The head of Here's World view: **Game** or **Draft**
    /// (docs/apps/studio/frame.md, "One World"), and why the Draft shows
    /// when the game is not on this level. A source `world.source` set is
    /// taken up here.
    pub(super) fn level_view_switch(&mut self, ui: &Ui, app: &mut App) {
        let asked = app.frame.world.asked;
        if asked != self.world_seen {
            self.world_seen = asked;
            self.level_game = asked == Source::Game;
        }
        let shown = usize::from(!self.level_game);
        match super::controls::segmented(ui, &["Game", "Draft"], "world-source", shown) {
            Some(0) => self.focus_level_game(app),
            Some(_) => {
                self.level_game = false;
                app.frame.world.asked = Source::Draft;
                self.world_seen = Source::Draft;
                app.pairing.input.request_release();
            }
            None => {}
        }
        if self.level_game && self.play.engine_offered() {
            ui.same_line();
            views_switch(ui, app);
        }
        if self.level_game {
            ui.same_line();
            lighting_menu(ui, app);
        }
        if self.level_game && app.pairing.engine.lighting == Some(crate::play::engine::Lighting::Dynamic) {
            sun_strip(ui, app);
        }
        if self.level_game
            && let Some(why) = app.world_shown().why
        {
            ui.same_line();
            ui.text_disabled(why);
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
        // Live with no game starts one into this level, at this view's size.
        let [w, h] = ui.content_region_avail();
        self.play.world_size = Some([w.clamp(64.0, 8192.0) as u32, h.clamp(64.0, 8192.0) as u32]);
        app.world_live_wanted();
        let view = self.play.displayed_link(app);
        if !view.paired {
            self.start_bar(ui, app, &view);
        }
        if let Some(own) = &view.own {
            let off = ui.begin_disabled_with_cond(app.pairing.input.captured());
            camera_picker(ui, app);
            drop(off);
            ui.same_line();
            capture_toggle(ui, app);
            if own.editor {
                ui.same_line();
                overlay_menu(ui, app);
            }
        }
        ui.same_line();
        if let Some(_popup) = super::controls::menu(ui, "Controls", LEVEL_CONTROLS, "Start, stop and the game's details") {
            let height = ui.main_viewport().work_size()[1] * 0.5;
            theme::fixed_pane(ui, "##game-controls-body", [400.0, height], || {
                if view.paired {
                    self.start_bar(ui, app, &view);
                }
                self.details(ui, app, &view);
            });
        }
        if view.paired {
            ui.same_line();
            let vr = self.play.vr.on();
            let off = ui.begin_disabled_with_cond(app.pairing.input.captured() || vr);
            super::controls::toggle(ui, "Compare", "level-compare", &mut self.compare);
            drop(off);
            let compare_hint = if vr {
                "Disable VR to compare a single game view"
            } else if app.pairing.input.captured() {
                "Release game input to use the wipe"
            } else {
                "Wipe between the level viewport and a matching game frame"
            };
            ui.set_item_tooltip(compare_hint);
            let header = self.picture_header(&view);
            let wipe = (self.compare && !app.pairing.input.captured() && !vr)
                .then_some(&mut self.wipe);
            self.game_view.draw(ui, app, &header, gpu, viewport, hint, wipe);
        } else {
            states::panel(ui, app, Panel::Game);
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
    fn start_bar(&mut self, ui: &Ui, app: &mut App, view: &LinkView) {
        let Some(document) = app.session.map_name().map(str::to_owned) else {
            return;
        };
        let mode = app.pairing.modes.get(&document);
        let enabled = ui.begin_disabled_with_cond(!view.can_play);
        if ui.button("Start") {
            self.play.request(Request::StartOwn);
        }
        enabled.end();
        ui.set_item_tooltip("Start Studio's own game on the open map in the mode beside it");
        ui.same_line();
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
            if ui.checkbox("Show live objects in the viewport", &mut live) {
                let mut layers = app.layers.clone();
                layers.set(scenario_edit::layers::LayerId::Live, live);
                app.dispatch(crate::app::Action::SetLayers(layers));
            }
            ui.checkbox("Latest (no interpolation)", &mut app.pairing.latest);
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
        changed |= ui.checkbox("Hands##vr-hands", &mut pose.hands);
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
        for view in ["eyes", "left", "right"] {
            ui.same_line();
            if ui.button(format!("Capture {view}##vr-{view}")) {
                self.play.request(R::Vr(VrOp::Capture(view.into())));
            }
        }
        self.vr_replay(ui);
        if let Some(shot) = self.play.vr.shot.as_ref()
            && let Some(tex) = self.game_view.vr_shot(shot, gpu)
        {
            let wide = ui.content_region_avail()[0].max(64.0);
            let [w, h] = shot.size;
            ui.image(tex, [wide, wide * h as f32 / w.max(1) as f32]);
            ui.text_disabled(format!("{} {}x{}", shot.view, w, h));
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
        ui.set_next_item_width(180.0);
        if let Some(_combo) = ui.begin_combo("Spawn", self.play.spawn_choice(app).label()) {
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
        if ui.button("Play") {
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
    ui.set_next_item_width(124.0);
    if let Some(_combo) = ui.begin_combo("Bots", shown(count).as_str()) {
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
    ui.set_next_item_width(124.0);
    if let Some(_combo) = ui.begin_combo("Difficulty##bots", difficulty.label()) {
        for d in Difficulty::ALL {
            if ui.selectable_config(d.label()).selected(d == difficulty).build() {
                play.bots = Request::new(count, d).ok();
            }
        }
    }
    ui.set_item_tooltip("How well the bots play; Mixed is Normal, Heroic and Easy in turn");
}

/// The panel toolbar's camera: Player, Free or Editor (`play::camera`).
/// The World's projection of the game's picture: `Preview | Lighting & art
/// | Full` as one segmented control, and under a projection with a fold of
/// modes the menu of them (docs/apps/studio/inspect.md, "Views"). Picking a
/// projection draws its base mode, a row of the fold another; the game gets
/// `render.mode` once a frame (`Play::engine_pump`).
fn views_switch(ui: &Ui, app: &mut App) {
    use crate::play::engine::{Ask, PROJECTIONS, projection_of};
    let mode = app.pairing.engine.mode.clone().unwrap_or_else(|| "lit".to_owned());
    let shown = projection_of(&mode);
    let labels: Vec<&str> = PROJECTIONS.iter().map(|(label, _)| *label).collect();
    let mut pick: Option<String> = None;
    if let Some(i) = super::controls::segmented(ui, &labels, "world-projection", shown) {
        // Full runs the level the game booted held on, whether or not it
        // was the projection shown.
        if PROJECTIONS[i].0 == "Full" {
            app.world_release();
        }
        if i != shown {
            pick = Some(PROJECTIONS[i].1[0].to_owned());
        }
    }
    let fold = PROJECTIONS[shown].1;
    if fold.len() > 1 {
        ui.same_line();
        if let Some(_list) = super::controls::menu(ui, &mode.replace('_', " "), "world-mode", "The modes of this projection") {
            for name in fold {
                if ui.selectable_config(name.replace('_', " ")).selected(*name == mode).build() {
                    pick = Some((*name).to_owned());
                }
            }
        }
    }
    if let Some(name) = pick {
        app.pairing.engine.mode = (name != "lit").then(|| name.clone());
        app.pairing.engine.asks.push(Ask::Mode(name));
    }
}

/// The Lighting menu beside the views switch: Retail, Vibey and Dynamic,
/// each with its one line; each changes the game live. The choice
/// is the session's (`Engine::choose_lighting`), applied to each game
/// Studio starts.
fn lighting_menu(ui: &Ui, app: &mut App) {
    use crate::play::engine::Lighting;
    let chosen = app.pairing.engine.lighting;
    let text = chosen.map_or("Lighting".to_owned(), |l| format!("Lighting: {}", l.label()));
    if let Some(_list) = super::controls::menu(ui, &text, "world-lighting", "What kind of lighting the game draws with") {
        for l in Lighting::ALL {
            if ui.selectable_config(l.label()).selected(chosen == Some(l)).build() {
                app.pairing.engine.choose_lighting(l);
            }
            ui.same_line();
            ui.text_disabled(l.blurb());
        }
    }
}

/// The Sun strip under the head, drawn while the Lighting choice is
/// Dynamic (docs/apps/studio/game-view.md, "Sun"): the time of day, a sweep
/// and its speed, the yaw, pitch and strength, and Reset. Each change is
/// left on `Engine::sun`; the pump sends one `render.sun` a frame.
fn sun_strip(ui: &Ui, app: &mut App) {
    use crate::play::sun::{DAYS, PITCH_MAX, PITCH_MIN, SCALE_MAX};
    let sun = &mut app.pairing.engine.sun;
    ui.text_disabled("Sun, time");
    ui.same_line();
    ui.set_next_item_width(120.0);
    let mut time = sun.time;
    if ui.slider_f32("##sun-time", &mut time, 0.0, 1.0) {
        sun.set_time(time);
    }
    ui.set_item_tooltip("Time of day: the sun rises at the left, is highest in the middle and sets at the right");
    ui.same_line();
    if super::controls::switch(ui, "Sweep", "sun-sweep", sun.sweeping) {
        let on = !sun.sweeping;
        sun.set_sweeping(on);
    }
    ui.set_item_tooltip("Run the day round and round");
    ui.same_line();
    let day = if sun.day_seconds() == DAYS[sun.day.min(DAYS.len() - 1)].1 {
        DAYS[sun.day.min(DAYS.len() - 1)].0.to_owned()
    } else {
        format!("{} s", sun.day_seconds())
    };
    if let Some(_list) = super::controls::menu(ui, &format!("A day: {day}"), "sun-day", "How long the sweep takes for one day") {
        let chosen = sun.day;
        for (i, (label, _)) in DAYS.iter().enumerate() {
            if ui.selectable_config(label).selected(i == chosen).build() {
                sun.choose_day(i);
            }
        }
    }
    ui.same_line();
    ui.text_disabled("Yaw deg");
    ui.same_line();
    ui.set_next_item_width(100.0);
    let mut yaw = sun.yaw;
    if ui.slider_f32("##sun-yaw", &mut yaw, -180.0, 360.0) {
        sun.set_yaw(yaw);
    }
    ui.same_line();
    ui.text_disabled("Pitch deg");
    ui.same_line();
    ui.set_next_item_width(100.0);
    let mut pitch = sun.pitch;
    if ui.slider_f32("##sun-pitch", &mut pitch, PITCH_MIN, PITCH_MAX) {
        sun.set_pitch(pitch);
    }
    ui.same_line();
    ui.text_disabled("Strength");
    ui.same_line();
    ui.set_next_item_width(100.0);
    let mut scale = sun.scale;
    if ui.slider_f32("##sun-strength", &mut scale, 0.0, SCALE_MAX) {
        sun.set_scale(scale);
    }
    ui.same_line();
    if super::controls::action(ui, "Reset", "sun-reset") {
        sun.reset();
    }
    ui.set_item_tooltip("Back to the sky tag's own sun");
}

fn camera_picker(ui: &Ui, app: &mut App) {
    let mode = app.pairing.view.mode();
    ui.set_next_item_width(124.0);
    if let Some(_combo) = ui.begin_combo("##Game camera", mode.label()) {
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
    ui.set_next_item_width(124.0);
    if let Some(_combo) = ui.begin_combo("##Game overlays", format!("Overlays ({count})")) {
        let mut selection = overlays.selection();
        if ui.checkbox("Selection##overlay-selection", &mut selection) {
            overlays.set_selection(selection);
        }
        ui.separator();
        for view in View::ALL {
            let mut on = overlays.is_on(view);
            if ui.checkbox(format!("{}##overlay-{}", view.label(), view.name()), &mut on) {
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
            app.frame.drawer = Some(crate::app::frame::Drawer::Patches);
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
            if app.pairing.pending.is_empty() && move_refusal.is_none() {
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
