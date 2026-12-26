//! The Path tool's panel over the World's picture and its piece picker
//! (docs/tools/path-array/studio-path-tool.md): the level's placed paths,
//! the pieces the one in hand repeats, how they are spaced and turned, the
//! picked point, and Place. The state and the writes are `app::path_tool`,
//! the picture's points and curves `viewport::path_tool`. A bar's drag is
//! written when it is let go (`DeskMut::path_settle`), so it is one undo step.

use dear_imgui_rs::Ui;
use path_array::{Align, Spacing};
use scenario_edit::{BlockKind, Role};

use super::controls::{self, Mark, ToolItem};
use super::place_tools::{block_mark, palette_name};
use crate::app::App;
use crate::app::path_tool::{auto_handles, is_smooth, split};
use crate::theme::{self, ValueBar, icon};

/// The panel's width, pixels.
pub(crate) const PANEL_WIDTH: f32 = 304.0;
/// How far the panel stays above the picture's foot (the day bar).
const PANEL_FOOT: f32 = 56.0;
/// The most placed paths listed before the list scrolls.
const LISTED: usize = 5;
const PICKER: &str = "path-pieces";

/// The panel, down the picture's right edge while the tool is in hand.
pub(crate) fn panel(ui: &Ui, app: &mut App, origin: [f32; 2], size: [f32; 2]) {
    use dear_imgui_rs::{StyleColor, StyleVar, WindowFlags};
    if !app.path_tool.on || size[0] < PANEL_WIDTH + 200.0 || size[1] < 200.0 {
        app.path_tool.panel = None;
        return;
    }
    let a = [origin[0] + size[0] - PANEL_WIDTH - 10.0, origin[1] + 10.0];
    // As tall as what it holds, up to the room above the day bar.
    let h = (size[1] - 10.0 - PANEL_FOOT).max(120.0);
    if app.path_tool.panel.is_none() {
        app.path_tool.panel = Some((a, [a[0] + PANEL_WIDTH, a[1] + h]));
    }
    let flags = WindowFlags::NO_TITLE_BAR
        | WindowFlags::NO_MOVE
        | WindowFlags::NO_RESIZE
        | WindowFlags::ALWAYS_AUTO_RESIZE
        | WindowFlags::NO_COLLAPSE
        | WindowFlags::NO_DOCKING
        | WindowFlags::NO_SAVED_SETTINGS
        | WindowFlags::NO_FOCUS_ON_APPEARING;
    let _bg = ui.push_style_color(StyleColor::WindowBg, theme::faded(theme::CANVAS, 0.94));
    let _rounding = ui.push_style_var(StyleVar::WindowRounding(8.0));
    let host = controls::Host { pos: origin, size };
    controls::anchored_window(ui, "##path-panel", host, controls::Anchor::TopRight, [10.0, 10.0], flags)
        .size_constraints([PANEL_WIDTH, 0.0], [PANEL_WIDTH, h])
        .build(|| {
            let (at, drawn) = (ui.window_pos(), ui.window_size());
            app.path_tool.panel = Some((at, [at[0] + drawn[0], at[1] + drawn[1]]));
            let _density = theme::density(ui, theme::Density::Compact);
            paths(ui, app);
            pieces(ui, app);
            spacing(ui, app);
            turn(ui, app);
            point(ui, app);
            place(ui, app);
            // A bar let go, or a number typed and left.
            if !ui.is_any_item_active() {
                app.desk_mut().path_settle();
            }
        });
}

/// A bar over one of the recipe's numbers.
fn bar(ui: &Ui, id: &str, value: &mut f64, width: f32, look: ValueBar<'_>) -> bool {
    let mut v = *value as f32;
    let changed = controls::value_bar(ui, id, &mut v, width, look);
    if changed {
        // As short as it reads: the recipe is saved as it is.
        *value = (f64::from(v) * 1e4).round() / 1e4;
    }
    changed
}

/// Half the row, for two bars side by side.
fn half(ui: &Ui) -> f32 {
    ((ui.content_region_avail()[0] - ui.clone_style().item_spacing()[0]) * 0.5).max(60.0)
}

/// The level's placed paths, the picked one marked.
fn paths(ui: &Ui, app: &mut App) {
    theme::group_header(ui, "Path");
    let rows: Vec<(String, usize, usize)> =
        app.path_tool.placed().iter().map(|p| (p.id.clone(), p.entries.len(), p.missing)).collect();
    if rows.is_empty() {
        return;
    }
    let mut pick = None;
    let width = ui.content_region_avail()[0];
    theme::bounded_list(ui, "##path-list", width, ui.text_line_height_with_spacing(), rows.len(), LISTED, || {
        for (id, pieces, missing) in &rows {
            let on = app.path_tool.id.as_ref() == Some(id);
            let gone = if *missing > 0 { format!(", {missing} deleted") } else { String::new() };
            let row = controls::fit_text(ui, &format!("{id}  {pieces} pieces{gone}"), (width - 8.0).max(40.0));
            if ui.selectable_config(format!("{row}###path-row-{id}")).selected(on).build() && !on {
                pick = Some(id.clone());
            }
            if *missing > 0 {
                ui.set_item_tooltip("Some of its pieces were deleted by hand; the next change puts them back");
            }
        }
    });
    if let Some(id) = pick
        && let Err(why) = app.desk_mut().path_select(Some(&id))
    {
        app.error(why);
    }
}

/// The pieces the path repeats in turn, each with its length along the path.
fn pieces(ui: &Ui, app: &mut App) {
    theme::group_header(ui, "Pieces");
    let mut gone = None;
    for i in 0..app.path_tool.doc.pieces.len() {
        let piece = app.path_tool.doc.pieces[i];
        let name = palette_name(app, piece.block, piece.palette);
        let shown = controls::fit_text(ui, &name, 104.0);
        if controls::picker(ui, &shown, &format!("path-piece-{i}")) {
            app.path_tool.picker = Some(i);
        }
        ui.set_item_tooltip(format!("{name}: pick another piece"));
        ui.same_line();
        let look = ValueBar { label: "Length", lo: 0.1, hi: 20.0, decimals: 2, unit: "wu" };
        let room = (ui.content_region_avail()[0] - theme::control_h() - ui.clone_style().item_spacing()[0]).max(60.0);
        if bar(ui, &format!("path-length-{i}"), &mut app.path_tool.doc.recipe.pieces[i].length, room, look) {
            app.path_tool.touch();
        }
        ui.set_item_tooltip("How much of the path one piece takes: its model's length to start with");
        ui.same_line();
        let last = (app.path_tool.id.is_some() && app.path_tool.doc.pieces.len() == 1).then_some("A placed path needs a piece");
        if controls::icon_tool(ui, &ToolItem::new(Mark::Font(icon::TRASH), format!("path-drop-{i}"), "Take this piece out").off(last)) {
            gone = Some(i);
        }
    }
    if let Some(i) = gone {
        app.path_tool.doc.pieces.remove(i);
        app.path_tool.doc.recipe.pieces.remove(i);
        app.path_tool.touch();
    }
    let n = app.path_tool.doc.pieces.len();
    if controls::picker(ui, if n == 0 { "Pick a piece" } else { "Add another" }, "path-piece-add") {
        app.path_tool.picker = Some(n);
    }
    ui.set_item_tooltip("Pieces are used in turn along the path");
}

/// How the pieces are spaced, and the path's trimmed ends.
fn spacing(ui: &Ui, app: &mut App) {
    theme::group_header(ui, "Spacing");
    let placed = app.path_tool.preview_made().and_then(|p| Some(p.layout.as_ref().ok()?.placements.len()));
    let length = app.path_tool.preview_made().and_then(|p| Some(p.layout.as_ref().ok()?.length)).unwrap_or(20.0);
    let recipe = &mut app.path_tool.doc.recipe;
    let mut changed = false;
    let now = match recipe.spacing {
        Spacing::PieceLength => 0,
        Spacing::Gap { .. } => 1,
        Spacing::Count { .. } => 2,
    };
    if let Some(i) = controls::segmented(ui, &["Touching", "Gap", "Count"], "path-spacing", now)
        && i != now
    {
        recipe.spacing = match i {
            0 => Spacing::PieceLength,
            1 => Spacing::Gap { gap: 0.5 },
            _ => Spacing::Count { count: placed.unwrap_or(0).max(2) as u32 },
        };
        changed = true;
    }
    let width = ui.content_region_avail()[0];
    // A gap may overlap the pieces, never swallow one.
    let shortest = recipe.pieces.iter().map(|p| p.length).fold(1.0f64, f64::min) as f32;
    match &mut recipe.spacing {
        Spacing::PieceLength => {}
        Spacing::Gap { gap } => {
            let look = ValueBar { label: "Gap", lo: -0.9 * shortest, hi: 10.0, decimals: 2, unit: "wu" };
            changed |= bar(ui, "path-gap", gap, width, look);
            ui.set_item_tooltip("The space after each piece; under 0 they overlap");
        }
        Spacing::Count { count } => {
            changed |= controls::count_bar(ui, "path-count", "Pieces", count, 1, 200, width);
            ui.set_item_tooltip("Exactly this many, spread over the path");
        }
    }
    let w = half(ui);
    let trim = |label| ValueBar { label, lo: 0.0, hi: (length as f32).max(1.0), decimals: 2, unit: "wu" };
    changed |= bar(ui, "path-start", &mut recipe.start_offset, w, trim("Start"));
    ui.set_item_tooltip("How far along the path the first piece starts");
    ui.same_line();
    changed |= bar(ui, "path-end", &mut recipe.end_offset, w, trim("End"));
    ui.set_item_tooltip("How far before the path's end the last piece stops");
    let mut closed = recipe.closed;
    let joined = controls::toggle(ui, "Closed loop", "path-loop", &mut closed);
    if !matches!(recipe.spacing, Spacing::Count { .. }) {
        ui.same_line();
        changed |= controls::toggle(ui, "Reach the end", "path-fit", &mut recipe.scale_to_fit);
        ui.set_item_tooltip("Spread the pieces by up to 5% so the last one ends where the path does");
    }
    if joined {
        app.path_tool.set_closed(closed);
    } else if changed {
        app.path_tool.touch();
    }
}

/// How the pieces are turned, and moved off the curve.
fn turn(ui: &Ui, app: &mut App) {
    theme::group_header(ui, "Pieces' turn and offset");
    let recipe = &mut app.path_tool.doc.recipe;
    let mut changed = false;
    let now = usize::from(recipe.align == Align::Upright);
    if let Some(i) = controls::segmented(ui, &["Follow the curve", "Stay upright"], "path-align", now)
        && i != now
    {
        recipe.align = if i == 0 { Align::Follow } else { Align::Upright };
        changed = true;
    }
    let w = half(ui);
    let across = |label| ValueBar { label, lo: -5.0, hi: 5.0, decimals: 2, unit: "wu" };
    changed |= bar(ui, "path-side", &mut recipe.offset[0], w, across("Side"));
    ui.set_item_tooltip("Move every piece to the right of the curve; under 0, to its left");
    ui.same_line();
    changed |= bar(ui, "path-lift", &mut recipe.offset[1], w, across("Lift"));
    ui.set_item_tooltip("Move every piece up from the curve");
    let look = ValueBar { label: "Roll", lo: -180.0, hi: 180.0, decimals: 0, unit: "\u{b0}" };
    changed |= bar(ui, "path-bank", &mut recipe.bank, ui.content_region_avail()[0], look);
    ui.set_item_tooltip("Roll every piece about the curve");
    if changed {
        app.path_tool.touch();
    }
}

/// The picked point: its shape, tilt and scale.
fn point(ui: &Ui, app: &mut App) {
    let recipe = &mut app.path_tool.doc.recipe;
    let (n, closed) = (recipe.points.len(), recipe.closed);
    let Some(i) = app.path_tool.point.filter(|i| *i < n) else { return };
    theme::group_header(ui, &format!("Point {} of {n}", i + 1));
    let mut changed = false;
    // An open path's end has one handle: neither shape.
    if closed || (i > 0 && i + 1 < n) {
        let now = usize::from(is_smooth(&recipe.points[i]));
        if let Some(k) = controls::segmented(ui, &["Corner", "Smooth"], "path-point-shape", now)
            && k != now
        {
            auto_handles(&mut recipe.points, i, closed, k == 1);
            changed = true;
        }
    }
    let w = half(ui);
    let look = ValueBar { label: "Tilt", lo: -180.0, hi: 180.0, decimals: 0, unit: "\u{b0}" };
    changed |= bar(ui, "path-tilt", &mut recipe.points[i].tilt, w, look);
    ui.set_item_tooltip("Roll the pieces here, blending to the next point's");
    ui.same_line();
    let look = ValueBar { label: "Scale", lo: 0.1, hi: 4.0, decimals: 2, unit: "" };
    changed |= bar(ui, "path-scale", &mut recipe.points[i].scale, w, look);
    ui.set_item_tooltip("The pieces' size here, blending to the next point's");
    if (closed || i + 1 < n) && n > 1 {
        if controls::ghost(ui, "Add a point after", "path-point-split") {
            app.path_tool.point = split(&mut recipe.points, closed, i);
            changed = true;
        }
        ui.set_item_tooltip("Put a point halfway to the next one; the curve keeps its shape");
        ui.same_line();
    }
    let gone = controls::ghost(ui, "Remove point", "path-point-remove");
    if changed {
        app.path_tool.touch();
    }
    if gone && let Err(why) = app.path_tool.remove_point() {
        app.error(why);
    }
}

/// What the path in hand comes to, and its Place, or a placed path's Remove.
fn place(ui: &Ui, app: &mut App) {
    let id = app.path_tool.id.clone();
    let Some(preview) = app.path_tool.preview_made() else {
        controls::note(ui, "Click the ground to draw a path", Some(theme::DIM));
        return;
    };
    let off = preview.off().map(str::to_owned);
    if let Ok(l) = &preview.layout {
        theme::group_header(ui, "Result");
        controls::note(ui, &format!("{} pieces on {:.2} wu", l.placements.len(), l.length), None);
        for b in &preview.budget {
            let label = scenario_edit::layout::block(b.block).label;
            let most = b.max.map_or(String::new(), |m| format!(" of {m}"));
            let ink = if b.off.is_some() { theme::WARN } else { theme::DIM };
            controls::note(ui, &format!("{label}: {} to {}{most}", b.now, b.after), Some(ink));
        }
        if app.path_tool.doc.recipe.points.iter().any(|p| p.scale != 1.0)
            && let Some(b) = preview.budget.iter().find(|b| scenario_edit::layout::block(b.block).role(Role::Scale).is_none())
        {
            let label = scenario_edit::layout::block(b.block).label;
            controls::note(ui, &format!("{label} placements have no scale: theirs stays 1"), Some(theme::DIM));
        }
    }
    let Some(id) = id else {
        if let Some(why) = &off {
            controls::note(ui, why, Some(theme::WARN));
        }
        if controls::primary_action_off(ui, "Place path", "path-place", off.as_deref())
            && let Err(why) = app.desk_mut().path_place()
        {
            app.error(why);
        }
        return;
    };
    let remove = controls::ghost(ui, "Remove path", "path-remove");
    ui.set_item_tooltip("Remove the path and its pieces, as one undo step");
    controls::same_line_with_room(ui, controls::button_width(ui, "Keep pieces only"));
    let keep = controls::ghost(ui, "Keep pieces only", "path-bake");
    ui.set_item_tooltip("Leave the pieces as plain placements. Undo does not bring the curve back");
    controls::same_line_with_room(ui, controls::button_width(ui, "New path"));
    let new = controls::ghost(ui, "New path", "path-new");
    ui.set_item_tooltip("Start another path with the same pieces");
    let done = if remove {
        app.desk_mut().path_remove(&id).map(drop)
    } else if keep {
        app.path_bake(&id).map(drop)
    } else if new {
        app.desk_mut().path_select(None)
    } else {
        return;
    };
    if let Err(why) = done {
        app.error(why);
    }
}

/// One item the picker offers.
struct Item {
    block: BlockKind,
    palette: usize,
    name: String,
    /// Its whole tag path.
    path: String,
}

/// Every palette's items whose path holds `query`, by block.
fn items(app: &App, query: &str) -> Vec<(BlockKind, Vec<Item>)> {
    let Some(s) = app.session.scenario() else { return Vec::new() };
    let query = query.trim().to_lowercase();
    scenario_edit::layout::BLOCKS
        .iter()
        .filter(|def| def.role(Role::PaletteIndex).is_some() && def.role(Role::Position).is_some())
        .filter_map(|def| {
            let here: Vec<Item> = s
                .block(def.kind)
                .palette
                .iter()
                .enumerate()
                .filter(|(_, r)| !r.is_none())
                .map(|(palette, r)| Item {
                    block: def.kind,
                    palette,
                    name: palette_name(app, def.kind, palette),
                    path: s.tags.get(&r.id).and_then(|t| t.name.clone()).unwrap_or_default(),
                })
                .filter(|i| [&i.name, &i.path].iter().any(|text| text.to_lowercase().contains(&query)))
                .collect();
            (!here.is_empty()).then_some((def.kind, here))
        })
        .collect()
}

/// The piece picker: the level's palettes, a group for each block, with a
/// search. A pick or Esc closes it.
pub(crate) fn pieces_dialog(ui: &Ui, app: &mut App) {
    let slot = app.path_tool.picker.filter(|_| app.path_tool.on);
    let mut want = slot.is_some();
    let mut query = std::mem::take(&mut app.path_tool.query);
    let current = slot.and_then(|i| app.path_tool.doc.pieces.get(i)).map(|p| (p.block, p.palette));
    let mut picked = None;
    controls::dialog(ui, PICKER, &mut want, [440.0, 320.0], [600.0, 680.0], || {
        let width = ui.content_region_avail()[0];
        theme::section(ui, "Pick a piece");
        theme::search(ui, "path-piece-search", "Search this level's palettes", &mut query, width);
        let groups = items(app, &query);
        if groups.is_empty() {
            crate::ui::states::empty(ui, "No piece matches");
        }
        let count: usize = groups.iter().map(|(_, g)| g.len() + 1).sum();
        theme::bounded_list(ui, "##path-piece-list", width, 38.0, count, 10, || {
            let inner = ui.content_region_avail()[0];
            for (block, here) in &groups {
                theme::list_caption(ui, scenario_edit::layout::block(*block).label);
                let glyph = match block_mark(*block) {
                    Mark::Font(glyph) => glyph,
                    Mark::Drawn(_) => icon::BOX,
                };
                for i in here {
                    let id = format!("path-pick-{}-{}", block.name(), i.palette);
                    let row = controls::MenuItem::new((), id, glyph, i.name.clone(), i.path.clone())
                        .current(current == Some((i.block, i.palette)));
                    if controls::rich_row(ui, &row, inner) {
                        picked = Some((i.block, i.palette));
                    }
                }
            }
        });
        controls::ghost(ui, "Close", "path-piece-close") || picked.is_some()
    });
    app.path_tool.query = query;
    if let (Some(slot), Some((block, palette))) = (slot, picked) {
        match app.desk_mut().path_pick_piece(slot, block, palette) {
            Ok(()) => app.desk_mut().path_settle(),
            Err(why) => app.error(why),
        }
    }
    if !want {
        app.path_tool.picker = None;
        app.path_tool.query.clear();
    }
}
