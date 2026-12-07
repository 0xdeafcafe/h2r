//! The Font editor's bench (docs/apps/studio/fonts.md): Content → Fonts.
//! The font picker and its facts on top, the glyph grid (one picture of a
//! page of glyphs, cut into cells), the selected glyph zoomed for the
//! brush (left paints, right erases), its metrics, the kerning table, the
//! sample text as the game lays it out, then import, italic and save.
//! Every button calls the `app::font_edit` method the `font.*` API calls.
use std::sync::Arc;

use bitmap_edit::Stroke;
use dear_imgui_rs::{MouseButton, Ui};
use font::KernPair;

use super::controls;
use super::map_list::MapListUi;
use crate::app::App;
use crate::app::font_edit::{self, PAGE, label, parse_units};
use crate::theme;
use crate::viewport::Gpu;

/// Grid cells across, and a cell's side in points.
const COLS: u32 = 16;
const CELL: f32 = 28.0;

fn status(app: &mut App, r: Result<String, String>) {
    app.font_edit.status = Some(r);
}

pub(super) fn draw(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
    app.sync_fonts();
    head(ui, app);
    if app.font_edit.open.is_none() {
        ui.text_disabled(match &app.font_edit.list {
            Ok(l) if l.is_empty() => "This folder holds no fonts.",
            Ok(_) => "Pick a font to edit.",
            Err(_) => "Open a disc image or a maps folder: Halo 2's fonts are files under maps/fonts, not tags.",
        });
        return;
    }
    grid(ui, app, gpu, pictures);
    glyph(ui, app);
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
        let r = app.font_edit.open_font(&name, true).map(|()| format!("{name} open"));
        status(app, r);
    }
    let (can_undo, can_redo) = app.font_edit.open.as_ref().map_or((false, false), |o| (o.can_undo(), o.can_redo()));
    ui.same_line();
    if controls::action_off(ui, "Undo", "font-undo", (!can_undo).then_some("Nothing to undo"))
        && let Some(o) = app.font_edit.open.as_mut()
    {
        let r = o.step(false).map(|l| format!("undid {l}")).ok_or_else(|| "nothing to undo".to_owned());
        status(app, r);
    }
    ui.same_line();
    if controls::action_off(ui, "Redo", "font-redo", (!can_redo).then_some("Nothing to redo"))
        && let Some(o) = app.font_edit.open.as_mut()
    {
        let r = o.step(true).map(|l| format!("redid {l}")).ok_or_else(|| "nothing to redo".to_owned());
        status(app, r);
    }
    if let Some(o) = &app.font_edit.open {
        let f = o.font();
        let h = &f.header;
        ui.text_disabled(format!(
            "ascent {}  descent {}  leading {}  ·  {} records, {} drawn units  ·  {} kerning pairs{}",
            h.ascent,
            h.descent,
            h.leading,
            h.glyph_count,
            o.rows.len(),
            h.kerning.len(),
            if o.edited() { "  ·  Edited" } else { "" },
        ));
    }
    match &app.font_edit.status {
        Some(Ok(s)) => ui.text_disabled(s),
        Some(Err(e)) => ui.text_colored(theme::ERROR, e),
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
        if controls::action_off(ui, "Previous", "font-page-prev", (page == 0).then_some("First page")) {
            app.font_edit.page = page - 1;
        }
        ui.same_line();
        ui.text_disabled(format!("page {} of {pages}", page + 1));
        ui.same_line();
        if controls::action_off(ui, "Next", "font-page-next", (page + 1 == pages).then_some("Last page")) {
            app.font_edit.page = page + 1;
        }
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

fn glyph(ui: &Ui, app: &mut App) {
    let Some(unit) = app.font_edit.unit else {
        ui.text_disabled("Click a glyph to edit its pixels and metrics.");
        return;
    };
    theme::section(ui, label(unit));
    let zoom = 10.0f32;
    let size = {
        let Some(p) = app.font_edit.painting() else {
            ui.text_disabled("This glyph does not open: see the status line.");
            return;
        };
        [p.bx.width as f32 * zoom, p.bx.height as f32 * zoom]
    };
    let origin = ui.cursor_screen_pos();
    ui.invisible_button("##font-glyph-well", size);
    let (hovered, active) = (ui.is_item_hovered(), ui.is_item_active());
    let mouse = ui.io().mouse_pos();
    let at = [(mouse[0] - origin[0]) / zoom, (mouse[1] - origin[1]) / zoom];
    let inside = at[0] >= 0.0 && at[1] >= 0.0 && at[0] < size[0] / zoom && at[1] < size[1] / zoom;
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
                let p0 = [origin[0] + x as f32 * zoom, origin[1] + y as f32 * zoom];
                dl.add_rect(p0, [p0[0] + zoom, p0[1] + zoom], col).filled(true).build();
            }
        }
        // The baseline and the pen: where the next glyph starts.
        let base = origin[1] + (-p.bx.top) as f32 * zoom;
        dl.add_line([origin[0], base], [origin[0] + size[0], base], theme::ACCENT).build();
        let pen = origin[0] + (p.bx.pen - p.bx.left) as f32 * zoom;
        dl.add_line([pen, origin[1]], [pen, origin[1] + size[1]], theme::RULE_STRONG).build();
        let x0 = origin[0] + (-p.bx.left) as f32 * zoom;
        dl.add_line([x0, origin[1]], [x0, origin[1] + size[1]], theme::RULE_STRONG).build();
        if hovered && inside {
            dl.add_circle(mouse, (brush.size * zoom / 2.0).max(2.0), theme::TEXT).build();
        }
    }
    let painting = app.font_edit.painting.as_ref().is_some_and(|p| p.stroke.is_some());
    if painting && !ui.is_mouse_down(MouseButton::Left) && !ui.is_mouse_down(MouseButton::Right) {
        let r = app.font_edit.end_stroke().map(|()| format!("{} painted", label(unit)));
        status(app, r);
    }
    ui.text_disabled("Left paints, right erases. Blue is the baseline; grey the pen before and after.");
    let mut brush_size = app.font_edit.brush.size;
    ui.set_next_item_width(120.0);
    if ui.input_float("Brush##font-brush", &mut brush_size) && brush_size.is_finite() {
        app.font_edit.brush.size = brush_size.clamp(0.5, 32.0);
    }
    // Metrics: each change is one undo step.
    let Some(open) = &app.font_edit.open else { return };
    let f = open.font();
    let Ok(r) = f.record(f.glyph_index(unit)) else { return };
    let (mut adv, mut x, mut y) = (i32::from(r.advance), i32::from(r.x_offset), i32::from(r.y_offset));
    let mut set = (None, None, None);
    ui.set_next_item_width(120.0);
    if ui.input_int("Advance##font-adv", &mut adv) {
        set.0 = i16::try_from(adv).ok();
    }
    ui.set_next_item_width(120.0);
    if ui.input_int("Bearing X##font-x", &mut x) {
        set.1 = i16::try_from(x).ok();
    }
    ui.set_next_item_width(120.0);
    if ui.input_int("Bearing Y (above baseline)##font-y", &mut y) {
        set.2 = i16::try_from(y).ok();
    }
    ui.text_disabled(format!("{} by {} pixels, record {}", r.width, r.height, f.glyph_index(unit)));
    if set != (None, None, None)
        && let Some(open) = app.font_edit.open.as_mut()
    {
        let r = open.set_metrics(unit, set.0, set.1, set.2).map(|()| format!("{} metrics", label(unit)));
        status(app, r);
    }
}

fn kerning(ui: &Ui, app: &mut App) {
    if !theme::fold(ui, "Kerning##font-kerning", false) {
        return;
    }
    let Some(open) = &app.font_edit.open else { return };
    let mut pairs: Vec<KernPair> = open.font().header.kerning.clone();
    let mut changed = false;
    let mut remove = None;
    for (i, k) in pairs.iter_mut().enumerate() {
        let name = |b: u8| (b as char).to_string();
        ui.text(format!("{} {}", name(k.first), name(k.second)));
        ui.same_line();
        let mut amount = i32::from(k.amount);
        ui.set_next_item_width(100.0);
        if ui.input_int(format!("##kern-{i}"), &mut amount) && let Ok(a) = i16::try_from(amount) {
            k.amount = a;
            changed = true;
        }
        ui.same_line();
        if controls::ghost(ui, "Remove", &format!("kern-remove-{i}")) {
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
    ui.set_next_item_width(120.0);
    ui.input_float("Size (pixels)##font-size", &mut fe.import_size);
    ui.set_next_item_width(-1.0);
    ui.input_text("Units##font-range", &mut fe.range).build();
    ui.text_disabled("all, or A-Z, 0-9, U+0020-U+007E, 0xE000; commas between");
    ui.set_next_item_width(120.0);
    ui.input_float("Italic slant##font-slant", &mut fe.slant);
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
