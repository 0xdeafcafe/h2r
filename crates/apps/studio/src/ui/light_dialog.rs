//! The "Generate lightmaps..." dialog (docs/apps/studio/light-lens.md,
//! "Generate lightmaps"): a modal that bakes the current map, ticked maps
//! or every map one after another (`app::light_queue`), at a tier and a
//! memory profile. Once started it shows each map's bar and the whole
//! queue's; closing it leaves the queue running. Opened from the
//! Environment tool's Bake group and the Content menu.
use dear_imgui_rs::{Key, StyleColor, Ui, WindowFlags};

use super::controls;
use crate::app::App;
use crate::app::light_queue::{Dialog, Item, ItemState, Scope, Section};
use crate::theme;

const POPUP: &str = "Generate lightmaps###light-dialog";
/// The dialog's inner width, points.
const WIDTH: f32 = 540.0;
const SCOPE_LABELS: [&str; 3] = ["Current map", "Maps...", "All maps"];
const BSP_LABELS: [&str; 2] = ["All BSPs", "One BSP"];
const TIER_LABELS: [&str; 3] = ["Draft", "Standard", "Final"];
const MEMORY_LABELS: [&str; 3] = ["Low", "Balanced", "High"];

/// Draws the dialog while it is open.
pub(super) fn modal(ui: &Ui, app: &mut App) {
    if !app.light_bake.dialog.open {
        return;
    }
    if !ui.is_popup_open(POPUP) {
        ui.open_popup(POPUP);
    }
    let Some(_modal) = ui
        .begin_modal_popup_config(POPUP)
        .flags(WindowFlags::ALWAYS_AUTO_RESIZE | WindowFlags::NO_SAVED_SETTINGS)
        .begin()
    else {
        return;
    };
    ui.text("Generate lightmaps");
    ui.text_disabled("Bakes each map's lightmaps one after another with h2 lighting lightmaps");
    ui.separator();
    let show_queue = !app.light_bake.queue.items.is_empty() && !app.light_bake.dialog.setup;
    let close = if show_queue { queue_view(ui, app) } else { form(ui, app) };
    if close || ui.is_key_pressed(Key::Escape) {
        ui.close_current_popup();
        app.light_bake.dialog.open = false;
    }
}

/// The setup form; whether it was closed.
fn form(ui: &Ui, app: &mut App) -> bool {
    app.light_queue_count_current();
    let current = app.light_bake_map(None);
    let scope = app.light_bake.dialog.scope;
    let query = app.light_bake.dialog.query.trim().to_lowercase();
    let sections = if scope == Scope::Maps { app.light_queue_sections(&query) } else { Vec::new() };
    let all = if scope == Scope::All { app.light_queue_all_maps() } else { Vec::new() };
    let queued = app.light_bake.queue.active();
    let d = &mut app.light_bake.dialog;

    ui.text_disabled("Maps");
    if let Some(i) = controls::segmented(ui, &SCOPE_LABELS, "lq-scope", d.scope as usize) {
        d.scope = [Scope::Current, Scope::Maps, Scope::All][i];
    }
    match d.scope {
        Scope::Current => current_map(ui, d, current.as_deref()),
        Scope::Maps => map_list(ui, d, &sections),
        Scope::All => {
            controls::readout(
                ui,
                &format!("Every map the disc folder holds that has a scenario ({} maps), not shared or single_player_shared", all.len()),
                None,
            );
        }
    }

    ui.spacing();
    ui.text_disabled("Tier");
    if let Some(i) = controls::segmented(ui, &TIER_LABELS, "lq-tier", d.tier) {
        d.tier = i;
    }
    ui.set_item_tooltip("Draft and Standard bake at 1x (about 6 s a BSP); Final at the recipe's density");
    ui.spacing();
    controls::toggle(ui, "Skip maps already up to date", "lq-skip", &mut d.skip_up_to_date);
    ui.set_item_tooltip(
        "On: a BSP with a bundle of this tier or a higher one is kept. Off: BSPs of this tier bake again; a higher tier is still kept",
    );
    ui.text_disabled("Memory");
    if let Some(i) = controls::segmented(ui, &MEMORY_LABELS, "lq-memory", d.memory) {
        d.memory = i;
    }
    ui.set_item_tooltip("How much a bake holds at once: Low one 384 MiB page group; Balanced and High larger groups");

    ui.separator();
    let plan = d.plan(current.as_deref(), &all);
    match &plan {
        Ok(p) => controls::readout(ui, &d.summary_of(p), None),
        Err(why) => controls::readout(ui, why, Some(theme::WARN)),
    }
    if let Some(note) = &d.note {
        controls::readout(ui, note, Some(theme::WARN));
    }
    let off = match &plan {
        _ if queued => Some("A bake queue is running"),
        Err(why) => Some(why.as_str()),
        Ok(_) => None,
    };
    let generate = controls::primary_action_off(ui, "Generate", "lq-generate", off);
    ui.same_line();
    let cancel = controls::ghost(ui, "Cancel", "lq-cancel");
    let has_queue = !app.light_bake.queue.items.is_empty();
    if has_queue {
        ui.same_line();
        if controls::ghost(ui, "Show queue", "lq-show-queue") {
            app.light_bake.dialog.setup = false;
        }
    }
    if generate && let Ok(plan) = plan {
        match app.light_queue_start(plan) {
            Ok(_) => {
                app.light_bake.dialog.setup = false;
                app.light_bake.dialog.note = None;
            }
            Err(why) => app.light_bake.dialog.note = Some(why),
        }
    }
    cancel
}

/// The current map's row: its name and which BSPs.
fn current_map(ui: &Ui, d: &mut Dialog, current: Option<&str>) {
    match current {
        Some(map) => controls::readout(ui, &format!("Map: {map}"), None),
        None => controls::readout(ui, "No level is open: pick maps, or all maps", Some(theme::WARN)),
    }
    if let Some(i) = controls::segmented(ui, &BSP_LABELS, "lq-bsps", usize::from(!d.all_bsps)) {
        d.all_bsps = i == 0;
    }
    if !d.all_bsps {
        ui.same_line();
        ui.set_next_item_width(90.0);
        if ui.input_int("BSP###lq-bsp", &mut d.bsp) {
            d.bsp = d.bsp.clamp(0, i32::from(u16::MAX));
        }
    }
}

/// The searchable multi-select of maps, grouped as the level picker
/// groups them, each group with a select all.
fn map_list(ui: &Ui, d: &mut Dialog, sections: &[Section]) {
    theme::search(ui, "lq-search", "Search maps", &mut d.query, 260.0);
    ui.same_line();
    controls::readout(ui, &format!("{} ticked", d.picked.len()), None);
    if sections.is_empty() {
        controls::readout(ui, "No map matches", Some(theme::FAINT));
        return;
    }
    let spacing = ui.clone_style().item_spacing()[1];
    let row = theme::control_h() + spacing;
    let rows: usize = sections.iter().map(|s| s.maps.len() + 1).sum();
    theme::bounded_list(ui, "##lq-maps", WIDTH, row, rows, 12, || {
        for (n, section) in sections.iter().enumerate() {
            let all_on = section.maps.iter().all(|(stem, _)| d.picked.contains(stem));
            controls::readout(ui, &section.label.to_uppercase(), Some(theme::FAINT));
            ui.same_line_with_pos(WIDTH - 110.0);
            if controls::ghost(ui, if all_on { "Clear" } else { "Select all" }, &format!("lq-section-{n}")) {
                for (stem, _) in &section.maps {
                    if all_on {
                        d.picked.remove(stem);
                    } else {
                        d.picked.insert(stem.clone());
                    }
                }
            }
            for (stem, title) in &section.maps {
                let label = if title.eq_ignore_ascii_case(stem) { title.clone() } else { format!("{title} \u{b7} {stem}") };
                let mut on = d.picked.contains(stem);
                if controls::toggle(ui, &label, &format!("lq-map-{n}-{stem}"), &mut on) {
                    if on {
                        d.picked.insert(stem.clone());
                    } else {
                        d.picked.remove(stem);
                    }
                }
            }
        }
    });
}

/// The queue while it runs, or what it did: a bar a map and one for all.
/// Whether the dialog was closed.
fn queue_view(ui: &Ui, app: &mut App) -> bool {
    let q = app.light_bake.queue.clone();
    let active = q.active();
    let c = q.counts();
    let head = match q.state_name() {
        "running" => format!("Baking {} of {} maps at {}", c[2] + c[3] + c[4] + c[5] + 1, q.items.len(), q.tier),
        "cancelled" => format!("Cancelled: {} baked, {} left out", c[2] + c[3], c[5]),
        _ => format!("Done: {} baked, {} up to date, {} failed", c[2], c[3], c[4]),
    };
    controls::readout(ui, &head, None);
    bar(ui, f32::from(q.percent()) / 100.0, WIDTH, 14.0, theme::ACCENT, Some(format!("{}%", q.percent())));
    ui.spacing();
    let row = ui.text_line_height_with_spacing() + 12.0;
    theme::bounded_list(ui, "##lq-queue", WIDTH, row, q.items.len(), 12, || {
        for item in &q.items {
            item_row(ui, item);
        }
    });
    ui.separator();
    if active {
        ui.text_disabled("Closing keeps the queue running; the console's jobs list shows it");
    }
    let mut close = false;
    if active {
        if controls::action(ui, "Cancel queue", "lq-cancel-queue") {
            app.light_bake.dialog.note = app.light_queue_cancel().err();
        }
        ui.same_line();
    } else if controls::action(ui, "New bake", "lq-new") {
        app.light_bake.dialog.setup = true;
        ui.same_line();
    }
    if controls::ghost(ui, "Close", "lq-close") {
        close = true;
    }
    if let Some(note) = &app.light_bake.dialog.note {
        controls::readout(ui, note, Some(theme::WARN));
    }
    close
}

/// One map: its name, its state, and its bar.
fn item_row(ui: &Ui, item: &Item) {
    let (word, colour) = match &item.state {
        ItemState::Queued => ("queued".to_owned(), theme::FAINT),
        ItemState::Running => (format!("{}%", item.percent), theme::ACCENT),
        ItemState::Done => ("baked".to_owned(), theme::OK),
        ItemState::Kept => ("up to date".to_owned(), theme::OK),
        ItemState::Failed(_) => ("failed".to_owned(), theme::ERROR),
        ItemState::Cancelled => ("cancelled".to_owned(), theme::WARN),
    };
    ui.text(&item.map);
    ui.same_line_with_pos(WIDTH - 110.0);
    ui.text_colored(colour, &word);
    if let ItemState::Failed(why) = &item.state {
        ui.set_item_tooltip(why);
    }
    bar(ui, f32::from(item.percent) / 100.0, WIDTH - 16.0, 6.0, colour, None);
}

/// A bar `fraction` full, in `colour`.
fn bar(ui: &Ui, fraction: f32, width: f32, height: f32, colour: [f32; 4], overlay: Option<String>) {
    let _bar = ui.push_style_color(StyleColor::PlotHistogram, colour);
    let b = ui.progress_bar(fraction.clamp(0.0, 1.0)).size([width, height]);
    match overlay {
        Some(text) => b.overlay_text(text).build(),
        None => b.overlay_text("").build(),
    }
}
