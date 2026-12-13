//! The VR workspace's inspector tabs after **Performance**: **Hold**,
//! **Body**, **Controls** and **Settings**, and the **Test pose** fold at its
//! foot (docs/apps/studio/game-view.md, "Enable VR").
use std::cell::{Cell, RefCell};

use dear_imgui_rs::Ui;
use serde_json::json;

use super::vr_editor::LABEL_W;
use crate::app::App;
use crate::play::grip::{CM_PER_UNIT, Outcome};
use crate::play::pair::Request as R;
use crate::play::vr::VrOp;
use crate::play::vr_bench::{BenchOp, Class, Orbit, OrbitPatch, SourceMode};
use crate::play::vr_editor::{EditorOp, KeysOp, Row, RowKind, STREAM_FPS, SettingGroup, plain_words};
use crate::play::vr_keys::{self, SLOTS};
use crate::theme::{self, ValueBar};
use crate::ui::controls;

thread_local! {
    /// Whether the Test pose fold was open last frame: the tab's body
    /// leaves it that much room.
    static POSE_OPEN: Cell<bool> = const { Cell::new(false) };
    /// A setting's bar being dragged: its key and value, sent when let go.
    static DRAG: RefCell<Option<(String, f32)>> = const { RefCell::new(None) };
    /// Open or close the Test pose fold on its next draw (the frame shots).
    static POSE_NEXT: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Open or close the Test pose fold (the frame shots).
#[cfg(test)]
pub(crate) fn open_test_pose(open: bool) {
    POSE_NEXT.with(|p| p.set(Some(open)));
}

/// A weapon class in the editor's words.
pub(super) fn class_words(c: Class) -> &'static str {
    match c {
        Class::OneHand => "One hand",
        Class::TwoHand => "Two hands",
        Class::Shoulder => "Shoulder",
    }
}

impl super::PlayUi {
    /// A tab with nothing to show: one quiet line.
    fn vr_quiet(&self, ui: &Ui, line: &str) {
        ui.dummy([0.0, 6.0]);
        controls::readout(ui, line, None);
    }

    // Hold -------------------------------------------------------------

    pub(super) fn vr_hold(&mut self, ui: &Ui, app: &mut App) {
        if !self.play.is_paired() {
            return self.vr_quiet(ui, "Start a VR test to tune how a weapon is held.");
        }
        theme::group_header(ui, "Weapon");
        controls::row_label(ui, "In the hands", LABEL_W);
        let label = self.play.bench.equipped.as_ref().map_or("None".to_owned(), |w| format!("{}  ·  {}", w.name, class_words(w.class)));
        if let Some(_list) = controls::menu(ui, &label, "vr-hold-weapon", "Give the player a weapon from content/vr/grips") {
            if self.play.bench.weapons.is_empty() {
                controls::readout(ui, "No grips in content/vr", None);
            }
            for w in self.play.bench.weapons.clone() {
                let picked = self.play.bench.equipped.as_ref().is_some_and(|e| e.name == w.name);
                if ui.selectable_config(format!("{}  ·  {}##vh-{}", w.name, class_words(w.class), w.name)).selected(picked).build() {
                    self.play.request(R::VrEditor(EditorOp::Weapon(w.name)));
                    super::vr_editor::show_view(super::vr_editor::View::Body);
                }
            }
        }
        self.vr_hold_tuning(ui);
        self.vr_hold_contact(ui, app);
    }

    /// The hold's tuning for the equipped class: the A/B sets, the support
    /// hand, the shoulder and the aim filter, and the verdict.
    fn vr_hold_tuning(&mut self, ui: &Ui) {
        use crate::play::vr_bench::{Ab, Choice, HoldPatch, Slot};
        let Some((class, pair)) = self.play.bench.current() else {
            theme::group_header(ui, "Hold");
            if controls::action(ui, "Read the game's hold", "vr-hold-read") {
                self.play.request(R::Bench(BenchOp::Ab(Ab::Show(Slot::A))));
            }
            return;
        };
        theme::group_header(ui, &format!("Hold · {}", class_words(class)));
        controls::row_label(ui, "Set in force", LABEL_W);
        let at = usize::from(pair.active == Slot::B);
        if let Some(i) = controls::segmented(ui, &["A", "B"], "vr-hold-ab", at) {
            self.play.request(R::Bench(BenchOp::Ab(Ab::Show([Slot::A, Slot::B][i]))));
        }
        ui.same_line();
        let other = pair.active.other().name().to_uppercase();
        if controls::ghost(ui, &format!("Copy to {other}"), "vr-hold-copy") {
            let (from, to) = (pair.active, pair.active.other());
            self.play.request(R::Bench(BenchOp::Ab(Ab::Copy { from, to })));
        }
        let mut hold = pair.get(pair.active);
        let mut patch = HoldPatch::default();
        let row = |ui: &Ui, id: &str, name: &str, v: &mut f32, lo: f32, hi: f32, decimals: usize, unit: &str| {
            controls::value_row(ui, id, name, v, ValueBar { label: "", lo, hi, decimals, unit }, LABEL_W)
        };
        if row(ui, "vr-hold-in", "Support, full", &mut hold.support_in_m, 0.0, 0.4, 2, "m") {
            patch.support_in_m = Some(hold.support_in_m);
        }
        ui.set_item_tooltip("How far the support hand reaches with the weapon held fully");
        if row(ui, "vr-hold-out", "Support, none", &mut hold.support_out_m, 0.0, 0.6, 2, "m") {
            patch.support_out_m = Some(hold.support_out_m);
        }
        let mut shoulder = hold.shoulder;
        let mut moved = false;
        for (i, axis) in ["Shoulder forward", "Shoulder out", "Shoulder up"].into_iter().enumerate() {
            moved |= row(ui, &format!("vr-hold-sh{i}"), axis, &mut shoulder[i], -0.3, 0.3, 2, "m");
        }
        if moved {
            patch.shoulder = Some(shoulder);
        }
        if row(ui, "vr-hold-cut", "Steadying", &mut hold.damping_cutoff_hz, 0.1, 10.0, 1, "Hz") {
            patch.damping_cutoff_hz = Some(hold.damping_cutoff_hz);
        }
        if row(ui, "vr-hold-beta", "Follow speed", &mut hold.damping_beta, 0.0, 10.0, 1, "") {
            patch.damping_beta = Some(hold.damping_beta);
        }
        if patch != HoldPatch::default() {
            self.play.request(R::Bench(BenchOp::Hold { class: None, slot: None, patch }));
        }
        ui.dummy([0.0, 2.0]);
        controls::row_label(ui, &format!("{} against {other}", pair.active.name().to_uppercase()), LABEL_W);
        for (i, (choice, label)) in [(Choice::Better, "Better"), (Choice::Same, "Same"), (Choice::Worse, "Worse")].into_iter().enumerate() {
            if i > 0 {
                ui.same_line_with_spacing(0.0, 4.0);
            }
            if controls::action(ui, label, &format!("vr-hold-{}", choice.name())) {
                self.play.request(R::Bench(BenchOp::Verdict { choice, note: None }));
            }
        }
        ui.dummy([0.0, 2.0]);
        if controls::action(ui, "Save the hold", "vr-hold-save-tuning") {
            self.play.request(R::Bench(BenchOp::Save));
        }
        ui.set_item_tooltip("Write the set in force into content/vr/tuning.vr.yaml");
    }

    /// The right hand's contact on the weapon, in centimetres: the grip
    /// tag's own value, sent to the game while the edit lease allows.
    fn vr_hold_contact(&mut self, ui: &Ui, app: &mut App) {
        if !self.play.grip.is_open() {
            return;
        }
        theme::group_header(ui, "Right hand on the grip");
        let mut cm = self.play.grip.contact_cm();
        let half = cm.iter().map(|v| super::super::props::window(*v, 25.0)).fold(0.0, f32::max);
        let mut moved = false;
        let mut held = false;
        for (i, axis) in ["Forward", "Left", "Up"].into_iter().enumerate() {
            let bar = ValueBar { label: "", lo: -half, hi: half, decimals: 1, unit: "cm" };
            moved |= controls::value_row(ui, &format!("vr-grip-{i}"), axis, &mut cm[i], bar, LABEL_W);
            held |= ui.is_item_active();
        }
        if moved {
            self.play.grip_drag(app, cm.map(|c| c / CM_PER_UNIT));
        } else if !held {
            self.play.grip_end_drag(app);
        }
        if controls::action_off(ui, "Undo", "vr-grip-undo", (!self.play.grip.can_undo()).then_some("Nothing to undo")) {
            self.play.grip_undo(app);
        }
        ui.same_line();
        if controls::action_off(ui, "Save the grip", "vr-grip-save", (!self.play.grip.dirty()).then_some("Nothing to save")) {
            match self.play.grip_save() {
                Ok(path) => app.info(format!("grip saved to {}", path.display())),
                Err(why) => app.error(format!("grip: {why}")),
            }
        }
        let line = match self.play.grip.outcome() {
            Outcome::Local(why) => format!("Kept here only: {}", plain_words(&why)),
            Outcome::Sent => "Sending to the game".into(),
            Outcome::Applied(_) => "The game holds this grip".into(),
            Outcome::Refused(why) => plain_words(&why),
        };
        controls::readout(ui, &line, None);
    }

    // Body -------------------------------------------------------------

    pub(super) fn vr_body(&mut self, ui: &Ui) {
        if !self.play.is_paired() {
            return self.vr_quiet(ui, "Start a VR test to see your character from outside.");
        }
        theme::group_header(ui, "Camera");
        let mirror = self.play.bench.mirror;
        if controls::switch(ui, "Follow the body", "vr-body-mirror", mirror) {
            self.play.request(R::Bench(BenchOp::Mirror(!mirror)));
            if !mirror {
                super::vr_editor::show_view(super::vr_editor::View::Body);
            }
        }
        ui.set_item_tooltip("A camera that follows the player round the body; it takes the game's picture while on");
        let o = self.play.bench.orbit;
        let mut az = o.azimuth_deg;
        let mut dist = o.distance_m;
        let mut height = o.height_m;
        let mut patch = OrbitPatch::default();
        if controls::value_row(ui, "vr-body-az", "Round", &mut az, ValueBar { label: "", lo: -180.0, hi: 180.0, decimals: 0, unit: "°" }, LABEL_W) {
            patch.azimuth_deg = Some(az);
        }
        if controls::value_row(ui, "vr-body-dist", "Away", &mut dist, ValueBar { label: "", lo: Orbit::DISTANCE.0, hi: Orbit::DISTANCE.1, decimals: 1, unit: "m" }, LABEL_W) {
            patch.distance_m = Some(dist);
        }
        if controls::value_row(ui, "vr-body-height", "Eye height", &mut height, ValueBar { label: "", lo: Orbit::HEIGHT.0, hi: Orbit::HEIGHT.1, decimals: 1, unit: "m" }, LABEL_W) {
            patch.height_m = Some(height);
        }
        if patch != OrbitPatch::default() {
            self.play.request(R::Bench(BenchOp::Orbit(patch)));
        }
        let home = Orbit::default();
        let off = (o == home).then_some("The camera is where it starts");
        if controls::action_off(ui, "Reset camera", "vr-body-reset", off) {
            self.play.request(R::Bench(BenchOp::Orbit(OrbitPatch {
                azimuth_deg: Some(home.azimuth_deg),
                distance_m: Some(home.distance_m),
                height_m: Some(home.height_m),
            })));
        }
        controls::readout(ui, "Or drag the Body view to walk round, and scroll to come closer.", Some(theme::FAINT));

        theme::group_header(ui, "Motion");
        controls::row_label(ui, "Moved by", LABEL_W);
        let modes = [SourceMode::Live, SourceMode::Replay, SourceMode::None];
        let at = modes.iter().position(|m| *m == self.play.bench.source).unwrap_or(0);
        if let Some(i) = controls::segmented(ui, &["Live headset", "Recording", "Nothing"], "vr-body-source", at) {
            self.play.request(R::Bench(BenchOp::Source { mode: modes[i], file: None, speed: None }));
        }
        if self.play.bench.source == SourceMode::Replay {
            let file = self.play.bench.file.clone().or_else(|| self.play.vr.picked.clone());
            let playing = self.play.bench.playing;
            controls::readout(ui, &file.map_or("Pick a recording from Rec above.".into(), |f| {
                if playing { format!("Replaying {f}.") } else { format!("Selected: {f}. Start replay from Rec above.") }
            }), None);
        }
    }

    // Controls ---------------------------------------------------------

    pub(super) fn vr_controls(&mut self, ui: &Ui) {
        let listening = self.play.editor.keys.listening.clone();
        let paired = self.play.is_paired();
        controls::readout(ui, if paired { "Choose an action, then press a controller button to bind it." } else { "Start a VR test to listen for controller buttons. Reset and Save are available offline." }, None);
        let width = ui.content_region_avail()[0];
        // A column at the right holds each changed row's own Reset.
        let reset_w = 64.0;
        let label_w = LABEL_W.min((width - reset_w - 100.0).max(72.0));
        let cell_w = (width - label_w - 8.0 - reset_w - 6.0).max(40.0);
        ui.dummy([0.0, 4.0]);
        {
            let [x, y] = ui.cursor_screen_pos();
            let dl = theme::paint();
            dl.add_text([x, y], theme::FAINT, "Action");
            dl.add_text([x + label_w + 8.0, y], theme::FAINT, "Binding");
            ui.dummy([width, ui.text_line_height() + 4.0]);
        }
        for slot in SLOTS {
            let input = self.play.editor.keys.map.get(slot.id).and_then(vr_keys::input);
            let changed = self.play.editor.keys.map.changed(slot.id);
            let [x, y] = ui.cursor_screen_pos();
            let h = theme::control_h();
            let ty = y + ((h - ui.text_line_height()) * 0.5).round();
            theme::paint().add_text([x, ty], if changed { theme::TEXT } else { theme::DIM }, theme::fit(ui, slot.name, label_w));
            ui.set_cursor_screen_pos([x + label_w + 8.0, y]);
            let waiting = listening.as_deref() == Some(slot.id);
            let text = if waiting {
                format!("Press a button{}", controls::ELLIPSIS)
            } else {
                input.map_or("None".into(), |i| i.name.to_owned())
            };
            let disabled = ui.begin_disabled_with_cond(!paired);
            if controls::capture_cell(ui, &format!("vr-key-{}", slot.id), &text, waiting, cell_w) {
                let op = if waiting { KeysOp::Cancel } else { KeysOp::Listen(slot.id.to_owned()) };
                self.play.request(R::VrEditor(EditorOp::Keys(op)));
            }
            drop(disabled);
            ui.set_item_tooltip(if !paired { "Start a VR test to listen" } else if waiting { "Press the button on the controller, or click to stop" } else { slot.does });
            if changed {
                // The dot sits in the gap before the cell, clear of the name.
                let [_, cy] = ui.item_rect_min();
                theme::paint().add_circle([x + label_w + 3.0, cy + h * 0.5], 2.5, theme::ACCENT).filled(true).build();
                ui.set_cursor_screen_pos([x + label_w + 8.0 + cell_w + 6.0, y]);
                if controls::ghost(ui, "Reset", &format!("vr-key-reset-{}", slot.id)) {
                    self.play.request(R::VrEditor(EditorOp::Keys(KeysOp::Reset(Some(slot.id.to_owned())))));
                }
                ui.set_item_tooltip("Put this action back on the headset's own button");
            }
        }
        ui.dummy([0.0, 6.0]);
        let keys = &self.play.editor.keys;
        let (factory, dirty) = (keys.map.is_factory(), keys.dirty());
        if controls::action_off(ui, "Reset all", "vr-keys-reset", factory.then_some("Every action is on the headset's own button")) {
            self.play.request(R::VrEditor(EditorOp::Keys(KeysOp::Reset(None))));
        }
        ui.same_line();
        if controls::action_off(ui, "Save", "vr-keys-save", (!dirty).then_some("Nothing to save")) {
            self.play.request(R::VrEditor(EditorOp::Keys(KeysOp::Save)));
        }
        if self.play.editor.keys.applied == Some(false) {
            controls::readout(ui, "Saved for later: this game build reads its own key map.", None);
        }
    }

    // Settings ---------------------------------------------------------

    pub(super) fn vr_settings(&mut self, ui: &Ui) {
        let rows: Vec<Row> = self.play.editor.graphics.rows.clone();
        theme::group_header(ui, "Game");
        controls::row_label(ui, "Menu", LABEL_W);
        let off = (!self.play.is_paired()).then_some("Start a VR test first");
        if controls::action_off(ui, "Pause menu", "vr-pause-menu", off) {
            self.play.request(R::VrEditor(EditorOp::PauseMenu));
        }
        ui.set_item_tooltip("Open the game's own pause menu in the headset");
        for group in SettingGroup::ALL {
            let here: Vec<&Row> = rows.iter().filter(|r| SettingGroup::of(&r.key) == group).collect();
            let preview = group == SettingGroup::Picture && self.play.is_paired();
            if here.is_empty() && !preview {
                continue;
            }
            theme::group_header(ui, group.label());
            for row in here {
                self.vr_setting_row(ui, row);
            }
            if preview {
                let mut fps = self.play.editor.stream.fps;
                let bar = ValueBar { label: "", lo: STREAM_FPS.0, hi: STREAM_FPS.1, decimals: 0, unit: "a second" };
                if controls::value_row(ui, "vr-set-preview", "Studio preview", &mut fps, bar, LABEL_W) {
                    self.play.request(R::VrEditor(EditorOp::Stream { on: None, fps: Some(fps) }));
                }
                ui.set_item_tooltip("How often Studio shows the headset's eyes; the headset itself is not slowed");
            }
        }
        if rows.is_empty() {
            let line = if !self.play.is_paired() {
                "Start a VR test to change its settings."
            } else if self.play.editor.graphics.reading {
                "Reading the game's settings…"
            } else {
                "This game build lists no VR settings."
            };
            self.vr_quiet(ui, line);
        }
    }

    fn vr_setting_row(&mut self, ui: &Ui, row: &Row) {
        let id = format!("vr-set-{}", row.key);
        let set = |this: &mut Self, value: serde_json::Value| {
            this.play.request(R::VrEditor(EditorOp::Graphics(Some((row.key.clone(), value)))));
        };
        let name = row.label.trim_start_matches("VR ").to_owned();
        let _off = ui.begin_disabled_with_cond(row.locked.is_some());
        match &row.kind {
            RowKind::Bool => {
                let on = row.value.as_bool().unwrap_or(false);
                controls::row_label(ui, &name, LABEL_W);
                if controls::switch(ui, if on { "On" } else { "Off" }, &id, on) {
                    set(self, json!(!on));
                }
            }
            RowKind::Choice(choices) => {
                controls::row_label(ui, &name, LABEL_W);
                let labels: Vec<&str> = choices.iter().map(|(.., l)| l.as_str()).collect();
                let at = choices.iter().position(|(n, ..)| row.value.as_i64() == Some(*n)).unwrap_or(0);
                if choices.len() <= 4 {
                    if let Some(i) = controls::segmented(ui, &labels, &id, at) {
                        set(self, json!(choices[i].0));
                    }
                } else if let Some(_list) = controls::menu(ui, &row.shown(), &id, "") {
                    for (i, (n, _, label)) in choices.iter().enumerate() {
                        if ui.selectable_config(format!("{label}##{id}-{i}")).selected(i == at).build() {
                            set(self, json!(n));
                        }
                    }
                }
            }
            RowKind::Int { min, max, steps } => {
                let now = row.value.as_i64().unwrap_or(*min);
                if !steps.is_empty() && steps.len() <= 4 {
                    controls::row_label(ui, &name, LABEL_W);
                    let labels: Vec<&str> = steps.iter().map(|(_, l)| l.as_str()).collect();
                    let at = steps.iter().position(|(n, _)| *n == now).unwrap_or(0);
                    if let Some(i) = controls::segmented(ui, &labels, &id, at) {
                        set(self, json!(steps[i].0));
                    }
                } else {
                    let unit = if row.key.contains("scale") { "%" } else { "" };
                    let mut v = DRAG.with(|d| d.borrow().as_ref().filter(|(k, _)| *k == row.key).map(|(_, v)| *v)).unwrap_or(now as f32);
                    let bar = ValueBar { label: "", lo: *min as f32, hi: *max as f32, decimals: 0, unit };
                    if controls::value_row(ui, &id, &name, &mut v, bar, LABEL_W) {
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
                        set(self, json!(v as i64));
                    }
                }
            }
            RowKind::Resolution => {
                controls::row_label(ui, &name, LABEL_W);
                controls::readout(ui, &row.shown(), None);
            }
        }
        drop(_off);
        if !row.help.is_empty() {
            ui.set_item_tooltip(&row.help);
        }
        let note = match (&row.locked, row.pending, row.apply.as_str()) {
            (Some(by), ..) => Some(format!("Set by {by} for this run")),
            (_, true, "next_map") => Some("Takes hold at the next map".into()),
            (_, true, _) => Some("Takes hold when the game starts again".into()),
            _ => None,
        };
        if let Some(note) = note {
            let [x, _] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + LABEL_W, ui.cursor_screen_pos()[1]]);
            controls::readout(ui, &note, Some(theme::FAINT));
        }
    }

    // Test pose --------------------------------------------------------

    /// The room the Test pose fold takes at the inspector's foot.
    pub(super) fn vr_pose_height(&self) -> f32 {
        let row = theme::control_h() + theme::space().item_spacing[1];
        if POSE_OPEN.with(Cell::get) { row * 6.0 + 16.0 } else { row + 12.0 }
    }

    /// A pose for the game to draw with no headset on: head yaw, pitch and
    /// height and the hands, sent once (`vr.pose.set`).
    pub(super) fn vr_test_pose(&mut self, ui: &Ui) {
        let [x, y] = ui.cursor_screen_pos();
        theme::paint().add_line([x, y + 4.0], [x + ui.content_region_avail()[0], y + 4.0], theme::RULE).build();
        ui.dummy([0.0, 8.0]);
        if let Some(open) = POSE_NEXT.with(Cell::take) {
            ui.set_next_item_open(open);
        }
        let open = theme::fold(ui, "Test pose###vr-test-pose", false);
        POSE_OPEN.with(|p| p.set(open));
        if !open {
            return;
        }
        let mut pose = self.play.vr.pose;
        let bar = |lo, hi, decimals, unit| ValueBar { label: "", lo, hi, decimals, unit };
        controls::value_row(ui, "vr-pose-yaw", "Head turn", &mut pose.yaw_deg, bar(-180.0, 180.0, 0, "°"), LABEL_W);
        controls::value_row(ui, "vr-pose-pitch", "Head tilt", &mut pose.pitch_deg, bar(-80.0, 80.0, 0, "°"), LABEL_W);
        controls::value_row(ui, "vr-pose-height", "Head height", &mut pose.head[1], bar(0.2, 2.2, 2, "m"), LABEL_W);
        controls::row_label(ui, "Hands", LABEL_W);
        if controls::switch(ui, if pose.hands { "Shown" } else { "Hidden" }, "vr-pose-hands", pose.hands) {
            pose.hands = !pose.hands;
        }
        self.play.vr.pose = pose;
        let off = if !self.play.is_paired() {
            Some("Start a VR test first")
        } else if !self.play.vr.on() {
            Some("Turn VR on first")
        } else {
            None
        };
        if controls::action_off(ui, "Send pose", "vr-pose-send", off) {
            self.play.request(R::Vr(VrOp::Pose { yaw_deg: pose.yaw_deg, pitch_deg: pose.pitch_deg, head: pose.head, hands: pose.hands }));
        }
        ui.set_item_tooltip("The game holds a pose for a second: send it again to keep it");
        ui.same_line();
        let home = crate::play::vr::Pose::default();
        if controls::ghost(ui, "Reset", "vr-pose-reset") {
            self.play.vr.pose = home;
        }
        ui.set_item_tooltip("Put the sliders back on a standing head, hands shown (nothing is sent)");
    }
}
