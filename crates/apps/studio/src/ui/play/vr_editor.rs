//! The VR workspace, **Game → VR** (docs/apps/studio/game-view.md,
//! "Enable VR"; the calls in `play::vr_editor`).
//!
//! ```text
//!  VR  Next scene…  [Stop]        (● Headset · USB · 72 Hz ▾) (● Rec ▾) (Screenshot ▾)
//!  ─────────────────────────────────────────────────────────────────────────────────────
//!  View: Lens | Left eye | Body | Wide       │ Performance  Hold  Camera  Controls  Settings
//!  ┌───────────────────────────────────────┐   │ the open tab
//!  │ one picture, fitted                   │   │
//!  └───────────────────────────────────────┘   │
//!  one muted line: what the picture is         │ ▸ Test pose
//! ```
//!
//! The canvas shows one picture at a time, never the two eyes side by side:
//! **Lens** is the left eye cut to the lens's centre, **Left eye** the
//! whole eye, **Body** the third-person orbit (drag to walk round, wheel to
//! come closer) and **Wide** the game's own flat picture.
use std::cell::Cell;
use std::time::Instant;

use dear_imgui_rs::{MouseButton, TextureId, Ui};

use crate::app::App;
use crate::play::pair::Request as R;
use crate::play::vr::VrOp;
use crate::play::vr_bench::{BenchOp, Orbit, OrbitPatch};
use crate::play::vr_editor::{EditorOp, plain_words};
use crate::theme::{self, Fonts, ValueBar};
use crate::ui::controls::{self, Dot};
use crate::viewport::Gpu;

/// What the canvas shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum View {
    Headset,
    LeftEye,
    Body,
    Wide,
}

impl View {
    const ALL: [View; 4] = [View::Headset, View::LeftEye, View::Body, View::Wide];

    fn label(self) -> &'static str {
        match self {
            View::Headset => "Lens",
            View::LeftEye => "Left eye",
            View::Body => "Body",
            View::Wide => "Wide",
        }
    }

    fn eyes(self) -> bool {
        matches!(self, View::Headset | View::LeftEye)
    }
}

/// The inspector's open tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tab {
    Performance,
    Hold,
    Body,
    Controls,
    Settings,
}

impl Tab {
    const ALL: [Tab; 5] = [Tab::Performance, Tab::Hold, Tab::Body, Tab::Controls, Tab::Settings];

    fn label(self) -> &'static str {
        match self {
            Tab::Performance => "Performance",
            Tab::Hold => "Hold",
            Tab::Body => "Camera",
            Tab::Controls => "Controls",
            Tab::Settings => "Settings",
        }
    }
}

thread_local! {
    static VIEW: Cell<View> = const { Cell::new(View::Headset) };
    static TAB: Cell<Tab> = const { Cell::new(Tab::Performance) };
    /// The view the stream or the body camera was last set for.
    static SET_FOR: Cell<Option<View>> = const { Cell::new(None) };
}

/// Show `view` in the canvas: a weapon picked on **Hold** shows the body.
pub(super) fn show_view(view: View) {
    VIEW.with(|v| v.set(view));
}

/// Open `view` and `tab` (the frame shots).
#[cfg(test)]
pub(crate) fn show(view: View, tab: Tab) {
    VIEW.with(|v| v.set(view));
    TAB.with(|t| t.set(tab));
}

/// The inspector's width, and the column its labels take.
pub(super) const INSPECTOR_W: f32 = 372.0;
pub(super) const LABEL_W: f32 = 128.0;
/// The gap between the canvas and the inspector.
const GAP: f32 = 20.0;
/// How much of the left eye **Lens** keeps about the lens's centre.
const LENS: f32 = 0.72;

impl super::PlayUi {
    /// The whole workspace: the header, the canvas and the inspector.
    pub(super) fn vr_workspace(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, fonts: &Fonts, pictures: &mut crate::ui::map_list::MapListUi) {
        self.vr_header(ui, app, gpu, fonts, pictures);
        let [w, h] = ui.content_region_avail();
        let Some((canvas, inspector)) = workspace_widths(w) else {
            let top = (h * 0.48).max(120.0);
            theme::fixed_pane(ui, "##vr-canvas", [w, top], || self.vr_canvas(ui, app, gpu));
            ui.separator();
            let below = ui.content_region_avail()[1].max(120.0);
            theme::fixed_pane(ui, "##vr-inspector", [w, below], || self.vr_inspector(ui, app, fonts));
            return;
        };
        theme::fixed_pane(ui, "##vr-canvas", [canvas, h], || self.vr_canvas(ui, app, gpu));
        ui.same_line_with_spacing(0.0, GAP);
        let [x, y] = ui.cursor_screen_pos();
        theme::paint().add_line([x - GAP * 0.5, y], [x - GAP * 0.5, y + h], theme::RULE).build();
        theme::fixed_pane(ui, "##vr-inspector", [inspector, h], || self.vr_inspector(ui, app, fonts));
    }

    // Header -----------------------------------------------------------

    fn vr_header(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, fonts: &Fonts, pictures: &mut crate::ui::map_list::MapListUi) {
        let [x0, y0] = ui.cursor_screen_pos();
        let width = ui.content_region_avail()[0];
        let h = theme::control_h();
        {
            let _title = ui.push_font(fonts.title);
            let th = ui.text_line_height();
            ui.set_cursor_screen_pos([x0, y0 + ((h - th) * 0.5).round()]);
            ui.text("VR");
        }
        ui.set_cursor_screen_pos([ui.item_rect_max()[0] + 16.0, y0]);
        self.vr_scene_menu(ui, app, gpu, pictures);
        self.vr_stop(ui, app);

        let headset = self.vr_pill(app);
        let gap = theme::space().item_spacing[0];
        let right = match &headset {
            Some((pill, ..)) => controls::dot_menu_width(ui, pill),
            None => theme::menu_button_width(ui, "Headset", false),
        } + gap
            + controls::dot_menu_width(ui, "Rec")
            + gap
            + theme::menu_button_width(ui, "Screenshot", false);
        let first_row_end = ui.item_rect_max()[0];
        let wrap = first_row_end + 8.0 + right > x0 + width;
        let bar_y = if wrap { ui.item_rect_max()[1] + 6.0 } else { ui.item_rect_min()[1] };
        let at = if wrap { x0 } else { x0 + width - right };
        ui.set_cursor_screen_pos([at, bar_y]);
        // The global link owns the session. Without one this menu still
        // offers the local Quest check, without another connection light.
        if let Some(_list) = match headset {
            Some((pill, dot, tip)) => controls::dot_menu(ui, &pill, "vr-status", tip, dot),
            None => controls::menu(ui, "Headset", "vr-status", "Check Quest apps over USB"),
        } {
            self.vr_connection(ui, app);
        }
        controls::same_line_with_room(ui, controls::dot_menu_width(ui, "Rec") + gap);
        let rec = Dot { colour: theme::ERROR, filled: true, framed: false };
        if let Some(_list) = controls::dot_menu(ui, "Rec", "vr-rec", "Record the headset's motion and replay it", rec) {
            self.vr_rec_menu(ui);
        }
        controls::same_line_if_fits(ui, "Screenshot");
        let mut take_wide = self.play.vr.on()
            && !self.play.vr.busy()
            && !ui.io().want_text_input()
            && ui.is_window_focused_with_flags(dear_imgui_rs::FocusedFlags::CHILD_WINDOWS)
            && ui.is_key_pressed_with_repeat(dear_imgui_rs::Key::F12, false);
        let mut wide = self.play.vr.wide();
        if let Some(_list) = controls::menu(ui, "Screenshot", "vr-screenshot", "Save what the game draws for the headset (F12: a wide shot)") {
            take_wide |= self.vr_screenshot_menu(ui, &mut wide);
        }
        self.play.vr.set_wide(wide);
        if !ui.is_mouse_down(MouseButton::Left) {
            self.play.vr.flush_wide();
        }
        if take_wide {
            let settings = self.play.vr.wide();
            self.play.request(R::Vr(VrOp::CaptureWide(settings)));
        }
        let y = ui.item_rect_max()[1] + 10.0;
        theme::paint().add_line([x0, y], [x0 + width, y], theme::RULE).build();
        ui.set_cursor_screen_pos([x0, y + 12.0]);
        ui.dummy([0.0, 0.0]);
    }

    /// Only a live session has headset status to report.
    fn vr_pill(&self, app: &App) -> Option<(String, Dot, &'static str)> {
        let hollow = |colour| Dot { colour, filled: false, framed: true };
        if !self.play.displayed_link(app).paired {
            return None;
        }
        let Some(s) = self.play.vr.status.as_ref().filter(|s| s.on) else {
            return Some(("Headset".into(), hollow(theme::DIM), "Enable headset streaming"));
        };
        let p = &s.perf;
        let connected = p.transport.route.is_some();
        if !connected {
            let colour = if self.play.vr.error { theme::WARN } else { theme::DIM };
            return Some(("Headset".into(), hollow(colour), "Waiting for a headset to receive the picture"));
        }
        let mut words = vec!["Headset".to_owned(), route(s).to_owned()];
        if let Some(hz) = p.transport.client_display_hz.or(p.frames.display_hz) {
            words.push(format!("{hz:.0} Hz"));
        }
        let colour = if self.play.vr.error { theme::WARN } else { theme::OK };
        Some((words.join(" · "), Dot { colour, filled: true, framed: true }, "Headset connection"))
    }

    /// The headset menu contains only device and stream controls.
    fn vr_connection(&mut self, ui: &Ui, app: &mut App) {
        ui.dummy([300.0, 0.0]);
        let row = |name: &str, value: &str| {
            ui.text_colored(theme::DIM, name);
            ui.same_line_with_pos(110.0);
            ui.text(value);
        };
        if self.play.is_paired() {
            theme::group_header(ui, "Streaming");
            if let Some(s) = self.play.vr.status.as_ref().filter(|s| s.on) {
                let p = &s.perf;
                row("Eye stream", if p.transport.route.is_some() { route(s) } else { "No client reported" });
                if let Some(hz) = p.transport.client_display_hz.or(p.frames.display_hz) {
                    row("Display", &format!("{hz:.0} Hz"));
                }
                if let (Some(w), Some(h)) = (p.encoding.eye_width, p.encoding.eye_height) {
                    let codec = p.encoding.codec.as_deref().unwrap_or("video").to_ascii_uppercase();
                    row("Picture", &format!("{codec}, {w} × {h} each eye"));
                }
                row("Pose", if s.pose_held { "Held (headset or test pose)" } else { "None" });
                ui.set_item_tooltip("A test pose can be active without a connected headset");
                if let Some(port) = s.port {
                    row("Port", &port.to_string());
                }
                row("Game process", &s.pid.to_string());
            }
            if !self.play.vr.usb.is_empty() {
                controls::note(ui, &plain_words(&self.play.vr.usb), None);
            }
            let off = if self.play.lab_read_only() {
                Some("Pair again with Allow player controls to change VR")
            } else if self.play.vr.busy() {
                Some("Waiting for the game")
            } else {
                None
            };
            if self.play.vr.on() {
                if controls::action_off(ui, "Turn VR off", "vr-disable", off) {
                    self.play.request(R::Vr(VrOp::Disable));
                }
            } else {
                controls::action_group(ui, |actions| {
                    if actions.action_off("Turn VR on", "vr-enable", off) {
                        self.play.request(R::Vr(VrOp::Enable { lan: false }));
                    }
                    if off.is_none() {
                        ui.set_item_tooltip("Stream to a headset over USB");
                    }
                    if actions.action_off("Over LAN", "vr-enable-lan", off) {
                        self.play.request(R::Vr(VrOp::Enable { lan: true }));
                    }
                    if off.is_none() {
                        ui.set_item_tooltip("Stream to a headset on the same network");
                    }
                });
            }
        }
        if !self.play.over_lab() {
            let quest = &self.play.vr.quest;
            if self.play.is_paired() || quest.result.is_some() {
                theme::group_header(ui, "Quest apps on USB");
            }
            if let Some((at, result)) = &quest.result {
                match result {
                    Ok(apps) => {
                        let installed = |yes| if yes { "Installed" } else { "Missing" };
                        row("Viewer", installed(apps.viewer));
                        ui.set_item_tooltip(if apps.viewer {
                            "Streams the game from a computer"
                        } else {
                            "To stream from a computer, install ship/platform/quest/app/build/manual/h2quest.apk"
                        });
                        row("Standalone", installed(apps.game));
                        if apps.game {
                            row("Game files", if apps.files { "Present" } else { "Missing or unreadable" });
                            row("Last launch", &apps.last_launch());
                        }
                        ui.text_wrapped(apps.next());
                        if let Some(command) = apps.command() {
                            if controls::action(ui, "Copy command", "quest-command") {
                                crate::ui::console::copy_text(ui, command);
                            }
                            ui.set_item_tooltip(command);
                        }
                    }
                    Err(why) => ui.text_wrapped(why),
                }
                ui.text_colored(theme::DIM, format!("Checked {} s ago", at.elapsed().as_secs()));
            }
            let label = if quest.busy() { "Checking USB…" } else { "Check Quest apps" };
            if controls::action_off(ui, label, "quest-apps", quest.busy().then_some("Waiting for USB")) {
                self.play.request(R::Vr(VrOp::CheckQuest));
            }
            ui.set_item_tooltip("Check the apps installed on the Quest connected by USB");
        } else if !self.play.is_paired() {
            controls::note(ui, "USB checks are local to this Mac.", None);
        }
        if controls::action(ui, "Quest builds", "vr-quest-builds") {
            app.device_build.open_target = Some(crate::device_build::Target::Quest);
            ui.close_current_popup();
        }
        ui.set_item_tooltip("Open Devices to build or install Quest apps from this computer");
    }

    /// **● Rec**: the game's ring of headset motion, the recordings and the replay.
    fn vr_rec_menu(&mut self, ui: &Ui) {
        use crate::play::vr_bench::SourceMode;
        use crate::play::vr_editor::RecordOp;
        ui.dummy([320.0, 0.0]);
        let paired = self.play.is_paired();
        if !paired && self.play.vr.recordings.is_empty() {
            controls::note(ui, "A VR test records headset motion for replay.", None);
            return;
        }
        // Opening the list reads what the game holds; Refresh reads it again.
        if paired && ui.is_window_appearing() {
            self.play.request(R::VrEditor(EditorOp::Record(RecordOp::Status)));
            self.play.request(R::Vr(VrOp::Recordings));
        }
        theme::group_header(ui, "Headset motion");
        let held = self.play.editor.record.status.as_ref().map(|s| (s.span_s, s.samples));
        let line = match held {
            Some((span, n)) if n > 0 => format!("The game holds the last {span:.0} s of motion"),
            Some(_) => "Nothing recorded yet: the game keeps motion while a headset is on".into(),
            None if paired => "Reading what the game holds…".into(),
            None => "Start a VR test to record the headset".into(),
        };
        controls::note(ui, &line, None);
        let off = if !paired { Some("Start a VR test first") } else if self.play.vr.busy() { Some("Waiting for the game") } else if held.is_none() { Some("Wait for recording status") } else if held.is_some_and(|(_, n)| n == 0) { Some("No motion samples to save") } else { None };
        if controls::action_off(ui, "Save the last minutes", "vr-record-save", off) {
            self.play.request(R::VrEditor(EditorOp::Record(RecordOp::Save(None))));
        }
        ui.same_line();
        if controls::action_off(ui, "Refresh", "vr-record-refresh", (!paired).then_some("Start a VR test first")) {
            self.play.request(R::VrEditor(EditorOp::Record(RecordOp::Status)));
            self.play.request(R::Vr(VrOp::Recordings));
        }
        theme::group_header(ui, "Recordings");
        let file = self.play.bench.file.clone().or_else(|| self.play.vr.picked.clone());
        if self.play.vr.recordings.is_empty() {
            controls::readout(ui, "No recordings yet", None);
        }
        // Seven rows show; more scroll, so the list never runs off the window.
        let shown = self.play.vr.recordings.len().min(7);
        if shown > 0 {
            // The rows are the shared list rows, one pitch each: they fill
            // the pane and reach no further than its edge.
            let _off = theme::off(ui, self.play.bench.playing.then_some("Stop the replay first"));
            theme::fixed_pane(ui, "##vr-rec-list", [0.0, shown as f32 * theme::row_h()], || {
                for f in self.play.vr.recordings.clone() {
                    let replaying = self.play.bench.playing && file.as_deref() == Some(f.name.as_str());
                    let line = format!("{}  ·  {:.0} s{}##vr-rec-{}", f.name, f.span_s, if replaying { "  ·  replaying" } else { "" }, f.name);
                    // The menu stays open: Speed and Replay follow the pick.
                    if controls::ListRow::new(&line, file.as_deref() == Some(f.name.as_str())).keep_open().draw(ui) {
                        self.play.vr.picked = Some(f.name.clone());
                        self.play.request(R::Bench(BenchOp::Source { mode: SourceMode::Replay, file: Some(f.name), speed: None }));
                    }
                }
            });
        }
        if self.play.bench.playing {
            controls::readout(ui, "Stop replay to choose another recording.", None);
        }
        let mut speed = self.play.bench.speed as f32;
        let bar = ValueBar { label: "", lo: 0.25, hi: 2.0, decimals: 2, unit: "x" };
        let speed_why = if !paired {
            Some("Start a VR test first")
        } else if self.play.bench.playing {
            Some("Stop the replay first")
        } else {
            None
        };
        let _speed_off = theme::off(ui, speed_why);
        if controls::value_row(ui, "vr-rec-speed", "Speed", &mut speed, bar, 80.0) {
            self.play.request(R::Bench(BenchOp::Source { mode: SourceMode::Replay, file: None, speed: Some(f64::from(speed)) }));
        }
        drop(_speed_off);
        if self.play.bench.playing {
            if controls::action(ui, "Stop replay", "vr-rec-stop") {
                self.play.request(R::Bench(BenchOp::Stop));
            }
        } else {
            let off = if !paired { Some("Start a VR test first") } else { file.is_none().then_some("Pick a recording first") };
            if controls::action_off(ui, "Replay", "vr-rec-play", off) {
                self.play.request(R::Bench(BenchOp::Play { file: None, speed: None }));
            }
        }
        if let Some(r) = &self.play.vr.replay {
            controls::readout(ui, &format!("Aim was off by {:.2}° on average, {:.2}° at most", r.aim.mean_deg, r.aim.max_deg), None);
        }
    }

    /// The Screenshot list: a wide shot from the head's centre eye (a
    /// fisheye by default, one picture, no lens split), the eyes as the
    /// headset draws them, and the wide shot's settings, which are kept.
    /// Returns whether the wide shot was picked.
    fn vr_screenshot_menu(&mut self, ui: &Ui, wide: &mut crate::play::vr::WideSettings) -> bool {
        use agent_proto_vr::Projection;
        ui.dummy([280.0, 0.0]);
        let off = !self.play.vr.on() || self.play.vr.busy();
        let take = ui.selectable_config(format!("Wide shot ({})##vr-shot-wide", wide.projection.name())).disabled(off).build();
        for (label, view) in [("Both eyes", "eyes"), ("Left eye", "left"), ("Right eye", "right")] {
            if ui.selectable_config(format!("{label}##vr-shot-{view}")).disabled(off).build() {
                self.play.request(R::Vr(VrOp::Capture(view.into())));
            }
        }
        if off {
            controls::readout(ui, "Turn VR on to take a screenshot", None);
        } else if let Some(shot) = &self.play.vr.shot {
            let name = shot.path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
            controls::readout(ui, &format!("Last: {name}"), None);
            ui.set_item_tooltip(shot.path.display().to_string());
        }
        theme::group_header(ui, "Wide shot");
        let bar = ValueBar { label: "", lo: 90.0, hi: wide.projection.max_fov_deg(), decimals: 0, unit: "°" };
        controls::value_row(ui, "vr-wide-fov", "Field of view", &mut wide.fov_deg, bar, 100.0);
        if let Some(_combo) = theme::combo(ui, "Projection", wide.projection.name(), 160.0) {
            for p in Projection::ALL {
                if crate::ui::controls::option_row(ui, p.name(), p == wide.projection) {
                    wide.projection = p;
                }
            }
        }
        let size = format!("{} x {}", wide.size[0], wide.size[1]);
        if let Some(_combo) = theme::combo(ui, "Size", &size, 160.0) {
            for s in crate::play::vr::WIDE_SIZES {
                if crate::ui::controls::option_row(ui, format!("{} x {}", s[0], s[1]), s == wide.size) {
                    wide.size = s;
                }
            }
        }
        theme::checkbox(ui, "Level horizon##vr-wide-level", &mut wide.level);
        theme::checkbox(ui, "HUD in the picture##vr-wide-hud", &mut wide.hud);
        take
    }

    // Canvas -----------------------------------------------------------

    fn vr_canvas(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>) {
        if !self.play.displayed_link(app).paired {
            // A stale body or wide frame never obscures the next launch.
            SET_FOR.with(|s| s.set(None));
            let caption = self.vr_state_line(app, View::Headset);
            let [w, h] = ui.content_region_avail();
            let footer = if caption.is_some() { ui.text_line_height_with_spacing() + 8.0 } else { 0.0 };
            self.vr_setup(ui, app, [w, (h - footer).max(80.0)]);
            self.vr_caption(ui, caption);
            return;
        }
        let view = VIEW.with(Cell::get);
        let labels: Vec<&str> = View::ALL.iter().map(|v| v.label()).collect();
        let at = View::ALL.iter().position(|v| *v == view).unwrap_or(0);
        let [x0, y0] = ui.cursor_screen_pos();
        let width = ui.content_region_avail()[0];
        let h = theme::control_h();
        let ty = y0 + ((h - ui.text_line_height()) * 0.5).round();
        let tabs = labels.iter().map(|label| theme::tab_width(ui, label, None)).sum::<f32>()
            + theme::SEGMENT_GAP * (labels.len() - 1) as f32;
        let prefix = ui.calc_text_size("View")[0] + 10.0;
        if width >= tabs + prefix {
            theme::paint().add_text([x0, ty], theme::DIM, "View");
            ui.set_cursor_screen_pos([x0 + prefix, y0]);
        }
        if let Some(i) = controls::segmented(ui, &labels, "vr-view", at) {
            VIEW.with(|v| v.set(View::ALL[i]));
        }
        let view = VIEW.with(Cell::get);
        self.vr_view_follows(view);
        if let Some(size) = self.vr_source_size(app, view) {
            let w = ui.calc_text_size(&size)[0];
            if x0 + width - w > ui.item_rect_max()[0] + 12.0 {
                theme::paint().add_text([x0 + width - w, ty], theme::FAINT, &size);
            }
        }
        ui.set_cursor_screen_pos([x0, y0 + h + 10.0]);
        ui.dummy([0.0, 0.0]);
        let caption = self.vr_state_line(app, view);
        let footer = if caption.is_some() { ui.text_line_height_with_spacing() + 8.0 } else { 0.0 };
        let [w, h] = ui.content_region_avail();
        self.vr_picture(ui, app, gpu, view, [w, (h - footer).max(80.0)]);
        self.vr_caption(ui, caption);
    }

    fn vr_caption(&self, ui: &Ui, caption: Option<(String, bool)>) {
        let Some((line, problem)) = caption else { return };
        ui.dummy([0.0, 2.0]);
        if problem {
            let [x, y] = ui.cursor_screen_pos();
            theme::paint().add_circle([x + 4.0, y + ui.text_line_height() * 0.5], 3.0, theme::WARN).filled(true).build();
            ui.set_cursor_screen_pos([x + 14.0, y]);
        }
        let fitted = controls::fit_text(ui, &line, ui.content_region_avail()[0]);
        controls::readout(ui, &fitted, None);
        if fitted != line {
            ui.set_item_tooltip(&line);
        }
    }

    /// The stream is on while an eye is shown, and the body camera while
    /// the body is: switching the view switches them, once.
    fn vr_view_follows(&mut self, view: View) {
        if !self.play.is_paired() || (view.eyes() && !self.play.vr.on()) {
            SET_FOR.with(|s| s.set(None));
            return;
        }
        if SET_FOR.with(Cell::get) == Some(view) {
            return;
        }
        SET_FOR.with(|s| s.set(Some(view)));
        let stream = self.play.editor.stream.on;
        if view.eyes() && !stream && self.play.can_stream_eyes() {
            self.play.request(R::VrEditor(EditorOp::Stream { on: Some(true), fps: None }));
        } else if !view.eyes() && stream {
            self.play.request(R::VrEditor(EditorOp::Stream { on: Some(false), fps: None }));
        }
        let mirror = self.play.bench.mirror;
        if (view == View::Body) != mirror {
            self.play.request(R::Bench(BenchOp::Mirror(view == View::Body)));
        }
    }

    /// The shown picture's size in plain words, for the corner.
    fn vr_source_size(&self, app: &App, view: View) -> Option<String> {
        if view.eyes() {
            if !self.play.is_paired() || !self.play.vr.on() || !self.play.can_stream_eyes() {
                return None;
            }
            let shot = self.play.vr.shot.as_ref().filter(|s| s.view == "eyes" || s.view == "left")?;
            let [w, h] = shot.size;
            let w = if shot.view == "eyes" { w / 2 } else { w };
            return Some(format!("{w} × {h} each eye"));
        }
        let f = app.pairing.picture.as_ref()?.frame()?;
        Some(format!("{} × {}", f.width, f.height))
    }

    /// The texture for `view`, its part to show and its aspect.
    fn vr_texture(&mut self, app: &mut App, gpu: &mut Gpu<'_>, view: View) -> Option<(TextureId, [f32; 2], [f32; 2], f32)> {
        if view.eyes() {
            if !self.play.is_paired() || !self.play.vr.on() || !self.play.can_stream_eyes() {
                return None;
            }
            let shot = self.play.vr.shot.as_ref().filter(|s| s.view == "eyes" || s.view == "left")?;
            let tex = self.game_view.vr_shot(shot, gpu)?;
            let [w, h] = shot.size.map(|v| v.max(1) as f32);
            // A two-eye shot is the left eye then the right.
            let eye_w = if shot.view == "eyes" { 0.5 } else { 1.0 };
            let (u0, u1, v0, v1) = match view {
                View::Headset => {
                    let m = (1.0 - LENS) * 0.5;
                    (eye_w * m, eye_w * (1.0 - m), m, 1.0 - m)
                }
                _ => (0.0, eye_w, 0.0, 1.0),
            };
            let aspect = (w * (u1 - u0)) / (h * (v1 - v0));
            return Some((tex, [u0, v0], [u1, v1], aspect));
        }
        let picture = app.pairing.picture.as_mut()?;
        picture.poll(Instant::now());
        let tex = self.game_view.upload(picture, gpu)?;
        let f = picture.frame()?;
        Some((tex, [0.0, 0.0], [1.0, 1.0], f.width as f32 / f.height.max(1) as f32))
    }

    /// The one picture, fitted inside `area`, on a dark well; with none, a
    /// title and a line in the well. Drag and wheel orbit the body.
    fn vr_picture(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, view: View, area: [f32; 2]) {
        let [x, y] = ui.cursor_screen_pos();
        let end = [x + area[0], y + area[1]];
        {
            let dl = theme::paint();
            dl.add_rect([x, y], end, theme::VIEWPORT_BG).rounding(theme::container_r(6.0)).filled(true).build();
            dl.add_rect([x + 0.5, y + 0.5], [end[0] - 0.5, end[1] - 0.5], theme::HAIRLINE).rounding(theme::container_r(6.0)).build();
        }
        match self.vr_texture(app, gpu, view) {
            Some((tex, uv0, uv1, aspect)) => {
                let (_, hovered, held) = theme::press_box(ui, "##vr-picture", area);
                if view == View::Body {
                    self.vr_orbit(ui, hovered, held);
                }
                let inset = 1.0;
                let (aw, ah) = (area[0] - 2.0 * inset, area[1] - 2.0 * inset);
                let (pw, ph) = if aw / ah > aspect { (ah * aspect, ah) } else { (aw, aw / aspect) };
                ui.set_cursor_screen_pos([x + inset + (aw - pw) * 0.5, y + inset + (ah - ph) * 0.5]);
                let _image = ui.push_style_var(dear_imgui_rs::StyleVar::ImageRounding(theme::container_r(0.0)));
                ui.image_config(tex, [pw.floor(), ph.floor()]).uv0(uv0).uv1(uv1).build();
            }
            None => {
                use controls::{EmptyAction, empty_view};
                let glyph = if view.eyes() { theme::icon::EYE } else { theme::icon::USERS };
                if view.eyes() && !self.play.vr.on() && self.play.vr_scene.starting() {
                    empty_view(ui, area, glyph, "Starting the VR test…", "Waiting for headset streaming.", None);
                } else if view.eyes() && !self.play.vr.on() {
                    let enable = R::Vr(VrOp::Enable { lan: false });
                    let off = enable.refusal(&self.play.displayed_link(app))
                        .or_else(|| self.play.vr.busy().then_some("Waiting for the game"));
                    let cmd = EmptyAction { label: "Turn VR on", id: "vr-preview-enable", off };
                    let hint = off.unwrap_or("Stream this game over USB or choose Over LAN in the Headset menu.");
                    if empty_view(ui, area, glyph, "Headset preview", hint, Some(cmd)) {
                        self.play.request(enable);
                    }
                } else if view.eyes() && !self.play.can_stream_eyes() {
                    let cmd = EmptyAction { label: "Show wide view", id: "vr-show-wide", off: None };
                    if empty_view(ui, area, glyph, "No headset preview", "This game build only shares the flat picture.", Some(cmd)) {
                        show_view(View::Wide);
                    }
                } else {
                    let title = match view {
                        View::Headset | View::LeftEye => "Waiting for the first eye frame…",
                        View::Body => "Waiting for the body camera…",
                        View::Wide => "Waiting for the game picture…",
                    };
                    empty_view(ui, area, glyph, title, "", None);
                }
            }
        }
        ui.set_cursor_screen_pos([x, end[1]]);
        ui.dummy([area[0], 0.0]);
    }

    /// A drag on the body walks round it; the wheel comes closer.
    fn vr_orbit(&mut self, ui: &Ui, hovered: bool, held: bool) {
        let o = self.play.bench.orbit;
        let mut patch = OrbitPatch::default();
        let [dx, dy] = ui.io().mouse_delta();
        if held && ui.is_mouse_down(MouseButton::Left) && (dx != 0.0 || dy != 0.0) {
            patch.azimuth_deg = Some(wrap_deg(o.azimuth_deg - dx * 0.4));
            patch.height_m = Some((o.height_m + dy * 0.01).clamp(Orbit::HEIGHT.0, Orbit::HEIGHT.1));
        }
        let wheel = ui.io().mouse_wheel();
        if hovered && wheel != 0.0 {
            patch.distance_m = Some((o.distance_m * (1.0 - wheel * 0.08)).clamp(Orbit::DISTANCE.0, Orbit::DISTANCE.1));
        }
        if patch != OrbitPatch::default() {
            self.play.request(R::Bench(BenchOp::Orbit(patch)));
        }
        if hovered {
            ui.set_mouse_cursor(Some(dear_imgui_rs::MouseCursor::ResizeAll));
        }
    }

    /// The canvas's one line, and whether it names a problem.
    fn vr_state_line(&self, app: &App, view: View) -> Option<(String, bool)> {
        // Offline, the canvas already owns launch progress and errors.
        if self.play.displayed_link(app).paired
            && !(view.eyes() && !self.play.vr.on() && self.play.vr_scene.starting())
            && let Some(line) = self.vr_scene_line()
        {
            return Some(line);
        }
        for (line, error) in [
            (&self.play.editor.line, self.play.editor.error),
            (&self.play.vr.line, self.play.vr.error),
            (&self.play.bench.line, self.play.bench.error),
        ] {
            if error && !line.is_empty() {
                return Some((plain_words(line), true));
            }
        }
        if !self.play.displayed_link(app).paired
            || (view.eyes() && (!self.play.vr.on() || !self.play.can_stream_eyes()))
        {
            return None;
        }
        let stream = self.play.editor.stream;
        let line = match view {
            View::Headset => format!("Centre crop of the left eye · ick preview target {:.0} fps", stream.fps),
            View::LeftEye => format!("Whole left eye, lens edges included · ick preview target {:.0} fps", stream.fps),
            View::Body => {
                let o = self.play.bench.orbit;
                format!(
                    "Drag to walk round, scroll to come closer · {:.0}° round, {:.1} m away, {:.1} m up",
                    o.azimuth_deg, o.distance_m, o.height_m
                )
            }
            View::Wide => "The game's own picture, as a flat screen shows it.".into(),
        };
        Some((line, false))
    }

    // Inspector --------------------------------------------------------

    fn vr_inspector(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts) {
        let tab = TAB.with(Cell::get);
        let names: Vec<&str> = Tab::ALL.iter().map(|t| t.label()).collect();
        let at = Tab::ALL.iter().position(|t| *t == tab).unwrap_or(0);
        let required: f32 = names.iter().map(|n| ui.calc_text_size(n)[0] + 8.0).sum();
        if ui.content_region_avail()[0] < required {
            if let Some(_list) = controls::menu(ui, tab.label(), "vr-tab-compact", "Inspector section") {
                for (i, name) in names.iter().enumerate() {
                    if crate::ui::controls::option_row(ui, format!("{name}##vr-tab-{i}"), i == at) {
                        TAB.with(|t| t.set(Tab::ALL[i]));
                    }
                }
            }
        } else if let Some(i) = controls::section_tabs(ui, "vr-tab", &names, at) {
            TAB.with(|t| t.set(Tab::ALL[i]));
        }
        let tab = TAB.with(Cell::get);
        let foot = self.vr_pose_height();
        let h = (ui.content_region_avail()[1] - foot).max(80.0);
        theme::fixed_pane(ui, "##vr-tab-body", [0.0, h], || match tab {
            Tab::Performance => self.vr_perf(ui, app, fonts),
            Tab::Hold => self.vr_hold(ui, app),
            Tab::Body => self.vr_body(ui),
            Tab::Controls => self.vr_controls(ui),
            Tab::Settings => self.vr_settings(ui),
        });
        self.vr_test_pose(ui);
    }
}

/// How the headset reaches the game, in two words.
fn route(s: &agent_proto_vr::VrStreamStatus) -> &'static str {
    match s.perf.transport.route.as_deref().map(str::to_ascii_lowercase) {
        Some(r) if r.contains("usb") || r.contains("adb") => "USB",
        Some(r) if r.contains("lan") || r.contains("wifi") || r.contains("wi-fi") || r.contains("tcp") => "LAN",
        _ => "Unknown route",
    }
}

fn wrap_deg(d: f32) -> f32 {
    (d + 180.0).rem_euclid(360.0) - 180.0
}

/// Keep the picture useful while leaving enough width for inspector rows.
fn workspace_widths(width: f32) -> Option<(f32, f32)> {
    if width < 300.0 + GAP + 260.0 {
        return None;
    }
    let available = (width - GAP).max(0.0);
    let inspector = INSPECTOR_W.min((available - 480.0).max(260.0)).min(available);
    Some((available - inspector, inspector))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_headset_menu_keeps_usb_checks_and_device_builds_local() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut view = super::super::PlayUi::default();
        let mut app = App::new();
        assert!(view.vr_pill(&app).is_none());
        view.play.vr_scene.failure = Some("No image available".into());
        assert_eq!(view.vr_scene_line(), Some(("No image available".into(), true)));
        assert!(view.vr_state_line(&app, View::Headset).is_none(), "the canvas already shows the failure");
        view.play.vr_scene.failure = None;
        for mode in View::ALL {
            assert!(view.vr_state_line(&app, mode).is_none());
        }
        view.play.vr.line = "USB check failed".into();
        view.play.vr.error = true;
        assert!(view.vr_state_line(&app, View::Headset).is_some_and(|(_, problem)| problem));

        let (mut ctx, _fonts) = crate::context(None);
        ctx.font_atlas().try_claim_legacy_renderer().unwrap().build();
        ctx.io_mut().set_display_size([700.0, 600.0]);
        ctx.io_mut().set_delta_time(1.0 / 60.0);
        let ui = ctx.frame();
        crate::probe::begin();
        ui.window("Headset")
            .size([420.0, 490.0], dear_imgui_rs::Condition::Always)
            .build(|| view.vr_connection(ui, &mut app));
        let items = crate::probe::items();
        assert!(items.iter().any(|item| item.label.ends_with("###quest-apps")));
        assert!(items.iter().any(|item| item.label.ends_with("###vr-quest-builds")));
        assert!(!items.iter().any(|item| item.label.contains("vr-enable") || item.label.contains("lab-")));
        let _ = ctx.render_legacy();
    }

    #[test]
    fn workspace_reserves_canvas_and_restores_inspector() {
        assert_eq!(workspace_widths(400.0), None);
        assert_eq!(workspace_widths(579.0), None);
        assert_eq!(workspace_widths(580.0), Some((300.0, 260.0)));
        assert_eq!(workspace_widths(600.0), Some((320.0, 260.0)));
        assert_eq!(workspace_widths(800.0), Some((480.0, 300.0)));
        assert_eq!(workspace_widths(1024.0), Some((632.0, 372.0)));
        assert_eq!(workspace_widths(1600.0), Some((1208.0, 372.0)));
    }

    #[test]
    fn unknown_route_is_not_inferred_from_listen_mode() {
        let mut s = agent_proto_vr::VrStreamStatus::default();
        s.lan = false;
        assert_eq!(route(&s), "Unknown route");
        s.lan = true;
        assert_eq!(route(&s), "Unknown route");
        s.perf.transport.route = Some("usb".into());
        assert_eq!(route(&s), "USB");
        s.perf.transport.route = Some("lan".into());
        assert_eq!(route(&s), "LAN");
    }
}
