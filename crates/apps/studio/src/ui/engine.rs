//! The Engine bench's rows (docs/apps/studio/frame.md, "The game"): the
//! paired game's render pass groups as boxes, and its frame timing as
//! rows. Both are `app.pairing.engine`, read from the game by
//! `play::engine` and shown by `bench.engine` as the same numbers.
use crate::theme;
use dear_imgui_rs::Ui;

use crate::app::App;
use crate::play::engine::Ask;

/// Draws the pass boxes and the timing table. A box changed asks the game
/// for `render.pass.set` (on releases the override); the bench's rows are
/// read again while this is drawn.
pub fn draw(ui: &Ui, app: &mut App) {
    app.pairing.engine.wanted = true;
    ui.text_disabled("RENDER PASSES");
    let toggles = app.pairing.engine.toggles();
    if toggles.is_empty() {
        ui.text_disabled(app.pairing.engine.note.as_deref().unwrap_or("Waiting for the game's passes"));
    }
    let mut asks = Vec::new();
    for t in &toggles {
        let mut on = t.on;
        if theme::checkbox(ui, &format!("{}##engine-{}", t.label, t.id), &mut on) {
            let mode = if on { "on" } else { "off" };
            asks.push(Ask::Set { id: t.id.clone(), mode: mode.to_owned() });
        }
        if !t.scheduled {
            ui.same_line();
            ui.text_disabled("not scheduled");
        }
    }
    app.pairing.engine.asks.extend(asks);
    ui.separator();
    ui.text_disabled("PERF");
    match app.pairing.engine.perf() {
        None => ui.text_disabled("Waiting for the game's timing"),
        Some(perf) => {
            ui.text_disabled(format!("{:.0} fps over {} frames", perf.fps, perf.frames));
            if let Some(_t) = ui.begin_table("##engine-perf", 4) {
                ui.table_next_row();
                for head in ["", "mean ms", "p95", "max"] {
                    ui.table_next_column();
                    ui.text_disabled(head);
                }
                for r in &perf.rows {
                    ui.table_next_row();
                    ui.table_next_column();
                    ui.text(&r.label);
                    for v in [r.mean, r.p95, r.max] {
                        ui.table_next_column();
                        ui.text(format!("{v:.2}"));
                    }
                }
            }
        }
    }
    ui.separator();
}
