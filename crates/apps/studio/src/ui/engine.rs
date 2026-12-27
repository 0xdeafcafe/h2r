//! The Engine bench's rows (docs/apps/studio/frame.md, "The game"): the
//! paired game's render pass groups as boxes, and its frame timing as
//! rows. Both are `app.pairing.engine`, read from the game by
//! `play::engine` and shown by `bench.engine` as the same numbers. A
//! section is drawn when it has data; until either has some, one quiet
//! status line says what is awaited.
use crate::theme;
use crate::ui::kit::tips;
use dear_imgui_rs::{TableColumnFlags, TableColumnWidth, Ui};

use crate::app::App;
use crate::play::engine::Ask;

/// Draws the pass boxes and the timing table. A box changed asks the game
/// for `render.pass.set` (on releases the override); the bench's rows are
/// read again while this is drawn.
pub fn draw(ui: &Ui, app: &mut App) {
    app.pairing.engine.wanted = true;
    let toggles = app.pairing.engine.toggles();
    let perf = app.pairing.engine.perf();
    if toggles.is_empty() && perf.is_none() {
        let waiting = match app.pairing.engine.note.as_deref() {
            Some(note) => crate::plain::told(note),
            None => "Waiting for the game's passes and timing".to_owned(),
        };
        ui.text_disabled(waiting);
        return;
    }
    if !toggles.is_empty() {
        theme::group_header(ui, "Render passes");
        let mut asks = Vec::new();
        for t in &toggles {
            let mut on = t.on;
            if tips::told(ui, theme::checkbox(ui, &format!("{}##engine-{}", t.label, t.id), &mut on), "Draws this pass of the running game's picture, or leaves it out") {
                let mode = if on { "on" } else { "off" };
                asks.push(Ask::Set { id: t.id.clone(), mode: mode.to_owned() });
            }
            if !t.scheduled {
                ui.same_line();
                ui.text_disabled("not scheduled");
            }
        }
        app.pairing.engine.asks.extend(asks);
    }
    if let Some(perf) = perf {
        theme::group_header(ui, "Timing");
        ui.text_disabled(format!("{:.0} fps over {} frames", perf.fps, perf.frames));
        if let Some(_t) = ui.begin_table_with_flags("##engine-perf", 4, theme::table_flags()) {
            ui.table_setup_column("Pass", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(2.0)));
            for head in ["Mean ms", "p95", "Max"] {
                ui.table_setup_column(head, TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
            }
            theme::table_head(ui, &[1, 2, 3]);
            for r in &perf.rows {
                ui.table_next_row();
                ui.table_next_column();
                ui.text(&r.label);
                for v in [r.mean, r.p95, r.max] {
                    ui.table_next_column();
                    theme::cell_right(ui, &format!("{v:.2}"));
                }
            }
        }
    }
}
