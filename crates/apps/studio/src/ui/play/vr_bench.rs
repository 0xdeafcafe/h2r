//! The Game panel's **VR bench** section: a weapon, the mirror camera, the
//! motion source, the hold sliders, A/B and the verdict buttons
//! (docs/apps/studio/game-view.md, "VR bench"; `play::vr_bench`).
use dear_imgui_rs::Ui;

use crate::play::pair::Request as R;
use crate::play::vr::VrOp;
use crate::play::vr_bench::{Ab, BenchOp, Choice, HoldPatch, Slot, SourceMode};
use crate::theme;
use crate::ui::controls;

impl super::PlayUi {
    pub(super) fn vr_bench(&mut self, ui: &Ui) {
        self.bench_weapon(ui);
        let mut mirror = self.play.bench.mirror;
        if controls::toggle(ui, "Mirror camera", "vr-bench-mirror", &mut mirror) {
            self.play.request(R::Bench(BenchOp::Mirror(mirror)));
        }
        ui.set_item_tooltip("A view 2.5 m away, front-left of the player, that follows them");
        self.bench_source(ui);
        self.bench_hold(ui);
        let line = &self.play.bench.line;
        if !line.is_empty() {
            if self.play.bench.error {
                ui.text_colored(theme::WARN, line);
            } else {
                controls::readout(ui, line, None);
            }
        }
    }

    fn bench_weapon(&mut self, ui: &Ui) {
        let label = self.play.bench.equipped.as_ref().map_or("Weapon".to_owned(), |w| w.name.clone());
        if controls::picker(ui, &label, "vr-bench-weapon") {
            crate::ui::controls::open_popup_below(ui, "vr-bench-weapons");
        }
        ui.set_item_tooltip("Give the player a weapon from content/vr/grips");
        if let Some(_popup) = crate::ui::controls::begin_popup_below(ui, "vr-bench-weapons") {
            if self.play.bench.weapons.is_empty() {
                controls::readout(ui, "No grips found in content/vr", None);
            }
            for w in self.play.bench.weapons.clone() {
                let picked = self.play.bench.equipped.as_ref().is_some_and(|e| e.name == w.name);
                if ui
                    .selectable_config(format!("{}  {}##bw-{}", w.name, w.class.name(), w.name))
                    .selected(picked)
                    .build()
                {
                    self.play.request(R::Bench(BenchOp::Give(w.name)));
                }
            }
        }
    }

    fn bench_source(&mut self, ui: &Ui) {
        let modes = [SourceMode::Live, SourceMode::Replay, SourceMode::None];
        let at = modes.iter().position(|m| *m == self.play.bench.source).unwrap_or(0);
        let labels = ["Live headset", "Recording", "None"];
        if let Some(i) = controls::segmented(ui, &labels, "vr-bench-source", at) {
            self.play.request(R::Bench(BenchOp::Source { mode: modes[i], file: None, speed: None }));
        }
        if self.play.bench.source != SourceMode::Replay {
            return;
        }
        let file = self.play.bench.file.clone().or_else(|| self.play.vr.picked.clone());
        if controls::picker(ui, file.as_deref().unwrap_or("Recording"), "vr-bench-recording") {
            self.play.request(R::Vr(VrOp::Recordings));
            crate::ui::controls::open_popup_below(ui, "vr-bench-recordings");
        }
        if let Some(_popup) = crate::ui::controls::begin_popup_below(ui, "vr-bench-recordings") {
            if self.play.vr.recordings.is_empty() {
                controls::readout(ui, "No recordings yet", None);
            }
            for f in self.play.vr.recordings.clone() {
                let line = format!("{}  {:.0} s##br-{}", f.name, f.span_s, f.name);
                if controls::option_row(ui, line, file.as_deref() == Some(f.name.as_str())) {
                    self.play.request(R::Bench(BenchOp::Source {
                        mode: SourceMode::Replay,
                        file: Some(f.name),
                        speed: None,
                    }));
                }
            }
        }
        let mut speed = self.play.bench.speed as f32;
        let bar = crate::theme::ValueBar { label: "", lo: 0.25, hi: 2.0, decimals: 2, unit: "x" };
        if controls::value_row(ui, "vr-bench-speed", "Speed", &mut speed, bar, super::vr_editor::LABEL_W) {
            self.play.request(R::Bench(BenchOp::Source {
                mode: SourceMode::Replay,
                file: None,
                speed: Some(f64::from(speed)),
            }));
        }
        let off = file.is_none().then_some("Pick a recording first");
        if controls::action_off(ui, "Play recording", "vr-bench-play", off) {
            self.play.request(R::Bench(BenchOp::Play { file: None, speed: None }));
        }
        ui.same_line();
        if controls::action(ui, "Stop recording", "vr-bench-stop") {
            self.play.request(R::Bench(BenchOp::Stop));
        }
    }

    fn bench_hold(&mut self, ui: &Ui) {
        let Some((class, pair)) = self.play.bench.current() else {
            if controls::action(ui, "Read the game's hold", "vr-bench-read") {
                self.play.request(R::Bench(BenchOp::Ab(Ab::Show(Slot::A))));
            }
            return;
        };
        controls::readout(ui, &format!("Hold for {} (set {})", class.name(), pair.active.name().to_uppercase()), None);
        let at = usize::from(pair.active == Slot::B);
        if let Some(i) = controls::segmented(ui, &["A", "B"], "vr-bench-ab", at) {
            self.play.request(R::Bench(BenchOp::Ab(Ab::Show([Slot::A, Slot::B][i]))));
        }
        let mut hold = pair.get(pair.active);
        let mut patch = HoldPatch::default();
        // The number sits beside its bar, not under the thumb.
        let slide = |ui: &Ui, label: &str, lo: f32, hi: f32, v: &mut f32| -> bool {
            let (name, id) = label.split_once("##").unwrap_or((label, label));
            let bar = crate::theme::ValueBar { label: "", lo, hi, decimals: 2, unit: "" };
            controls::value_row(ui, id, name, v, bar, super::vr_editor::LABEL_W + 32.0)
        };
        if slide(ui, "Support reach, full (m)##vr-bench-in", 0.0, 0.4, &mut hold.support_in_m) {
            patch.support_in_m = Some(hold.support_in_m);
        }
        if slide(ui, "Support reach, none (m)##vr-bench-out", 0.0, 0.6, &mut hold.support_out_m) {
            patch.support_out_m = Some(hold.support_out_m);
        }
        let mut shoulder = hold.shoulder;
        let mut moved = false;
        for (i, axis) in ["Forward", "Out", "Up"].into_iter().enumerate() {
            moved |= slide(ui, &format!("Shoulder {axis}##vr-bench-sh{i}"), -0.3, 0.3, &mut shoulder[i]);
        }
        if moved {
            patch.shoulder = Some(shoulder);
        }
        if slide(ui, "Damping cutoff (Hz)##vr-bench-cut", 0.1, 10.0, &mut hold.damping_cutoff_hz) {
            patch.damping_cutoff_hz = Some(hold.damping_cutoff_hz);
        }
        if slide(ui, "Damping speed gain##vr-bench-beta", 0.0, 10.0, &mut hold.damping_beta) {
            patch.damping_beta = Some(hold.damping_beta);
        }
        if patch != HoldPatch::default() {
            self.play.request(R::Bench(BenchOp::Hold { class: None, slot: None, patch }));
        }
        if controls::action(ui, "Copy to the other set", "vr-bench-copy") {
            let (from, to) = (pair.active, pair.active.other());
            self.play.request(R::Bench(BenchOp::Ab(Ab::Copy { from, to })));
        }
        ui.same_line();
        if controls::action(ui, "Save to content/vr", "vr-bench-save") {
            self.play.request(R::Bench(BenchOp::Save));
        }
        for (choice, label) in [(Choice::Better, "Better"), (Choice::Same, "Same"), (Choice::Worse, "Worse")] {
            if controls::action(ui, label, &format!("vr-bench-{}", choice.name())) {
                self.play.request(R::Bench(BenchOp::Verdict { choice, note: None }));
            }
            ui.same_line();
        }
        ui.new_line();
    }
}
