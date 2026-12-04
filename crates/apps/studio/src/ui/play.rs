//! The Game panel and the controls shared with the bar and Game menu.

mod toasts;

use std::path::PathBuf;

use agent_proto::Endpoint;
use agent_proto::debug::View;
use dear_imgui_rs::{Key, Ui, WindowKey};

use crate::app::App;
use crate::play::camera;
use crate::play::mode::Mode;
use crate::play::pair::{Request, relation_text};
use crate::play::{self, LinkState, LinkTone, LinkView, Play, Spawn, launch, phase_label};
use crate::app::panel_state::Panel;
use crate::ui::states;
use crate::theme::{self, icon};
use crate::viewport::{Gpu, ViewportView};

use super::game_view::{GameViewUi, PictureLayout};

const LINK_POPUP: &str = "##game-link-popup";
const MODE_POPUP: &str = "Start mode";
const LEVEL_CONTROLS: &str = "##level-game-controls";
const VR_POSES: &str = "VR poses";
const TAB_MENU: &str = "##game-tab-menu";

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
    sockets: Vec<PathBuf>,
    step_ticks: i32,
    open_link_popup: bool,
    picking_game: bool,
    /// The mode picker's file box (`play::mode`).
    mode_file: String,
    pub game_view: GameViewUi,
    level_game: bool,
    level_vr_poses: bool,
    compare: bool,
    wipe: f32,
}

impl Default for PlayUi {
    fn default() -> Self {
        Self {
            play: Play::discovering(),
            sockets: launch::discover(),
            step_ticks: 1,
            open_link_popup: false,
            picking_game: false,
            mode_file: String::new(),
            game_view: GameViewUi::default(),
            level_game: false,
            level_vr_poses: false,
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

    pub(super) fn pair_with_game(&mut self, app: &App) {
        if !self.pair_offer(self.play.notice(app)) {
            self.open_link_popup = true;
        }
    }

    /// Pair immediately when there is a single offer. With several games
    /// the popover lets the user choose.
    fn pair_offer(&mut self, offer: Option<play::pair::Notice>) -> bool {
        if let Some(socket) = offer.and_then(|n| n.socket) {
            self.play.request(Request::Pair(Endpoint::Unix(socket)));
            true
        } else {
            false
        }
    }

    pub fn bar_pill(&mut self, ui: &Ui, app: &mut App, view: &LinkView, clicked: bool) {
        let pick = self.play.picking_game();
        let open = std::mem::take(&mut self.open_link_popup) || (pick && !self.picking_game);
        self.picking_game = pick;
        self.link_popup(ui, app, view, open, clicked);
        if pick && !open && !ui.is_popup_open(LINK_POPUP) {
            self.play.cancel_picker();
        }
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

    fn pill(&mut self, ui: &Ui, app: &mut App, view: &LinkView, open: bool) {
        let clicked = theme::pill(
            ui,
            theme::link_colour(view.tone),
            link_icon(view.tone),
            &view.text,
        );
        if let Some(why) = &view.why {
            ui.set_item_tooltip(why);
        }
        self.link_popup(ui, app, view, open, clicked);
    }

    fn link_popup(&mut self, ui: &Ui, app: &mut App, view: &LinkView, open: bool, clicked: bool) {
        let pair_now = clicked
            && matches!(view.state, LinkState::Found { .. })
            && self.pair_offer(self.play.notice(app));
        if open || (clicked && !pair_now) {
            ui.open_popup(LINK_POPUP);
        }
        let Some(_popup) = ui.begin_popup(LINK_POPUP) else {
            return;
        };

        match &view.state {
            LinkState::Connecting | LinkState::Reconnecting { .. } if ui.button("Cancel") => {
                self.play.request(Request::Unpair);
                ui.close_current_popup();
            }
            LinkState::Lost { .. } => {
                if let Some(endpoint) = self.play.retry_endpoint().cloned()
                    && ui.button("Pair again")
                {
                    self.play.request(Request::PairSocket(endpoint));
                    ui.close_current_popup();
                }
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

        let games = self.play.finder.running();
        if games.is_empty() && self.play.endpoint().is_none() {
            ui.text_disabled("No games found");
        }
        let mut selected = None;
        for game in games {
            let Some(status) = &game.status else { continue };
            let socket = game.path.to_string_lossy();
            let _id = ui.push_id(socket.as_ref());
            let endpoint = game.endpoint();
            let current = self.play.endpoint() == Some(&endpoint);
            let map = status.at.map.as_deref().unwrap_or("No map yet");
            ui.text(format!(
                "{map} · {}",
                phase_label(status.at.phase, status.at.paused)
            ));
            ui.set_item_tooltip(format!(
                "{socket}: {}",
                relation_text(
                    play::pair::map_match(app, game.map()),
                    game.map(),
                    app.loaded_map()
                ),
            ));
            ui.same_line();
            if current {
                ui.text_disabled(if view.paired {
                    "Connected"
                } else {
                    "Connecting"
                });
            } else if ui.small_button("Connect") {
                selected = Some(endpoint);
            }
        }
        if let Some(endpoint) = selected {
            self.play.request(Request::Pair(endpoint));
            ui.close_current_popup();
        }
        ui.separator();
        if view.paired && ui.button("Disconnect") {
            self.play.request(Request::Unpair);
            ui.close_current_popup();
        }
    }

    pub fn edit_switch(&mut self, ui: &Ui, view: &LinkView) {
        let _disabled = ui.begin_disabled_with_cond(!view.state.can_edit());
        let on = self.play.live_edits;
        if theme::edit_switch(ui, on) {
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

    pub(super) fn focus_level_game(&mut self) {
        self.level_game = true;
    }

    pub(super) fn open_vr_poses(&mut self) {
        self.focus_level_game();
        self.level_vr_poses = true;
    }

    pub(super) fn level_game_visible(&self) -> bool {
        self.level_game
    }

    pub(super) fn level_view_switch(&mut self, ui: &Ui, app: &mut App) {
        if ui.radio_button_bool("Viewport##level-view", !self.level_game) {
            self.level_game = false;
            app.pairing.input.request_release();
        }
        ui.same_line();
        if ui.radio_button_bool("Game##level-view", self.level_game) {
            self.focus_level_game();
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
        if !view.paired {
            if ui.button("Pair with game") {
                self.pair_with_game(app);
            }
            ui.same_line();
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
        let open_vr = std::mem::take(&mut self.level_vr_poses);
        if ui.button("VR poses") || open_vr {
            ui.open_popup(VR_POSES);
        }
        if let Some(_popup) = ui.begin_popup(VR_POSES) {
            if view.paired {
                let height = ui.main_viewport().work_size()[1] * 0.5;
                theme::fixed_pane(ui, "##vr-poses-body", [400.0, height], || self.vr(ui, gpu));
            } else {
                ui.text_wrapped("Start or pair with a game to send poses and capture the VR eyes.");
            }
        }
        ui.same_line();
        if ui.button("Controls") {
            ui.open_popup(LEVEL_CONTROLS);
        }
        if let Some(_popup) = ui.begin_popup(LEVEL_CONTROLS) {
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
            ui.checkbox("Compare", &mut self.compare);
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
            self.game_view.draw(ui, app, &header, gpu, viewport, hint, PictureLayout::Fit(wipe));
        } else {
            states::panel(ui, app, Panel::Game);
        }
    }

    /// `viewport` lends the picture its tools and gizmo
    /// (docs/apps/studio/game-view.md, "Editing in the panel"); `hint` is the
    /// status bar's.
    pub fn window(
        &mut self,
        ui: &Ui,
        app: &mut App,
        key: &WindowKey,
        gpu: &mut Gpu<'_>,
        viewport: &mut ViewportView,
        hint: &mut Option<String>,
    ) {
        ui.window(key).build(|| {
            // The tab's menu: a right click in the panel.
            if ui.is_window_hovered() && ui.is_mouse_clicked(dear_imgui_rs::MouseButton::Right) {
                ui.open_popup(TAB_MENU);
            }
            if let Some(_menu) = ui.begin_popup(TAB_MENU) {
                pop_out_item(ui);
            }
            let view = self.play.displayed_link(app);
            self.pill(ui, app, &view, false);
            // No game, one connecting, or edits it is not taking.
            states::panel(ui, app, Panel::Game);
            self.start_bar(ui, app, &view);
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
            if view.paired {
                theme::section(ui, "Picture");
                let header = self.picture_header(&view);
                self.game_view.draw(ui, app, &header, gpu, viewport, hint, PictureLayout::Scroll);
            }
            if view.paired {
                theme::section(ui, "VR");
                self.vr(ui, gpu);
            }
            self.details(ui, app, &view);
        });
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
        if let Some(shot) = self.play.vr.shot.as_ref()
            && let Some(tex) = self.game_view.vr_shot(shot, gpu)
        {
            let wide = ui.content_region_avail()[0].max(64.0);
            let [w, h] = shot.size;
            ui.image(tex, [wide, wide * h as f32 / w.max(1) as f32]);
            ui.text_disabled(format!("{} {}x{}", shot.view, w, h));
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

    fn advanced(&mut self, ui: &Ui, app: &mut App) {
        let p = &mut self.play;
        ui.set_next_item_width(-1.0);
        ui.input_text("##agent-socket", &mut p.socket_text)
            .hint("socket path or tcp://HOST:PORT")
            .build();
        if ui.button("Pair") {
            p.pair_socket_text(app);
        }
        ui.same_line();
        if ui.button(format!("{} Find", icon::SEARCH)) {
            self.sockets = launch::discover();
            p.finder.look_again();
        }
        for socket in &self.sockets {
            let path = socket.to_string_lossy();
            if ui
                .selectable_config(path.as_ref())
                .selected(p.socket_text == path.as_ref())
                .build()
            {
                p.socket_text = path.into_owned();
            }
        }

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

pub fn link_icon(tone: LinkTone) -> &'static str {
    match tone {
        LinkTone::View => icon::EYE,
        LinkTone::Live => icon::ZAP,
        LinkTone::Warn | LinkTone::Error => icon::ALERT,
        LinkTone::Idle | LinkTone::Notice => icon::INFO,
    }
}

impl PlayUi {
    pub fn pending_window(&mut self, ui: &Ui, app: &mut App, key: &WindowKey) {
        use crate::play::Apply;
        let p = &mut self.play;
        let mut action = None;
        let focus = std::mem::take(&mut app.pairing.open_pending);
        ui.window(key).focused(focus).build(|| {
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
                states::panel(ui, app, Panel::Pending);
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
