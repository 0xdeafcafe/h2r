//! The New scenario dialog (docs/apps/studio/editor-scenario.md, "New map"):
//! File > New scenario... and `shell.dialog {id: "new-map"}` open it. A name, a
//! kind and a starter (the tiles `map.templates` lists, each with what it is
//! and what a map made from it holds), then **Build map**. The build runs
//! in the background (`App::start_new_map`); the dialog shows its progress,
//! closes when the new map opens, or says why it did not build. The map
//! then opens in block-out with the Plan tool on (`App::land_new_map`).
//! The fields are `app.dialogs.new_map`, so an agent can set them.

use std::cell::OnceCell;

use dear_imgui_rs::{Key, StyleVar, Ui};
use starter_map::{Kind, Template};

use super::{controls, states};
use crate::app::{Action, App};
use crate::theme::{self, icon};

pub(super) const POPUP: &str = "New scenario###new-map";

/// The kinds, as the dialog lists them, each with what it makes.
const KINDS: [(Kind, &str, &str); 2] = [
    (Kind::Multiplayer, "Multiplayer", "16 spawns, every game type, a weapon and a vehicle"),
    (Kind::Campaign, "Campaign", "The player's start, one squad and its firing positions"),
];

/// The starter tiles in a row; a starter past them starts the next row.
const TILES_A_ROW: usize = 3;

/// The width of a row of starter tiles.
fn tiles_width() -> f32 {
    TILES_A_ROW as f32 * theme::MENU_TILE_W + (TILES_A_ROW - 1) as f32 * theme::MENU_TILE_GAP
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
        "courtyard" => icon::MAP,
        "range" => icon::FOCUS,
        "incursion" => icon::MOUNTAIN,
        _ => icon::LAYERS,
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
    let running = app.new_map_running().map(|r| r.started.elapsed().as_secs());
    let mut shown = true;
    let Some(_modal) = controls::auto_dialog(ui, POPUP, running.is_none().then_some(&mut shown)) else {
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

    theme::section(ui, "Name");
    ui.set_next_item_width(tiles_width());
    ui.input_text("##new-map-name", &mut form.title).hint("Hill").build();

    theme::section(ui, "Kind");
    let labels: Vec<&str> = KINDS.iter().map(|k| k.1).collect();
    let mut at = KINDS.iter().position(|k| k.0 == form.kind).unwrap_or(0);
    if let Some(i) = controls::segmented(ui, &labels, "new-map-kind", at) {
        at = i;
        form.kind = KINDS[i].0;
    }
    ui.text_disabled(KINDS[at].2);

    theme::section(ui, "Starter");
    let refusal = STARTERS.with(|cell| {
        let starters = cell.get().expect("the starters are read");
        let _gap = ui.push_style_var(StyleVar::ItemSpacing([theme::MENU_TILE_GAP, theme::MENU_TILE_GAP]));
        for (i, (name, template)) in starters.iter().enumerate() {
            if i % TILES_A_ROW != 0 {
                ui.same_line();
            }
            let (clicked, _) =
                theme::menu_tile(ui, &format!("##new-map-starter-{name}"), (glyph(name), theme::DIM), &template.title, form.template == *name);
            ui.set_item_tooltip(controls::tooltip(short(&template.description)));
            if clicked {
                form.template = *name;
            }
        }
        // What the starter is and what the map holds, so the map is known
        // to be playable before Build (`map.templates` answers the same).
        let (_, chosen) = starters.iter().find(|(name, _)| *name == form.template).unwrap_or(&starters[0]);
        {
            let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + tiles_width());
            ui.text(short(&chosen.description));
            ui.text_disabled(crate::api::new_map_holds_line(chosen, form.kind));
        }
        app.new_map_refusal_for(chosen, form.kind)
    });

    let name = starter_map::template::map_name(&form.title);
    ui.spacing();
    match (&name, &refusal) {
        (_, Some(why)) => ui.text_disabled(why),
        (Err(e), None) if !form.title.trim().is_empty() => ui.text_disabled(e.to_string()),
        (Ok(n), None) => ui.text_disabled(format!("Made as maps/{n}/")),
        _ => {}
    }
    if let Some(secs) = running {
        states::loading_step(ui, &format!("Building the map, {secs} s so far"));
    } else if let Some(e) = app.new_map_error() {
        states::failed(ui, "The map was not built", e);
    }

    ui.spacing();
    // Cancel, then Build map: the primary on the right. The build cannot
    // stop once it runs, so Cancel is off until it ends.
    let building = running.is_some().then_some("The map is building");
    let cancel = (controls::action_off(ui, "Cancel", "new-map-cancel", building) || ui.is_key_pressed(Key::Escape)) && running.is_none();
    ui.same_line();
    let why = match (&name, &refusal) {
        _ if running.is_some() => Some("The map is building".to_owned()),
        (_, Some(why)) => Some(why.clone()),
        (Err(e), None) => Some(if form.title.trim().is_empty() { "Name the map".to_owned() } else { e.to_string() }),
        (Ok(_), None) => None,
    };
    let build = controls::primary_action_off(ui, "Build map", "new-map-build", why.as_deref());
    if build {
        actions.push(Action::NewMap { title: form.title.clone(), kind: form.kind, template: form.template });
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
