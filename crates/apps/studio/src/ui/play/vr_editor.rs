//! The VR editor page: six sections as icon tabs under the test scene
//! (docs/apps/studio/vr-editor.md; `play::vr_editor`).
//!
//! ```text
//!  VR   [Test scene · Content stage…]
//!  (sliders Graphics)(eye)(users)(crosshair)(command)(disc)       icon_tabs
//!  ┌────────────────────────────────────────────────────────┐
//!  │ the open section: its picture, then the controls under │
//!  └────────────────────────────────────────────────────────┘
//! ```
//!
//! Every value is a switch, a segmented control, a picker or a bar (design
//! standards, rule 1). The headset and body pictures are the game's own.
use std::cell::{Cell, RefCell};
use std::time::Instant;

use dear_imgui_rs::{MouseButton, Ui};
use serde_json::json;

use crate::app::App;
use crate::play::grip::{CM_PER_UNIT, Outcome};
use crate::play::pair::Request as R;
use crate::play::vr::VrOp;
use crate::play::vr_bench::{BenchOp, Orbit, OrbitPatch};
use crate::play::vr_editor::{EditorOp, KeysOp, RecordOp, Row, RowKind, STREAM_FPS};
use crate::play::vr_keys::{self, INPUTS, SLOTS};
use crate::theme::{self, ValueBar, icon};
use crate::ui::controls::{self, Mark};
use crate::viewport::Gpu;

thread_local! {
    /// The section that is open (an index of [`SECTIONS`]).
    static SECTION: Cell<usize> = const { Cell::new(0) };
    /// A bar being dragged: the setting and the value it shows, sent when it is let go.
    static DRAG: RefCell<Option<(String, f32)>> = const { RefCell::new(None) };
}

const SECTIONS: [(Mark, &str); 6] = [
    (Mark::Font(icon::SLIDERS), "Graphics"),
    (Mark::Font(icon::EYE), "Headset"),
    (Mark::Font(icon::USERS), "Body"),
    (Mark::Font(icon::CROSSHAIR), "Hold"),
    (Mark::Font(icon::COMMAND), "Keys"),
    (Mark::Font(icon::DISC), "Record"),
];

const BAR: f32 = 200.0;

impl super::PlayUi {
    /// The sections and the open one's controls.
    pub(super) fn vr_editor(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>) {
        let open = SECTION.with(Cell::get).min(SECTIONS.len() - 1);
        if let Some(i) = controls::icon_tabs(ui, "vr-editor-section", &SECTIONS, open) {
            SECTION.with(|s| s.set(i));
        }
        match SECTION.with(Cell::get).min(SECTIONS.len() - 1) {
            0 => self.vr_graphics(ui),
            1 => self.vr_headset(ui, gpu),
            2 => self.vr_body(ui, app, gpu),
            3 => self.vr_hold(ui, app, gpu),
            4 => self.vr_keys(ui),
            _ => self.vr_record(ui),
        }
        let e = &self.play.editor;
        if !e.line.is_empty() {
            if e.error {
                ui.text_colored(theme::WARN, &e.line);
            } else {
                controls::readout(ui, &e.line, None);
            }
        }
    }

    fn vr_empty(&self, ui: &Ui, why: &str) {
        controls::readout(ui, why, None);
    }

    // Graphics ---------------------------------------------------------

    fn vr_graphics(&mut self, ui: &Ui) {
        if !self.play.is_paired() {
            return self.vr_empty(ui, "Pair a game to edit its Video settings");
        }
        if self.play.editor.graphics.rows.is_empty() {
            let why = if self.play.editor.graphics.reading { "Reading the game's Video settings" } else { "The game lists no Video settings" };
            return self.vr_empty(ui, why);
        }
        for row in self.play.editor.graphics.rows.clone() {
            self.graphics_row(ui, &row);
        }
    }

    fn graphics_row(&mut self, ui: &Ui, row: &Row) {
        let id = format!("vr-gfx-{}", row.key);
        let off = row.locked.is_some();
        let set = |this: &mut Self, value: serde_json::Value| {
            this.play.request(R::VrEditor(EditorOp::Graphics(Some((row.key.clone(), value)))));
        };
        let _off = ui.begin_disabled_with_cond(off);
        match &row.kind {
            RowKind::Bool => {
                let on = row.value.as_bool().unwrap_or(false);
                if controls::switch(ui, &row.label, &id, on) {
                    set(self, json!(!on));
                }
            }
            RowKind::Choice(choices) => {
                ui.text_colored(theme::DIM, &row.label);
                ui.same_line();
                let labels: Vec<&str> = choices.iter().map(|(.., l)| l.as_str()).collect();
                let at = choices.iter().position(|(n, ..)| row.value.as_i64() == Some(*n)).unwrap_or(0);
                if choices.len() <= 4 {
                    if let Some(i) = controls::segmented(ui, &labels, &id, at) {
                        set(self, json!(choices[i].0));
                    }
                } else {
                    if controls::picker(ui, row.shown().as_str(), &id) {
                        ui.open_popup(&id);
                    }
                    if let Some(_p) = ui.begin_popup(&id) {
                        for (i, (n, _, label)) in choices.iter().enumerate() {
                            if ui.selectable_config(format!("{label}##{id}-{i}")).selected(i == at).build() {
                                set(self, json!(n));
                            }
                        }
                    }
                }
            }
            RowKind::Int { min, max, steps } => {
                ui.text_colored(theme::DIM, &row.label);
                ui.same_line();
                let now = row.value.as_i64().unwrap_or(*min);
                if (2..=5).contains(&steps.len()) {
                    let labels: Vec<&str> = steps.iter().map(|(_, l)| l.as_str()).collect();
                    let at = steps.iter().position(|(n, _)| *n == now);
                    if let Some(i) = controls::segmented(ui, &labels, &id, at.unwrap_or(usize::MAX)) {
                        set(self, json!(steps[i].0));
                    }
                } else {
                    self.graphics_bar(ui, row, &id, (*min as f32, *max as f32), now as f32);
                }
            }
            RowKind::Resolution => {
                ui.text_colored(theme::DIM, &row.label);
                ui.same_line();
                controls::readout(ui, &format!("{} (Settings > Video)", row.shown()), None);
            }
        }
        drop(_off);
        if !row.help.is_empty() {
            ui.set_item_tooltip(&row.help);
        }
        let note = match (&row.locked, row.pending, row.apply.as_str()) {
            (Some(by), ..) => Some(format!("set by {by} for this run")),
            (_, true, "next_map") => Some("takes hold at the next map".into()),
            (_, true, _) => Some("takes hold at the next launch".into()),
            _ => None,
        };
        if let Some(note) = note {
            ui.same_line();
            ui.text_disabled(note);
        }
    }

    /// A whole number on a bar: sent when the bar is let go, not along the drag.
    fn graphics_bar(&mut self, ui: &Ui, row: &Row, id: &str, (lo, hi): (f32, f32), now: f32) {
        let mut v = DRAG.with(|d| d.borrow().as_ref().filter(|(k, _)| *k == row.key).map(|(_, v)| *v)).unwrap_or(now);
        let bar = ValueBar { label: "", lo, hi, decimals: 0, unit: "" };
        if controls::value_bar(ui, id, &mut v, BAR, bar) {
            DRAG.with(|d| *d.borrow_mut() = Some((row.key.clone(), v.round())));
        }
        let held = ui.is_item_active();
        let send = DRAG.with(|d| {
            let mut d = d.borrow_mut();
            match d.as_ref() {
                Some((k, v)) if *k == row.key && !held => {
                    let v = *v;
                    *d = None;
                    Some(v)
                }
                _ => None,
            }
        });
        if let Some(v) = send {
            self.play.request(R::VrEditor(EditorOp::Graphics(Some((row.key.clone(), json!(v as i64))))));
        }
    }

    // Headset ----------------------------------------------------------

    fn vr_headset(&mut self, ui: &Ui, gpu: &mut Gpu<'_>) {
        if !self.play.is_paired() {
            return self.vr_empty(ui, "Pair a game to see through the headset");
        }
        let on = self.play.vr.on();
        if !on {
            self.vr_empty(ui, "The headset service is off: enable VR to see through the headset");
            if controls::action_off(ui, "Enable VR", "vr-editor-enable", self.play.vr.busy().then_some("Waiting for the game")) {
                self.play.request(R::Vr(VrOp::Enable { lan: false }));
            }
            return;
        }
        let stream = self.play.editor.stream;
        if controls::switch(ui, "Stream", "vr-editor-stream", stream.on) {
            self.play.request(R::VrEditor(EditorOp::Stream { on: Some(!stream.on), fps: None }));
        }
        ui.same_line();
        let mut fps = stream.fps;
        let bar = ValueBar { label: "Rate", lo: STREAM_FPS.0, hi: STREAM_FPS.1, decimals: 0, unit: "per s" };
        if controls::value_bar(ui, "vr-editor-fps", &mut fps, 140.0, bar) {
            self.play.request(R::VrEditor(EditorOp::Stream { on: None, fps: Some(fps) }));
        }
        let shown = self.play.vr.shot.as_ref().and_then(|s| self.game_view.vr_shot(s, gpu).map(|t| (t, s.size)));
        match shown {
            Some((tex, [w, h])) => {
                let wide = ui.content_region_avail()[0].max(64.0);
                ui.image(tex, [wide, wide * h as f32 / w.max(1) as f32]);
                ui.text_disabled(format!("Both eyes, {w}x{h}{}", if stream.on { format!(", frame {}", stream.frames) } else { String::new() }));
            }
            None if stream.on => self.vr_empty(ui, "Waiting for the first frame from the headset"),
            None => self.vr_empty(ui, "Stream is off: switch it on to watch the headset's eyes"),
        }
    }

    // Body -------------------------------------------------------------

    /// The game's own picture, fitted to the width, as a rectangle to
    /// orbit by: the pixels and whether the pointer is on it.
    fn vr_picture(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>) -> Option<bool> {
        let picture = app.pairing.picture.as_mut()?;
        picture.poll(Instant::now());
        let tex = self.game_view.upload(picture, gpu)?;
        let frame = picture.frame()?;
        let (w, h) = (frame.width as f32, frame.height as f32);
        let wide = ui.content_region_avail()[0].clamp(64.0, 640.0);
        ui.image(tex, [wide, wide * h / w.max(1.0)]);
        Some(ui.is_item_hovered())
    }

    fn orbit_bars(&mut self, ui: &Ui) {
        let o = self.play.bench.orbit;
        let (mut az, mut dist, mut height) = (o.azimuth_deg, o.distance_m, o.height_m);
        let mut patch = OrbitPatch::default();
        let bars = [
            ("Around", &mut az, -180.0, 180.0, 0, "deg", 0),
            ("Distance", &mut dist, Orbit::DISTANCE.0, Orbit::DISTANCE.1, 1, "m", 1),
            ("Height", &mut height, Orbit::HEIGHT.0, Orbit::HEIGHT.1, 1, "m", 2),
        ];
        for (label, v, lo, hi, decimals, unit, i) in bars {
            let bar = ValueBar { label, lo, hi, decimals, unit };
            if controls::value_bar(ui, &format!("vr-orbit-{i}"), v, BAR, bar) {
                match i {
                    0 => patch.azimuth_deg = Some(*v),
                    1 => patch.distance_m = Some(*v),
                    _ => patch.height_m = Some(*v),
                }
            }
        }
        if patch != OrbitPatch::default() {
            self.play.request(R::Bench(BenchOp::Orbit(patch)));
        }
    }

    /// Drag on the picture to walk round, wheel to come closer.
    fn orbit_drag(&mut self, ui: &Ui) {
        let o = self.play.bench.orbit;
        let [dx, dy] = ui.io().mouse_delta();
        let mut patch = OrbitPatch::default();
        if ui.is_mouse_down(MouseButton::Left) && (dx != 0.0 || dy != 0.0) {
            patch.azimuth_deg = Some(o.azimuth_deg - dx * 0.4);
            patch.height_m = Some(o.height_m + dy * 0.01);
        }
        let wheel = ui.io().mouse_wheel();
        if wheel != 0.0 {
            patch.distance_m = Some(o.distance_m * (1.0 - wheel * 0.08));
        }
        if patch != OrbitPatch::default() {
            self.play.request(R::Bench(BenchOp::Orbit(patch)));
        }
    }

    fn vr_body(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>) {
        if !self.play.is_paired() {
            return self.vr_empty(ui, "Pair a game to see your character from outside");
        }
        let mirror = self.play.bench.mirror;
        if controls::switch(ui, "Body view", "vr-editor-mirror", mirror) {
            self.play.request(R::Bench(BenchOp::Mirror(!mirror)));
        }
        ui.set_item_tooltip("A camera that follows the player round the body; it takes the game's view");
        if !mirror {
            return self.vr_empty(ui, "Body view is off: switch it on to orbit your character");
        }
        match self.vr_picture(ui, app, gpu) {
            Some(true) => self.orbit_drag(ui),
            Some(false) => {}
            None => self.vr_empty(ui, "Waiting for the game's picture"),
        }
        self.orbit_bars(ui);
    }

    // Hold -------------------------------------------------------------

    fn vr_hold(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>) {
        if !self.play.is_paired() {
            return self.vr_empty(ui, "Pair a game to see how you hold a weapon");
        }
        let label = self.play.bench.equipped.as_ref().map_or("Weapon".to_owned(), |w| w.name.clone());
        if controls::picker(ui, &label, "vr-hold-weapon") {
            ui.open_popup("vr-hold-weapons");
        }
        ui.set_item_tooltip("Give the player a weapon from content/vr/grips and show how it is held");
        if let Some(_p) = ui.begin_popup("vr-hold-weapons") {
            if self.play.bench.weapons.is_empty() {
                controls::readout(ui, "No grips found in content/vr", None);
            }
            for w in self.play.bench.weapons.clone() {
                let picked = self.play.bench.equipped.as_ref().is_some_and(|e| e.name == w.name);
                if ui.selectable_config(format!("{}  {}##vh-{}", w.name, w.class.name(), w.name)).selected(picked).build() {
                    self.play.request(R::VrEditor(EditorOp::Weapon(w.name)));
                    if !self.play.bench.mirror {
                        self.play.request(R::Bench(BenchOp::Mirror(true)));
                    }
                }
            }
        }
        if self.play.bench.mirror {
            if self.vr_picture(ui, app, gpu) == Some(true) {
                self.orbit_drag(ui);
            }
        } else {
            self.vr_empty(ui, "Pick a weapon to see it held");
        }
        self.hold_contact(ui, app);
    }

    /// The right hand's contact on the weapon, in centimetres: the grip tag's
    /// own value, sent to the game while the edit lease allows and saved to
    /// the tag's file.
    fn hold_contact(&mut self, ui: &Ui, app: &mut App) {
        if !self.play.grip.is_open() {
            return;
        }
        ui.text_colored(theme::DIM, "Right hand contact");
        let mut cm = self.play.grip.contact_cm();
        let half = cm.iter().map(|v| super::super::props::window(*v, 25.0)).fold(0.0, f32::max);
        let mut moved = false;
        let mut held = false;
        for (i, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
            if i > 0 {
                ui.same_line_with_spacing(0.0, 4.0);
            }
            let bar = ValueBar { label: axis, lo: -half, hi: half, decimals: 1, unit: "cm" };
            moved |= controls::value_bar(ui, &format!("vr-hold-{axis}"), &mut cm[i], 96.0, bar);
            held |= ui.is_item_active();
        }
        if moved {
            self.play.grip_drag(app, cm.map(|c| c / CM_PER_UNIT));
        } else if !held {
            self.play.grip_end_drag(app);
        }
        if controls::action_off(ui, "Undo", "vr-hold-undo", (!self.play.grip.can_undo()).then_some("Nothing to undo")) {
            self.play.grip_undo(app);
        }
        ui.same_line();
        if controls::action_off(ui, "Save to the grip tag", "vr-hold-save", (!self.play.grip.dirty()).then_some("Nothing to save")) {
            match self.play.grip_save() {
                Ok(path) => app.info(format!("grip saved to {}", path.display())),
                Err(why) => app.error(format!("grip: {why}")),
            }
        }
        match self.play.grip.outcome() {
            Outcome::Local(why) => ui.text_disabled(format!("Not in the game: {why}")),
            Outcome::Sent => ui.text_disabled("Sending"),
            Outcome::Applied(g) => ui.text_disabled(format!("In the game: generation {g}")),
            Outcome::Refused(why) => ui.text_colored(theme::WARN, why),
        }
        if let Some(why) = self.play.grip_preview_blocked(app) {
            ui.text_disabled(why);
        }
    }

    // Keys -------------------------------------------------------------

    fn vr_keys(&mut self, ui: &Ui) {
        let listening = self.play.editor.keys.listening.clone();
        for slot in SLOTS {
            let input = self.play.editor.keys.map.get(slot.id).and_then(vr_keys::input);
            let changed = self.play.editor.keys.map.changed(slot.id);
            ui.text_colored(if changed { theme::TEXT } else { theme::DIM }, slot.name);
            ui.set_item_tooltip(slot.does);
            ui.same_line_with_pos(170.0);
            let waiting = listening.as_deref() == Some(slot.id);
            let label = if waiting { "Press a button".to_owned() } else { input.map_or("None".into(), |i| i.name.to_owned()) };
            if controls::action(ui, &label, &format!("vr-key-{}", slot.id)) {
                let op = if waiting { KeysOp::Cancel } else { KeysOp::Listen(slot.id.to_owned()) };
                self.play.request(R::VrEditor(EditorOp::Keys(op)));
            }
            ui.set_item_tooltip(if waiting { "Click to stop listening" } else { "Click, then press the button on the controller" });
            ui.same_line();
            if controls::picker(ui, "List", &format!("vr-key-pick-{}", slot.id)) {
                ui.open_popup(&format!("vr-key-list-{}", slot.id));
            }
            ui.set_item_tooltip("Choose the input from a list");
            if let Some(_p) = ui.begin_popup(&format!("vr-key-list-{}", slot.id)) {
                for i in INPUTS {
                    let taken = self.play.editor.keys.map.slot_of(i.id).and_then(vr_keys::slot).map_or(String::new(), |s| format!("  {}", s.name));
                    let picked = input.is_some_and(|c| c.id == i.id);
                    if ui.selectable_config(format!("{}{taken}##{}-{}", i.name, slot.id, i.id)).selected(picked).build() {
                        self.play.request(R::VrEditor(EditorOp::Keys(KeysOp::Bind { slot: slot.id.to_owned(), input: i.id.to_owned() })));
                    }
                }
            }
            if changed {
                ui.same_line();
                if controls::action(ui, "Reset", &format!("vr-key-reset-{}", slot.id)) {
                    self.play.request(R::VrEditor(EditorOp::Keys(KeysOp::Reset(Some(slot.id.to_owned())))));
                }
            }
        }
        let keys = &self.play.editor.keys;
        let (factory, dirty) = (keys.map.is_factory(), keys.dirty());
        if controls::action_off(ui, "Reset all", "vr-keys-reset", factory.then_some("Every key is on the headset's own")) {
            self.play.request(R::VrEditor(EditorOp::Keys(KeysOp::Reset(None))));
        }
        ui.same_line();
        if controls::action_off(ui, "Save", "vr-keys-save", (!dirty).then_some("Nothing to save")) {
            self.play.request(R::VrEditor(EditorOp::Keys(KeysOp::Save)));
        }
        if self.play.editor.keys.applied == Some(false) {
            ui.text_disabled("The game does not take a key map live yet: Save keeps it in content/vr/bindings.yaml");
        }
    }

    // Record -----------------------------------------------------------

    fn vr_record(&mut self, ui: &Ui) {
        if !self.play.is_paired() {
            return self.vr_empty(ui, "Pair a game to record and replay the headset's motion");
        }
        if let Some(s) = &self.play.editor.record.status {
            controls::readout(ui, &format!("The game holds {:.0} s of motion, {} samples", s.span_s, s.samples), None);
        }
        if controls::action(ui, "Save the last minutes", "vr-record-save") {
            self.play.request(R::VrEditor(EditorOp::Record(RecordOp::Save(None))));
        }
        ui.same_line();
        if controls::action(ui, "Refresh", "vr-record-refresh") {
            self.play.request(R::VrEditor(EditorOp::Record(RecordOp::Status)));
            self.play.request(R::Vr(VrOp::Recordings));
        }
        let file = self.play.bench.file.clone().or_else(|| self.play.vr.picked.clone());
        if controls::picker(ui, file.as_deref().unwrap_or("Recording"), "vr-record-file") {
            self.play.request(R::Vr(VrOp::Recordings));
            ui.open_popup("vr-record-files");
        }
        if let Some(_p) = ui.begin_popup("vr-record-files") {
            if self.play.vr.recordings.is_empty() {
                controls::readout(ui, "No recordings yet", None);
            }
            for f in self.play.vr.recordings.clone() {
                let line = format!("{}  {:.0} s##vrf-{}", f.name, f.span_s, f.name);
                if ui.selectable_config(line).selected(file.as_deref() == Some(f.name.as_str())).build() {
                    self.play.vr.picked = Some(f.name.clone());
                    self.play.bench.file = Some(f.name);
                }
            }
        }
        let mut speed = self.play.bench.speed as f32;
        let bar = ValueBar { label: "Speed", lo: 0.25, hi: 2.0, decimals: 2, unit: "x" };
        if controls::value_bar(ui, "vr-record-speed", &mut speed, 160.0, bar) {
            self.play.request(R::Bench(BenchOp::Source {
                mode: crate::play::vr_bench::SourceMode::Replay,
                file: None,
                speed: Some(f64::from(speed)),
            }));
        }
        let playing = self.play.bench.playing;
        let off = file.is_none().then_some("Pick a recording first");
        if !playing {
            if controls::action_off(ui, "Replay", "vr-record-play", off) {
                self.play.request(R::Bench(BenchOp::Play { file: None, speed: None }));
            }
        } else if controls::action(ui, "Stop replay", "vr-record-stop") {
            self.play.request(R::Bench(BenchOp::Stop));
        }
        ui.text_disabled("A replay moves the headset, body and hold views as the headset did");
    }
}
