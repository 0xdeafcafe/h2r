//! The World's menus at the cursor (docs/apps/studio/editor-scenario.md,
//! "Blender keys"): the add menu (Shift+A), the pie menu (a middle
//! click that does not drag) and the lists of the toolbar's More menu a key
//! opens. The viewport asks for one (`viewport::menus`); this draws it and
//! turns a pick into the actions the toolbar and the outliner use, so
//! there is no second path.

use dear_imgui_rs::{Key, Ui};
use scenario_edit::BlockKind;

use crate::ui::kit::menu::rich::MenuItem;
use crate::ui::kit::menu::rich::MenuRow;
use super::screens::world::arrange;
use super::toolbar;
use crate::app::{Action, App};
use crate::theme;
use crate::app::shortcuts::Command;
use crate::app::world_tool::WorldTool;
use crate::ui::kit::tips::{self, Bound};
use crate::viewport::ViewportView;
use crate::viewport::menus::Ask;

use crate::viewport::tools::PLACEABLE;

const ADD: &str = "##viewport-add";
const PIE: &str = "##viewport-pie";
const TOOL: &str = "##viewport-keyed";

/// The add menu's width.
const ADD_W: f32 = 320.0;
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
            ui.open_popup(ADD);
        }
        Some(Ask::Pie) => {
            ui.open_popup(PIE);
        }
        Some(Ask::Tool(id)) => {
            viewport.menus.tool = Some(id);
            ui.open_popup(TOOL);
        }
        None => {}
    }
    add_popup(ui, app, viewport, actions);
    pie_popup(ui, app, viewport, actions);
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
    let width = crate::ui::kit::menu::rich::rich_width(ui, &rows).max(ADD_W);
    crate::ui::kit::menu::rich::menu_group(ui, "Add at the cursor", width);
    if std::mem::take(&mut viewport.menus.focus) {
        ui.set_keyboard_focus_here();
    }
    crate::ui::kit::field::Search::new("##viewport-add-search", "Search what to add", width).show(ui, &mut viewport.menus.query, &mut false).0;
    let mut pick = None;
    if ui.is_key_pressed(Key::Enter) {
        pick = first_pick(&rows);
    }
    if rows.is_empty() {
        crate::ui::kit::words::readout(ui, "Nothing matches", Some(theme::FAINT));
    } else {
        let row = crate::ui::kit::tokens::density::control_h() * 1.8;
        let count = rows.len();
        crate::ui::kit::pane::window::bounded(ui, "##viewport-add-list", width, row, count, ADD_ROWS, || {
            if let Some(key) = crate::ui::kit::menu::rich::rich_rows(ui, &rows, true) {
                pick = Some(key);
            }
        });
    }
    if let Some(picked) = pick {
        place(app, viewport, actions, picked);
        ui.close_current_popup();
    } else if ui.is_key_pressed(Key::Escape) {
        ui.close_current_popup();
    }
}

/// A slot of the pie: what it does, its key and whether it needs a selection.
struct Slot {
    label: &'static str,
    id: &'static str,
    tip: &'static str,
    key: Bound,
    selected: bool,
}

/// The pie's slots, clockwise from the top.
const SLOTS: [Slot; 8] = [
    Slot { label: "Move", id: "pie-move", tip: "Moves the selection with the pointer, until a click", key: Bound::Shell(Command::Take(WorldTool::Move)), selected: true },
    Slot { label: "Rotate", id: "pie-rotate", tip: "Turns the selection with the pointer, until a click", key: Bound::Shell(Command::Take(WorldTool::Rotate)), selected: true },
    Slot { label: "Scale", id: "pie-scale", tip: "Sizes the selection with the pointer, until a click", key: Bound::Shell(Command::Take(WorldTool::Scale)), selected: true },
    Slot { label: "Duplicate", id: "pie-duplicate", tip: "Copies the selection in place", key: Bound::Shell(Command::Duplicate), selected: true },
    Slot { label: "Delete", id: "pie-delete", tip: "Takes the selection out of the level", key: Bound::Shell(Command::Delete), selected: true },
    Slot { label: "To ground", id: "pie-ground", tip: "Puts the selection on the surface below it", key: Bound::Shell(Command::SnapToGround), selected: true },
    Slot { label: "Frame", id: "pie-frame", tip: "Brings the camera round to the selection", key: Bound::Shell(Command::Frame), selected: true },
    Slot { label: "Add", id: "pie-add", tip: "Lists what can be added at the cursor", key: Bound::Shell(Command::AddMenu), selected: false },
];

/// The pie's radius: the ring the slots' centres sit on, along x and y.
const PIE_R: [f32; 2] = [96.0, 62.0];

fn pie_popup(ui: &Ui, app: &mut App, viewport: &mut ViewportView, actions: &mut Vec<Action>) {
    let at = viewport.menus.at;
    // SAFETY: on the UI thread's context, before the popup's Begin; the
    // safe API has no next-window position. It centres the pie on the
    // cursor the menu was asked at.
    unsafe {
        dear_imgui_rs::sys::igSetNextWindowPos(
            dear_imgui_rs::sys::ImVec2 { x: at[0], y: at[1] },
            dear_imgui_rs::sys::ImGuiCond_Always as _,
            dear_imgui_rs::sys::ImVec2 { x: 0.5, y: 0.5 },
        );
    }
    let popup = {
        let _style = crate::ui::kit::popup_anchor::style(ui);
        crate::ui::kit::popup_anchor::begin_popup_below(ui, PIE)
    };
    let Some(_popup) = popup else { return };
    if ui.is_key_pressed(Key::Escape) {
        return ui.close_current_popup();
    }
    let widest = SLOTS.iter().map(|s| crate::ui::kit::button::button_width(ui, s.label)).fold(0.0f32, f32::max);
    let size = [2.0 * PIE_R[0] + widest, 2.0 * PIE_R[1] + crate::ui::kit::tokens::density::control_h()];
    let origin = ui.cursor_screen_pos();
    let centre = [origin[0] + size[0] * 0.5, origin[1] + size[1] * 0.5];
    let nothing = app.session.selection().is_empty();
    let mut picked = None;
    for (i, slot) in SLOTS.iter().enumerate() {
        let angle = (i as f32) * std::f32::consts::FRAC_PI_4 - std::f32::consts::FRAC_PI_2;
        let width = crate::ui::kit::button::button_width(ui, slot.label);
        let place = [
            centre[0] + PIE_R[0] * angle.cos() - width * 0.5,
            centre[1] + PIE_R[1] * angle.sin() - crate::ui::kit::tokens::density::control_h() * 0.5,
        ];
        ui.set_cursor_screen_pos(place);
        let off = crate::ui::kit::touch::disabled::off_if(ui, slot.selected && nothing, "Select an object first");
        if crate::ui::kit::button::named_tool(ui, slot.label, slot.id, false) {
            picked = Some(i);
        }
        tips::says_key(ui, slot.tip, slot.key);
        drop(off);
    }
    ui.set_cursor_screen_pos(origin);
    ui.dummy(size);
    let Some(i) = picked else { return };
    match i {
        0 => arrange::start(ui, app, viewport, WorldTool::Move),
        1 => arrange::start(ui, app, viewport, WorldTool::Rotate),
        2 => arrange::start(ui, app, viewport, WorldTool::Scale),
        3 => actions.push(Action::Duplicate),
        4 => actions.push(Action::Delete),
        5 => actions.push(super::snap_to_ground_action(app)),
        6 => actions.push(Action::FocusSelected),
        _ => {
            // The add menu takes the pie's place, still placing where the
            // cursor met the level when the pie was asked for.
            viewport.menus.reopen(Ask::Add);
        }
    }
    ui.close_current_popup();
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
