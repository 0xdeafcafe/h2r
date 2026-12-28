//! The Engine bench's rows (docs/apps/studio/frame.md, "The game"): the
//! paired game's render pass groups as boxes, and its frame timing as
//! rows. Both are `app.pairing.engine`, read from the game by
//! `play::engine` and shown by `bench.engine` as the same numbers. A
//! section is drawn when it has data; until either has some, one quiet
//! status line says what is awaited.
use crate::ui::kit::words;
use crate::theme;
use crate::ui::kit::{row::Table, tips};
use dear_imgui_rs::{TableColumnWidth, Ui};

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
        words::muted(ui, waiting);
        return;
    }
    if !toggles.is_empty() {
        crate::ui::kit::words::group_header(ui, "Render passes");
        let mut asks = Vec::new();
        for t in &toggles {
            let mut on = t.on;
            if tips::told(ui, crate::ui::kit::button::inline::checkbox(ui, &format!("{}##engine-{}", t.label, t.id), &mut on), "Draws this pass of the running game's picture, or leaves it out") {
                let mode = if on { "on" } else { "off" };
                asks.push(Ask::Set { id: t.id.clone(), mode: mode.to_owned() });
            }
            if !t.scheduled {
                let status = "not scheduled";
                crate::ui::kit::bar::same_line_with_room(ui, ui.calc_text_size(status)[0]);
                words::muted(ui, status);
            }
        }
        app.pairing.engine.asks.extend(asks);
    }
    if let Some(perf) = perf {
        crate::ui::kit::words::group_header(ui, "Timing");
        words::muted(ui, format!("{:.0} fps over {} frames", perf.fps, perf.frames));
        if let Some(table) = Table::data(ui, "##engine-perf", 4, [0.0; 2]) {
            table.column("Pass", Some(TableColumnWidth::Stretch(2.0)));
            for head in ["Mean ms", "p95", "Max"] {
                table.column(head, Some(TableColumnWidth::Stretch(1.0)));
            }
            table.head(&[1, 2, 3]);
            for r in &perf.rows {
                table.row(0.0);
                table.next_cell();
                words::body(ui, &r.label);
                for v in [r.mean, r.p95, r.max] {
                    table.next_cell();
                    crate::ui::kit::row::cell_right(ui, &format!("{v:.2}"));
                }
            }
        }
    }
}
