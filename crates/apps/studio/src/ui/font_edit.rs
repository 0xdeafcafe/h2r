//! The Font editor's bench (docs/apps/studio/fonts.md): Content → Fonts.
//! The font picker and its facts on top, the glyph grid (one picture of a
//! page of glyphs, cut into cells), the selected glyph zoomed for the
//! brush (left paints, right erases), its metrics, the kerning table, the
//! sample text as the game lays it out, then import, italic and save.
//! Every button calls the `app::font_edit` method the `font.*` API calls.
use std::sync::Arc;

use bitmap_edit::Stroke;
use dear_imgui_rs::{MouseButton, MouseCursor, Ui};
use font::KernPair;

use super::controls::{self, Mark, ToolItem};
use super::map_list::MapListUi;
use crate::app::App;
use crate::app::font_edit::{self, PAGE, label, parse_units};
use crate::theme::{self, ValueBar, icon};
use crate::viewport::Gpu;

/// Grid cells across, and a cell's side in points.
const COLS: u32 = 16;
const CELL: f32 = 28.0;
/// The grid's width: its cells and the 2 pt between them.
const GRID_W: f32 = COLS as f32 * (CELL + 2.0) - 2.0;
/// The space between the grid and the glyph, and the least width the glyph
/// needs beside it.
const SIDE_GAP: f32 = 16.0;
const GLYPH_MIN_W: f32 = 260.0;
/// A glyph pixel's side on the canvas, in points.
const ZOOM: f32 = 10.0;
/// A canvas handle's grab width, in points.
const GRIP: f32 = 10.0;

fn status(app: &mut App, r: Result<String, String>) {
    app.font_edit.status = Some(r);
}

pub(super) fn draw(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
    app.sync_fonts();
    head(ui, app);
    confirm_switch(ui, app);
    if app.font_edit.open.is_none() {
        ui.text_disabled(match &app.font_edit.list {
            Ok(l) if l.is_empty() => "This folder holds no fonts.",
            Ok(_) => "Pick a font to edit.",
            Err(_) => "Open a disc image or a maps folder: Halo 2's fonts are files under maps/fonts, not tags.",
        });
        return;
    }
    // The glyph grid and the glyph stand side by side when the pane is
    // wide enough, one over the other when it is not.
    let [x0, y0] = ui.cursor_screen_pos();
    let wide = ui.content_region_avail()[0] >= GRID_W + SIDE_GAP + GLYPH_MIN_W;
    grid(ui, app, gpu, pictures);
    let grid_bottom = ui.cursor_screen_pos()[1];
    if wide {
        ui.set_cursor_screen_pos([x0 + GRID_W + SIDE_GAP, y0]);
    }
    glyph(ui, app);
    if wide {
        let bottom = ui.cursor_screen_pos()[1].max(grid_bottom);
        ui.set_cursor_screen_pos([x0, bottom]);
    }
    kerning(ui, app);
    sample(ui, app, gpu, pictures);
    import(ui, app);
    save(ui, app);
}

fn head(ui: &Ui, app: &mut App) {
    let fe = &app.font_edit;
    let origin = fe.origin.as_ref().map(|o| format!("{} {}", o.kind(), o.path().display()));
    ui.text_disabled(origin.as_deref().unwrap_or("No fonts: open a disc image or a maps folder"));
    let names: Vec<(String, String)> = match &fe.list {
        Ok(l) => l
            .iter()
            .map(|f| {
                let slots = if f.slots.is_empty() {
                    String::new()
                } else {
                    format!("  (font {})", f.slots.iter().map(usize::to_string).collect::<Vec<_>>().join(", "))
                };
                (f.name.clone(), format!("{}{slots}", f.name))
            })
            .collect(),
        Err(e) => {
            ui.text_wrapped(e);
            Vec::new()
        }
    };
    let shown = fe.open.as_ref().map_or("Pick a font", |o| o.name.as_str()).to_owned();
    let mut pick = None;
    if let Some(_combo) = theme::combo(ui, "##font-pick", &shown, ui.content_region_avail()[0].min(320.0)) {
        for (name, text) in &names {
            if ui.selectable_config(format!("{text}##font-{name}")).selected(*name == shown).build() {
                pick = Some(name.clone());
            }
        }
    }
    if let Some(name) = pick {
        match app.font_edit.open_font(&name, false) {
            Ok(()) => status(app, Ok(format!("{name} open"))),
            Err(_) if app.font_edit.open.as_ref().is_some_and(|font| font.unsaved()) => {
                app.font_edit.status = None;
                app.font_edit.switching = Some(name);
            }
            Err(e) => status(app, Err(e)),
        }
    }
    let (can_undo, can_redo) = app.font_edit.open.as_ref().map_or((false, false), |o| (o.can_undo(), o.can_redo()));
    ui.same_line();
    let undo = ToolItem::new(Mark::Font(icon::UNDO), "font-undo", "Undo").off((!can_undo).then_some("Nothing to undo"));
    if controls::icon_tool(ui, &undo)
        && let Some(o) = app.font_edit.open.as_mut()
    {
        let r = o.step(false).map(|l| format!("undid {l}")).ok_or_else(|| "nothing to undo".to_owned());
        status(app, r);
    }
    ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
    let redo = ToolItem::new(Mark::Font(icon::REDO), "font-redo", "Redo").off((!can_redo).then_some("Nothing to redo"));
    if controls::icon_tool(ui, &redo)
        && let Some(o) = app.font_edit.open.as_mut()
    {
        let r = o.step(true).map(|l| format!("redid {l}")).ok_or_else(|| "nothing to redo".to_owned());
        status(app, r);
    }
    if let Some(o) = &app.font_edit.open {
        let f = o.font();
        let h = &f.header;
        ui.text_disabled(format!(
            "ascent {}  descent {}  leading {}  ·  {} records, {} drawn units  ·  {} kerning pairs",
            h.ascent,
            h.descent,
            h.leading,
            h.glyph_count,
            o.rows.len(),
            h.kerning.len(),
        ));
        if o.unsaved() {
            ui.same_line();
            controls::mark_badge(ui, Mark::Font(icon::PENCIL_RULER), "Unsaved", theme::ACCENT);
        }
    }
    match &app.font_edit.status {
        Some(Ok(s)) => ui.text_disabled(s),
        Some(Err(e)) => crate::ui::message::line(ui, "font_edit-1", &e, theme::ERROR),
        None => {}
    }
}

fn grid(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
    theme::section(ui, "Glyphs");
    let Some(open) = &app.font_edit.open else { return };
    let pages = open.rows.len().div_ceil(PAGE).max(1);
    let page = app.font_edit.page.min(pages - 1);
    let units: Vec<u16> = open.rows.iter().skip(page * PAGE).take(PAGE).map(|r| r.unit).collect();
    let line = (i32::from(open.font().header.ascent) + i32::from(open.font().header.descent)).clamp(8, 64) as u32 + 2;
    let key = (open.rev, page);
    let pic = match &app.font_edit.sheet {
        Some((k, p)) if *k == key => p.clone(),
        _ => {
            let p = Arc::new(open.sheet(&units, line, COLS));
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
        ui.text_disabled(format!("page {} of {pages}", page + 1));
    }
    let tex = pictures.picture(gpu, "font-sheet", &pic);
    let dl = ui.get_window_draw_list();
    let (pw, ph) = (pic.width as f32, pic.height as f32);
    let mut clicked = None;
    for (i, u) in units.iter().enumerate() {
        if i as u32 % COLS != 0 {
            ui.same_line_with_spacing(0.0, 2.0);
        }
        let p = ui.cursor_screen_pos();
        let q = [p[0] + CELL, p[1] + CELL];
        if ui.invisible_button(format!("##glyph-{u}"), [CELL, CELL]) {
            clicked = Some(*u);
        }
        let selected = app.font_edit.unit == Some(*u);
        let fill = if selected { theme::RULE_STRONG } else { theme::INPUT };
        dl.add_rect(p, q, fill).filled(true).build();
        if let Some(tex) = tex {
            let (cx, cy) = ((i as u32 % COLS) * line, (i as u32 / COLS) * line);
            let uv0 = [cx as f32 / pw, cy as f32 / ph];
            let uv1 = [(cx + line) as f32 / pw, (cy + line) as f32 / ph];
            dl.add_image(tex, p, q, uv0, uv1, theme::IMAGE);
        }
        if selected {
            dl.add_rect(p, q, theme::ACCENT).build();
        }
        if ui.is_item_hovered() {
            ui.tooltip_text(label(*u));
        }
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

/// A canvas handle: a strip over a guide line that is dragged along one
/// axis. The whole pixels moved so far, and whether the drag just ended.
fn grip(ui: &Ui, id: &str, at: [f32; 2], size: [f32; 2], across_x: bool) -> (i32, bool) {
    ui.set_cursor_screen_pos(at);
    ui.invisible_button(id, size);
    let (active, ended) = (ui.is_item_active(), ui.is_item_deactivated());
    if active || ui.is_item_hovered() {
        ui.set_mouse_cursor(Some(if across_x { MouseCursor::ResizeEW } else { MouseCursor::ResizeNS }));
    }
    if !(active || ended) {
        return (0, false);
    }
    let d = ui.mouse_drag_delta(MouseButton::Left);
    (drag_steps(d[usize::from(!across_x)], ZOOM), ended)
}

/// The selected glyph: its pixels on a zoomed canvas, painted by the brush
/// (left paints, right erases), and its three metrics as guide lines on the
/// canvas: drag the baseline for the glyph's height above it, the origin
/// line for the bearing from the pen, the pen line for the advance. One
/// undo step per drag.
fn glyph(ui: &Ui, app: &mut App) {
    let Some(unit) = app.font_edit.unit else {
        ui.text_disabled("Click a glyph to edit its pixels and metrics.");
        return;
    };
    theme::section(ui, label(unit));
    let size = {
        let Some(p) = app.font_edit.painting() else {
            ui.text_disabled("This glyph does not open: see the status line.");
            return;
        };
        [p.bx.width as f32 * ZOOM, p.bx.height as f32 * ZOOM]
    };
    let origin = ui.cursor_screen_pos();
    ui.invisible_button("##font-glyph-well", size);
    let (hovered, active) = (ui.is_item_hovered(), ui.is_item_active());
    let mouse = ui.io().mouse_pos();
    let at = [(mouse[0] - origin[0]) / ZOOM, (mouse[1] - origin[1]) / ZOOM];
    let inside = at[0] >= 0.0 && at[1] >= 0.0 && at[0] < size[0] / ZOOM && at[1] < size[1] / ZOOM;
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
    let base = origin[1] + (-bx_top) as f32 * ZOOM;
    let home = origin[0] + (-bx_left) as f32 * ZOOM;
    let pen = origin[0] + (bx_pen - bx_left) as f32 * ZOOM;
    let (d_base, base_done) = grip(ui, "##font-grip-base", [origin[0], base - GRIP * 0.5], [size[0], GRIP], false);
    let (d_home, home_done) = grip(ui, "##font-grip-origin", [home - GRIP * 0.5, origin[1]], [GRIP, size[1]], true);
    let (d_pen, pen_done) = grip(ui, "##font-grip-pen", [pen - GRIP * 0.5, origin[1]], [GRIP, size[1]], true);
    ui.set_cursor_screen_pos([origin[0], origin[1] + size[1]]);
    let dragging = d_base != 0 || d_home != 0 || d_pen != 0;
    if let Some(p) = app.font_edit.painting.as_ref() {
        let dl = ui.get_window_draw_list();
        dl.add_rect(origin, [origin[0] + size[0], origin[1] + size[1]], theme::INPUT).filled(true).build();
        for y in 0..p.bx.height {
            for x in 0..p.bx.width {
                let c = p.canvas.pixel(x, y);
                if c[3] == 0 {
                    continue;
                }
                let a = f32::from(c[3]) / 255.0;
                let col = [f32::from(c[0]) / 255.0, f32::from(c[1]) / 255.0, f32::from(c[2]) / 255.0, a];
                let p0 = [origin[0] + x as f32 * ZOOM, origin[1] + y as f32 * ZOOM];
                dl.add_rect(p0, [p0[0] + ZOOM, p0[1] + ZOOM], col).filled(true).build();
            }
        }
        // The baseline, the origin and the pen (where the next glyph
        // starts), each where a drag in progress puts it.
        let (by, hx, px) = (base + d_base as f32 * ZOOM, home + d_home as f32 * ZOOM, pen + d_pen as f32 * ZOOM);
        let hot = |d: i32| if d != 0 { theme::TEXT } else { theme::ACCENT };
        dl.add_line([origin[0], by], [origin[0] + size[0], by], hot(d_base)).build();
        dl.add_line([hx, origin[1]], [hx, origin[1] + size[1]], if d_home != 0 { theme::TEXT } else { theme::RULE_STRONG }).build();
        dl.add_line([px, origin[1]], [px, origin[1] + size[1]], if d_pen != 0 { theme::TEXT } else { theme::RULE_STRONG }).build();
        if hovered && inside && !dragging {
            dl.add_circle(mouse, (brush.size * ZOOM / 2.0).max(2.0), theme::TEXT).build();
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
        status(app, r);
    }
    // A finished drag is one metrics edit.
    if (base_done || home_done || pen_done) && (d_base != 0 || d_home != 0 || d_pen != 0) {
        if let Some(open) = app.font_edit.open.as_mut() {
            let f = open.font();
            if let Ok(r) = f.record(f.glyph_index(unit)) {
                let (adv, x, y) = (i32::from(r.advance), i32::from(r.x_offset), i32::from(r.y_offset));
                let (a, x, y) = moved_metrics(adv, x, y, d_pen, d_home, d_base);
                let r = open.set_metrics(unit, a, x, y).map(|()| format!("{} metrics", label(unit)));
                status(app, r);
            }
        }
    }
    let mut brush_size = app.font_edit.brush.size;
    let bar = ValueBar { label: "Brush", lo: 0.5, hi: 32.0, decimals: 1, unit: " px" };
    if controls::value_bar(ui, "font-brush", &mut brush_size, 150.0, bar) && brush_size.is_finite() {
        app.font_edit.brush.size = brush_size.clamp(0.5, 32.0);
    }
    ui.same_line();
    ui.text_disabled("Left paints, right erases.");
    ui.text_disabled("Drag the blue line (baseline) or a grey one (origin, pen) to set the metrics.");
    let Some(open) = &app.font_edit.open else { return };
    let f = open.font();
    if let Ok(r) = f.record(f.glyph_index(unit)) {
        ui.text_disabled(format!("{} by {} pixels, record {}", r.width, r.height, f.glyph_index(unit)));
    }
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

fn kerning(ui: &Ui, app: &mut App) {
    if !theme::fold(ui, "Kerning##font-kerning", false) {
        return;
    }
    let Some(open) = &app.font_edit.open else { return };
    let mut pairs: Vec<KernPair> = open.font().header.kerning.clone();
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
        if controls::value_bar(ui, &format!("kern-{i}"), &mut amount, 110.0, bar) {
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
    ui.text_disabled(format!("{} of 96 pairs; units 1 to 255 only, as the engine kerns", pairs.len()));
    if let Some(u) = app.font_edit.unit
        && let Ok(first) = u8::try_from(u)
        && first != 0
        && controls::action_off(ui, "Add pair after this glyph", "kern-add", (pairs.len() >= 96).then_some("The table holds 96 pairs"))
        && !pairs.iter().any(|k| k.first == first && k.second == b'A')
    {
        pairs.push(KernPair { first, second: b'A', amount: -1 });
        changed = true;
    }
    if changed && let Some(open) = app.font_edit.open.as_mut() {
        let r = open.set_kerning(&pairs).map(|()| "kerning set".to_owned());
        status(app, r);
    }
}

/// One kerning pair's width: its two characters, the bar and the remove tool.
const KERN_W: f32 = 28.0 + 6.0 + 110.0 + 2.0 + 26.0;

fn sample(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
    theme::section(ui, "Sample");
    ui.set_next_item_width(-1.0);
    ui.input_text("##font-sample", &mut app.font_edit.sample).build();
    let scale = app.font_edit.sample_scale.clamp(1, 2);
    if let Some(i) = controls::segmented(ui, &["1x", "2x"], "font-sample-scale", scale as usize - 1) {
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
                ui.text_disabled(e);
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
        dl.add_rect(origin, [origin[0] + size[0], origin[1] + size[1]], theme::INPUT).filled(true).build();
        dl.add_image(tex, origin, [origin[0] + size[0], origin[1] + size[1]], [0.0, 0.0], [1.0, 1.0], theme::IMAGE);
    }
    ui.text_disabled("Laid out as the game draws it: offsets, kerning and line height; no markup or icons.");
}

fn import(ui: &Ui, app: &mut App) {
    if !theme::fold(ui, "Import and italic##font-import", false) {
        return;
    }
    let fe = &mut app.font_edit;
    ui.set_next_item_width(-1.0);
    ui.input_text("TTF or OTF##font-ttf", &mut fe.import_path).build();
    let bar = ValueBar { label: "Size", lo: 4.0, hi: 64.0, decimals: 0, unit: " px" };
    controls::value_bar(ui, "font-size", &mut fe.import_size, 150.0, bar);
    ui.same_line();
    ui.set_next_item_width(-1.0);
    ui.input_text("Units##font-range", &mut fe.range).build();
    ui.text_disabled("all, or A-Z, 0-9, U+0020-U+007E, 0xE000; commas between");
    let bar = ValueBar { label: "Slant", lo: 0.0, hi: 1.0, decimals: 2, unit: "" };
    controls::value_bar(ui, "font-slant", &mut fe.slant, 150.0, bar);
    ui.same_line();
    ui.text_disabled(format!("Pixels right per pixel up; {} leans as Halo 1's HUD digits do. 0 is upright.", font_edit::SLANT));
    let path = fe.import_path.trim().to_owned();
    let (size, slant, range) = (fe.import_size, fe.slant, fe.range.clone());
    if controls::action_off(ui, "Import", "font-import", path.is_empty().then_some("Name a TTF or OTF file")) {
        let r = (|| {
            let open = app.font_edit.open.as_mut().ok_or("no font is open")?;
            let units = parse_units(&range, &open.rows)?;
            let ttf = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
            let (done, left) = open.import(&ttf, size, &units, slant)?;
            Ok::<_, String>(format!("{} imported, {} left out", done.len(), left.len()))
        })();
        status(app, r);
    }
    ui.same_line();
    if controls::action(ui, "Slant these units", "font-italic") {
        let r = (|| {
            let open = app.font_edit.open.as_mut().ok_or("no font is open")?;
            let units = parse_units(&range, &open.rows)?;
            let n = open.italic(&units, slant)?;
            Ok::<_, String>(format!("{n} glyphs slanted"))
        })();
        status(app, r);
    }
}

fn confirm_switch(ui: &Ui, app: &mut App) {
    const SWITCH: &str = "Unsaved font###font-switch";
    let fe = &mut app.font_edit;
    let Some(next) = fe.switching.clone() else { return };
    if !ui.is_popup_open(SWITCH) {
        ui.open_popup(SWITCH);
    }
    let Some(_modal) = controls::auto_dialog(ui, SWITCH, None) else { return };
    let width = controls::dialog_width(ui, 380.0);
    let wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
    let current = fe.open.as_ref().map_or("This font", |font| &font.name);
    ui.text(format!("Save changes to {current} before opening {next}?"));
    if let Some(Err(error)) = &fe.status {
        ui.text_colored(theme::ERROR, error);
    }
    drop(wrap);
    ui.set_next_item_width(width);
    ui.input_text("##switch-font-file", &mut fe.save_path).hint("Output file").build();
    let path = fe.save_path.trim();
    let (cancel, discard, save) = controls::action_group(ui, |row| {
        (row.ghost("Cancel", "font-switch-cancel"),
         row.button("Discard and open", theme::ButtonKind::Danger),
         row.primary_action_off("Save and open", "font-switch-save", path.is_empty().then_some("Enter an output file")))
    });
    if cancel || ui.is_key_pressed(dear_imgui_rs::Key::Escape) {
        fe.switching = None;
        ui.close_current_popup();
    } else if discard || save {
        if save && let Some(font) = &mut fe.open && let Err(error) = font.save(std::path::Path::new(path)) {
            fe.status = Some(Err(error));
            return;
        }
        fe.switching = None;
        fe.status = Some(fe.open_font(&next, discard).map(|()| format!("{next} open")));
        ui.close_current_popup();
    }
}

fn save(ui: &Ui, app: &mut App) {
    theme::section(ui, "Save");
    let fe = &mut app.font_edit;
    if fe.save_path.is_empty()
        && let Some(o) = &fe.open
    {
        fe.save_path = o.saved.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
    }
    ui.set_next_item_width(-1.0);
    ui.input_text("##font-save", &mut fe.save_path).build();
    let out = fe.save_path.trim().to_owned();
    if controls::action_off(ui, "Save font", "font-save", out.is_empty().then_some("Name the file to write")) {
        let r = match app.font_edit.open.as_mut() {
            Some(o) => o.save(std::path::Path::new(&out)).map(|()| format!("saved {out}")),
            None => Err("no font is open".into()),
        };
        status(app, r);
    }
    ui.text_disabled("The game reads fonts from maps/fonts by font_table.txt: put the saved file there in a folder copy of the disc.");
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
}
