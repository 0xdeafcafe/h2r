//! The Pixels bench (docs/apps/studio/pixels.md): a simple Photoshop for a
//! bitmap tag, with the bitmap wrapped on an object beside it. The tool
//! strip runs along the top; the image fills the left with the UV wires of
//! the model in edit mode over it; **On an object** fills the right (below
//! the image in a narrow window): the bitmap on an object of the map that
//! uses it, or on a shape, turned by a drag; the layers, the mips and the
//! file are folds under them. Every button calls the `App::pixels_*`
//! method the `pixels.*` API calls, and the preview is `bitmap.preview`'s
//! (`app::bitmap_preview`).
//!
//! The image is one texture of the whole composite (or the mip, or its
//! alpha), drawn at its zoom, so every texel shows: no texel is skipped
//! however large the image, and a mask in the alpha does not draw a
//! checker over the colour unless **Both** is asked for.
use std::sync::Arc;

use dear_imgui_rs::{MouseButton, Ui};

use crate::app::App;
use crate::app::bitmap_preview::{Shape, Subject, User};
use crate::app::map_pack::Picture;
use crate::app::model_view::Orbit;
use crate::app::pixels::{Pen, tag_text};
use crate::theme::tool_glyph::ToolGlyph;
use crate::theme::{self, Face, Paint, Press, icon};
use crate::ui::controls::{self, Mark, ToolItem, Thumb};
use crate::ui::map_list::MapListUi;
use crate::ui::states;
use crate::viewport::Gpu;
use ::workspace::pixels::FORMATS;

/// The narrowest a window is that puts the preview beside the image.
const SIDE_BY_SIDE: f32 = 760.0;
/// The preview's share of the width beside the image.
const PREVIEW_SHARE: f32 = 0.42;
/// A mip thumbnail's height, points.
const THUMB: f32 = 40.0;

/// How the image shows its channels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Channels {
    /// The colour, opaque: what most Halo 2 bitmaps mean (their alpha is
    /// a mask, not cut-out).
    #[default]
    Colour,
    /// The alpha as grey.
    Alpha,
    /// The colour over a checker by its alpha.
    Both,
}

impl Channels {
    const ALL: [Channels; 3] = [Channels::Colour, Channels::Alpha, Channels::Both];

    fn label(self) -> &'static str {
        match self {
            Channels::Colour => "Colour",
            Channels::Alpha => "Alpha",
            Channels::Both => "Both",
        }
    }
}

/// The bench's own state: the pictures on the GPU and how the image shows.
#[derive(Default)]
pub struct PixelsUi {
    pictures: MapListUi,
    channels: Channels,
    /// The image's picture and what it was made from: revision, mip and
    /// channels.
    image: Option<((u64, usize, Channels), Arc<Picture>)>,
    /// The mip chain's pictures at a revision.
    mips: Option<(u64, Vec<Arc<Picture>>)>,
}

/// A pen's colour as the swatch's red, green and blue (0 to 1).
fn to_rgb(c: [u8; 4]) -> [f32; 3] {
    [c[0], c[1], c[2]].map(|v| f32::from(v) / 255.0)
}

/// The pen's colour `c` with the swatch's red, green and blue, its alpha
/// kept.
fn with_rgb(c: [u8; 4], rgb: [f32; 3]) -> [u8; 4] {
    let to = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    [to(rgb[0]), to(rgb[1]), to(rgb[2]), c[3]]
}

/// `rgba` as `channels` shows it.
fn shown(rgba: &[u8], channels: Channels) -> Vec<u8> {
    match channels {
        Channels::Both => rgba.to_vec(),
        Channels::Colour => rgba
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        Channels::Alpha => rgba
            .chunks_exact(4)
            .flat_map(|p| [p[3], p[3], p[3], 255])
            .collect(),
    }
}

/// The Pixels bench of `tag` (`bitm:<path>`).
pub fn draw(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut PixelsUi, tag: &str) {
    let want = tag_text(tag);
    if app.pixels.tag.as_deref() != Some(want.as_str()) {
        if let Err(e) = app.pixels_open(&want, None) {
            app.pixels.status = e;
        }
        app.pixels.zoom = 0.0;
        app.bitmap_preview.chosen = None;
        st.image = None;
        st.mips = None;
    }
    if app.pixels.doc.is_none() {
        empty(ui, app, &want);
        return;
    }
    tools(ui, app);
    ui.spacing();
    let avail = ui.content_region_avail();
    if avail[0] >= SIDE_BY_SIDE {
        let right = (avail[0] * PREVIEW_SHARE).floor();
        let left = avail[0] - right - ui.clone_style().item_spacing()[0];
        let height = (avail[1] - 170.0).max(240.0);
        ui.child_window("##px-left")
            .size([left, height])
            .build(ui, || canvas(ui, app, gpu, st));
        ui.same_line();
        ui.child_window("##px-right")
            .size([right, height])
            .build(ui, || on_object(ui, app, gpu, st));
    } else {
        ui.child_window("##px-left")
            .size([avail[0], (avail[1] * 0.55).max(240.0)])
            .build(ui, || canvas(ui, app, gpu, st));
        ui.child_window("##px-right")
            .size([avail[0], 360.0])
            .build(ui, || on_object(ui, app, gpu, st));
    }
    layers(ui, app);
    image(ui, app, gpu, st);
    file(ui, app);
    if !app.pixels.status.is_empty() {
        ui.text_disabled(&app.pixels.status);
    }
    // Room under the last fold, so the status row never cuts it.
    ui.dummy([0.0, 12.0]);
}

/// No image yet: import one.
fn empty(ui: &Ui, app: &mut App, tag: &str) {
    states::empty(
        ui,
        "This bitmap is not in the open map or the package: import a PNG",
    );
    import_row(ui, app, tag, false);
    if !app.pixels.status.is_empty() {
        ui.text_disabled(&app.pixels.status);
    }
}

fn import_row(ui: &Ui, app: &mut App, tag: &str, as_layer: bool) {
    ui.set_next_item_width(-120.0);
    ui.input_text("##px-path", &mut app.pixels.path)
        .hint("PNG file")
        .build();
    ui.same_line();
    let (text, id) = if as_layer {
        ("As layer", "px-import-layer")
    } else {
        ("Import PNG", "px-import")
    };
    let off = app.pixels.path.is_empty().then_some("Name a PNG file first");
    if controls::action_off(ui, text, id, off) {
        let path = app.pixels.path.clone();
        let name = path
            .rsplit('/')
            .next()
            .unwrap_or("art")
            .trim_end_matches(".png")
            .to_owned();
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

/// A pen's mark, drawn about `c` in `col`.
fn paint_pen(dl: &Paint, pen: Pen, c: [f32; 2], col: [f32; 4]) {
    match pen {
        Pen::Brush => {
            dl.add_line([c[0] - 5.0, c[1] + 5.0], [c[0] + 3.0, c[1] - 3.0], col).thickness(3.0).build();
            dl.add_circle([c[0] + 5.0, c[1] - 5.0], 2.5, col).build();
        }
        Pen::Erase => {
            dl.add_rect([c[0] - 6.0, c[1] - 3.5], [c[0] + 6.0, c[1] + 4.0], col).rounding(2.0).thickness(1.5).build();
            dl.add_rect([c[0] - 6.0, c[1] - 3.5], [c[0], c[1] + 4.0], col).rounding(2.0).filled(true).build();
        }
        Pen::Fill => {
            dl.add_rect([c[0] - 6.0, c[1] - 2.0], [c[0] + 3.0, c[1] + 6.0], col).rounding(2.0).filled(true).build();
            dl.add_line([c[0] - 3.0, c[1] - 2.0], [c[0] + 0.5, c[1] - 6.0], col).thickness(1.5).build();
            dl.add_circle([c[0] + 6.0, c[1] - 1.0], 2.0, col).build();
        }
        Pen::Picker => {
            dl.add_line([c[0] - 5.0, c[1] + 5.0], [c[0] + 2.0, c[1] - 2.0], col).thickness(2.0).build();
            dl.add_circle([c[0] + 5.0, c[1] - 5.0], 3.0, col).filled(false).build();
        }
    }
}

/// The pens as icons side by side, the one in use selected. The pen
/// clicked.
fn pens(ui: &Ui, current: Pen) -> Option<Pen> {
    let h = theme::control_h();
    let mut picked = None;
    for (i, pen) in Pen::ALL.iter().enumerate() {
        if i > 0 {
            ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
        }
        let (clicked, hovered, held) = theme::press_box(ui, &format!("###px-pen-{i}"), [h, h]);
        let [x, y] = ui.item_rect_min();
        let on = current == *pen;
        let dl = theme::paint();
        theme::paint_face(&dl, [x, y], [x + h, y + h], Face::Bare, Press { selected: on, hovered, held });
        let col = if on || hovered || held { theme::TEXT } else { theme::DIM };
        paint_pen(&dl, *pen, [x + h * 0.5, y + h * 0.5], col);
        drop(dl);
        theme::nav_ring(ui);
        ui.set_item_tooltip(pen.label());
        if clicked {
            picked = Some(*pen);
        }
    }
    picked
}

fn tools(ui: &Ui, app: &mut App) {
    // One tool strip: the pens, undo and redo, then the brush as bars and
    // a swatch.
    if let Some(pen) = pens(ui, app.pixels.pen) {
        app.pixels.pen = pen;
    }
    controls::strip_rule(ui);
    let (undo, redo) = app
        .pixels
        .doc
        .as_ref()
        .map(|d| (d.undo_len() > 0, d.redo_len() > 0))
        .unwrap_or_default();
    let undo_tool = ToolItem::new(Mark::Font(icon::UNDO), "px-undo", "Undo").off((!undo).then_some("Nothing to undo"));
    if controls::icon_tool(ui, &undo_tool) {
        app.pixels.status = app.pixels_undo(false).err().unwrap_or_default();
    }
    ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
    let redo_tool = ToolItem::new(Mark::Font(icon::REDO), "px-redo", "Redo").off((!redo).then_some("Nothing to redo"));
    if controls::icon_tool(ui, &redo_tool) {
        app.pixels.status = app.pixels_undo(true).err().unwrap_or_default();
    }
    controls::strip_rule(ui);
    let b = &mut app.pixels.brush;
    if app.pixels.pen == Pen::Fill {
        let mut t = u32::from(app.pixels.tolerance);
        if controls::count_bar(ui, "px-tol", "Tolerance", &mut t, 0, 255, 140.0) {
            app.pixels.tolerance = t.min(255) as u8;
        }
    } else {
        let size = theme::ValueBar { label: "Size", lo: 1.0, hi: 128.0, decimals: 0, unit: " px" };
        controls::value_bar(ui, "px-size", &mut b.size, 120.0, size);
        ui.same_line();
        let hard = theme::ValueBar { label: "Hardness", lo: 0.0, hi: 1.0, decimals: 2, unit: "" };
        controls::value_bar(ui, "px-hard", &mut b.hardness, 120.0, hard);
        b.size = b.size.clamp(1.0, 128.0);
        b.hardness = b.hardness.clamp(0.0, 1.0);
    }
    // The colour is one swatch that opens the picker.
    let mut rgb = to_rgb(b.color);
    ui.same_line();
    if controls::swatch(ui, "px-colour", &mut rgb, "Colour") {
        b.color = with_rgb(b.color, rgb);
    }
}

/// The image at its zoom: the texels, the UV wires, the pen's pointer.
fn canvas(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut PixelsUi) {
    let Some(d) = app.pixels.doc.as_ref() else {
        return;
    };
    // The view row: Fit and 1:1, the channels, the UV wires.
    let avail = ui.content_region_avail();
    let fit = ((avail[0] - 4.0) / d.width().max(1) as f32)
        .min((avail[1] - 40.0).max(96.0) / d.height().max(1) as f32)
        .clamp(0.05, 32.0);
    if app.pixels.zoom <= 0.0 {
        app.pixels.zoom = fit;
    }
    let fit_tool = ToolItem::new(Mark::Font(icon::MAXIMIZE), "px-zoom-fit", "Fit to the window");
    if controls::icon_tool(ui, &fit_tool) {
        app.pixels.zoom = fit;
    }
    ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
    let one_tool = ToolItem::new(Mark::Font(icon::SEARCH), "px-zoom-1", "Actual size (1:1)");
    if controls::icon_tool(ui, &one_tool) {
        app.pixels.zoom = 1.0;
    }
    controls::strip_rule(ui);
    let at = Channels::ALL
        .iter()
        .position(|c| *c == st.channels)
        .unwrap_or(0);
    let modes = [
        (Mark::Font(icon::PALETTE), Channels::Colour.label()),
        (Mark::Font(icon::EYE), Channels::Alpha.label()),
        (Mark::Font(icon::LAYERS), Channels::Both.label()),
    ];
    if let Some(i) = controls::icon_segmented(ui, "px-channels", &modes, at) {
        st.channels = Channels::ALL[i];
    }
    controls::strip_rule(ui);
    controls::icon_toggle(ui, Mark::Drawn(ToolGlyph::Wire), "px-wires", "UV wires of the model in edit mode", &mut app.pixels.show_wires);
    if app.pixels.show_wires {
        app.pixels_wires();
    }
    let Some(d) = app.pixels.doc.as_ref() else {
        return;
    };
    let (w, h, rev) = (d.width(), d.height(), d.rev());
    // The chain halves to 1 x 1 (`Doc::mips`), counted without building it.
    let levels = (32 - w.max(h).max(1).leading_zeros()) as usize;
    app.pixels.mip = app.pixels.mip.min(levels.saturating_sub(1));
    let mip = app.pixels.mip;
    let key = (rev, mip, st.channels);
    if st.image.as_ref().is_none_or(|(k, _)| *k != key) {
        let (iw, ih, rgba) = if mip == 0 {
            let p = match &app.pixels.shown {
                Some((r, p)) if *r == rev => p.clone(),
                _ => {
                    let p = d.composite();
                    app.pixels.shown = Some((rev, p.clone()));
                    p
                }
            };
            (w, h, p)
        } else {
            let m = d.mips().swap_remove(mip);
            (m.width, m.height, m.rgba)
        };
        let pic = Picture {
            width: iw,
            height: ih,
            rgba: shown(&rgba, st.channels),
        };
        st.image = Some((key, Arc::new(pic)));
    }
    let Some((_, pic)) = &st.image else { return };
    let pic = pic.clone();
    let zoom = app.pixels.zoom;
    let size = [w as f32 * zoom, h as f32 * zoom];
    // The picture sits centred in a well (`INPUT`) that fills the room; a
    // zoom past the well grows it.
    let room = ui.content_region_avail();
    let well = [room[0].max(size[0]), room[1].max(96.0).max(size[1])];
    let well_origin = ui.cursor_screen_pos();
    let origin = [
        well_origin[0] + ((well[0] - size[0]) * 0.5).floor(),
        well_origin[1] + ((well[1] - size[1]) * 0.5).floor(),
    ];
    ui.invisible_button("##px-canvas", well);
    let (hovered, active) = (ui.is_item_hovered(), ui.is_item_active());
    if hovered && ui.io().mouse_wheel() != 0.0 {
        app.pixels.zoom = (app.pixels.zoom * 1.1f32.powf(ui.io().mouse_wheel())).clamp(0.05, 32.0);
    }
    let dl = ui.get_window_draw_list();
    dl.add_rect(
        well_origin,
        [well_origin[0] + well[0], well_origin[1] + well[1]],
        theme::INPUT,
    )
    .rounding(6.0)
    .filled(true)
    .build();
    let end = [origin[0] + size[0], origin[1] + size[1]];
    if st.channels == Channels::Both {
        let (wp, ws) = (ui.window_pos(), ui.window_size());
        let lo = [origin[0].max(wp[0]), origin[1].max(wp[1])];
        let hi = [end[0].min(wp[0] + ws[0]), end[1].min(wp[1] + ws[1])];
        super::textures::checker(&dl, lo, hi);
    }
    if let Some(id) = st.pictures.picture(gpu, "pixels-image", &pic) {
        dl.add_image(id, origin, end, [0.0, 0.0], [1.0, 1.0], theme::IMAGE);
    }
    if app.pixels.show_wires {
        for e in &app.pixels.wires {
            let at = |u: f32, v: f32| [origin[0] + u * size[0], origin[1] + v * size[1]];
            dl.add_line(at(e[0], e[1]), at(e[2], e[3]), theme::ACCENT)
                .thickness(1.0)
                .build();
        }
    }
    let mouse = ui.io().mouse_pos();
    let px = [(mouse[0] - origin[0]) / zoom, (mouse[1] - origin[1]) / zoom];
    let inside = px[0] >= 0.0 && px[1] >= 0.0 && px[0] < w as f32 && px[1] < h as f32;
    if mip != 0 {
        return;
    }
    if hovered && inside {
        let r = app.pixels.brush.size * zoom / 2.0;
        dl.add_circle(mouse, r.max(2.0), theme::TEXT)
            .thickness(1.0)
            .build();
    }
    if active && ui.is_mouse_down(MouseButton::Left) && inside {
        let at = app
            .pixels
            .drag
            .last()
            .is_none_or(|l| (l[0] - px[0]).abs() + (l[1] - px[1]).abs() >= 0.25);
        if at {
            app.pixels.drag.push(px);
        }
    }
    for p in &app.pixels.drag {
        let q = [origin[0] + p[0] * zoom, origin[1] + p[1] * zoom];
        dl.add_circle(
            q,
            (app.pixels.brush.size * zoom / 2.0).max(1.0),
            theme::ACCENT,
        )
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

/// A shape drawn small in its tile: a lit sphere, a cube, a flat plane.
fn shape_picture(dl: &Paint, shape: Shape, a: [f32; 2], b: [f32; 2]) {
    let (w, h) = (b[0] - a[0], b[1] - a[1]);
    let c = [a[0] + w * 0.5, a[1] + h * 0.5];
    dl.add_rect(a, b, theme::INPUT).rounding(theme::CONTROL_R).filled(true).build();
    let body = [0.62, 0.62, 0.64, 1.0];
    let lit = [0.85, 0.85, 0.88, 1.0];
    let shade = [0.42, 0.42, 0.45, 1.0];
    match shape {
        Shape::Sphere => {
            let r = h * 0.38;
            dl.add_circle(c, r, body).build();
            dl.add_circle([c[0] - r * 0.3, c[1] - r * 0.3], r * 0.45, lit).build();
        }
        Shape::Cube => {
            let s = h * 0.62;
            let (x0, y0) = (c[0] - s * 0.5, c[1] - s * 0.5 + 2.0);
            dl.add_rect([x0, y0], [x0 + s, y0 + s], body).filled(true).build();
            dl.add_rect([x0, y0 - 4.0], [x0 + s, y0], lit).filled(true).build();
            dl.add_rect([x0 + s - 5.0, y0], [x0 + s, y0 + s], shade).filled(true).build();
        }
        Shape::Plane => {
            dl.add_rect([c[0] - w * 0.36, c[1] - h * 0.12], [c[0] + w * 0.36, c[1] + h * 0.22], body).filled(true).build();
            dl.add_rect([c[0] - w * 0.36, c[1] - h * 0.12], [c[0] + w * 0.36, c[1] - h * 0.04], lit).filled(true).build();
        }
    }
}

/// **On an object**: the bitmap on the subject, turned by a drag, with
/// the users and the shapes to pick under it.
fn on_object(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut PixelsUi) {
    let tag = app.pixels.tag.clone().unwrap_or_default();
    let users = app.bitmap_users(&tag);
    let list: &[User] = users.as_deref().unwrap_or(&[]);
    let subject = app.bitmap_preview_subject(list);
    let avail = ui.content_region_avail();
    let picks_h = 2.0 * (theme::control_h() + 6.0) + ui.text_line_height() + 8.0;
    let view = [avail[0].max(64.0), (avail[1] - picks_h).max(120.0)];
    let size = [view[0].round() as u32, view[1].round() as u32];
    let origin = ui.cursor_screen_pos();
    ui.invisible_button("##px-preview", view);
    let (hovered, active) = (ui.is_item_hovered(), ui.is_item_active());
    if hovered {
        ui.set_item_tooltip("Drag to turn · wheel to zoom · double-click to reset");
    }
    let drawn = app.bitmap_preview(size);
    let dl = ui.get_window_draw_list();
    let end = [origin[0] + view[0], origin[1] + view[1]];
    dl.add_rect(origin, end, theme::INPUT)
        .rounding(6.0)
        .filled(true)
        .build();
    match &drawn {
        Ok(shown) => {
            if let Some(id) = st.pictures.picture(gpu, "pixels-preview", &shown.picture) {
                dl.add_image(id, origin, end, [0.0, 0.0], [1.0, 1.0], theme::IMAGE);
            }
            let name = match &shown.subject {
                Subject::Shape(s) => s.label().to_owned(),
                Subject::User(k) => list
                    .iter()
                    .find(|u| u.key() == *k)
                    .map_or(k.clone(), |u| u.label().to_owned()),
            };
            dl.add_text([origin[0] + 10.0, origin[1] + 8.0], theme::TEXT, &name);
            for (i, note) in shown.notes.iter().enumerate() {
                let y = end[1] - 8.0 - (shown.notes.len() - i) as f32 * ui.text_line_height();
                dl.add_text([origin[0] + 10.0, y], theme::DIM, note);
            }
        }
        Err(e) => dl.add_text(
            [origin[0] + 10.0, origin[1] + 8.0],
            theme::DIM,
            format!("Not drawn: {e}"),
        ),
    }
    drop(dl);
    let orbit = &mut app.bitmap_preview.orbit;
    if active && ui.is_mouse_dragging(MouseButton::Left) {
        let [dx, dy] = ui.io().mouse_delta();
        orbit.yaw -= dx * 0.01;
        orbit.pitch = (orbit.pitch + dy * 0.01).clamp(-1.5, 1.5);
    }
    let wheel = ui.io().mouse_wheel();
    if hovered && wheel != 0.0 {
        orbit.zoom = (orbit.zoom * (1.0 - wheel * 0.1)).clamp(0.05, 20.0);
    }
    if hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
        *orbit = Orbit::default();
    }
    // The users as chips, wrapped to the width.
    let width = ui.content_region_avail()[0];
    match &users {
        Ok(u) if u.is_empty() => controls::readout(
            ui,
            "Nothing in the map uses this bitmap: shown on a shape",
            None,
        ),
        Ok(u) => controls::readout(ui, &format!("Used by {}", u.len()), None),
        Err(_) => controls::readout(ui, "Open a map to see the objects that use it", None),
    }
    let mut x = 0.0;
    let mut chip =
        |ui: &Ui, glyph: Option<(&str, [f32; 4])>, text: &str, id: &str, on: bool| -> bool {
            let w = controls::filter_chip_width(ui, glyph.map(|g| g.0), text);
            if x > 0.0 && x + w <= width {
                ui.same_line();
            } else {
                x = 0.0;
            }
            x += w + ui.clone_style().item_spacing()[0];
            controls::filter_chip(ui, glyph, text, id, on)
        };
    let mut pick = None;
    for (i, u) in list.iter().enumerate() {
        let on = subject == Subject::User(u.key());
        if chip(
            ui,
            Some((theme::icon::BOX, theme::DIM)),
            u.label(),
            &format!("px-user-{i}"),
            on,
        ) {
            pick = Some(Subject::User(u.key()));
        }
        if ui.is_item_hovered() {
            ui.tooltip_text(format!("{}\nthrough {}", u.key(), u.shaders.join(", ")));
        }
    }
    // The shapes are tiles that show themselves, under the users.
    ui.spacing();
    let tiles: Vec<Thumb> = Shape::ALL
        .iter()
        .map(|s| Thumb::new(format!("px-shape-{}", s.id()), s.label(), format!("Show the bitmap on a {}", s.label().to_lowercase())))
        .collect();
    let on = Shape::ALL.iter().position(|s| subject == Subject::Shape(*s));
    if let Some(i) = controls::thumbnail_grid(ui, &tiles, on, [44.0, 30.0], |dl, i, a, b| shape_picture(dl, Shape::ALL[i], a, b)) {
        pick = Some(Subject::Shape(Shape::ALL[i]));
    }
    if let Some(p) = pick {
        app.bitmap_preview.chosen = Some(p);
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
        .map(|d| {
            d.layers()
                .iter()
                .map(|l| (l.name.clone(), l.visible))
                .collect()
        })
        .unwrap_or_default();
    for (i, (name, visible)) in rows.iter().enumerate().rev() {
        // One row: the selection fill spans the eye and the name.
        let [x, y] = ui.cursor_screen_pos();
        let width = ui.content_region_avail()[0];
        let label = if i == 0 {
            format!("{name} (disc image)")
        } else {
            name.clone()
        };
        if ui
            .selectable_config(format!("##px-layer-{i}"))
            .selected(app.pixels.active == i)
            .size([width, theme::control_h()])
            .build()
        {
            app.pixels.active = i;
        }
        let ty = y + ((theme::control_h() - ui.text_line_height()) * 0.5).round();
        ui.get_window_draw_list()
            .add_text([x + theme::control_h() + 8.0, ty], if *visible { theme::TEXT } else { theme::FAINT }, label);
        ui.set_cursor_screen_pos([x + 4.0, y]);
        let mut on = *visible;
        if controls::icon_toggle(ui, Mark::Font(icon::EYE), &format!("px-vis-{i}"), "Show or hide the layer", &mut on) {
            if let Some(d) = app.pixels.doc.as_mut() {
                let _ = d.set_visible(i, on);
            }
            let _ = app.pixels_send();
        }
        ui.set_cursor_screen_pos([
            x,
            y + theme::control_h() + ui.clone_style().item_spacing()[1],
        ]);
    }
    let add = ToolItem::new(Mark::Font(icon::PLUS), "px-add", "Add a layer");
    if controls::icon_tool(ui, &add) {
        let at = app.pixels.doc.as_mut().map(|d| d.add_layer("paint"));
        if let Some(at) = at {
            app.pixels.active = at;
        }
    }
    ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
    let remove = app.pixels.active;
    let cut = ToolItem::new(Mark::Font(icon::TRASH), "px-remove", "Remove the layer")
        .off((remove == 0).then_some("The disc image layer stays"));
    if controls::icon_tool(ui, &cut) {
        app.pixels.status = match app.pixels.doc.as_mut().map(|d| d.remove_layer(remove)) {
            Some(Err(e)) => e,
            _ => String::new(),
        };
        let n = app.pixels.doc.as_ref().map_or(1, |d| d.layers().len());
        app.pixels.active = app.pixels.active.min(n - 1);
        let _ = app.pixels_send();
    }
}

/// The image's size, format and mips: the mips as a strip of thumbnails
/// (a click shows that one on the canvas), the size and format as menus.
fn image(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut PixelsUi) {
    if !theme::fold(ui, "Image##px-image", false) {
        return;
    }
    let Some(d) = app.pixels.doc.as_ref() else {
        return;
    };
    let (w, h, rev) = (d.width(), d.height(), d.rev());
    if st.mips.as_ref().is_none_or(|(r, _)| *r != rev) {
        let pics = d
            .mips()
            .into_iter()
            .map(|m| {
                Arc::new(Picture {
                    width: m.width,
                    height: m.height,
                    rgba: shown(&m.rgba, Channels::Colour),
                })
            })
            .collect();
        st.pictures.forget(gpu, "pixels-mip-");
        st.mips = Some((rev, pics));
    }
    let Some((_, pics)) = &st.mips else { return };
    let pics = pics.clone();
    for (i, pic) in pics.iter().enumerate() {
        if i > 0 {
            ui.same_line();
        }
        let tw = (THUMB * pic.width as f32 / pic.height.max(1) as f32).clamp(8.0, THUMB * 4.0);
        let at = ui.cursor_screen_pos();
        if ui.invisible_button(format!("##px-mip-{i}"), [tw, THUMB]) {
            app.pixels.mip = i;
        }
        ui.set_item_tooltip(format!("Mip {i}: {} x {}", pic.width, pic.height));
        let dl = ui.get_window_draw_list();
        if let Some(id) = st.pictures.picture(gpu, &format!("pixels-mip-{i}"), pic) {
            dl.add_image(
                id,
                at,
                [at[0] + tw, at[1] + THUMB],
                [0.0, 0.0],
                [1.0, 1.0],
                theme::IMAGE,
            );
        }
        let ring = if app.pixels.mip == i {
            theme::ACCENT
        } else {
            [1.0, 1.0, 1.0, 0.08]
        };
        dl.add_rect(at, [at[0] + tw, at[1] + THUMB], ring)
            .thickness(if app.pixels.mip == i { 2.0 } else { 1.0 })
            .build();
    }
    // Size: a menu of halves and doubles, so a size is picked, not typed.
    let now = format!("{w} x {h}");
    if let Some(_c) = theme::combo(ui, "##px-size-menu", &now, 140.0) {
        let mut sizes: Vec<(u32, u32)> = (-3i32..=2)
            .filter(|k| *k != 0)
            .map(|k| {
                if k < 0 {
                    (w >> -k, h >> -k)
                } else {
                    (w << k, h << k)
                }
            })
            .filter(|(a, b)| (1..=4096).contains(a) && (1..=4096).contains(b))
            .collect();
        sizes.sort_unstable();
        for (a, b) in sizes {
            if ui.selectable(format!("{a} x {b}##px-size-{a}-{b}")) {
                app.pixels.size = [a as i32, b as i32];
                app.pixels.status = match app.pixels.doc.as_mut().map(|d| d.resize(a, b)) {
                    Some(Err(e)) => e,
                    _ => "resized: the patch reloads the map".to_owned(),
                };
                let _ = app.pixels_send();
            }
        }
    }
    ui.same_line();
    let now = app
        .pixels
        .doc
        .as_ref()
        .map(|d| d.format().to_owned())
        .unwrap_or_default();
    if let Some(_c) = theme::combo(ui, "##px-format", &now.to_uppercase(), 140.0) {
        for f in FORMATS {
            if ui
                .selectable_config(format!("{}##px-format-{f}", f.to_uppercase()))
                .selected(now == f)
                .build()
            {
                app.pixels.status = match app.pixels.doc.as_mut().map(|d| d.set_format(f)) {
                    Some(Err(e)) => e,
                    _ => "format changed: the patch reloads the map".to_owned(),
                };
            }
        }
    }
}

fn file(ui: &Ui, app: &mut App) {
    if !theme::fold(ui, "Import and save##px-file", false) {
        return;
    }
    let tag = app.pixels.tag.clone().unwrap_or_default();
    import_row(ui, app, &tag, true);
    if controls::action(ui, "Save as raw patch", "px-save") {
        app.pixels.status = match app.pixels_save(None, None) {
            Ok((pkg, id)) => format!("saved: {id} in {pkg}"),
            Err(e) => e,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_swatch_keeps_the_pens_alpha() {
        let c = [10, 128, 255, 77];
        assert_eq!(with_rgb(c, to_rgb(c)), c);
        assert_eq!(with_rgb(c, [1.0, 0.0, 0.0]), [255, 0, 0, 77]);
        assert_eq!(with_rgb(c, [2.0, -1.0, 0.5]), [255, 0, 128, 77]);
    }
}
