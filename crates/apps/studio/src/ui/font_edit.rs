//! The Font editor's bench (docs/apps/studio/fonts.md): Assets → Fonts,
//! on the data-view kit (`controls::page_header`, `page_section`,
//! `view_state`). The header names the open font, its write chip, and
//! Save, Undo and Redo. The font list stands at the left (above, when the
//! pane is narrow). Beside it: the searchable glyph grid (one picture of a
//! page of glyphs, cut into cells), the selected glyph large for the brush
//! (left paints, right erases; its guide lines drag the metrics) with its
//! metrics form, then the sample as the game lays it out, the font's
//! facts, the kerning table, import and italic, and the output file.
//! Every command calls the `app::font_edit` method the `font.*` API calls;
//! another font opens through the one unsaved-edits list
//! (`Action::OpenFont`).
use std::sync::Arc;

use bitmap_edit::Stroke;
use dear_imgui_rs::{MouseButton, MouseCursor, Ui, WindowFlags};
use font::KernPair;

use super::controls::{self, HeadAction, Mark, PageHead, ToolItem, ViewState, WriteChip};
use super::map_list::MapListUi;
use crate::app::font_edit::{self, FontEdit, Origin, PAGE, label, parse_units, search_units};
use crate::app::{Action, App};
use crate::theme::{self, ButtonKind, ValueBar, icon};
use crate::app::shortcuts::Command;
use crate::ui::kit::tips::{self, Bound};
use crate::viewport::Gpu;

/// A grid cell's side and the gap between cells, in points; the most and
/// fewest cells across.
const CELL: f32 = 28.0;
const CELL_GAP: f32 = 2.0;
const MAX_COLS: u32 = 16;
const MIN_COLS: u32 = 4;
/// The grid at its widest: sixteen cells.
const GRID_W: f32 = MAX_COLS as f32 * (CELL + CELL_GAP) - CELL_GAP;
/// The font list's width at the left, and the least the rest needs beside it.
const LIST_W: f32 = 220.0;
const BODY_MIN_W: f32 = 420.0;
/// The space between the grid and the glyph, and the least width the glyph
/// needs beside the grid.
const SIDE_GAP: f32 = 16.0;
const GLYPH_MIN_W: f32 = 260.0;
/// A glyph pixel's side on the canvas, in points: at least, and at most.
const ZOOM_MIN: f32 = 6.0;
const ZOOM_MAX: f32 = 16.0;
/// A canvas handle's grab width, in points.
const GRIP: f32 = 10.0;

fn set_status(app: &mut App, r: Result<String, String>) {
    app.font_edit.status = Some(r);
}

/// The page. `dialogs` offers the native file dialog (Save as…); off in
/// headless renders and tests.
pub(super) fn draw(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, dialogs: bool) {
    app.sync_fonts();
    fill_output(&mut app.font_edit);
    header(ui, app, dialogs);
    status(ui, app);
    // A source with no fonts to list replaces the list alone: a font open
    // from before keeps its body, the Output section with it, so its
    // draft can still be named a file and saved.
    let count = match &app.font_edit.list {
        Err(e) => {
            // One instruction: with nothing open the reason is the hint
            // itself; an open source that failed says why.
            let detail = if app.font_edit.origin.is_none() {
                "Halo 2's fonts are files under maps/fonts, not tags: open a disc image, a maps folder or a font file.".to_owned()
            } else {
                format!("The fonts could not be read: {e}")
            };
            controls::view_state(ui, ViewState::NoSource, "No fonts to read", &detail, None);
            None
        }
        Ok(l) if l.is_empty() => {
            controls::view_state_marked(
                ui,
                ViewState::Empty,
                theme::type_glyph::fonts_page().0,
                "This folder holds no fonts",
                "Halo 2's fonts sit in maps/fonts, beside font_table.txt.",
                None,
            );
            None
        }
        Ok(l) => Some(l.len()),
    };
    let Some(count) = count else {
        if app.font_edit.open.is_some() {
            body(ui, app, gpu, pictures);
        }
        return;
    };
    let gap = theme::space().item_spacing[0];
    if ui.content_region_avail()[0] >= LIST_W + gap + BODY_MIN_W {
        theme::panel_pane(ui, "##font-list", LIST_W, WindowFlags::empty(), || font_list(ui, app));
        ui.same_line();
        theme::panel_body(ui, "##font-body", || body(ui, app, gpu, pictures));
    } else {
        if controls::page_section(ui, "font-list", "Fonts", Some(count), app.font_edit.open.is_none()) {
            font_list(ui, app);
        }
        body(ui, app, gpu, pictures);
    }
}

/// The output field starts at where the font was last saved.
fn fill_output(fe: &mut FontEdit) {
    if fe.save_path.is_empty()
        && let Some(saved) = fe.open.as_ref().and_then(|o| o.saved.as_ref())
    {
        fe.save_path = saved.display().to_string();
    }
}

/// Where Save writes: the output field, else the last save.
fn output_file(fe: &FontEdit) -> Option<String> {
    match fe.save_path.trim() {
        "" => fe.open.as_ref()?.saved.as_ref().map(|p| p.display().to_string()),
        path => Some(path.to_owned()),
    }
}

/// Where the open font is read from, as the header's path line says it.
fn font_path(origin: &Origin, name: &str) -> String {
    match origin {
        Origin::File(p) => p.display().to_string(),
        Origin::Folder(dir) => dir.join(name).display().to_string(),
        Origin::Disc(disc) => format!("{}/maps/fonts/{name}", disc.display()),
    }
}

/// Where **Save as…** writes the open font: the native save dialog,
/// starting at the output file's folder and the font's name.
fn save_as_dialog(app: &App) -> Option<std::path::PathBuf> {
    let fe = &app.font_edit;
    let name = fe.open.as_ref()?.name.clone();
    let mut dialog = crate::ui::file_dialog::FileDialog::new().set_title(format!("Save {name} as")).set_file_name(name);
    let out = output_file(fe);
    if let Some(dir) = out.as_deref().map(std::path::Path::new).and_then(std::path::Path::parent).filter(|d| d.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    dialog.save_file()
}

/// The page header: the open font (or **Fonts**), where it is read from,
/// the write chip (the output file, the changes not yet written to it),
/// and Save, Save as… (a file dialog, so a draft with no output file is
/// never stuck: the Output field names one too), Undo and Redo.
fn header(ui: &Ui, app: &mut App, dialogs: bool) {
    let fe = &app.font_edit;
    let open = fe.open.as_ref();
    let title = open.map_or("Fonts", |o| o.name.as_str()).to_owned();
    let path = match (open, &fe.origin) {
        (Some(o), _) => font_path(&o.origin, &o.name),
        (None, Some(origin)) => origin.path().display().to_string(),
        (None, None) => String::new(),
    };
    let target = output_file(fe);
    let write = open.map(|o| WriteChip::To {
        package: target.as_deref().unwrap_or("No output file"),
        scope: "This font",
        unsaved: o.changes,
    });
    let (can_undo, can_redo) = open.map_or((false, false), |o| (o.can_undo(), o.can_redo()));
    // The same reason File > Save and Cmd+S give (`App::save_action`).
    let save_off = app.font_save_off();
    let save_as_off = (!dialogs).then_some("No file dialog here: name the file in the Output field");
    let actions = [
        HeadAction { text: "Save", id: "font-save", kind: ButtonKind::Primary, off: save_off },
        HeadAction { text: "Save as\u{2026}", id: "font-save-as", kind: ButtonKind::Secondary, off: save_as_off },
        HeadAction { text: "Undo", id: "font-undo", kind: ButtonKind::Secondary, off: (!can_undo).then_some("Nothing to undo") },
        HeadAction { text: "Redo", id: "font-redo", kind: ButtonKind::Secondary, off: (!can_redo).then_some("Nothing to redo") },
    ];
    // The commands File > Save, Cmd+S, Cmd+Z and Shift+Cmd+Z run on this
    // page too (`Action::SaveFont`, `EditOwner::Font`).
    let does = [
        ("Writes the font to its file", Bound::Shell(Command::Save)),
        ("Writes the font to a file you pick", Bound::None),
        ("Takes back the last change to the font", Bound::Shell(Command::Undo)),
        ("Makes the change again that was taken back last", Bound::Shell(Command::Redo)),
    ];
    let shown: &[HeadAction<'_>] = if open.is_some() { &actions } else { &[] };
    let clicked = controls::page_header_told(ui, &PageHead {
        glyph: theme::type_glyph::fonts_page(),
        title: &title,
        kind: "",
        path: &path,
        write,
        actions: shown,
    }, &does);
    match clicked {
        Some(0) => app.dispatch(Action::SaveFont),
        Some(1) => {
            if let Some(out) = save_as_dialog(app) {
                let r = app.save_font_draft_as(&out).map(|()| format!("saved to {}", out.display()));
                set_status(app, r);
            }
        }
        Some(i) => app.font_step(i == 3),
        None => {}
    }
}

/// The last command's outcome: a failure as a band with its cause, a done
/// step as a dim line.
fn status(ui: &Ui, app: &mut App) {
    match &app.font_edit.status {
        Some(Err(e)) => {
            let e = e.clone();
            if controls::view_state(ui, ViewState::Failed, "That did not go through", &e, Some(("Dismiss", "font-status-dismiss"))) {
                app.font_edit.status = None;
            }
        }
        Some(Ok(s)) => controls::note(ui, s, None),
        None => {}
    }
}

/// Whether the row `name` of the fonts listed from `origin` is the open
/// font: the same file of the same source. A font of the same name from
/// another source is another font, and a pick opens it.
fn is_open_row(open: Option<(&str, &Origin)>, origin: Option<&Origin>, name: &str) -> bool {
    open.is_some_and(|(n, o)| n.eq_ignore_ascii_case(name) && origin == Some(o))
}

/// The origin's fonts, each with the `font_table.txt` lines that name it.
/// A pick opens through the one unsaved-edits list. While the open font is
/// another source's (the open source moved), a line above the list says
/// whose it is: the header, the glyphs and Save stay that font's until a
/// pick opens one of these.
fn font_list(ui: &Ui, app: &mut App) {
    let Ok(list) = &app.font_edit.list else { return };
    let open = app.font_edit.open.as_ref().map(|o| (o.name.clone(), o.origin.clone()));
    let open_ref = open.as_ref().map(|(n, o)| (n.as_str(), o));
    if let Some((name, from)) = open_ref
        && app.font_edit.origin.as_ref() != Some(from)
    {
        controls::note(ui, &format!("Open: {name} from {}, not this folder", from.path().display()), Some(theme::WARN));
    }
    let mut pick = None;
    for f in list {
        let slots = if f.slots.is_empty() {
            String::new()
        } else {
            format!("  \u{b7} font {}", f.slots.iter().map(usize::to_string).collect::<Vec<_>>().join(", "))
        };
        let selected = is_open_row(open_ref, app.font_edit.origin.as_ref(), &f.name);
        if controls::list_row(ui, &format!("{}{slots}###font-row-{}", f.name, f.name), selected) && !selected {
            pick = Some(f.name.clone());
        }
        if ui.is_item_hovered() {
            let table = if f.slots.is_empty() { " \u{b7} no font_table.txt line" } else { "" };
            tips::says(ui, format!("{} \u{b7} {} bytes{table}", f.name, f.bytes));
        }
    }
    if let Some(name) = pick {
        app.dispatch(Action::OpenFont(name));
    }
}

/// Everything under the header beside the list: the grid and the glyph
/// side by side when the pane is wide enough, one over the other when it
/// is not; then the sections.
fn body(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
    if app.font_edit.open.is_none() {
        controls::view_state(
            ui,
            ViewState::Empty,
            "No font open",
            "Pick a font in the list to edit its glyphs, metrics and kerning.",
            None,
        );
        return;
    }
    let [x0, y0] = ui.cursor_screen_pos();
    let avail = ui.content_region_avail()[0].max(1.0);
    let wide = avail >= GRID_W + SIDE_GAP + GLYPH_MIN_W;
    glyphs(ui, app, gpu, pictures, if wide { GRID_W } else { avail });
    if wide {
        let grid_bottom = ui.cursor_screen_pos()[1];
        // The glyph column: every line of it starts at its left edge.
        ui.set_cursor_screen_pos([x0, y0]);
        ui.indent_by(GRID_W + SIDE_GAP);
        glyph(ui, app, avail - GRID_W - SIDE_GAP);
        metrics(ui, app);
        ui.unindent_by(GRID_W + SIDE_GAP);
        let bottom = ui.cursor_screen_pos()[1].max(grid_bottom);
        ui.set_cursor_screen_pos([x0, bottom]);
    } else {
        glyph(ui, app, avail);
        metrics(ui, app);
    }
    sample(ui, app, gpu, pictures);
    facts(ui, app);
    kerning(ui, app);
    import(ui, app);
    output(ui, app);
}

/// Grid cells across in `width` points, from [`MIN_COLS`] to [`MAX_COLS`].
fn grid_cols(width: f32) -> u32 {
    if !width.is_finite() {
        return MIN_COLS;
    }
    (((width + CELL_GAP) / (CELL + CELL_GAP)).floor().max(0.0) as u32).clamp(MIN_COLS, MAX_COLS)
}

/// The glyph grid: the search over it, its pages, and the cells `width`
/// points across at most.
fn glyphs(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, width: f32) {
    let total = app.font_edit.open.as_ref().map_or(0, |o| o.rows.len());
    if !controls::page_section(ui, "font-glyphs", "Glyphs", Some(total), true) {
        return;
    }
    if theme::search(ui, "font-glyph-search", "Search: A-Z, U+0041, 0x41", &mut app.font_edit.query, width) {
        app.font_edit.page = 0;
    }
    let found = match &app.font_edit.open {
        Some(o) => search_units(&o.rows, &app.font_edit.query),
        None => return,
    };
    if found.is_empty() {
        let query = app.font_edit.query.trim().to_owned();
        if query.is_empty() {
            controls::view_state(
                ui,
                ViewState::Empty,
                "This font draws no glyphs",
                "Import some from a TTF or OTF under Import and italic.",
                None,
            );
        } else if controls::view_state(
            ui,
            ViewState::NoMatches,
            &format!("No glyphs match \u{201c}{query}\u{201d}"),
            "Try a range such as A-Z, a character, or a code such as U+0041.",
            Some(("Clear search", "font-search-clear")),
        ) {
            app.font_edit.query.clear();
        }
        return;
    }
    let cols = grid_cols(width);
    let pages = found.len().div_ceil(PAGE).max(1);
    let page = app.font_edit.page.min(pages - 1);
    let units: Vec<u16> = found.iter().skip(page * PAGE).take(PAGE).copied().collect();
    let Some(open) = &app.font_edit.open else { return };
    let line = (i32::from(open.font().header.ascent) + i32::from(open.font().header.descent)).clamp(8, 64) as u32 + 2;
    let key = (open.rev, cols, units.clone());
    let pic = match &app.font_edit.sheet {
        Some((k, p)) if *k == key => p.clone(),
        _ => {
            let p = Arc::new(open.sheet(&units, line, cols));
            app.font_edit.sheet = Some((key, p.clone()));
            p
        }
    };
    if pages > 1 {
        let prev = ToolItem::new(Mark::Font(icon::SKIP_BACK), "font-page-prev", "Previous page").off((page == 0).then_some("First page"));
        if controls::icon_tool(ui, &prev) {
            app.font_edit.page = page - 1;
        }
        ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
        let next = ToolItem::new(Mark::Font(icon::SKIP_FORWARD), "font-page-next", "Next page").off((page + 1 == pages).then_some("Last page"));
        if controls::icon_tool(ui, &next) {
            app.font_edit.page = page + 1;
        }
        ui.same_line();
        ui.align_text_to_frame_padding();
        ui.text_disabled(format!("page {} of {pages}", page + 1));
    }
    if found.len() < total {
        controls::note(ui, &format!("{} of {total} glyphs", found.len()), None);
    }
    let tex = pictures.picture(gpu, "font-sheet", &pic);
    let dl = ui.get_window_draw_list();
    let (pw, ph) = (pic.width as f32, pic.height as f32);
    let mut clicked = None;
    for (i, u) in units.iter().enumerate() {
        if i as u32 % cols != 0 {
            ui.same_line_with_spacing(0.0, CELL_GAP);
        }
        let p = ui.cursor_screen_pos();
        let q = [p[0] + CELL, p[1] + CELL];
        if ui.invisible_button(format!("##glyph-{u}"), [CELL, CELL]) {
            clicked = Some(*u);
        }
        let selected = app.font_edit.unit == Some(*u);
        let fill = if selected { theme::RULE_STRONG } else { theme::WELL };
        dl.add_rect(p, q, fill).filled(true).build();
        if let Some(tex) = tex {
            let (cx, cy) = ((i as u32 % cols) * line, (i as u32 / cols) * line);
            let uv0 = [cx as f32 / pw, cy as f32 / ph];
            let uv1 = [(cx + line) as f32 / pw, (cy + line) as f32 / ph];
            dl.add_image(tex, p, q, uv0, uv1, theme::IMAGE);
        }
        if selected {
            dl.add_rect(p, q, theme::ACCENT).build();
        }
        tips::says(ui, label(*u));
    }
    if let Some(u) = clicked {
        app.font_edit.unit = Some(u);
        app.font_edit.painting = None;
    }
}

/// The whole pixels a drag of `delta` points moves a glyph on a canvas
/// drawn `zoom` times up.
fn drag_steps(delta: f32, zoom: f32) -> i32 {
    if delta.is_finite() && zoom > 0.0 { (delta / zoom).round() as i32 } else { 0 }
}

/// The canvas's zoom for a box `box_w` pixels wide in `room` points: as
/// large as fits, from [`ZOOM_MIN`] to [`ZOOM_MAX`], whole points a pixel.
fn canvas_zoom(room: f32, box_w: u32) -> f32 {
    if !room.is_finite() {
        return ZOOM_MIN;
    }
    (room / box_w.max(1) as f32).floor().clamp(ZOOM_MIN, ZOOM_MAX)
}

/// A canvas handle: a strip over a guide line that is dragged along one
/// axis. The whole pixels moved so far, and whether the drag just ended.
fn grip(ui: &Ui, id: &str, at: [f32; 2], size: [f32; 2], across_x: bool, zoom: f32, does: &str) -> (i32, bool) {
    ui.set_cursor_screen_pos(at);
    tips::told(ui, ui.invisible_button(id, size), does);
    let (active, ended) = (ui.is_item_active(), ui.is_item_deactivated());
    if active || ui.is_item_hovered() {
        ui.set_mouse_cursor(Some(if across_x { MouseCursor::ResizeEW } else { MouseCursor::ResizeNS }));
    }
    if !(active || ended) {
        return (0, false);
    }
    let d = ui.mouse_drag_delta(MouseButton::Left);
    (drag_steps(d[usize::from(!across_x)], zoom), ended)
}

/// The selected glyph, large: its pixels on a canvas as wide as `room`
/// allows, painted by the brush (left paints, right erases), and its three
/// metrics as guide lines: drag the baseline for the glyph's height above
/// it, the origin line for the bearing from the pen, the pen line for the
/// advance. One undo step per drag.
fn glyph(ui: &Ui, app: &mut App, room: f32) {
    let Some(unit) = app.font_edit.unit else {
        controls::view_state(
            ui,
            ViewState::Empty,
            "No glyph selected",
            "Click a glyph in the grid to paint it and set its metrics.",
            None,
        );
        return;
    };
    if !controls::page_section(ui, "font-glyph", &label(unit), None, true) {
        return;
    }
    let (box_w, box_h) = {
        let Some(p) = app.font_edit.painting() else {
            controls::view_state(
                ui,
                ViewState::Failed,
                "This glyph does not open",
                "Its record does not read. Pick another glyph, or import this unit from a TTF.",
                None,
            );
            return;
        };
        (p.bx.width, p.bx.height)
    };
    let zoom = canvas_zoom(room, box_w);
    let size = [box_w as f32 * zoom, box_h as f32 * zoom];
    let origin = ui.cursor_screen_pos();
    tips::told(ui, ui.invisible_button("##font-glyph-well", size), "Glyph: draw with the left button, rub out with the right. Drag a line to move it");
    let (hovered, active) = (ui.is_item_hovered(), ui.is_item_active());
    let mouse = ui.io().mouse_pos();
    let at = [(mouse[0] - origin[0]) / zoom, (mouse[1] - origin[1]) / zoom];
    let inside = at[0] >= 0.0 && at[1] >= 0.0 && at[0] < box_w as f32 && at[1] < box_h as f32;
    let left = active && ui.is_mouse_down(MouseButton::Left);
    let right = hovered && ui.is_mouse_down(MouseButton::Right);
    let mut brush = app.font_edit.brush.clone();
    brush.erase = right && !left;
    if (left || right) && inside
        && let Some(p) = app.font_edit.painting()
    {
        let stroke = p.stroke.get_or_insert_with(Stroke::new);
        stroke.to(&mut p.canvas, &brush, at[0], at[1]);
    }
    // The guide lines' places on the canvas, and the handles over them.
    let Some((bx_left, bx_top, bx_pen)) = app.font_edit.painting.as_ref().map(|p| (p.bx.left, p.bx.top, p.bx.pen)) else {
        return;
    };
    let base = origin[1] + (-bx_top) as f32 * zoom;
    let home = origin[0] + (-bx_left) as f32 * zoom;
    let pen = origin[0] + (bx_pen - bx_left) as f32 * zoom;
    let (d_base, base_done) = grip(ui, "##font-grip-base", [origin[0], base - GRIP * 0.5], [size[0], GRIP], false, zoom, "Baseline: the line letters stand on. Drag it to move the glyph up or down");
    let (d_home, home_done) = grip(ui, "##font-grip-origin", [home - GRIP * 0.5, origin[1]], [GRIP, size[1]], true, zoom, "Origin: where the pen is before the glyph. Drag it to change Bearing X");
    let (d_pen, pen_done) = grip(ui, "##font-grip-pen", [pen - GRIP * 0.5, origin[1]], [GRIP, size[1]], true, zoom, "Pen: where the next glyph starts. Drag it to change Advance");
    ui.set_cursor_screen_pos([origin[0], origin[1] + size[1]]);
    let dragging = d_base != 0 || d_home != 0 || d_pen != 0;
    if let Some(p) = app.font_edit.painting.as_ref() {
        let dl = ui.get_window_draw_list();
        dl.add_rect(origin, [origin[0] + size[0], origin[1] + size[1]], theme::WELL).filled(true).build();
        for y in 0..p.bx.height {
            for x in 0..p.bx.width {
                let c = p.canvas.pixel(x, y);
                if c[3] == 0 {
                    continue;
                }
                let a = f32::from(c[3]) / 255.0;
                let col = [f32::from(c[0]) / 255.0, f32::from(c[1]) / 255.0, f32::from(c[2]) / 255.0, a];
                let p0 = [origin[0] + x as f32 * zoom, origin[1] + y as f32 * zoom];
                dl.add_rect(p0, [p0[0] + zoom, p0[1] + zoom], col).filled(true).build();
            }
        }
        // The baseline, the origin and the pen (where the next glyph
        // starts), each where a drag in progress puts it.
        let (by, hx, px) = (base + d_base as f32 * zoom, home + d_home as f32 * zoom, pen + d_pen as f32 * zoom);
        let hot = |d: i32, rest: [f32; 4]| if d != 0 { theme::TEXT } else { rest };
        dl.add_line([origin[0], by], [origin[0] + size[0], by], hot(d_base, theme::ACCENT)).build();
        dl.add_line([hx, origin[1]], [hx, origin[1] + size[1]], hot(d_home, theme::RULE_STRONG)).build();
        dl.add_line([px, origin[1]], [px, origin[1] + size[1]], hot(d_pen, theme::RULE_STRONG)).build();
        if hovered && inside && !dragging {
            dl.add_circle(mouse, (brush.size * zoom / 2.0).max(2.0), theme::TEXT).build();
        }
    }
    if dragging {
        let what = match (d_base != 0, d_home != 0) {
            (true, _) => format!("height {:+}", d_base),
            (_, true) => format!("bearing {:+}", -d_home),
            _ => format!("advance {:+}", d_pen),
        };
        ui.tooltip_text(what);
    }
    let painting = app.font_edit.painting.as_ref().is_some_and(|p| p.stroke.is_some());
    if painting && !ui.is_mouse_down(MouseButton::Left) && !ui.is_mouse_down(MouseButton::Right) {
        let r = app.font_edit.end_stroke().map(|()| format!("{} painted", label(unit)));
        set_status(app, r);
    }
    // A finished drag is one metrics edit.
    if (base_done || home_done || pen_done) && dragging
        && let Some(open) = app.font_edit.open.as_mut()
    {
        let f = open.font();
        if let Ok(r) = f.record(f.glyph_index(unit)) {
            let (adv, x, y) = (i32::from(r.advance), i32::from(r.x_offset), i32::from(r.y_offset));
            let (a, x, y) = moved_metrics(adv, x, y, d_pen, d_home, d_base);
            let r = open.set_metrics(unit, a, x, y).map(|()| format!("{} metrics", label(unit)));
            set_status(app, r);
        }
    }
    if app.font_edit.open.as_ref().is_some_and(|o| o.glyph_rgba(unit).is_none()) {
        controls::note(ui, "No pixels yet: paint them here, or import this unit from a TTF.", None);
    }
    let column = controls::section_column(ui, &[("Brush", "")]);
    let mut brush_size = app.font_edit.brush.size;
    let bar = ValueBar { label: "", lo: 0.5, hi: 32.0, decimals: 1, unit: "px" };
    if tips::told(ui, controls::value_row(ui, "font-brush", "Brush", &mut brush_size, bar, column), "How wide the brush draws, in pixels of the glyph") && brush_size.is_finite() {
        app.font_edit.brush.size = brush_size.clamp(0.5, 32.0);
    }
    controls::note(ui, "Left paints, right erases. Drag the blue baseline, or a grey line (origin, pen), to set the metrics.", None);
}

/// The advance, bearing X and bearing Y a finished drag sets, each `None`
/// when it did not move (or leaves `i16`). The pen line moved `pen`
/// pixels right, the origin line `home` right (the ink's bearing from it
/// shrinks by as many), the baseline `base` down (the ink stands as many
/// rows higher above it).
fn moved_metrics(advance: i32, x: i32, y: i32, pen: i32, home: i32, base: i32) -> (Option<i16>, Option<i16>, Option<i16>) {
    let some = |was: i32, by: i32| if by == 0 { None } else { i16::try_from(was + by).ok() };
    (some(advance, pen), some(x, -home), some(y, base))
}

/// The metrics a form entry sets: each field that differs from the glyph's
/// value now, as `i16` (`None` for one unchanged or out of range).
fn entered_metrics(now: [i64; 3], typed: [i64; 3]) -> [Option<i16>; 3] {
    std::array::from_fn(|i| if typed[i] == now[i] { None } else { i16::try_from(typed[i]).ok() })
}

/// What each number of [`metrics`] sets.
const METRIC_DOES: [&str; 3] = [
    "Advance: how far the pen moves on after the glyph, in pixels",
    "Bearing X: how far right of the pen the glyph starts, in pixels",
    "Bearing Y: how far the glyph's top is above the line, in pixels",
];

/// The selected glyph's metrics form: advance, bearing X and bearing Y as
/// fields (one undo step when a field is entered), its size and record.
fn metrics(ui: &Ui, app: &mut App) {
    let Some(unit) = app.font_edit.unit else { return };
    let Some(open) = &app.font_edit.open else { return };
    let (now, size, index) = {
        let f = open.font();
        let index = f.glyph_index(unit);
        let Ok(r) = f.record(index) else { return };
        ([i64::from(r.advance), i64::from(r.x_offset), i64::from(r.y_offset)], format!("{} by {}", r.width, r.height), index)
    };
    if !controls::page_section(ui, "font-metrics", "Metrics", None, true) {
        return;
    }
    // Record 0 is the space and every unit the font lacks: it has no
    // pixels to give a record of its own.
    let shared = index == 0;
    let names = [("Advance", "px"), ("Bearing X", "px"), ("Bearing Y", "px"), ("Size", "px"), ("Record", "")];
    let column = controls::section_column(ui, &names);
    let mut typed = match app.font_edit.metrics_draft {
        Some((u, v)) if u == unit => v,
        _ => now,
    };
    let (mut changed, mut entered) = (false, false);
    for (i, (name, unit_name)) in names[..3].iter().enumerate() {
        controls::field_row(ui, name, unit_name, column, |width| {
            let _off = theme::off_if(ui, shared, "This unit shares record 0: paint it first");
            let lo = i64::from(i16::MIN);
            let hi = i64::from(i16::MAX);
            changed |= tips::told(ui, theme::number_i64(ui, &format!("font-metric-{i}"), &mut typed[i], width.min(140.0), 0.1, lo, hi), METRIC_DOES[i]);
            entered |= ui.is_item_deactivated_after_edit();
        });
    }
    if shared {
        controls::field_note(ui, "This unit draws record 0, which every missing unit shares: paint it first.", column, None);
    }
    controls::fact_row(ui, names[3].0, names[3].1, &size, column, None);
    controls::fact_row(ui, names[4].0, names[4].1, &index.to_string(), column, None);
    if changed {
        app.font_edit.metrics_draft = Some((unit, typed));
    }
    if entered {
        app.font_edit.metrics_draft = None;
        let [a, x, y] = entered_metrics(now, typed);
        if let Some(open) = app.font_edit.open.as_mut() {
            let r = open.set_metrics(unit, a, x, y).map(|()| format!("{} metrics", label(unit)));
            set_status(app, r);
        }
    }
}

/// The font's own facts: its line metrics, records and table lines.
fn facts(ui: &Ui, app: &App) {
    let Some(open) = &app.font_edit.open else { return };
    if !controls::page_section(ui, "font-facts", "Font", None, false) {
        return;
    }
    let f = open.font();
    let h = &f.header;
    let slots = match &app.font_edit.list {
        Ok(l) => l
            .iter()
            .find(|l| l.name.eq_ignore_ascii_case(&open.name))
            .map(|l| l.slots.iter().map(usize::to_string).collect::<Vec<_>>().join(", "))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "none".to_owned()),
        Err(_) => "none".to_owned(),
    };
    let rows = [
        ("Ascent", "px", h.ascent.to_string()),
        ("Descent", "px", h.descent.to_string()),
        ("Leading", "px", h.leading.to_string()),
        ("Records", "", h.glyph_count.to_string()),
        ("Drawn units", "", open.rows.len().to_string()),
        ("Kerning pairs", "", h.kerning.len().to_string()),
        ("font_table.txt lines", "", slots),
    ];
    let column = controls::section_column(ui, &rows.each_ref().map(|(l, u, _)| (*l, *u)));
    for (l, u, v) in &rows {
        controls::fact_row(ui, l, u, v, column, None);
    }
}

fn kerning(ui: &Ui, app: &mut App) {
    let Some(open) = &app.font_edit.open else { return };
    let mut pairs: Vec<KernPair> = open.font().header.kerning.clone();
    if !controls::page_section(ui, "font-kerning", "Kerning", Some(pairs.len()), false) {
        return;
    }
    let mut changed = false;
    let mut remove = None;
    // Each pair is its two characters and a bar, as many to a line as fit.
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    for (i, k) in pairs.iter_mut().enumerate() {
        if i > 0 && ui.item_rect_max()[0] + 12.0 + KERN_W <= right {
            ui.same_line_with_spacing(0.0, 12.0);
        }
        let name = |b: u8| (b as char).to_string();
        ui.align_text_to_frame_padding();
        ui.text(format!("{}{}", name(k.first), name(k.second)));
        ui.same_line_with_spacing(0.0, 6.0);
        let mut amount = f32::from(k.amount);
        let bar = ValueBar { label: "", lo: -16.0, hi: 16.0, decimals: 0, unit: " px" };
        if tips::told(ui, controls::value_bar(ui, &format!("kern-{i}"), &mut amount, 110.0, bar), "Kerning: how far this pair's second letter moves, in pixels. Below 0 is closer") {
            k.amount = amount.round().clamp(-32768.0, 32767.0) as i16;
            changed = true;
        }
        ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
        let cut = ToolItem::new(Mark::Font(icon::CLOSE), format!("kern-remove-{i}"), "Remove the pair");
        if controls::icon_tool(ui, &cut) {
            remove = Some(i);
        }
    }
    if let Some(i) = remove {
        pairs.remove(i);
        changed = true;
    }
    controls::note(ui, &format!("{} of 96 pairs; units 1 to 255 only, as the engine kerns", pairs.len()), None);
    if let Some(u) = app.font_edit.unit
        && let Ok(first) = u8::try_from(u)
        && first != 0
        && tips::told(ui, controls::action_off(ui, "Add pair after this glyph", "kern-add", (pairs.len() >= 96).then_some("The table holds 96 pairs")), "Adds a kerning pair of this glyph and an A, to change below")
        && !pairs.iter().any(|k| k.first == first && k.second == b'A')
    {
        pairs.push(KernPair { first, second: b'A', amount: -1 });
        changed = true;
    }
    if changed && let Some(open) = app.font_edit.open.as_mut() {
        let r = open.set_kerning(&pairs).map(|()| "kerning set".to_owned());
        set_status(app, r);
    }
}

/// One kerning pair's width: its two characters, the bar and the remove tool.
const KERN_W: f32 = 28.0 + 6.0 + 110.0 + 2.0 + 26.0;

fn sample(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
    if !controls::page_section(ui, "font-sample", "Sample", None, true) {
        return;
    }
    ui.set_next_item_width(-1.0);
    tips::told(ui, ui.input_text("##font-sample", &mut app.font_edit.sample).hint("Text to lay out").build(), "Sample: any words, drawn below in this font as the game spaces them");
    let scale = app.font_edit.sample_scale.clamp(1, 2);
    if let Some(i) = controls::segmented_tips(ui, &["1x", "2x"], &["Draws a pixel of the font as one here", "Draws the sample at twice its size"], "font-sample-scale", scale as usize - 1) {
        app.font_edit.sample_scale = i as u32 + 1;
    }
    let Some(open) = &app.font_edit.open else { return };
    let key = (open.rev, app.font_edit.sample.clone());
    let pic = match &app.font_edit.sample_pic {
        Some((k, p)) if *k == key => Some(p.clone()),
        _ => match open.sample(&app.font_edit.sample) {
            Ok(p) => {
                let p = Arc::new(p);
                app.font_edit.sample_pic = Some((key, p.clone()));
                Some(p)
            }
            Err(e) => {
                controls::note(ui, &e, Some(theme::ERROR));
                None
            }
        },
    };
    let Some(pic) = pic else { return };
    if let Some(tex) = pictures.picture(gpu, "font-sample", &pic) {
        let s = scale as f32;
        let origin = ui.cursor_screen_pos();
        let size = [pic.width as f32 * s, pic.height as f32 * s];
        ui.dummy(size);
        let dl = ui.get_window_draw_list();
        dl.add_rect(origin, [origin[0] + size[0], origin[1] + size[1]], theme::WELL).filled(true).build();
        dl.add_image(tex, origin, [origin[0] + size[0], origin[1] + size[1]], [0.0, 0.0], [1.0, 1.0], theme::IMAGE);
    }
    controls::note(ui, "Laid out as the game draws it: offsets, kerning and line height; no markup or icons.", None);
}

fn import(ui: &Ui, app: &mut App) {
    if !controls::page_section(ui, "font-import", "Import and italic", None, false) {
        return;
    }
    let fe = &mut app.font_edit;
    let names = [("TTF or OTF", ""), ("Size", ""), ("Units", ""), ("Slant", "")];
    let column = controls::section_column(ui, &names);
    controls::field_row(ui, names[0].0, names[0].1, column, |width| {
        ui.set_next_item_width(width);
        tips::told(ui, ui.input_text("##font-ttf", &mut fe.import_path).hint("A font file to rasterise").build(), "Font file: the path of a TTF or OTF on this Mac to make glyphs from");
    });
    let bar = ValueBar { label: "", lo: 4.0, hi: 64.0, decimals: 0, unit: "px" };
    tips::told(ui, controls::value_row(ui, "font-size", names[1].0, &mut fe.import_size, bar, column), "How tall a line of the new glyphs is, in pixels");
    controls::field_row(ui, names[2].0, names[2].1, column, |width| {
        ui.set_next_item_width(width);
        tips::told(ui, ui.input_text("##font-range", &mut fe.range).build(), "Units: which characters to take from the file");
    });
    controls::field_note(ui, "all, or A-Z, 0-9, U+0020-U+007E, 0xE000; commas between", column, None);
    let bar = ValueBar { label: "", lo: 0.0, hi: 1.0, decimals: 2, unit: "" };
    tips::told(ui, controls::value_row(ui, "font-slant", names[3].0, &mut fe.slant, bar, column), "How far the glyphs lean right, in pixels for each pixel up. 0 is upright");
    let slant_note = format!("Pixels right per pixel up; {} leans as Halo 1's HUD digits do. 0 is upright.", font_edit::SLANT);
    controls::field_note(ui, &slant_note, column, None);
    let path = fe.import_path.trim().to_owned();
    let (size, slant, range) = (fe.import_size, fe.slant, fe.range.clone());
    let (import, italic) = controls::action_row(ui, column, |row| {
        (tips::told(row.ui(), row.action_off("Import", "font-import", path.is_empty().then_some("Name a TTF or OTF file")), "Draws these units from the font file, over the glyphs that are here"),
         tips::told(row.ui(), row.action_off("Slant these units", "font-italic", None), "Leans the glyphs of the units above, as far as Slant says"))
    });
    if import {
        let r = (|| {
            let open = app.font_edit.open.as_mut().ok_or("no font is open")?;
            let units = parse_units(&range, &open.rows)?;
            let ttf = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
            let (done, left) = open.import(&ttf, size, &units, slant)?;
            Ok::<_, String>(format!("{} imported, {} left out", done.len(), left.len()))
        })();
        set_status(app, r);
    }
    if italic {
        let r = (|| {
            let open = app.font_edit.open.as_mut().ok_or("no font is open")?;
            let units = parse_units(&range, &open.rows)?;
            let n = open.italic(&units, slant)?;
            Ok::<_, String>(format!("{n} glyphs slanted"))
        })();
        set_status(app, r);
    }
}

/// Where Save writes. The header's chip and Save read it.
fn output(ui: &Ui, app: &mut App) {
    if !controls::page_section(ui, "font-output", "Output", None, true) {
        return;
    }
    let names = [("File", "")];
    let column = controls::section_column(ui, &names);
    let fe = &mut app.font_edit;
    controls::field_row(ui, names[0].0, names[0].1, column, |width| {
        ui.set_next_item_width(width);
        tips::told(ui, ui.input_text("##font-save", &mut fe.save_path).hint("Where Save writes the font").build(), "Font file: where Save writes this font on this Mac");
    });
    controls::field_note(
        ui,
        "Never the disc image, never inside a Git checkout. The game reads fonts from maps/fonts by font_table.txt: put the file there in a folder copy of the disc.",
        column,
        None,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_moves_whole_pixels() {
        assert_eq!(drag_steps(24.0, 10.0), 2);
        assert_eq!(drag_steps(-14.0, 10.0), -1);
        assert_eq!(drag_steps(4.0, 10.0), 0);
        assert_eq!(drag_steps(f32::NAN, 10.0), 0);
    }

    #[test]
    fn a_dragged_guide_sets_only_its_own_metric() {
        // The pen line two right: the advance grows by two.
        assert_eq!(moved_metrics(8, 1, 9, 2, 0, 0), (Some(10), None, None));
        // The origin line one right: the bearing shrinks by one.
        assert_eq!(moved_metrics(8, 1, 9, 0, 1, 0), (None, Some(0), None));
        // The baseline three down: the glyph stands three rows higher.
        assert_eq!(moved_metrics(8, 1, 9, 0, 0, 3), (None, None, Some(12)));
        // A drag out of `i16` sets nothing.
        assert_eq!(moved_metrics(32767, 0, 0, 5, 0, 0), (None, None, None));
    }

    #[test]
    fn an_entered_metric_sets_only_what_changed() {
        assert_eq!(entered_metrics([4, 0, 8], [4, 0, 8]), [None, None, None]);
        assert_eq!(entered_metrics([4, 0, 8], [6, 0, 7]), [Some(6), None, Some(7)]);
        assert_eq!(entered_metrics([4, 0, 8], [40_000, 0, 8]), [None, None, None]);
    }

    #[test]
    fn the_grid_fits_its_cells_to_the_width() {
        assert_eq!(grid_cols(GRID_W), MAX_COLS);
        assert_eq!(grid_cols(GRID_W * 2.0), MAX_COLS);
        assert_eq!(grid_cols(8.0 * (CELL + CELL_GAP) - CELL_GAP), 8);
        assert_eq!(grid_cols(10.0), MIN_COLS);
        assert_eq!(grid_cols(f32::NAN), MIN_COLS);
    }

    #[test]
    fn the_canvas_grows_with_its_room() {
        assert_eq!(canvas_zoom(100.0, 10), 10.0);
        assert_eq!(canvas_zoom(1000.0, 10), ZOOM_MAX);
        assert_eq!(canvas_zoom(20.0, 10), ZOOM_MIN);
        assert_eq!(canvas_zoom(f32::INFINITY, 10), ZOOM_MIN);
        assert_eq!(canvas_zoom(105.0, 0), ZOOM_MAX);
    }

    #[test]
    fn the_open_row_is_the_same_file_of_the_same_source() {
        use std::path::PathBuf;
        let a = Origin::Folder(PathBuf::from("/a/fonts"));
        let b = Origin::Folder(PathBuf::from("/b/fonts"));
        assert!(is_open_row(Some(("conduit-13", &a)), Some(&a), "Conduit-13"));
        // The source moved to B: B's font of the same name is another font.
        assert!(!is_open_row(Some(("conduit-13", &a)), Some(&b), "conduit-13"));
        assert!(!is_open_row(Some(("conduit-13", &a)), None, "conduit-13"));
        assert!(!is_open_row(Some(("conduit-13", &a)), Some(&a), "conduit-9"));
        assert!(!is_open_row(None, Some(&a), "conduit-13"));
    }
}
