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

use crate::ui::kit::words;
use std::cell::OnceCell;

use super::kit::button::{Button, Tone};
use super::kit::dialog::{Dialog, Foot};
use dear_imgui_rs::{StyleVar, Ui};
use starter_map::{Kind, Template};

use super::states;
use crate::app::{Action, App, new_map};
use crate::theme::{self, icon};
use crate::ui::kit::tips;

pub(super) const POPUP: &str = "New scenario###new-map";

/// Whether a new map may take the place of another, which is then kept aside.
/// A page has room for one of each name.
const REPLACES: bool = cfg!(feature = "native");

/// The kinds, as the dialog lists them, each with what it makes.
const KINDS: [(Kind, &str, &str); 2] = [
    (Kind::Multiplayer, "Multiplayer", "16 spawns, every game type, a weapon and a vehicle"),
    (Kind::Campaign, "Campaign", "The player's start, one squad and its firing positions"),
];

/// The starter tiles in a row for `n` starters and `room` points: all on
/// one row when they fit, else rows of equal length, so four make 2 × 2
/// and never 3 + 1.
fn tiles_a_row(n: usize, room: f32) -> usize {
    let fit = ((room + crate::ui::kit::tokens::rich_menu::MENU_TILE_GAP)
        / (crate::ui::kit::tokens::rich_menu::MENU_TILE_W + crate::ui::kit::tokens::rich_menu::MENU_TILE_GAP))
        .floor()
        .max(1.0) as usize;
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
        Some(if REPLACES {
            format!("Give it another name, or replace {map}")
        } else {
            format!("Give it another name, or delete {map} on Home first")
        })
    } else {
        refusal.map(|why| crate::ui::kit::tips::tooltip(why.trim_end_matches('.')))
    }
}

/// Draws the dialog while `app.dialogs.new_map` holds its fields.
pub(super) fn modal(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let Some(mut form) = app.dialogs.new_map.clone() else {
        return;
    };
    let mut shown = true;
    if let Some(r) = app.new_map_running() {
        let lead = format!("{} for *{}*.", r.step(), r.title);
        #[cfg(not(feature = "native"))]
        let fraction = r.progress();
        #[cfg(feature = "native")]
        let fraction = None;
        let elapsed = r.started.elapsed().as_secs_f32();
        Dialog::new(POPUP).lead(&lead).show(ui, &mut shown, |d| {
            d.body(|| d.working(fraction, elapsed, "You can carry on working."));
            #[cfg(feature = "native")]
            let stop = None;
            #[cfg(not(feature = "native"))]
            let stop = Some(Button::new("new-map-stop", "Stop", "Ends the build without keeping the map"));
            match d.background(stop) {
                #[cfg(not(feature = "native"))]
                Some(Foot::Other) => {
                    app.stop_new_map();
                    form.built = false;
                    false
                }
                picked => picked.is_some(),
            }
        });
        app.dialogs.new_map = shown.then_some(form);
        return;
    }
    if form.built && app.new_map_error().is_none() {
        app.dialogs.new_map = None;
        super::kit::dialog::close_popup_unshown(POPUP);
        return;
    }
    STARTERS.with(|cell| {
        cell.get_or_init(|| {
            starter_map::TEMPLATES
                .iter()
                .filter_map(|(name, _)| Template::named(name).ok().map(|t| (*name, t)))
                .collect()
        });
    });

    let count = STARTERS.with(|cell| cell.get().map_or(0, Vec::len));
    Dialog::new(POPUP).lead("Choose a name and a starter for the new scenario.").show(ui, &mut shown, |d| {
        let mut reason = None;
        let mut replaces = false;
        d.body_named("##new-map-starters", || {
            let columns = tiles_a_row(count, d.width());
            let width = tiles_width(columns).min(d.width());
            let tip = tips::Tip::new("Name", "What the map is called in the game's menus");
            d.input("Name", "new-map-name", tip, "Hill", &mut form.title, None);
            let name = starter_map::template::map_name(&form.title);
            let there = form.look_up(&app.data_root(), name.as_deref().unwrap_or_default()).cloned();
            replaces = there.is_some() && form.replace;
            let taken = there.as_ref().filter(|_| !replaces).map(|t| t.title.as_str());
            reason = build_reason(&form.title, name.is_ok(), taken, None);
            if let Some(why) = &reason {
                d.error(why);
            }
            if let Some(there) = there.as_ref().filter(|_| REPLACES) {
                d.ask(
                    &format!("{} already exists.", there.title),
                    &format!("Replacing it removes {}. File > Bring back the replaced map swaps the two.", there.holds),
                );
                tips::told(
                    ui,
                    crate::ui::kit::button::flip_setting(ui, &format!("Replace {}", there.title), "new-map-replace", &mut form.replace),
                    "Builds the new map in the place of the one that has its name",
                );
            }

            let labels: Vec<&str> = KINDS.iter().map(|k| k.1).collect();
            let does: Vec<&str> = KINDS.iter().map(|k| k.2).collect();
            let mut at = KINDS.iter().position(|k| k.0 == form.kind).unwrap_or(0);
            d.form("Kind", |_| {
                if let Some(i) = crate::ui::kit::tabs::segmented_tips(ui, &labels, &does, "new-map-kind", at) {
                    at = i;
                    form.kind = KINDS[i].0;
                }
            });
            words::note(ui, KINDS[at].2, None);
            let refusal = STARTERS.with(|cell| {
                let starters = cell.get().expect("the starters are read");
                {
                    let _gap = ui.push_style_var(StyleVar::ItemSpacing([
                        crate::ui::kit::tokens::rich_menu::MENU_TILE_GAP,
                        crate::ui::kit::tokens::rich_menu::MENU_TILE_GAP,
                    ]));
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
                    words::body(ui, short(&chosen.description));
                    words::muted(ui, new_map::holds_line(chosen, form.kind));
                }
                app.new_map_refusal_for(chosen, form.kind)
            });
            #[cfg(feature = "native")]
            let unsaved = name.as_deref().ok().filter(|_| replaces).and_then(|n| app.replace_refusal(n));
            #[cfg(not(feature = "native"))]
            let unsaved: Option<String> = None;
            if reason.is_none() {
                reason = unsaved.or(refusal);
                if let Some(why) = &reason {
                    d.error(why);
                } else if let Ok(n) = name {
                    d.note(format!("maps/{n}/"));
                }
            }
            if let Some(e) = app.new_map_error() {
                states::failed(ui, "The map was not built", e);
            }
        });
        let (label, tone) = if replaces {
            ("Replace and build", Tone::Danger)
        } else {
            ("Build map", Tone::Primary)
        };
        let build = Button::new("new-map-build", label, "Makes the scenario in your package and opens it")
            .tone(tone)
            .off(reason.as_deref());
        let cancel = Button::new("new-map-cancel", "Cancel", "Closes this without making a map");
        match d.buttons(&[(Foot::Does, build), (Foot::Leaves, cancel)]) {
            Some(Foot::Does) => {
                actions.push(Action::NewMap {
                    title: form.title.clone(),
                    kind: form.kind,
                    template: form.template,
                    replace: replaces,
                });
                form.built = true;
                false
            }
            picked => picked.is_some(),
        }
    });
    app.dialogs.new_map = shown.then_some(form);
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
        assert_eq!(
            build_reason("Hill", true, Some("Hill"), None).as_deref(),
            Some("Give it another name, or replace Hill")
        );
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
