//! View > Performance: the frame timing `studio.perf` reads, over the
//! window (crate::perf, docs/apps/studio/agent-api/agent-api.md, "studio.perf").

use crate::ui::controls;
use dear_imgui_rs::{Condition, Ui, WindowFlags};

use crate::perf;

/// The overlay's state: shown or not, and the summary it last drew.
#[derive(Default)]
pub(super) struct PerfOverlay {
    pub open: bool,
    /// The summary and the frame count it was made at: remade a few times
    /// a second, not every frame.
    shown: Option<(u64, perf::Stats)>,
}

/// Frames between remade summaries.
const EVERY: u64 = 15;

impl PerfOverlay {
    pub fn draw(&mut self, ui: &Ui) {
        if !self.open {
            return;
        }
        let drawn = perf::with(|r| r.drawn);
        if self.shown.as_ref().is_none_or(|(at, _)| drawn >= at + EVERY || drawn < *at) {
            self.shown = Some((drawn, perf::stats(None, perf::TOP)));
        }
        let Some((_, s)) = &self.shown else { return };
        let mut open = true;
        let mut reset = false;
        // Over the work area's top right corner, under the window's top rows, growing left and down.
        controls::anchored_window(ui, "Performance###perf-overlay", controls::Host::main(ui), controls::Anchor::TopRight, [12.0, super::shell::chrome::HEIGHT + 8.0], WindowFlags::NO_FOCUS_ON_APPEARING)
            .size([360.0, 0.0], Condition::FirstUseEver)
            .opened(&mut open)
            .build(|| {
                ui.text(format!(
                    "{:.2} ms mean   p95 {:.2}   max {:.2}",
                    s.mean_ms, s.p95_ms, s.max_ms
                ));
                match s.fps {
                    Some(fps) => ui.text_disabled(format!("{fps:.0} fps over {} frames", s.frames)),
                    None => ui.text_disabled(format!("{} frames", s.frames)),
                }
                if let Some(mean) = s.allocations_mean {
                    ui.text_disabled(format!(
                        "{mean:.0} allocations a frame, {} at most",
                        s.allocations_max.unwrap_or(0)
                    ));
                }
                ui.text_disabled(format!(
                    "redraw {}: {} ({} drawn, {} idle turns)",
                    s.mode.name(),
                    s.reason,
                    s.drawn,
                    s.skipped
                ));
                ui.separator();
                if let Some(_t) = ui.begin_table_with_flags("##perf-top", 3, crate::theme::table_flags()) {
                    for head in ["Stage", "Mean ms", "Max ms"] {
                        ui.table_setup_column(head, dear_imgui_rs::TableColumnFlags::NONE, None);
                    }
                    crate::theme::table_head(ui, &[1, 2]);
                    for c in &s.top {
                        ui.table_next_row();
                        ui.table_next_column();
                        ui.text(c.stage);
                        ui.table_next_column();
                        crate::theme::cell_right(ui, &format!("{:.3}", c.mean_ms));
                        ui.table_next_column();
                        crate::theme::cell_right(ui, &format!("{:.3}", c.max_ms));
                    }
                }
                reset = controls::ghost(ui, "Reset", "perf-reset");
            });
        if reset {
            perf::with(perf::Recorder::reset);
            self.shown = None;
        }
        if !open {
            self.open = false;
        }
    }
}
