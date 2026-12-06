//! The Pixels bench (docs/apps/studio/pixels.md): a simple Photoshop for a
//! bitmap tag. The tool strip and the layers are on top, the image under
//! them at its zoom with the UV wires of the model in edit mode over it,
//! and the image's size, format, mips and the import and save below. Every
//! button calls the `App::pixels_*` method the `pixels.*` API calls.
//!
//! The canvas is drawn with the window's draw list, one rectangle per
//! texel (a block of texels past 128 across), so a large image shows
//! coarsely; the edit and the game take the full pixels.
use dear_imgui_rs::{MouseButton, Ui};

use crate::app::App;
use crate::app::pixels::{Pen, tag_text};
use crate::theme;
use crate::ui::states;
use ::workspace::pixels::FORMATS;

/// Most cells drawn across the canvas.
const CELLS: u32 = 128;

fn to_f32(c: [u8; 4]) -> [f32; 4] {
    c.map(|v| f32::from(v) / 255.0)
}

fn to_u8(c: [f32; 4]) -> [u8; 4] {
    c.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
}

/// The Pixels bench of `tag` (`bitm:<path>`).
pub fn draw(ui: &Ui, app: &mut App, tag: &str) {
    let want = tag_text(tag);
    if app.pixels.tag.as_deref() != Some(want.as_str()) {
        if let Err(e) = app.pixels_open(&want, None) {
            app.pixels.status = e;
        }
    }
    // The head names the tag once; the lens names where edits go.
    theme::section(ui, format!("PIXELS   edits go to {}", app.write_target_name()));
    if app.pixels.doc.is_none() {
        empty(ui, app, &want);
        return;
    }
    tools(ui, app);
    ui.separator();
    canvas(ui, app);
    ui.separator();
    layers(ui, app);
    image(ui, app);
    file(ui, app);
    if !app.pixels.status.is_empty() {
        ui.text_disabled(&app.pixels.status);
    }
}

/// No image yet: import one.
fn empty(ui: &Ui, app: &mut App, tag: &str) {
    states::empty(ui, "This bitmap is not in the open map or the package: import a PNG");
    import_row(ui, app, tag, false);
    if !app.pixels.status.is_empty() {
        ui.text_disabled(&app.pixels.status);
    }
}

fn import_row(ui: &Ui, app: &mut App, tag: &str, as_layer: bool) {
    ui.set_next_item_width(-120.0);
    ui.input_text("##px-path", &mut app.pixels.path).hint("PNG file").build();
    ui.same_line();
    let label = if as_layer { "As layer##px-import-layer" } else { "Import PNG##px-import" };
    if ui.button(label) && !app.pixels.path.is_empty() {
        let path = app.pixels.path.clone();
        let name = path.rsplit('/').next().unwrap_or("art").trim_end_matches(".png").to_owned();
        app.pixels.status = match std::fs::read(&path) {
            Ok(bytes) => match app.pixels_import(tag, &bytes, as_layer.then_some(name.as_str())) {
                Ok(_) => {
                    let _ = app.pixels_send();
                    format!("imported {path}")
                }
                Err(e) => e,
            },
            Err(e) => format!("{path}: {e}"),
        };
    }
}

fn tools(ui: &Ui, app: &mut App) {
    for (i, pen) in Pen::ALL.into_iter().enumerate() {
        if i > 0 {
            ui.same_line();
        }
        if ui.radio_button_bool(format!("{}##px-pen", pen.label()), app.pixels.pen == pen) {
            app.pixels.pen = pen;
        }
    }
    let can = |app: &App| app.pixels.doc.as_ref().map(|d| (d.undo_len() > 0, d.redo_len() > 0)).unwrap_or_default();
    let (undo, redo) = can(app);
    ui.same_line();
    {
        let _d = ui.begin_disabled_with_cond(!undo);
        if ui.button("Undo##px-undo") {
            app.pixels.status = app.pixels_undo(false).err().unwrap_or_default();
        }
    }
    ui.same_line();
    {
        let _d = ui.begin_disabled_with_cond(!redo);
        if ui.button("Redo##px-redo") {
            app.pixels.status = app.pixels_undo(true).err().unwrap_or_default();
        }
    }
    let b = &mut app.pixels.brush;
    ui.slider_f32("Size##px-size", &mut b.size, 1.0, 128.0);
    ui.slider_f32("Hardness##px-hard", &mut b.hardness, 0.0, 1.0);
    let mut c = to_f32(b.color);
    if ui.color_edit4("Colour##px-colour", &mut c) {
        b.color = to_u8(c);
    }
    if app.pixels.pen == Pen::Fill {
        let mut t = i32::from(app.pixels.tolerance);
        if ui.slider_i32("Tolerance##px-tol", &mut t, 0, 255) {
            app.pixels.tolerance = t.clamp(0, 255) as u8;
        }
    }
}

/// The image at its zoom: the texels, the UV wires, the pen's pointer.
fn canvas(ui: &Ui, app: &mut App) {
    ui.slider_f32("Zoom##px-zoom", &mut app.pixels.zoom, 0.25, 32.0);
    let Some(d) = app.pixels.doc.as_ref() else {
        return;
    };
    let levels = d.mips().len();
    app.pixels.mip = app.pixels.mip.min(levels.saturating_sub(1));
    ui.same_line();
    if let Some(_c) = crate::theme::combo(ui, "##px-mip", &format!("Mip {}", app.pixels.mip), 96.0) {
        for m in 0..levels {
            if ui.selectable_config(format!("{m}##px-mip-{m}")).selected(app.pixels.mip == m).build() {
                app.pixels.mip = m;
            }
        }
    }
    ui.same_line();
    crate::theme::checkbox(ui, "UV wires##px-wires", &mut app.pixels.show_wires);
    if app.pixels.show_wires {
        app.pixels_wires();
    }
    let Some(d) = app.pixels.doc.as_ref() else {
        return;
    };
    let (w, h, rev) = (d.width(), d.height(), d.rev());
    let mip = app.pixels.mip;
    let pixels: Vec<u8> = if mip == 0 {
        match &app.pixels.shown {
            Some((r, p)) if *r == rev => p.clone(),
            _ => {
                let p = d.composite();
                app.pixels.shown = Some((rev, p.clone()));
                p
            }
        }
    } else {
        d.mips().swap_remove(mip).rgba
    };
    let (iw, ih) = (w >> mip.min(31), h >> mip.min(31));
    let (iw, ih) = (iw.max(1), ih.max(1));
    let zoom = app.pixels.zoom * (w as f32 / iw as f32);
    let size = [w as f32 * app.pixels.zoom, h as f32 * app.pixels.zoom];
    let origin = ui.cursor_screen_pos();
    ui.invisible_button("##px-canvas", size);
    let (hovered, active) = (ui.is_item_hovered(), ui.is_item_active());
    let dl = ui.get_window_draw_list();
    let step = iw.max(ih).div_ceil(CELLS).max(1);
    let cell = step as f32 * zoom;
    let mut y = 0;
    while y < ih {
        let mut x = 0;
        while x < iw {
            let i = ((y * iw + x) * 4) as usize;
            let a = f32::from(pixels[i + 3]) / 255.0;
            let grey = if ((x / step) + (y / step)) % 2 == 0 { 0.16 } else { 0.24 };
            let col = [
                f32::from(pixels[i]) / 255.0 * a + grey * (1.0 - a),
                f32::from(pixels[i + 1]) / 255.0 * a + grey * (1.0 - a),
                f32::from(pixels[i + 2]) / 255.0 * a + grey * (1.0 - a),
                1.0,
            ];
            let p0 = [origin[0] + x as f32 * zoom, origin[1] + y as f32 * zoom];
            dl.add_rect(p0, [p0[0] + cell, p0[1] + cell], col).filled(true).build();
            x += step;
        }
        y += step;
    }
    if app.pixels.show_wires {
        for e in &app.pixels.wires {
            let at = |u: f32, v: f32| [origin[0] + u * size[0], origin[1] + v * size[1]];
            dl.add_line(at(e[0], e[1]), at(e[2], e[3]), theme::ACCENT).thickness(1.0).build();
        }
    }
    let mouse = ui.io().mouse_pos();
    let px = [(mouse[0] - origin[0]) / app.pixels.zoom, (mouse[1] - origin[1]) / app.pixels.zoom];
    let inside = px[0] >= 0.0 && px[1] >= 0.0 && px[0] < w as f32 && px[1] < h as f32;
    if mip != 0 {
        return;
    }
    if hovered && inside {
        let r = app.pixels.brush.size * app.pixels.zoom / 2.0;
        dl.add_circle(mouse, r.max(2.0), theme::TEXT).thickness(1.0).build();
    }
    if active && ui.is_mouse_down(MouseButton::Left) && inside {
        let at = app.pixels.drag.last().is_none_or(|l| (l[0] - px[0]).abs() + (l[1] - px[1]).abs() >= 0.25);
        if at {
            app.pixels.drag.push(px);
        }
    }
    for p in &app.pixels.drag {
        let q = [origin[0] + p[0] * app.pixels.zoom, origin[1] + p[1] * app.pixels.zoom];
        dl.add_circle(q, (app.pixels.brush.size * app.pixels.zoom / 2.0).max(1.0), theme::ACCENT)
            .thickness(1.0)
            .build();
    }
    if !app.pixels.drag.is_empty() && !ui.is_mouse_down(MouseButton::Left) {
        let pts = std::mem::take(&mut app.pixels.drag);
        let pen = app.pixels.pen;
        app.pixels.status = match app.pixels_pen(pen, &pts) {
            Ok(_) if pen == Pen::Picker => format!("picked {:?}", app.pixels.brush.color),
            Ok(n) => format!("{n} pixels changed"),
            Err(e) => e,
        };
    }
}

fn layers(ui: &Ui, app: &mut App) {
    if !theme::fold(ui, "Layers##px-layers", true) {
        return;
    }
    let rows: Vec<(String, bool)> = app
        .pixels
        .doc
        .as_ref()
        .map(|d| d.layers().iter().map(|l| (l.name.clone(), l.visible)).collect())
        .unwrap_or_default();
    for (i, (name, visible)) in rows.iter().enumerate().rev() {
        let mut on = *visible;
        if crate::theme::checkbox(ui, &format!("##px-vis-{i}"), &mut on) {
            if let Some(d) = app.pixels.doc.as_mut() {
                let _ = d.set_visible(i, on);
            }
            let _ = app.pixels_send();
        }
        ui.same_line();
        let label = if i == 0 { format!("{name} (disc image)##px-layer-{i}") } else { format!("{name}##px-layer-{i}") };
        if ui.selectable_config(label).selected(app.pixels.active == i).build() {
            app.pixels.active = i;
        }
    }
    if ui.button("Add layer##px-add") {
        let at = app.pixels.doc.as_mut().map(|d| d.add_layer("paint"));
        if let Some(at) = at {
            app.pixels.active = at;
        }
    }
    ui.same_line();
    let remove = app.pixels.active;
    let _d = ui.begin_disabled_with_cond(remove == 0);
    if ui.button("Remove layer##px-remove") {
        app.pixels.status = match app.pixels.doc.as_mut().map(|d| d.remove_layer(remove)) {
            Some(Err(e)) => e,
            _ => String::new(),
        };
        let n = app.pixels.doc.as_ref().map_or(1, |d| d.layers().len());
        app.pixels.active = app.pixels.active.min(n - 1);
        let _ = app.pixels_send();
    }
}

fn image(ui: &Ui, app: &mut App) {
    if !theme::fold(ui, "Image##px-image", true) {
        return;
    }
    let Some(d) = app.pixels.doc.as_ref() else {
        return;
    };
    ui.text(format!("{} x {}  {}  mips {}", d.width(), d.height(), d.format().to_uppercase(), d.mips().len()));
    ui.set_next_item_width(100.0);
    ui.input_int("W##px-w", &mut app.pixels.size[0]);
    ui.same_line();
    ui.set_next_item_width(100.0);
    ui.input_int("H##px-h", &mut app.pixels.size[1]);
    ui.same_line();
    if ui.button("Resize##px-resize") {
        let [w, h] = app.pixels.size;
        app.pixels.status = match app.pixels.doc.as_mut().map(|d| d.resize(w.max(0) as u32, h.max(0) as u32)) {
            Some(Err(e)) => e,
            _ => "resized: the patch reloads the map".to_owned(),
        };
        let _ = app.pixels_send();
    }
    let now = app.pixels.doc.as_ref().map(|d| d.format().to_owned()).unwrap_or_default();
    if let Some(_c) = crate::theme::combo(ui, "##px-format", &now.to_uppercase(), ui.content_region_avail()[0]) {
        for f in FORMATS {
            if ui.selectable_config(format!("{}##px-format-{f}", f.to_uppercase())).selected(now == f).build() {
                app.pixels.status = match app.pixels.doc.as_mut().map(|d| d.set_format(f)) {
                    Some(Err(e)) => e,
                    _ => "format changed: the patch reloads the map".to_owned(),
                };
            }
        }
    }
    ui.text_disabled("Mips are rebuilt from the image on every save and shown at Mip.");
}

fn file(ui: &Ui, app: &mut App) {
    if !theme::fold(ui, "Import and save##px-file", true) {
        return;
    }
    let tag = app.pixels.tag.clone().unwrap_or_default();
    import_row(ui, app, &tag, true);
    if ui.button("Save as raw patch##px-save") {
        app.pixels.status = match app.pixels_save(None, None) {
            Ok((pkg, id)) => format!("saved: {id} in {pkg}"),
            Err(e) => e,
        };
    }
}
