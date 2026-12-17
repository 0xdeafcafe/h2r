//! The Pixels bench (docs/apps/studio/pixels.md): a simple Photoshop for a
//! bitmap tag, with the bitmap wrapped on an object beside it. The tool
//! strip runs along the top (the brush wraps to a second row when narrow);
//! the image fills the pane with the UV wires of the model in edit mode
//! over it, at 1:1 when it fits and fitted when not, until zoomed by hand; **In use** sits beside it (below
//! it when the two cannot both keep their width, [`layout`]): the bitmap on
//! an object of the map that uses it, or on a shape, turned by a drag; the
//! layers, the mips and the file are folds under them. Every button calls the `App::pixels_*`
//! method the `pixels.*` API calls, and the preview is `bitmap.preview`'s
//! (`app::bitmap_preview`).
//!
//! The image is one texture of the whole composite (or the mip, or its
//! alpha), drawn at its zoom, so every texel shows: no texel is skipped
//! however large the image, and a mask in the alpha does not draw a
//! checker over the colour unless **Both** is asked for.
use std::sync::Arc;

use dear_imgui_rs::{MouseButton, Ui};

use crate::app::bitmap_preview::{Mode, RENDERED_UNAVAILABLE, Shape, StripImage, Subject, User, image_path, strip_of};
use crate::app::map_pack::Picture;
use crate::app::model_view::Orbit;
use crate::app::pixels::{Pen, tag_text};
use crate::app::{Action, App};
use crate::theme;
use crate::ui::controls;
use crate::ui::map_list::MapListUi;
use crate::ui::states;
use crate::viewport::Gpu;
use ::workspace::pixels::FORMATS;

/// The brush's Size and Hardness bars and the fill's Tolerance bar, each
/// with its number's well, points.
const BRUSH_W: f32 = 150.0;
const TOLERANCE_W: f32 = 160.0;
/// The narrowest the image keeps beside **In use**.
const CANVAS_MIN: f32 = 480.0;
/// **In use**'s width beside the image, and its share of the room.
const USE_MIN: f32 = 240.0;
const USE_MAX: f32 = 360.0;
const USE_SHARE: f32 = 0.3;
/// The room under the panes for the folds' headers.
const FOLDS_H: f32 = 110.0;
/// A mip thumbnail's height, points.
const THUMB: f32 = 40.0;

/// The two panes' sizes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Layout {
    beside: bool,
    image: [f32; 2],
    in_use: [f32; 2],
}

/// The panes in `avail`: **In use** beside the image while the image keeps
/// [`CANVAS_MIN`], else under it, both in view.
fn layout(avail: [f32; 2], gap: f32) -> Layout {
    if avail[0] >= CANVAS_MIN + USE_MIN + gap {
        let side = (avail[0] * USE_SHARE)
            .clamp(USE_MIN, USE_MAX)
            .min(avail[0] - CANVAS_MIN - gap)
            .floor();
        let height = (avail[1] - FOLDS_H).max(240.0);
        Layout {
            beside: true,
            image: [avail[0] - side - gap, height],
            in_use: [side, height],
        }
    } else {
        let below = (avail[1] * 0.38).clamp(220.0, 300.0);
        Layout {
            beside: false,
            image: [avail[0], (avail[1] - below - gap).max(240.0)],
            in_use: [avail[0], below],
        }
    }
}

/// The zoom an image opens at, and keeps until zoomed by hand: 1:1 when
/// the whole image fits the room, else [`fit_zoom`]. A small image is
/// never blown up.
fn open_zoom(room: [f32; 2], w: u32, h: u32) -> f32 {
    fit_zoom(room, w, h).min(1.0)
}

/// The zoom that shows all of a `w` x `h` image in `room`.
fn fit_zoom(room: [f32; 2], w: u32, h: u32) -> f32 {
    ((room[0] - 4.0) / w.max(1) as f32)
        .min((room[1].max(96.0) - 4.0) / h.max(1) as f32)
        .clamp(0.05, 32.0)
}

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
    viewed: Option<String>,
    pictures: MapListUi,
    channels: Channels,
    /// The image's picture and what it was made from: revision, mip and
    /// channels.
    image: Option<((u64, usize, Channels), Arc<Picture>)>,
    /// The mip chain's pictures at a revision.
    mips: Option<(u64, Vec<Arc<Picture>>)>,
    /// The bitmap's images for the strip, read for the open map's tag,
    /// and their thumbnails as they are decoded.
    strip: Option<(map::TagId, Result<Vec<StripImage>, String>)>,
    thumbs: Vec<Option<Arc<Picture>>>,
    /// The strip's picked image.
    picked: usize,
    /// The zoom was set by hand: otherwise the image keeps its open zoom
    /// (or its fit, after **Fit**) as the pane resizes.
    manual_zoom: bool,
    /// **Fit** was asked: the image fills the room, a small one too.
    fit: bool,
    /// The **In use** picker's search.
    find: String,
}

fn to_f32(c: [u8; 4]) -> [f32; 4] {
    c.map(|v| f32::from(v) / 255.0)
}

fn to_u8(c: [f32; 4]) -> [u8; 4] {
    c.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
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
    if app.pixels.tag.as_deref() != Some(want.as_str())
        && let Err(e) = app.pixels_open(&want, None)
    {
        states::failed(ui, "Could not open the bitmap", &e);
        return;
    }
    if st.viewed.as_deref() != Some(want.as_str()) {
        st.viewed = Some(want.clone());
        app.bitmap_preview.recall(&want);
        st.manual_zoom = false;
        st.fit = false;
        st.find.clear();
        st.image = None;
        st.mips = None;
        st.strip = None;
        st.thumbs.clear();
        st.picked = 0;
    }
    if app.pixels.doc.is_none() {
        empty(ui, app, &want);
        return;
    }
    // The panes start on a row of their own, so they get the whole width.
    tools(ui, app);
    strip(ui, app, gpu, st);
    let gap = ui.clone_style().item_spacing()[0];
    let panes = layout(ui.content_region_avail(), gap);
    theme::fixed_pane(ui, "##px-left", panes.image, || canvas(ui, app, gpu, st));
    if panes.beside {
        ui.same_line();
    }
    theme::inset_pane(ui, "##px-right", panes.in_use, || in_use(ui, app, gpu, st));
    layers(ui, app);
    image(ui, app, gpu, st);
    file(ui, app);
    if !app.pixels.status.is_empty() {
        ui.text_disabled(&app.pixels.status);
    }
    // Room under the last fold, so the status row never cuts it.
    ui.dummy([0.0, 12.0]);
}

/// A strip thumbnail's height, points, and the pixel edge it is shrunk to.
const STRIP: f32 = 48.0;
const STRIP_PX: u32 = 96;

/// The bitmap's images as a strip of thumbnails, each with its index, size
/// and format (`StripImage::caption`); a pick selects `images[n]` in Tag data
/// and Bytes. Shown for a bitmap of the open map with more than one image.
/// One thumbnail is decoded a frame, so a bitmap of 59 images never stalls.
fn strip(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut PixelsUi) {
    let Some((id, _)) = app.pixels.live else {
        return;
    };
    if st.strip.as_ref().is_none_or(|(t, _)| *t != id) {
        let read = app.tag_media(id).map(|m| strip_of(&m));
        st.thumbs = vec![None; read.as_ref().map_or(0, Vec::len)];
        st.pictures.forget(gpu, "pixels-strip-");
        st.strip = Some((id, read));
    }
    let Some((_, Ok(images))) = &st.strip else {
        return;
    };
    if images.len() < 2 {
        return;
    }
    let images = images.clone();
    if let Some(k) = st.thumbs.iter().position(Option::is_none) {
        // A thumbnail that cannot be read is a blank cell, not a stall.
        let blank = || Picture { width: 1, height: 1, rgba: vec![0; 4] };
        let pic = app.bitmap_picture(id, k).map(|p| crate::app::assets::shrink(&p, STRIP_PX)).unwrap_or_else(|_| blank());
        st.thumbs[k] = Some(Arc::new(pic));
        crate::perf::keep_drawing("pixels image strip");
    }
    controls::readout(ui, &format!("{} images", images.len()), None);
    let line = ui.text_line_height_with_spacing();
    let bar = ui.clone_style().scrollbar_size();
    let mut picked = None;
    let flags = dear_imgui_rs::WindowFlags::HORIZONTAL_SCROLLBAR;
    crate::theme::scroll_region(ui, "##px-strip", [0.0, STRIP + line + bar + 8.0], flags, dear_imgui_rs::ChildFlags::NONE, "the image strip, which scrolls sideways", || {
            for (k, image) in images.iter().enumerate() {
                if k > 0 {
                    ui.same_line();
                }
                let w = (STRIP * image.width as f32 / image.height.max(1) as f32).clamp(16.0, STRIP * 2.0);
                let caption = image.caption();
                let cell = w.max(ui.calc_text_size(&caption)[0]);
                let at = ui.cursor_screen_pos();
                if ui.invisible_button(format!("##px-strip-{k}"), [cell, STRIP + line]) {
                    picked = Some(k);
                }
                ui.set_item_tooltip(format!("Image {}: {} x {}, {}", k, image.width, image.height, image.format));
                let dl = ui.get_window_draw_list();
                let x = at[0] + ((cell - w) * 0.5).round();
                if let Some(Some(pic)) = st.thumbs.get(k)
                    && let Some(tex) = st.pictures.picture(gpu, &format!("pixels-strip-{k}"), pic)
                {
                    dl.add_image_rounded(tex, [x, at[1]], [x + w, at[1] + STRIP], [0.0, 0.0], [1.0, 1.0], theme::IMAGE, theme::container_r(0.0), dear_imgui_rs::DrawFlags::ROUND_ALL);
                }
                let on = st.picked == k;
                dl.add_rect([x, at[1]], [x + w, at[1] + STRIP], if on { theme::ACCENT } else { theme::HAIRLINE })
                    .thickness(if on { 2.0 } else { 1.0 })
                    .build();
                dl.add_text([at[0], at[1] + STRIP + 2.0], if on { theme::TEXT } else { theme::DIM }, &caption);
            }
        });
    if let Some(k) = picked {
        st.picked = k;
        app.dispatch(Action::Navigate(crate::app::NavAction::Go {
            tag: id,
            path: Some(image_path(k)),
            element: None,
        }));
    }
}

/// No image yet: import one.
fn empty(ui: &Ui, app: &mut App, tag: &str) {
    states::empty(
        ui,
        "This bitmap is not in the open scenario or the package: import a PNG",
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
    let label = if as_layer {
        "As layer##px-import-layer"
    } else {
        "Import PNG##px-import"
    };
    if crate::theme::ButtonKind::Secondary.draw(ui, label) && !app.pixels.path.is_empty() {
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

fn tools(ui: &Ui, app: &mut App) {
    // One tool strip: pen, undo and redo, then the brush as bars and a
    // swatch.
    for (i, pen) in Pen::ALL.iter().enumerate() {
        if i > 0 {
            ui.same_line();
        }
        if controls::named_tool(
            ui,
            pen.label(),
            &format!("px-pen-{i}"),
            app.pixels.pen == *pen,
        ) {
            app.pixels.pen = *pen;
        }
    }
    let can = |app: &App| {
        app.pixels
            .doc
            .as_ref()
            .map(|d| (d.undo_len() > 0, d.redo_len() > 0))
            .unwrap_or_default()
    };
    let (undo, redo) = can(app);
    ui.same_line();
    {
        let _d = theme::off_if(ui, !undo, "Nothing to undo");
        if theme::icon_button(ui, theme::icon::UNDO, "px-undo", "Undo", false) {
            app.pixels.status = app.pixels_undo(false).err().unwrap_or_default();
        }
    }
    ui.same_line();
    {
        let _d = theme::off_if(ui, !redo, "Nothing to redo");
        if theme::icon_button(ui, theme::icon::REDO, "px-redo", "Redo", false) {
            app.pixels.status = app.pixels_undo(true).err().unwrap_or_default();
        }
    }
    let b = &mut app.pixels.brush;
    ui.same_line();
    // The brush takes a second row when the first has no room for it.
    // The bars are the shared value bar, `control_h` high as the pen
    // buttons are, each with its number in a well the fill never runs
    // under.
    let swatch = theme::control_h();
    let gap = theme::space().item_spacing[0];
    let brush_width = if app.pixels.pen == Pen::Fill {
        TOLERANCE_W + gap + swatch
    } else {
        2.0 * BRUSH_W + 2.0 * gap + swatch
    };
    if ui.content_region_avail()[0] < brush_width {
        ui.new_line();
    }
    if app.pixels.pen == Pen::Fill {
        let mut t = u32::from(app.pixels.tolerance);
        if controls::count_bar(ui, "px-tol", "Tolerance", &mut t, 0, 255, TOLERANCE_W) {
            app.pixels.tolerance = t.min(255) as u8;
        }
    } else {
        let size = theme::ValueBar { label: "Size", lo: 1.0, hi: 128.0, decimals: 0, unit: "px" };
        controls::value_bar(ui, "px-size", &mut b.size, BRUSH_W, size);
        ui.same_line();
        let hardness = theme::ValueBar { label: "Hardness", lo: 0.0, hi: 1.0, decimals: 2, unit: "" };
        controls::value_bar(ui, "px-hard", &mut b.hardness, BRUSH_W, hardness);
        b.size = b.size.clamp(1.0, 128.0);
        b.hardness = b.hardness.clamp(0.0, 1.0);
    }
    // The colour is one swatch that opens the picker.
    let mut c = to_f32(b.color);
    ui.same_line();
    if ui
        .color_button_config("Colour##px-colour", c)
        .size([swatch, swatch])
        .build()
    {
        crate::ui::controls::open_popup_below(ui, "##px-colour-popup");
    }
    if let Some(_popup) = crate::ui::controls::begin_popup_below(ui, "##px-colour-popup")
        && ui.color_picker4("##px-colour-picker", &mut c)
    {
        b.color = to_u8(c);
    }
}

/// The image at its zoom: the texels, the UV wires, the pen's pointer.
fn canvas(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut PixelsUi) {
    if app.pixels.doc.is_none() {
        return;
    }
    // The view row: Fit and 1:1, the channels, the UV wires, the scale.
    if controls::ghost(ui, "Fit", "px-zoom-fit") {
        st.manual_zoom = false;
        st.fit = true;
    }
    ui.same_line();
    if controls::ghost(ui, "1:1", "px-zoom-1") {
        app.pixels.zoom = 1.0;
        st.manual_zoom = true;
    }
    ui.same_line();
    let labels: Vec<&str> = Channels::ALL.iter().map(|c| c.label()).collect();
    let at = Channels::ALL
        .iter()
        .position(|c| *c == st.channels)
        .unwrap_or(0);
    if let Some(i) = controls::segmented(ui, &labels, "px-channels", at) {
        st.channels = Channels::ALL[i];
    }
    ui.same_line();
    controls::toggle(ui, "UV wires", "px-wires", &mut app.pixels.show_wires);
    ui.same_line();
    ui.text_disabled(format!(
        "{:.0}%{}",
        app.pixels.zoom * 100.0,
        if st.manual_zoom || app.pixels.zoom == 1.0 { "" } else { " fit" }
    ));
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
    // The picture sits centred in a well (`INPUT`) that fills the room; a
    // zoom past the well grows it.
    let room = ui.content_region_avail();
    if !st.manual_zoom {
        app.pixels.zoom = if st.fit { fit_zoom(room, w, h) } else { open_zoom(room, w, h) };
    }
    let zoom = app.pixels.zoom;
    let size = [w as f32 * zoom, h as f32 * zoom];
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
        st.manual_zoom = true;
    }
    let dl = ui.get_window_draw_list();
    dl.add_rect(
        well_origin,
        [well_origin[0] + well[0], well_origin[1] + well[1]],
        theme::INPUT,
    )
    .rounding(theme::control_r(6.0))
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

/// The mode's tooltip: what it draws and what it leaves out.
fn mode_tip(mode: Mode) -> String {
    let what = match mode {
        Mode::Mapping => "Mapping: where the bitmap lands, its colour on every face that uses it.",
        Mode::Shaded => "Shaded: the draft in the slot it fills (base, detail or bump), lit by a key light.",
    };
    let left: Vec<String> = mode.limits().iter().map(|l| format!("\u{b7} {l}")).collect();
    format!("{what}\nLeft out:\n{}\nJudge the final look in the game.", left.join("\n"))
}

/// What a subject is called.
fn subject_name(subject: &Subject, users: &[User]) -> String {
    match subject {
        Subject::Shape(s) => format!("Test {}", s.label().to_lowercase()),
        Subject::User(k) => users
            .iter()
            .find(|u| u.key() == *k)
            .map_or_else(|| k.clone(), |u| u.label().to_owned()),
    }
}

/// The user after `subject`, round to the first: the first when `subject`
/// is a shape.
fn next_user(subject: &Subject, users: &[User]) -> Option<Subject> {
    let at = match subject {
        Subject::User(k) => users.iter().position(|u| u.key() == *k),
        Subject::Shape(_) => None,
    };
    let next = at.map_or(0, |i| (i + 1) % users.len().max(1));
    users.get(next).map(|u| Subject::User(u.key()))
}

/// Whether `user` answers the picker's search.
fn matches(user: &User, find: &str) -> bool {
    let key = user.key().to_lowercase();
    find.split_whitespace()
        .all(|w| key.contains(&w.to_lowercase()))
}

/// The picker's list: the scenario's users, the other users, the test
/// shapes. Gives what was clicked.
fn picker(ui: &Ui, users: &[User], subject: &Subject, find: &mut String) -> Option<Subject> {
    ui.set_next_item_width(320.0);
    if ui.is_window_appearing() {
        ui.set_keyboard_focus_here();
    }
    ui.input_text("##px-use-find", find)
        .hint("Search users")
        .build();
    let mut pick = None;
    let height = (ui.main_viewport().work_size()[1] * 0.4).max(160.0);
    theme::fixed_pane(ui, "##px-use-list", [320.0, height], || {
        for (title, in_scenario) in [("In this scenario", true), ("Elsewhere in the map", false)] {
            let rows: Vec<(usize, &User)> = users
                .iter()
                .enumerate()
                .filter(|(_, u)| u.in_scenario == in_scenario && matches(u, find))
                .collect();
            if rows.is_empty() {
                continue;
            }
            ui.text_disabled(title);
            for (i, u) in rows {
                let group = u.key();
                let group = group.split(':').next().unwrap_or_default();
                if ui
                    .selectable_config(format!("{}  {group}##px-user-{i}", u.label()))
                    .selected(*subject == Subject::User(u.key()))
                    .build()
                {
                    pick = Some(Subject::User(u.key()));
                }
                if ui.is_item_hovered() {
                    ui.tooltip_text(format!(
                        "{} \u{b7} {} \u{b7} through {}",
                        u.key(),
                        u.model,
                        u.shaders.join(", ")
                    ));
                }
            }
        }
        ui.text_disabled("Test shapes");
        for s in Shape::ALL {
            if ui
                .selectable_config(format!("{}##px-shape-{}", s.label(), s.id()))
                .selected(*subject == Subject::Shape(s))
                .build()
            {
                pick = Some(Subject::Shape(s));
            }
        }
    });
    pick
}

/// **In use**: the bitmap on the subject, turned by a drag, with the user
/// it shows, the picker over the others, and what the picture is not.
fn in_use(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut PixelsUi) {
    let tag = app.pixels.tag.clone().unwrap_or_default();
    let users = app.bitmap_users(&tag);
    let list: &[User] = users.as_deref().unwrap_or(&[]);
    let (subject, why) = app.bitmap_preview_choice(list);
    let (role, _) = app.bitmap_role(&tag);
    let mut pick = None;
    let title = match &users {
        // The count names its scope: what draws the bitmap in the shown map.
        Ok(u) => crate::ui::tags::preview::drawn_by(u.len(), ("object or model", "objects and models"), app.shown_map_name()),
        Err(_) => "In use \u{b7} no map open".to_owned(),
    };
    controls::readout(ui, &title, Some(theme::TEXT));
    // How it draws: Mapping (fast, colour only) or Shaded (the draft in its
    // slot, lit); Rendered stays off with its reason.
    let labels: Vec<&str> = Mode::ALL.iter().map(|m| m.label()).chain(["Rendered"]).collect();
    let mut off: Vec<Option<&str>> = vec![None; Mode::ALL.len()];
    off.push(Some(RENDERED_UNAVAILABLE));
    let at = Mode::ALL.iter().position(|m| *m == app.bitmap_preview.mode).unwrap_or(0);
    if let Some(i) = controls::segmented_off(ui, &labels, &off, "px-use-mode", at)
        && let Some(m) = Mode::ALL.get(i)
    {
        app.bitmap_preview.mode = *m;
    }
    controls::readout(ui, &role.describe(), None);
    if ui.is_item_hovered() {
        ui.tooltip(|| {
            ui.text(mode_tip(app.bitmap_preview.mode));
            ui.text_colored(theme::DIM, "Slot inferred from bitmap usage or name");
        });
    }
    let name = subject_name(&subject, list);
    if controls::action(ui, &format!("{name}\u{2026}"), "px-use-pick") {
        st.find.clear();
        crate::ui::controls::open_popup_below(ui, "##px-use-picker");
    }
    if let Some(why) = &why
        && ui.is_item_hovered()
    {
        ui.tooltip_text(format!("Shown: {why}"));
    }
    if let Some(_popup) = crate::ui::controls::begin_popup_below(ui, "##px-use-picker") {
        pick = picker(ui, list, &subject, &mut st.find);
        if pick.is_some() {
            ui.close_current_popup();
        }
    }
    if list.len() > 1 {
        ui.same_line();
        if controls::ghost(ui, "Next", "px-use-next") {
            pick = next_user(&subject, list);
        }
    }

    let avail = ui.content_region_avail();
    let foot = theme::control_h() + ui.clone_style().item_spacing()[1];
    let view = [avail[0].max(64.0), (avail[1] - foot).max(120.0)];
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
        .rounding(theme::container_r(6.0))
        .filled(true)
        .build();
    match &drawn {
        Ok(shown) => {
            if let Some(id) = st.pictures.picture(gpu, "pixels-preview", &shown.picture) {
                dl.add_image_rounded(id, origin, end, [0.0, 0.0], [1.0, 1.0], theme::IMAGE, theme::container_r(0.0), dear_imgui_rs::DrawFlags::ROUND_ALL);
            }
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
    // What is shown: the share of the model the bitmap covers, and the
    // way to the object itself.
    if let Ok(shown) = &drawn {
        match &shown.subject {
            Subject::Shape(_) => controls::readout(ui, "A test shape, not a game object", None),
            Subject::User(k) => {
                controls::readout(
                    ui,
                    &format!("{} of {} triangles", shown.painted, shown.triangles),
                    None,
                );
                if let Some(u) = list.iter().find(|u| u.key() == *k) {
                    ui.same_line();
                    if controls::ghost(ui, "Open", "px-use-open") {
                        app.dispatch(Action::OpenTagBeside(u.tag));
                    }
                    if ui.is_item_hovered() {
                        ui.tooltip_text(format!(
                            "Open {} beside this bitmap (it draws the map's bitmaps, not this unsaved paint)",
                            u.key()
                        ));
                    }
                }
            }
        }
    }
    if let Some(p) = pick {
        app.bitmap_preview.pick(&tag, p);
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
        // One row: the selection fill spans the checkbox and the name.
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
            .add_text([x + 32.0, ty], theme::TEXT, label);
        ui.set_cursor_screen_pos([x + 8.0, y]);
        let mut on = *visible;
        if theme::checkbox(ui, &format!("##px-vis-{i}"), &mut on) {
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
    if controls::action(ui, "Add layer", "px-add") {
        let at = app.pixels.doc.as_mut().map(|d| d.add_layer("paint"));
        if let Some(at) = at {
            app.pixels.active = at;
        }
    }
    ui.same_line();
    let remove = app.pixels.active;
    let _d = theme::off_if(ui, remove == 0, "The base layer can't be removed");
    if controls::action(ui, "Remove layer", "px-remove") {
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
    if !theme::fold(ui, "Image##px-image", true) {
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
            dl.add_image_rounded(
                id,
                at,
                [at[0] + tw, at[1] + THUMB],
                [0.0, 0.0],
                [1.0, 1.0],
                theme::IMAGE,
                theme::container_r(0.0),
                dear_imgui_rs::DrawFlags::ROUND_ALL,
            );
        }
        let ring = if app.pixels.mip == i {
            theme::ACCENT
        } else {
            theme::HAIRLINE
        };
        dl.add_rect(at, [at[0] + tw, at[1] + THUMB], ring)
            .rounding(theme::container_r(0.0))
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
    if !theme::fold(ui, "Import and save##px-file", true) {
        return;
    }
    let tag = app.pixels.tag.clone().unwrap_or_default();
    import_row(ui, app, &tag, true);
    if crate::theme::ButtonKind::Primary.draw(ui, "Save as raw patch##px-save") {
        app.pixels.status = match app.pixels_save(None, None) {
            Ok((pkg, id)) => format!("saved: {id} in {pkg}"),
            Err(e) => e,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::{FourCC, TagId};

    fn user(name: &str, n: u32) -> User {
        User {
            tag: TagId(n),
            group: FourCC(*b"vehi"),
            name: name.to_owned(),
            mode: TagId(n),
            model: name.to_owned(),
            materials: vec![0],
            shaders: Vec::new(),
            in_scenario: false,
        }
    }

    #[test]
    fn the_image_keeps_its_width_or_takes_it_all() {
        for width in [300.0, 600.0, 727.0, 728.0, 900.0, 1400.0, 2400.0] {
            let l = layout([width, 700.0], 8.0);
            if l.beside {
                assert!(l.image[0] >= CANVAS_MIN, "{width}: {l:?}");
                assert!((USE_MIN..=USE_MAX).contains(&l.in_use[0]), "{width}: {l:?}");
                assert!(l.image[0] + l.in_use[0] + 8.0 <= width + 0.5);
            } else {
                assert_eq!(l.image[0], width);
                assert_eq!(l.in_use[0], width);
                assert!(
                    l.image[1] + l.in_use[1] + 8.0 <= 700.5,
                    "both in view: {l:?}"
                );
            }
        }
        assert!(!layout([727.0, 700.0], 8.0).beside);
        assert!(layout([728.0, 700.0], 8.0).beside);
    }

    #[test]
    fn fit_shows_the_whole_image_and_follows_the_room() {
        for room in [[500.0, 300.0], [200.0, 900.0]] {
            let z = fit_zoom(room, 256, 512);
            assert!(256.0 * z <= room[0] && 512.0 * z <= room[1], "{room:?} {z}");
        }
        assert!(fit_zoom([900.0, 900.0], 256, 256) > fit_zoom([300.0, 900.0], 256, 256));
        assert_eq!(fit_zoom([900.0, 900.0], 1, 1), 32.0);
    }

    /// An image opens at 1:1 when it fits, fitted when it does not.
    #[test]
    fn an_image_opens_at_one_to_one_when_it_fits() {
        assert_eq!(open_zoom([900.0, 900.0], 256, 256), 1.0);
        assert_eq!(open_zoom([900.0, 900.0], 1, 1), 1.0, "never blown up");
        let z = open_zoom([300.0, 900.0], 1024, 256);
        assert!(z < 1.0 && 1024.0 * z <= 300.0, "{z}");
    }

    #[test]
    fn next_cycles_the_users_and_search_takes_every_word() {
        let users = [user("a\\warthog", 1), user("b\\ghost", 2)];
        let first = Subject::User(users[0].key());
        let second = Subject::User(users[1].key());
        assert_eq!(next_user(&first, &users), Some(second.clone()));
        assert_eq!(next_user(&second, &users), Some(first.clone()));
        assert_eq!(next_user(&Subject::Shape(Shape::Cube), &users), Some(first));
        assert_eq!(next_user(&second, &[]), None);
        assert!(matches(&users[0], "Wart vehi") && !matches(&users[0], "wart ghost"));
        assert_eq!(subject_name(&second, &users), "ghost");
    }

    #[test]
    fn each_mode_says_what_it_leaves_out() {
        for m in Mode::ALL {
            let tip = mode_tip(m);
            assert!(tip.starts_with(m.label()), "{tip}");
            assert!(m.limits().iter().all(|l| tip.contains(l)));
        }
    }
}
