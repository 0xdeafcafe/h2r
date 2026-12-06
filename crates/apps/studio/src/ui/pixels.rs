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
        app.pixels.zoom = 0.0;
    }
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
    // Room under the last fold, so the status row never cuts it.
    ui.dummy([0.0, 12.0]);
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
    // One 32 pt tool strip: pen, undo and redo, then the brush's numbers.
    // Every tool that is on reads the same: the soft fill and accent text.
    for (i, pen) in Pen::ALL.iter().enumerate() {
        if i > 0 {
            ui.same_line();
        }
        if crate::ui::controls::named_tool(ui, pen.label(), &format!("px-pen-{i}"), app.pixels.pen == *pen) {
            app.pixels.pen = *pen;
        }
    }
    let can = |app: &App| app.pixels.doc.as_ref().map(|d| (d.undo_len() > 0, d.redo_len() > 0)).unwrap_or_default();
    let (undo, redo) = can(app);
    ui.same_line();
    {
        let _d = ui.begin_disabled_with_cond(!undo);
        if theme::icon_button(ui, theme::icon::UNDO, "px-undo", "Undo", false) {
            app.pixels.status = app.pixels_undo(false).err().unwrap_or_default();
        }
    }
    ui.same_line();
    {
        let _d = ui.begin_disabled_with_cond(!redo);
        if theme::icon_button(ui, theme::icon::REDO, "px-redo", "Redo", false) {
            app.pixels.status = app.pixels_undo(true).err().unwrap_or_default();
        }
    }
    let b = &mut app.pixels.brush;
    // Labelled numbers: the label before the field, the field 72 wide.
    for (label, value, id, speed, decimals) in [("Size", &mut b.size, "px-size", 0.5, 0), ("Hardness", &mut b.hardness, "px-hard", 0.01, 2)] {
        ui.same_line();
        ui.align_text_to_frame_padding();
        ui.text_disabled(label);
        ui.same_line();
        theme::number_f32(ui, id, value, 72.0, speed, decimals);
    }
    b.size = b.size.clamp(1.0, 128.0);
    b.hardness = b.hardness.clamp(0.0, 1.0);
    // The colour is one 24 pt swatch that opens the picker.
    let mut c = to_f32(b.color);
    ui.same_line();
    if ui.color_button_config("Colour##px-colour", c).size([24.0, 24.0]).build() {
        ui.open_popup("##px-colour-popup");
    }
    if let Some(_popup) = ui.begin_popup("##px-colour-popup") {
        if ui.color_picker4("##px-colour-picker", &mut c) {
            b.color = to_u8(c);
        }
    }
    if app.pixels.pen == Pen::Fill {
        let mut t = i32::from(app.pixels.tolerance);
        ui.align_text_to_frame_padding();
        ui.text_disabled("Tolerance");
        ui.same_line();
        ui.set_next_item_width(160.0);
        if ui.slider_i32("##px-tol", &mut t, 0, 255) {
            app.pixels.tolerance = t.clamp(0, 255) as u8;
        }
    }
}

/// The image at its zoom: the texels, the UV wires, the pen's pointer.
fn canvas(ui: &Ui, app: &mut App) {
    let Some(d) = app.pixels.doc.as_ref() else {
        return;
    };
    // Zoom: Fit and 1:1 ghosts and the wheel over the picture; Fit is the
    // default (a zoom of 0 asks for it).
    let avail = ui.content_region_avail();
    let fit = ((avail[0] - 4.0) / d.width().max(1) as f32)
        .min((avail[1] - 150.0).max(96.0) / d.height().max(1) as f32)
        .clamp(0.25, 32.0);
    if app.pixels.zoom <= 0.0 {
        app.pixels.zoom = fit;
    }
    if crate::ui::controls::ghost(ui, "Fit", "px-zoom-fit") {
        app.pixels.zoom = fit;
    }
    ui.same_line();
    if crate::ui::controls::ghost(ui, "1:1", "px-zoom-1") {
        app.pixels.zoom = 1.0;
    }
    ui.same_line();
    ui.align_text_to_frame_padding();
    ui.text_disabled(format!("{:.0}%", app.pixels.zoom * 100.0));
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
    // The picture sits centred in a well (`INPUT`) that fills the room above
    // Layers; a zoom past the well grows it.
    let room = ui.content_region_avail();
    let well = [room[0].max(size[0]), (room[1] - 150.0).max(96.0).max(size[1])];
    let well_origin = ui.cursor_screen_pos();
    let origin = [
        well_origin[0] + ((well[0] - size[0]) * 0.5).floor(),
        well_origin[1] + ((well[1] - size[1]) * 0.5).floor(),
    ];
    ui.invisible_button("##px-canvas", well);
    let (hovered, active) = (ui.is_item_hovered(), ui.is_item_active());
    if hovered && ui.io().mouse_wheel() != 0.0 {
        app.pixels.zoom = (app.pixels.zoom * 1.1f32.powf(ui.io().mouse_wheel())).clamp(0.25, 32.0);
    }
    let dl = ui.get_window_draw_list();
    dl.add_rect(well_origin, [well_origin[0] + well[0], well_origin[1] + well[1]], theme::INPUT)
        .rounding(6.0)
        .filled(true)
        .build();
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
        // One 24 pt row: the selection fill spans the checkbox and the name.
        let [x, y] = ui.cursor_screen_pos();
        let width = ui.content_region_avail()[0];
        let label = if i == 0 { format!("{name} (disc image)") } else { name.clone() };
        if ui
            .selectable_config(format!("##px-layer-{i}"))
            .selected(app.pixels.active == i)
            .size([width, theme::control_h()])
            .build()
        {
            app.pixels.active = i;
        }
        let ty = y + ((theme::control_h() - ui.text_line_height()) * 0.5).round();
        ui.get_window_draw_list().add_text([x + 32.0, ty], theme::TEXT, label);
        ui.set_cursor_screen_pos([x + 8.0, y]);
        let mut on = *visible;
        if crate::theme::checkbox(ui, &format!("##px-vis-{i}"), &mut on) {
            if let Some(d) = app.pixels.doc.as_mut() {
                let _ = d.set_visible(i, on);
            }
            let _ = app.pixels_send();
        }
        ui.set_cursor_screen_pos([x, y + theme::control_h() + ui.clone_style().item_spacing()[1]]);
    }
    if crate::ui::controls::action(ui, "Add layer", "px-add") {
        let at = app.pixels.doc.as_mut().map(|d| d.add_layer("paint"));
        if let Some(at) = at {
            app.pixels.active = at;
        }
    }
    ui.same_line();
    let remove = app.pixels.active;
    let _d = ui.begin_disabled_with_cond(remove == 0);
    if crate::ui::controls::action(ui, "Remove layer", "px-remove") {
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
