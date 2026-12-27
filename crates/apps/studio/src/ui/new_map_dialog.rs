//! The New scenario dialog (docs/apps/studio/editor-scenario.md, "New maps"):
//! File > New scenario... and `shell.dialog {id: "new-map"}` open it. A name, a
//! kind and a starter (the tiles `map.templates` lists, each with what it is
//! and what a map made from it holds), then **Build map**. The build runs
//! in the background (`App::start_new_map_with`); the dialog shows its progress,
//! closes when the new map opens, or says why it did not build. The map
//! then opens with its first tool in hand (`App::land_new_map`). Under a name
//! a map has already it says what that one holds, and builds in its place only
//! once **Replace** is on (`app::replaced_map`).
//! In the browser a build runs in a worker of the page's
//! (`app/browser/made_maps.rs`), the dialog can stop it, and no map takes the
//! place of another.
//! The fields are `app.dialogs.new_map`, so an agent can set them.

use std::cell::OnceCell;

use dear_imgui_rs::{ChildFlags, Key, StyleVar, Ui};
use starter_map::{Kind, Template};

use super::states;
use crate::app::{Action, App, new_map};
use crate::theme::{self, icon};
use crate::ui::kit::tips;

pub(super) const POPUP: &str = "New scenario###new-map";

/// A build in the browser ends with its worker. The native one is a thread,
/// which runs to its end.
const STOPS: bool = cfg!(not(feature = "native"));

/// Whether a new map may take the place of another, which is then kept aside.
/// A page has room for one of each name.
const REPLACES: bool = cfg!(feature = "native");

/// The kinds, as the dialog lists them, each with what it makes.
const KINDS: [(Kind, &str, &str); 2] = [
    (Kind::Multiplayer, "Multiplayer", "16 spawns, every game type, a weapon and a vehicle"),
    (Kind::Campaign, "Campaign", "The player's start, one squad and its firing positions"),
];

/// The clear margin a dialog keeps from the work area's edges
/// (`crate::ui::kit::dialog::auto_dialog`).
const DIALOG_MARGIN: f32 = theme::GROUP_GAP;

/// The starter tiles in a row for `n` starters and `room` points: all on
/// one row when they fit, else rows of equal length, so four make 2 × 2
/// and never 3 + 1.
fn tiles_a_row(n: usize, room: f32) -> usize {
    let fit = ((room + crate::ui::kit::tokens::rich_menu::MENU_TILE_GAP) / (crate::ui::kit::tokens::rich_menu::MENU_TILE_W + crate::ui::kit::tokens::rich_menu::MENU_TILE_GAP)).floor().max(1.0) as usize;
    let rows = n.div_ceil(fit.min(n).max(1)).max(1);
    n.div_ceil(rows).max(1)
}

/// The width of a row of `columns` starter tiles.
fn tiles_width(columns: usize) -> f32 {
    columns as f32 * crate::ui::kit::tokens::rich_menu::MENU_TILE_W + columns.saturating_sub(1) as f32 * crate::ui::kit::tokens::rich_menu::MENU_TILE_GAP
}

thread_local! {
    /// The starters, read once: each is a YAML template.
    static STARTERS: OnceCell<Vec<(&'static str, Template)>> = const { OnceCell::new() };
}

/// The first sentence of a starter's description: its short line.
fn short(description: &str) -> &str {
    description.split_once(". ").map_or(description.trim_end_matches('.'), |(first, _)| first)
}

fn glyph(name: &str) -> &'static str {
    match name {
        "ground" => icon::MOUNTAIN,
        "courtyard" => icon::MAP,
        "range" => icon::FOCUS,
        "incursion" => icon::FLAG,
        _ => icon::LAYERS,
    }
}

/// The same first step appears under the starters and on the disabled button.
/// `taken` is the map that has the name, while it is not to be replaced.
fn build_reason(title: &str, valid: bool, taken: Option<&str>, refusal: Option<&str>) -> Option<String> {
    if title.trim().is_empty() {
        Some("Enter a scenario name".into())
    } else if !valid {
        Some("Start with a letter and use up to 31 letters, digits, spaces, underscores or hyphens".into())
    } else if let Some(map) = taken {
        Some(if REPLACES { format!("Give it another name, or replace {map}") } else { format!("Give it another name, or delete {map} on Home first") })
    } else {
        refusal.map(|why| crate::ui::kit::tips::tooltip(why.trim_end_matches('.')))
    }
}

/// Draws the dialog while `app.dialogs.new_map` holds its fields.
pub(super) fn modal(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let Some(mut form) = app.dialogs.new_map.clone() else {
        return;
    };
    if !ui.is_popup_open(POPUP) {
        ui.open_popup(POPUP);
    }
    let running = app.new_map_running().map(|r| (r.step(), r.started.elapsed().as_secs()));
    let mut shown = true;
    let Some(_modal) = crate::ui::kit::dialog::auto_dialog(ui, POPUP, running.is_none().then_some(&mut shown)) else {
        if !shown {
            app.dialogs.new_map = None;
        }
        return;
    };
    STARTERS.with(|cell| {
        cell.get_or_init(|| {
            starter_map::TEMPLATES
                .iter()
                .filter_map(|(name, _)| Template::named(name).ok().map(|t| (*name, t)))
                .collect()
        });
    });

    let count = STARTERS.with(|cell| cell.get().map_or(0, Vec::len));
    // One inner width for the name, the help and the starters: the row of
    // tiles, every starter on one row when the work area has the room.
    let columns = tiles_a_row(count, crate::ui::kit::dialog::dialog_width(ui, f32::MAX));
    let width = tiles_width(columns);
    let left = ui.cursor_pos()[0];

    theme::section(ui, "Name (required)");
    crate::ui::kit::field::TextField::new("new-map-name", crate::ui::kit::tips::Tip::new("Name", "What the map is called in the game's menus"), "Hill", width).show(ui, &mut form.title);

    let name = starter_map::template::map_name(&form.title);
    let there = form.look_up(&app.data_root(), name.as_deref().unwrap_or_default()).cloned();
    if let Some(there) = there.as_ref().filter(|_| REPLACES) {
        let _wrap = ui.push_text_wrap_pos(left + width);
        let holds = &there.holds;
        ui.text_colored(theme::WARN, format!("There is a map {} already. A new one in its place has none of what it has: {holds}.", there.title));
        ui.text_disabled("The one that is there is kept: File > Bring back the replaced map swaps the two.");
        tips::told(ui, crate::ui::kit::button::flip_setting(ui, &format!("Replace {}", there.title), "new-map-replace", &mut form.replace), "Builds the new map in the place of the one that has its name");
    }

    theme::section(ui, "Kind");
    let labels: Vec<&str> = KINDS.iter().map(|k| k.1).collect();
    let does: Vec<&str> = KINDS.iter().map(|k| k.2).collect();
    let mut at = KINDS.iter().position(|k| k.0 == form.kind).unwrap_or(0);
    if let Some(i) = crate::ui::kit::tabs::segmented_tips(ui, &labels, &does, "new-map-kind", at) {
        at = i;
        form.kind = KINDS[i].0;
    }
    {
        let _wrap = ui.push_text_wrap_pos(left + width);
        ui.text_disabled(KINDS[at].2);
    }

    theme::section(ui, "Starter");
    // The tiles and what the chosen one holds scroll on their own on a
    // short window, so the reason and Cancel and Build map stay in view.
    let line = ui.text_line_height_with_spacing();
    let spacing = ui.clone_style().item_spacing()[1];
    let footer = 3.0 * line + theme::control_h() + 3.0 * spacing + theme::WINDOW_PADDING[1];
    let tallest = ui.main_viewport().work_size()[1] - 2.0 * DIALOG_MARGIN;
    let body_max = (tallest - ui.cursor_pos()[1] - footer).max(crate::ui::kit::tokens::rich_menu::MENU_TILE_H);
    let rows = count.div_ceil(columns);
    let body_h = rows as f32 * crate::ui::kit::tokens::rich_menu::MENU_TILE_H + rows.saturating_sub(1) as f32 * crate::ui::kit::tokens::rich_menu::MENU_TILE_GAP + 3.0 * line;
    let scrollbar = if body_h > body_max { ui.clone_style().scrollbar_size() } else { 0.0 };
    crate::ui::kit::popup_anchor::next_popup_size([0.0, 0.0], [f32::MAX, body_max]);
    let mut refusal = None;
    crate::theme::scroll_region(ui, "##new-map-starters", [width + scrollbar, 0.0], dear_imgui_rs::WindowFlags::empty(), ChildFlags::AUTO_RESIZE_Y, "the starters' tiles, which scroll", || {
            refusal = STARTERS.with(|cell| {
                let starters = cell.get().expect("the starters are read");
                {
                    let _gap = ui.push_style_var(StyleVar::ItemSpacing([crate::ui::kit::tokens::rich_menu::MENU_TILE_GAP, crate::ui::kit::tokens::rich_menu::MENU_TILE_GAP]));
                    for (i, (name, template)) in starters.iter().enumerate() {
                        if i % columns != 0 {
                            ui.same_line();
                        }
                        let (clicked, _) = crate::ui::kit::menu::rich::menu_tile(
                            ui,
                            &format!("##new-map-starter-{name}"),
                            (glyph(name), theme::DIM),
                            &template.title,
                            form.template == *name,
                        );
                        tips::says(ui, crate::ui::kit::tips::tooltip(short(&template.description)));
                        if clicked {
                            form.template = *name;
                        }
                    }
                }
                // What the starter is and what the map holds, so the map is
                // known to be playable before Build (`map.templates`
                // answers the same).
                let (_, chosen) = starters.iter().find(|(name, _)| *name == form.template).unwrap_or(&starters[0]);
                {
                    let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
                    ui.text(short(&chosen.description));
                    ui.text_disabled(new_map::holds_line(chosen, form.kind));
                }
                app.new_map_refusal_for(chosen, form.kind)
            });
        });

    let replaces = there.is_some() && form.replace;
    #[cfg(feature = "native")]
    let unsaved = name.as_deref().ok().filter(|_| replaces).and_then(|n| app.replace_refusal(n));
    #[cfg(not(feature = "native"))]
    let unsaved: Option<String> = None;
    let taken = there.as_ref().filter(|_| !replaces).map(|t| t.title.as_str());
    let reason = build_reason(&form.title, name.is_ok(), taken, unsaved.or(refusal).as_deref());
    ui.spacing();
    {
        let _wrap = ui.push_text_wrap_pos(left + width);
        if let Some(why) = &reason {
            ui.text_disabled(why);
        } else if let Ok(n) = name {
            ui.text_disabled(format!("Made as maps/{n}/"));
        }
    }
    if let Some((step, secs)) = &running {
        states::loading_step(ui, &format!("{step}, {secs} s so far"));
    } else if let Some(e) = app.new_map_error() {
        states::failed(ui, "The map was not built", e);
    }

    ui.spacing();
    // Cancel, then Build map: the primary on the right. A build that cannot
    // stop holds Cancel until it ends, and one that can has Stop in its place.
    let building = running.is_some().then_some("The map is building");
    #[cfg(not(feature = "native"))]
    if running.is_some() && tips::told(ui, crate::ui::kit::button::action_off(ui, "Stop", "new-map-stop", None), "Ends the build. Nothing of the map is kept") {
        app.stop_new_map();
        form.built = false;
    }
    let pressed = if STOPS && running.is_some() {
        false
    } else {
        tips::told(ui, crate::ui::kit::button::action_off(ui, "Cancel", "new-map-cancel", building), "Closes this without making a map")
    };
    let cancel = (pressed || ui.is_key_pressed(Key::Escape)) && running.is_none();
    ui.same_line();
    let (does, says) = match replaces {
        true => ("Replace and build", "Makes the map in the place of the one that has its name, and opens it"),
        false => ("Build map", "Makes the map in a package of yours and opens it"),
    };
    let build = tips::told(ui, crate::ui::kit::button::primary_action_off(ui, does, "new-map-build", building.or(reason.as_deref())), says);
    if build {
        actions.push(Action::NewMap { title: form.title.clone(), kind: form.kind, template: form.template, replace: replaces });
        form.built = true;
    }

    // Built: the build asked for has finished without an error (the new map
    // is open behind the dialog).
    let built = form.built && running.is_none() && app.new_map_error().is_none() && !build;
    if cancel || built {
        app.dialogs.new_map = None;
        ui.close_current_popup();
    } else {
        app.dialogs.new_map = Some(form);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_name_explains_the_required_field_before_the_missing_base() {
        let missing = Some("Open the source first.");
        for title in ["", "  "] {
            assert_eq!(build_reason(title, false, None, missing).as_deref(), Some("Enter a scenario name"));
        }
        assert!(build_reason("123", false, None, None).unwrap().starts_with("Start with a letter"));
        assert_eq!(build_reason("Hill", true, None, missing).as_deref(), Some("Open the source first"));
        assert_eq!(build_reason("Hill", true, Some("Hill"), None).as_deref(), Some("Give it another name, or replace Hill"));
        assert_eq!(build_reason("Hill", true, None, None), None);
    }

    #[test]
    fn starters_fill_one_row_or_rows_of_equal_length() {
        // Room for every starter: one row.
        assert_eq!(tiles_a_row(4, tiles_width(4)), 4);
        // Room for three: four make 2 × 2, never 3 + 1.
        assert_eq!(tiles_a_row(4, tiles_width(3)), 2);
        assert_eq!(tiles_a_row(3, tiles_width(3)), 3);
        assert_eq!(tiles_a_row(5, tiles_width(3)), 3);
        assert_eq!(tiles_a_row(4, 10.0), 1);
        assert_eq!(tiles_a_row(0, tiles_width(3)), 1);
    }
}
