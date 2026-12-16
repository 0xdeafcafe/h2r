//! The voice document's **Inventory**, under Setup: what the disc and the
//! level store hold for voice datasets, by game, and this character's
//! share, read only (`app::voice_inventory`, the same report as the agent
//! API's `voice.inventory`). docs/apps/studio/voice-cloning.md,
//! "Inventory".
use dear_imgui_rs::{TableColumnFlags, TableColumnWidth, Ui};
use serde_json::Value;

use crate::app::App;
use crate::app::voice_inventory::State;
use crate::theme;
use crate::voice::inventory::Query;

/// The report as drawn: when it was read, the whole and this character's.
#[derive(Default)]
pub(super) struct Shown {
    at_ms: u64,
    character: String,
    all: Value,
    mine: Value,
    /// Why the last Read sources was refused.
    note: Option<String>,
}

fn n(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}

fn minutes(seconds: &Value) -> String {
    format!("{:.1}", seconds.as_f64().unwrap_or(0.0) / 60.0)
}

fn percent(share: &Value) -> String {
    format!("{:.0}%", share.as_f64().unwrap_or(0.0) * 100.0)
}

pub(super) fn draw(ui: &Ui, app: &mut App, shown: &mut Shown, character: &str) {
    theme::section(ui, "Inventory");
    ui.text_disabled("What your disc and the imported Halo 1 and Halo 3 levels hold for voices. Reads only.");
    let state = app.voices.inventory.state();
    match &state {
        State::Reading { done, total, map, .. } => {
            let f = if *total > 0 { *done as f32 / *total as f32 } else { 0.0 };
            let w = (ui.content_region_avail()[0] - 90.0).max(60.0);
            ui.progress_bar(f)
                .size([w, theme::row_h()])
                .overlay_text(format!("{done}/{total} maps · {map}"))
                .build();
            ui.same_line();
            if theme::ButtonKind::Secondary.draw(ui, "Cancel##voice-inventory-cancel") {
                app.voices.inventory.cancel();
            }
            // The bar moves with each map read.
            crate::perf::keep_drawing("voice inventory");
        }
        _ => {
            let label = if state == State::Ready { "Read again##voice-inventory" } else { "Read sources##voice-inventory" };
            if theme::ButtonKind::Secondary.draw(ui, label)
                && let Err(e) = app.voice_inventory_start()
            {
                shown.note = Some(e.readable());
            }
            if let State::Failed(why) = &state {
                ui.text_colored(theme::WARN, why);
            }
            if let Some(why) = &shown.note {
                ui.text_colored(theme::WARN, why);
            }
        }
    }
    let Some(done) = app.voices.inventory.last() else {
        return;
    };
    if shown.at_ms != done.at_ms || shown.character != character {
        shown.at_ms = done.at_ms;
        shown.character = character.to_owned();
        shown.all = done.inventory.json(&Query { limit: 1, ..Query::default() });
        shown.mine = done.inventory.json(&Query { character: Some(character.to_owned()), limit: 1, ..Query::default() });
    }
    let games = shown.all["games"].as_array().cloned().unwrap_or_default();
    let flags = theme::table_flags();
    if let Some(_t) = ui.begin_table_with_flags("##voice-inventory", 6, flags) {
        ui.table_setup_column("Game", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(2.0)));
        for c in ["Usable min", "Subtitled", "Transcribed", "Waiting", "Coverage"] {
            ui.table_setup_column(c, TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
        }
        theme::table_head(ui, &[1, 2, 3, 4, 5]);
        for g in &games {
            ui.table_next_row();
            ui.table_next_column();
            ui.text(g["name"].as_str().unwrap_or_default());
            if ui.is_item_hovered() {
                let a = &g["alignment"];
                crate::ui::controls::tooltip_data_now(ui, &[
                    format!("{} maps, {} clips ({} kept)", g["maps"], g["clips"], g["kept"]["clips"]),
                    format!("Matches: {} exact, {} normalised, {} fuzzy", a["exact"], a["normalised"], a["fuzzy"]),
                    format!("Ambiguous: {} tags, {} subtitles claimed twice", a["ambiguous_tags"], a["contested_subtitles"]),
                    format!("Unmatched: {} clips, {} subtitles", a["unmatched_clips"], a["unmatched_subtitles"]),
                ]);
            }
            ui.table_next_column();
            theme::cell_right(ui, &minutes(&g["kept"]["seconds"]));
            for k in ["subtitle", "asr", "pending"] {
                ui.table_next_column();
                theme::cell_right(ui, &n(&g["text"][k]["clips"]).to_string());
            }
            ui.table_next_column();
            theme::cell_right(ui, &percent(&g["coverage"]["by_seconds"]));
        }
    }
    let m = &shown.mine["total"];
    ui.text_disabled(format!(
        "This voice: {} min usable in {} clips; {} subtitled, {} transcribed, {} waiting ({} subtitled by time)",
        minutes(&m["kept"]["seconds"]),
        n(&m["kept"]["clips"]),
        n(&m["text"]["subtitle"]["clips"]),
        n(&m["text"]["asr"]["clips"]),
        n(&m["text"]["pending"]["clips"]),
        percent(&m["coverage"]["by_seconds"]),
    ));
    let failed = shown.all["maps_failed"].as_array().map_or(0, Vec::len);
    if failed > 0 {
        ui.text_colored(theme::WARN, format!("{failed} maps did not read: voice.inventory lists them"));
    }
}
