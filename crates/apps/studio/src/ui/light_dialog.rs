//! The Generate lightmaps page (docs/apps/studio/light-lens.md,
//! "Generate lightmaps"; a page of the strip, docs/apps/studio/frame.md,
//! "Tool pages"): it bakes the current map, ticked maps
//! or every map one after another (`app::light_queue`), at a tier and a
//! memory profile. Once started it shows each map's bar and the whole
//! queue's; closing it leaves the queue running. Opened from the
//! Level menu.
use crate::ui::kit::words;
use std::collections::BTreeSet;

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::light_queue::{Dialog, Item, ItemState, Scope, Section};
use crate::theme;
use crate::ui::kit::selection::{self, Drag, Follow};
use crate::ui::kit::tips;

pub(super) type MapSweep = Option<Drag<BTreeSet<String>>>;

/// The dialog's inner width, points.
const WIDTH: f32 = 540.0;
const SCOPE_LABELS: [&str; 3] = ["Current map", "Maps...", "All custom maps"];
const BSP_LABELS: [&str; 2] = ["All BSPs", "One BSP"];
const TIER_LABELS: [&str; 3] = ["Draft", "Standard", "Final"];
const TIER_DOES: [&str; 3] = [
    "The quickest bake, at the level's own density. About 6 s a BSP",
    "Bakes at the level's own density. About 6 s a BSP",
    "Bakes at the density the map's recipe asks for, which takes longer",
];
const MEMORY_LABELS: [&str; 3] = ["Low", "Balanced", "High"];
const MEMORY_DOES: [&str; 3] = [
    "Holds one group of 384 MiB at a time, and leaves the rest of the Mac free",
    "Holds larger groups than Low, for a quicker bake",
    "Holds the largest groups, for the quickest bake",
];

/// The Generate lightmaps page's body (`LinkPage::GenerateLightmaps`,
/// docs/apps/studio/frame.md, "Tool pages"), open while
/// `light_bake.dialog.open` is: the setup form, or the queue once it runs.
/// Closing it leaves the queue running.
pub(super) fn page(ui: &Ui, app: &mut App, sweep: &mut MapSweep) {
    let show_queue = !app.light_bake.queue.items.is_empty() && !app.light_bake.dialog.setup;
    let close = if show_queue { queue_view(ui, app) } else { form(ui, app, sweep) };
    if close {
        *sweep = None;
        app.light_bake.dialog.open = false;
    }
}

/// The setup form; whether it was closed.
fn form(ui: &Ui, app: &mut App, sweep: &mut MapSweep) -> bool {
    app.light_queue_count_current();
    let current = app.light_bake_map(None);
    let scope = app.light_bake.dialog.scope;
    let query = app.light_bake.dialog.query.trim().to_lowercase();
    let sections = if scope == Scope::Maps { app.light_queue_sections(&query) } else { Vec::new() };
    let all = if scope == Scope::All { app.light_queue_all_maps() } else { Vec::new() };
    let queued = app.light_bake.queue.active();
    let d = &mut app.light_bake.dialog;

    crate::ui::kit::words::section(ui, "Maps");
    if let Some(i) = crate::ui::kit::tabs::segmented_tips(ui, &SCOPE_LABELS, &["Bakes the level that is open", "Bakes the maps you pick below", "Bakes every map made here"], "lq-scope", d.scope as usize) {
        d.scope = [Scope::Current, Scope::Maps, Scope::All][i];
    }
    if d.scope != Scope::Maps {
        *sweep = None;
    }
    match d.scope {
        Scope::Current => current_map(ui, d, current.as_deref()),
        Scope::Maps => map_list(ui, d, &sections, sweep),
        Scope::All => {
            crate::ui::kit::words::readout(
                ui,
                &format!("Every custom map made with File > New scenario ({} maps); Halo 1, 2 and 3 maps keep their shipped lighting", all.len()),
                None,
            );
        }
    }

    crate::ui::kit::words::section(ui, "Tier");
    if let Some(i) = crate::ui::kit::tabs::segmented_tips(ui, &TIER_LABELS, &TIER_DOES, "lq-tier", d.tier) {
        d.tier = i;
    }

    ui.spacing();
    crate::ui::kit::button::flip_setting(ui, "Skip maps already up to date", "lq-skip", &mut d.skip_up_to_date);
    tips::says(ui,
        "On keeps BSPs already baked at this tier or higher; off bakes this tier again",
    );
    crate::ui::kit::words::section(ui, "Memory");
    if let Some(i) = crate::ui::kit::tabs::segmented_tips(ui, &MEMORY_LABELS, &MEMORY_DOES, "lq-memory", d.memory) {
        d.memory = i;
    }


    ui.separator();
    let plan = d.plan(current.as_deref(), &all);
    match &plan {
        Ok(p) => crate::ui::kit::words::readout(ui, &d.summary_of(p), None),
        Err(why) => crate::ui::kit::words::readout(ui, why, Some(theme::WARN)),
    }
    if let Some(note) = &d.note {
        crate::ui::kit::words::readout(ui, note, Some(theme::WARN));
    }
    let off = match &plan {
        _ if queued => Some("A bake queue is running"),
        Err(why) => Some(why.as_str()),
        Ok(_) => None,
    };
    let has_queue = !app.light_bake.queue.items.is_empty();
    let (generate, cancel) = crate::ui::kit::bar::action_group(ui, |row| {
        let generate = tips::told(ui, row.primary_action_off("Generate", "lq-generate", off), "Adds these maps to the queue and starts baking");
        let cancel = tips::told(ui, row.ghost("Cancel", "lq-cancel"), "Closes this without baking anything");
        if has_queue && tips::told(ui, row.ghost("Show queue", "lq-show-queue"), "Goes back to the maps that are baking or waiting") {
            app.light_bake.dialog.setup = false;
        }
        (generate, cancel)
    });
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
        Some(map) => crate::ui::kit::words::readout(ui, &format!("Map: {map}"), None),
        None => crate::ui::kit::words::readout(ui, "No level is open: pick maps, or all maps", Some(theme::WARN)),
    }
    let choices = [
        (BSP_LABELS[0], "Bakes every part of the level"),
        (BSP_LABELS[1], "Bakes the one part whose number you give"),
    ];
    crate::ui::kit::bar::action_group(ui, |row| {
        let selected = row.item(crate::ui::kit::tabs::switch_width(ui, &choices), |ui| {
            crate::ui::kit::tabs::segmented_tips(
                ui, &BSP_LABELS, &choices.map(|(_, does)| does), "lq-bsps", usize::from(!d.all_bsps),
            )
        });
        if let Some(i) = selected {
            d.all_bsps = i == 0;
        }
        if !d.all_bsps {
            let tip = crate::ui::kit::tips::Tip::new("BSP", "Which part of the level to bake, by its number from 0");
            if row.item(90.0, |ui| crate::ui::kit::field::input_i32(ui, "BSP###lq-bsp", tip, &mut d.bsp, 90.0)) {
                d.bsp = d.bsp.clamp(0, i32::from(u16::MAX));
            }
        }
    });
}

/// The searchable multi-select of maps, grouped as the level picker
/// groups them, each group with a select all.
fn map_list(ui: &Ui, d: &mut Dialog, sections: &[Section], sweep: &mut MapSweep) {
    crate::ui::kit::bar::action_group(ui, |row| {
        row.item(260.0, |ui| crate::ui::kit::field::Search::new("lq-search", "Search maps", 260.0).show(ui, &mut d.query, &mut false));
        let ticked = format!("{} ticked", d.picked.len());
        row.item(ui.calc_text_size(&ticked)[0], |ui| words::readout(ui, &ticked, None));
    });
    if sections.is_empty() {
        *sweep = None;
        crate::ui::kit::words::readout(ui, "No map matches", Some(theme::FAINT));
        return;
    }
    let spacing = ui.clone_style().item_spacing()[1];
    let row = crate::ui::kit::tokens::density::control_h() + spacing;
    let rows: usize = sections.iter().map(|s| s.maps.len() + 1).sum();
    let width = ui.content_region_avail()[0].clamp(1.0, WIDTH);
    crate::ui::kit::pane::window::bounded(ui, "##lq-maps", width, row, rows, 12, || {
        let origin = ui.cursor_screen_pos();
        let view = selection::window(ui);
        let drag = sweep.take().map(|mut drag| {
            let state = drag.follow(ui);
            (drag, state)
        });
        let swept = matches!(&drag, Some((_, Follow::Box { .. } | Follow::Cancelled)));
        let marked = match &drag {
            Some((drag, Follow::Box { point, done })) => {
                if !done {
                    selection::scroll(ui, *point, view);
                }
                let from = [origin[0] + drag.from[0], origin[1] + drag.from[1]];
                Some(selection::bounds(from, selection::clamp(*point, view)))
            }
            _ => None,
        };
        let mut hits = Vec::new();
        for (n, section) in sections.iter().enumerate() {
            let all_on = section.maps.iter().all(|(stem, _)| d.picked.contains(stem));
            let mut toggle = false;
            crate::ui::kit::bar::ends(ui, width, 110.0, |end| match end {
                crate::ui::kit::bar::End::Left => words::readout(ui, &section.label.to_uppercase(), Some(theme::FAINT)),
                crate::ui::kit::bar::End::Right => {
                    let label = if all_on { "Clear" } else { "Select all" };
                    toggle = tips::told(
                        ui,
                        crate::ui::kit::button::ghost(ui, label, &format!("lq-section-{n}")),
                        "Picks every map of this group, or none of them",
                    );
                }
            });
            if toggle && !swept {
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
                let clicked = tips::told(ui, crate::ui::kit::button::flip_setting(ui, &label, &format!("lq-map-{n}-{stem}"), &mut on), "Ticks this map. Drag a box to tick several maps");
                let bounds = [[view[0][0], ui.item_rect_min()[1]], [view[1][0], ui.item_rect_max()[1]]];
                if drag.is_none() && sweep.is_none() && selection::pressed(ui, bounds) {
                    let [x, y] = ui.io().mouse_pos();
                    *sweep = Some(Drag::new(ui, [x - origin[0], y - origin[1]], d.picked.clone()));
                }
                if marked.is_some_and(|rect| selection::overlaps(rect, bounds)) {
                    hits.push(stem.clone());
                }
                if clicked && !swept {
                    if on {
                        d.picked.insert(stem.clone());
                    } else {
                        d.picked.remove(stem);
                    }
                }
            }
        }
        if let Some((drag, state)) = drag {
            match state {
                Follow::Waiting => *sweep = Some(drag),
                Follow::Click => {}
                Follow::Cancelled => d.picked = drag.before,
                Follow::Box { done, .. } => {
                    d.picked = drag.mode.apply(&drag.before, hits);
                    if !done {
                        *sweep = Some(drag);
                        if let Some(rect) = marked {
                            selection::paint(view, rect);
                        }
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
    crate::ui::kit::words::readout(ui, &head, None);
    let width = ui.content_region_avail()[0].clamp(1.0, WIDTH);
    bar(ui, f32::from(q.percent()) / 100.0, width, 14.0, theme::ACCENT, Some(format!("{}%", q.percent())));
    ui.spacing();
    let row = ui.text_line_height_with_spacing() + 12.0;
    crate::ui::kit::pane::window::bounded(ui, "##lq-queue", width, row, q.items.len(), 12, || {
        for item in &q.items {
            item_row(ui, item);
        }
    });
    ui.separator();
    if active {
        words::muted(ui, "The queue keeps running after you close this window. Follow it in Jobs.");
    }
    let close = crate::ui::kit::bar::action_group(ui, |row| {
        if active {
            if tips::told(ui, row.action_off("Cancel queue", "lq-cancel-queue", None), "Stops the bake that is running and drops those that wait") {
                app.light_bake.dialog.note = app.light_queue_cancel().err();
            }
        } else if tips::told(ui, row.action_off("New bake", "lq-new", None), "Chooses maps and a tier for another bake") {
            app.light_bake.dialog.setup = true;
        }
        tips::told(ui, row.ghost("Close", "lq-close"), "Closes this. Bakes that are running carry on")
    });
    if let Some(note) = &app.light_bake.dialog.note {
        crate::ui::kit::words::readout(ui, note, Some(theme::WARN));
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
    let width = ui.content_region_avail()[0];
    crate::ui::kit::bar::ends(ui, width, 110.0, |end| match end {
        crate::ui::kit::bar::End::Left => words::body(ui, crate::ui::kit::overlay::fit_text(ui, &item.map, width - 126.0)),
        crate::ui::kit::bar::End::Right => {
            words::coloured(ui, colour, &word);
            if let ItemState::Failed(why) = &item.state {
                tips::says(ui, why);
            }
        }
    });
    bar(ui, f32::from(item.percent) / 100.0, width, 6.0, colour, None);
}

/// A bar `fraction` full, in `colour`.
fn bar(ui: &Ui, fraction: f32, width: f32, height: f32, colour: [f32; 4], overlay: Option<String>) {
    crate::ui::kit::feedback::progress_labelled(ui, [width, height], Some(fraction), colour, overlay.as_deref().unwrap_or(""));
}
