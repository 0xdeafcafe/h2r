//! The World's menus at the cursor (docs/apps/studio/editor-scenario.md,
//! "Blender keys"): the add menu (Shift+A), the context menu (a middle
//! click that does not drag) and the lists of the toolbar's More menu a key
//! opens. The viewport asks for one (`viewport::menus`); this draws it and
//! turns a pick into the actions the toolbar and the outliner use, so
//! there is no second path.

use dear_imgui_rs::{Key, Ui};
use scenario_edit::BlockKind;

use super::toolbar;
use crate::app::{Action, App};
use crate::app::shortcuts::Command;
use crate::app::world_tool::WorldTool;
use crate::theme;
use crate::ui::kit::field::Search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout;
use crate::ui::kit::menu;
use crate::ui::kit::menu::rich::{self, MenuItem, MenuRow};
use crate::ui::kit::pane::window;
use crate::ui::kit::popup_anchor::Rect;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{density, rich_menu::MENU_ROW_H, size};
use crate::ui::kit::words;
use crate::ui::screens::world::{arrange, request_camera, request_show};
use crate::viewport::ViewportView;
use crate::viewport::menus::Ask;

use crate::viewport::tools::PLACEABLE;

const ADD: &str = "##viewport-add";
const CONTEXT: &str = "##viewport-pie";
const TOOL: &str = "##viewport-keyed";

/// Rows the add list shows before it scrolls.
const ADD_ROWS: usize = 9;
/// The most existing object types one block lists.
const TYPES_PER_BLOCK: usize = 60;

/// The groups the add menu lists, as the Outliner groups placements.
const GROUPS: [(&str, &[BlockKind]); 8] = [
    ("Scenery", &[BlockKind::Scenery, BlockKind::Machines]),
    ("Crates", &[BlockKind::Crates]),
    ("Spawns", &[BlockKind::StartingLocations]),
    ("Flags", &[BlockKind::NetgameFlags]),
    ("Equipment", &[BlockKind::Equipment, BlockKind::NetgameEquipment]),
    ("Weapons", &[BlockKind::Weapons]),
    ("Vehicles", &[BlockKind::Vehicles]),
    ("Creatures", &[BlockKind::Creatures]),
];

/// What an add row places: a new entry of the block, or a copy of an
/// entry that stands for an object type already in the level.
type Pick = (BlockKind, Option<usize>);

/// Open what was asked for, then draw whichever is open.
pub(super) fn draw(ui: &Ui, app: &mut App, viewport: &mut ViewportView, actions: &mut Vec<Action>) {
    match viewport.menus.ask.take() {
        Some(Ask::Add) => {
            menu::open_here(ui, ADD);
        }
        Some(Ask::Pie) => {
            let at = viewport.menus.at;
            menu::open_at(ui, CONTEXT, Some(Rect { min: at, max: at }));
        }
        Some(Ask::Tool("camera")) => {
            request_camera(app);
        }
        Some(Ask::Tool("view")) => {
            request_show(app);
        }
        Some(Ask::Tool(id)) => {
            viewport.menus.tool = Some(id);
            menu::open_here(ui, TOOL);
        }
        None => {}
    }
    add_popup(ui, app, viewport, actions);
    context_popup(ui, app, viewport, actions);
    tool_popup(ui, app, viewport, actions);
}

/// The object types the level already places for `kind`: the first entry
/// of each, by the tag's name. A new entry of the block takes the
/// palette's first item; a copy of one of these takes its type.
fn types_of(app: &App, kind: BlockKind) -> Vec<(String, usize)> {
    let Some(s) = app.session.scenario() else { return Vec::new() };
    let mut seen: Vec<(String, usize)> = Vec::new();
    for i in 0..s.block(kind).len() {
        let Some(name) = s.object_tag(kind, i).and_then(|r| s.tag_name(r.id)) else { continue };
        if !seen.iter().any(|(n, _)| n == name) {
            seen.push((name.to_owned(), i));
        }
    }
    seen.sort_by(|a, b| a.0.cmp(&b.0));
    seen.truncate(TYPES_PER_BLOCK);
    seen
}

/// A block's name in the add menu.
fn block_name(kind: BlockKind) -> &'static str {
    PLACEABLE.iter().find(|(k, _)| *k == kind).map_or("Entry", |(_, name)| name)
}

/// The add menu's rows: each group, under its heading, a new entry of each
/// of its blocks and a copy of each object type already placed. A search
/// keeps the rows whose name or group matches.
fn add_rows(app: &App, query: &str) -> Vec<MenuRow<Pick>> {
    let query = query.trim().to_lowercase();
    let mut rows = Vec::new();
    for (group, kinds) in GROUPS {
        let all = query.is_empty() || group.to_lowercase().contains(&query);
        let mut here: Vec<MenuRow<Pick>> = Vec::new();
        for &kind in kinds {
            let (glyph, colour) = theme::type_glyph::placement(kind);
            let off = app.session.add_refusal(kind);
            let name = block_name(kind);
            let new = format!("New {}", name.to_lowercase());
            if all || new.to_lowercase().contains(&query) {
                here.push(
                    MenuItem::new((kind, None), format!("add-{kind:?}"), glyph, new, toolbar::place_explain(kind))
                        .colour(colour)
                        .off(off)
                        .row(),
                );
            }
            for (type_name, index) in types_of(app, kind) {
                if all || type_name.to_lowercase().contains(&query) {
                    here.push(
                        MenuItem::new((kind, Some(index)), format!("add-{kind:?}-{index}"), glyph, type_name, format!("Another {} like it", name.to_lowercase()))
                            .colour(colour)
                            .off(app.session.add_refusal(kind))
                            .row(),
                    );
                }
            }
        }
        if !here.is_empty() {
            rows.push(MenuRow::group(group));
            rows.extend(here);
        }
    }
    rows
}

/// The first pick of `rows`, for Enter in the search box.
fn first_pick(rows: &[MenuRow<Pick>]) -> Option<Pick> {
    rows.iter().find_map(|r| match r {
        MenuRow::Item(item) if item.off.is_none() => Some(item.key),
        _ => None,
    })
}

/// Place what the add menu picked where the cursor met the level when it
/// opened: through the placing tool's own path
/// (`ViewportView::place_at_hit`), so tool options, snapping and the
/// selection of the new entry are the same.
fn place(app: &mut App, viewport: &mut ViewportView, actions: &mut Vec<Action>, (kind, like): Pick) {
    let Some(hit) = viewport.menus.hit else {
        return app.error("place it on the level: nothing is under the cursor");
    };
    actions.extend(crate::viewport::action::queued(viewport.place_at_hit(app, kind, like, hit)));
}

fn add_popup(ui: &Ui, app: &mut App, viewport: &mut ViewportView, actions: &mut Vec<Action>) {
    let popup = {
        let _style = crate::ui::kit::popup_anchor::style(ui);
        crate::ui::kit::popup_anchor::begin_popup_below(ui, ADD)
    };
    let Some(_popup) = popup else { return };
    let rows = add_rows(app, &viewport.menus.query);
    let width = rich::rich_width(ui, &rows).max(size::RIGHT.0);
    let pick = layout::column_wide(ui, width, |column| {
        column.gap(density::space().item_spacing[1]);
        column.put(|width| rich::menu_group(ui, "Add at the cursor", width));
        column.put(|width| {
            if std::mem::take(&mut viewport.menus.focus) {
                ui.set_keyboard_focus_here();
            }
            Search::new("##viewport-add-search", "Search what to add", width)
                .show(ui, &mut viewport.menus.query, &mut false);
        });
        let enter = ui.is_key_pressed(Key::Enter).then(|| first_pick(&rows)).flatten();
        let clicked = column.put(|width| add_list(ui, &rows, width));
        clicked.or(enter)
    });
    if let Some(picked) = pick {
        place(app, viewport, actions, picked);
        ui.close_current_popup();
    } else if ui.is_key_pressed(Key::Escape) {
        ui.close_current_popup();
    }
}

fn add_list(ui: &Ui, rows: &[MenuRow<Pick>], width: f32) -> Option<Pick> {
    if rows.is_empty() {
        words::readout(ui, "Nothing matches", Some(theme::FAINT));
        return None;
    }
    let mut pick = None;
    window::bounded(ui, "##viewport-add-list", width, MENU_ROW_H, rows.len(), ADD_ROWS, || {
        pick = rich::rich_rows(ui, rows, true);
    });
    pick
}

fn context_popup(ui: &Ui, app: &mut App, viewport: &mut ViewportView, actions: &mut Vec<Action>) {
    let Some(_popup) = menu::popup(ui, CONTEXT) else { return };
    if ui.is_key_pressed(Key::Escape) {
        return ui.close_current_popup();
    }
    let empty = app.session.selection().is_empty();
    let forge = app.forge_mode_on();
    let row = |label, icon, tip, command| {
        let forge_off = forge.then(|| match command {
            Command::AddMenu | Command::Duplicate => Some(crate::app::forge_mode::USE_PANEL),
            Command::Delete | Command::SnapToGround => Some(crate::app::forge_mode::PLACEMENTS),
            Command::Take(WorldTool::Scale) => Some("A map variant has no scale"),
            _ => None,
        }).flatten();
        menu::MenuRow::from_label(label)
            .icon(icon)
            .does(tip)
            .key(Bound::Shell(command))
            .off(forge_off.or((empty && command != Command::AddMenu).then_some("Select an object first")))
            .show(ui)
    };
    for (tool, label, icon, tip) in [
        (WorldTool::Move, "Move###pie-move", Icon::Move, "Moves the selection with the pointer, until a click"),
        (WorldTool::Rotate, "Rotate###pie-rotate", Icon::Rotate, "Turns the selection with the pointer, until a click"),
        (WorldTool::Scale, "Scale###pie-scale", Icon::Scale, "Sizes the selection with the pointer, until a click"),
    ] {
        if row(label, icon, tip, Command::Take(tool)) {
            arrange::start(ui, app, viewport, tool);
        }
    }
    if row("Duplicate###pie-duplicate", Icon::Duplicate, "Copies the selection in place", Command::Duplicate) {
        actions.push(Action::Duplicate);
    }
    if row("Delete###pie-delete", Icon::Delete, "Takes the selection out of the level", Command::Delete) {
        actions.push(Action::Delete);
    }
    if row("To ground###pie-ground", Icon::Drop, "Puts the selection on the surface below it", Command::SnapToGround) {
        actions.push(super::snap_to_ground_action(app));
    }
    if row("Frame###pie-frame", Icon::Target, "Brings the camera round to the selection", Command::Frame) {
        actions.push(Action::FocusSelected);
    }
    if row("Add###pie-add", Icon::Add, "Lists what can be added at the cursor", Command::AddMenu) {
        // Keep the hit from the original middle click for placement.
        viewport.menus.reopen(Ask::Add);
    }
}

fn tool_popup(ui: &Ui, app: &mut App, viewport: &mut ViewportView, actions: &mut Vec<Action>) {
    let popup = {
        let _style = crate::ui::kit::popup_anchor::style(ui);
        crate::ui::kit::popup_anchor::begin_popup_below(ui, TOOL)
    };
    let Some(_popup) = popup else { return };
    let Some(id) = viewport.menus.tool else { return };
    if ui.is_key_pressed(Key::Escape) {
        return ui.close_current_popup();
    }
    toolbar::keyed_body(ui, app, viewport, actions, id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_picks_the_first_available_add_row() {
        let scenery = (BlockKind::Scenery, None);
        let crate_type = (BlockKind::Crates, Some(2));
        let rows = [
            MenuRow::group("Scenery"),
            MenuItem::new(scenery, "scenery", "", "Scenery", "").off(Some("Unavailable")).row(),
            MenuRow::group("Crates"),
            MenuItem::new(crate_type, "crate", "", "Crate", "").row(),
        ];
        assert_eq!(first_pick(&rows[..2]), None);
        assert_eq!(first_pick(&rows), Some(crate_type));
    }
}
