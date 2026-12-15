//! Engine > Rendering (docs/apps/studio/frame-world.md, "Engine pages"):
//! the paired game's renderer as it runs. Its pass groups and frame timing
//! are the bench's rows (`ui::engine`, `render.passes` and
//! `profile.capture` on the link); its GPU memory is the
//! `host.memory.gpu` census, read about once a second while the page is
//! shown (`play::engine::live`). The pass tree with Off and Solo on each
//! op stays in Render passes.
use std::time::Instant;

use dear_imgui_rs::{TableColumnFlags, TableColumnWidth, Ui};

use super::engine_page;
use crate::app::App;
use crate::play::engine::live::{State, Which, bytes};
use crate::theme;
use crate::ui::controls;

/// The Rendering page.
pub fn draw(ui: &Ui, app: &mut App) {
    let now = Instant::now();
    app.pairing.engine_live.want(Which::Rendering);
    if engine_page::offline(ui, app, Which::Rendering) {
        return;
    }
    super::engine::draw(ui, app);
    theme::group_header(ui, "GPU memory");
    let live = &app.pairing.engine_live;
    match live.state(Which::Rendering) {
        State::Offline => {}
        State::Waiting => ui.text_disabled("Reading the game"),
        State::Failed => {
            let why = live.gate(Which::Rendering).failed.clone().unwrap_or_default();
            controls::note(ui, &why, Some(theme::WARN));
        }
        State::Ready => {
            engine_page::age_line(ui, app, Which::Rendering, now);
            let rows = live.rendering.as_deref().unwrap_or_default();
            if rows.is_empty() {
                ui.text_disabled("The game named no GPU resources");
                return;
            }
            if let Some(_t) = ui.begin_table_with_flags("##engine-gpu", 2, theme::table_flags()) {
                ui.table_setup_column("Resource", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(3.0)));
                ui.table_setup_column("Size", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
                theme::table_head(ui, &[1]);
                for (name, value) in rows {
                    ui.table_next_row();
                    ui.table_next_column();
                    ui.text(name);
                    ui.table_next_column();
                    let text = if name.ends_with("_bytes") { bytes(*value as u64) } else { format!("{value}") };
                    theme::cell_right(ui, &text);
                }
            }
        }
    }
}
