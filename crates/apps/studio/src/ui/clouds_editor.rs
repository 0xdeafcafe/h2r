//! The Clouds editor, the `clds` tag's own editor
//! (docs/apps/studio/clouds-editor.md): the map's cloud layer drawn in 3D
//! by the game's cloud march (`app::clouds_render`), shaped by dragging
//! it (`app::clouds_view`), its styles as tiles that show themselves
//! (`app::clouds_style`), and its softer values as bars and swatches.
//! Every edit is a tag edit through `app::clouds` (one undo step a drag,
//! live on a paired game through `edit.batch`), saved with **Save** into
//! the tag's `content/sky` source.
//!
//! It opens as a window from the Environment tool's Clouds group, the
//! inspector's Clouds panel and a click on the clouds in the viewport
//! (`EnvState::clouds_editor`), and as the **Clouds** tab of a `clds`
//! tag in Tags ([`tab`]). Both draw [`body`] with the one state.
//!
//! The layout is fixed: the styles along the top, the picture in the
//! middle with the volume's handles on it, the body and the light down
//! the right, and a line along the foot that says what the pointer is
//! over. No row is a number box: a bar's fill is its value, its number
//! shows only while it is dragged, and a double-click on it types one
//! (docs/apps/studio/design-standards.md, "Visual tools").
use std::time::Instant;

use dear_imgui_rs::{Condition, Key, MouseButton, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;
use sky_clouds::SkyClouds;

use super::controls;
use crate::app::App;
use crate::app::clouds;
use crate::app::clouds_render::{CloudPreview, SETTLE};
use crate::app::clouds_style::{self, STYLES};
use crate::app::clouds_view::{self as cv, Drag, Grab, Orbit};
use crate::theme;
use crate::viewport::Gpu;

/// The `clds` tab's id (`tag.view`'s `tab`).
pub const TAB: &str = "clouds";

/// A style tile's picture, pixels.
const THUMB: [u32; 2] = [112, 64];
/// The right-hand column's width.
const SIDE: f32 = 236.0;
/// A bar's height.
const BAR_H: f32 = 20.0;

/// The `clds` tab's row in the views table: ui/tags.rs draws [`tab`].
pub fn placeholder(_: &Ui, _: &App, _: TagId, _: &mut crate::fields::rich::ViewCx<'_, '_>, _: &mut Vec<crate::app::Action>) {}

/// One style tile's picture.
struct Tile {
    texture: wgpu::Texture,
    id: ExternalTextureId,
    /// What it was drawn of: the styled layer and the sun.
    key: Option<Vec<u8>>,
}

/// The tiles' pictures, drawn one a frame by one march.
struct Tiles {
    preview: CloudPreview,
    tiles: Vec<Tile>,
}

/// What the editor keeps between frames.
#[derive(Default)]
pub struct CloudsEditorUi {
    preview: Option<CloudPreview>,
    /// The picture registered with the UI renderer, and the targets'
    /// generation it was registered for.
    picture: Option<(ExternalTextureId, u64)>,
    /// What the picture shows, and frames drawn of it.
    drawn: Option<Vec<u8>>,
    settled: u32,
    orbit: Orbit,
    drag: Option<Drag>,
    /// A drag's first edit is made: the next ones merge into its step.
    drag_begun: bool,
    /// The bar or swatch being dragged, whose first change begins a step.
    gesture: Option<String>,
    /// The wind drifts the picture.
    playing: bool,
    seconds: f32,
    tiles: Option<Tiles>,
    said: Option<String>,
}

impl CloudsEditorUi {
    fn begin(&mut self, id: &str) -> bool {
        let begin = self.gesture.as_deref() != Some(id);
        self.gesture = Some(id.to_owned());
        begin
    }

    fn end(&mut self, ui: &Ui, id: &str) {
        if ui.is_item_deactivated() && self.gesture.as_deref() == Some(id) {
            self.gesture = None;
        }
    }
}

/// The window, while `EnvState::clouds_editor` is set.
pub fn window(ui: &Ui, app: &mut App, st: &mut CloudsEditorUi, gpu: &mut Gpu<'_>) {
    if !app.pairing.environment.clouds_editor {
        return;
    }
    let mut open = true;
    ui.window("Clouds###clouds-editor")
        .size([980.0, 660.0], Condition::FirstUseEver)
        .opened(&mut open)
        .build(|| body(ui, app, st, gpu));
    if !open {
        app.pairing.environment.clouds_editor = false;
    }
}

/// The `clds` tab of tag `tag` in Tags: the editor, when the tag is the
/// open map's (the one its edits write).
pub fn tab(ui: &Ui, app: &mut App, tag: TagId, st: &mut CloudsEditorUi, gpu: &mut Gpu<'_>) {
    let doc = clouds::find(app).ok().and_then(|t| t.doc);
    if doc != Some(tag) {
        controls::readout(ui, "This clds tag is not the open map's: the Clouds editor edits the map's own. Its fields are under All fields.", None);
        return;
    }
    if app.pairing.environment.clouds_editor {
        controls::readout(ui, "The Clouds editor is open in its window.", None);
        return;
    }
    body(ui, app, st, gpu);
}

/// The sun on the clouds now: the map's at the hour, else the layer's own.
fn sun_now(app: &mut App, layer: &SkyClouds) -> [f32; 3] {
    crate::app::sky_pick::lights(app, Instant::now()).map_or_else(|| layer.fallback_sun(), |l| l.sun)
}

/// What a picture of `layer` shows, as bytes: a new one draws again.
fn key_of(layer: &SkyClouds, sun: [f32; 3], extra: &[f32]) -> Vec<u8> {
    let mut k = sky_clouds::tag::write_root(layer);
    for v in sun.iter().chain(extra) {
        k.extend_from_slice(&v.to_le_bytes());
    }
    k
}

/// The editor.
pub fn body(ui: &Ui, app: &mut App, st: &mut CloudsEditorUi, gpu: &mut Gpu<'_>) {
    let t = match clouds::find(app) {
        Ok(t) => t,
        Err(why) => {
            controls::readout(ui, &why, None);
            return;
        }
    };
    let Some(layer) = clouds::now(app, &t).filter(|_| t.found()) else {
        // No layer: where it would live and Add clouds.
        let mut said = None;
        super::light_sky::clouds_head(ui, app, &mut said);
        if let Some(s) = said {
            st.said = Some(s);
        }
        if let Some(s) = &st.said {
            controls::readout(ui, s, None);
        }
        return;
    };
    let sun = sun_now(app, &layer);
    head(ui, app, st, &t);
    styles(ui, app, st, gpu, &layer, sun);
    let avail = ui.content_region_avail();
    let foot = ui.frame_height_with_spacing() + 4.0;
    let size = [(avail[0] - SIDE - 8.0).max(160.0), (avail[1] - foot).max(120.0)];
    let mut hint = None;
    ui.child_window("##clouds-picture-pane").size(size).build(ui, || {
        hint = picture(ui, app, st, gpu, &layer, sun, size);
    });
    ui.same_line();
    ui.child_window("##clouds-side").size([SIDE, size[1]]).build(ui, || side(ui, app, st, &layer));
    footer(ui, st, hint);
}

/// The editor inline, in the Environment tool's Clouds section
/// (docs/apps/studio/light-lens.md, "Clouds"): the same parts stacked for
/// the narrow column, the style tiles wrapping, the picture the column's
/// width with its handles, the wind's play and Undo under it, then the
/// body, the wind and the light. The section's head says where the tag
/// lives (Add and Remove) and its foot saves it, so the window's head is
/// not drawn. While the window is open the section says so.
pub fn inline(ui: &Ui, app: &mut App, st: &mut CloudsEditorUi, gpu: &mut Gpu<'_>) {
    if app.pairing.environment.clouds_editor {
        controls::readout(ui, "The Clouds editor is open in its window.", None);
        return;
    }
    let Ok(t) = clouds::find(app) else { return };
    let Some(layer) = clouds::now(app, &t).filter(|_| t.found()) else { return };
    let sun = sun_now(app, &layer);
    styles(ui, app, st, gpu, &layer, sun);
    let w = ui.content_region_avail()[0].max(160.0);
    let size = [w, (w * 0.62).clamp(160.0, 360.0)];
    let hint = picture(ui, app, st, gpu, &layer, sun, size);
    footer(ui, st, hint);
    let undo_off = app.pairing.environment.cloud_undo.is_empty().then_some("Nothing to undo");
    if controls::action_off(ui, "Undo", "clouds-inline-undo", undo_off) {
        clouds::undo(app);
    }
    ui.same_line();
    if controls::ghost(ui, "Open in a window", "clouds-inline-window") {
        clouds::open_editor(app);
    }
    side(ui, app, st, &layer);
}

/// The map, where its tag lives, Undo and Save.
fn head(ui: &Ui, app: &mut App, st: &mut CloudsEditorUi, t: &clouds::CloudTag) {
    let tag = t.doc.and_then(|id| app.tags.tag(id)).map(|e| e.name.clone());
    let source = t.item.as_ref().map(|i| i.source.clone());
    ui.text(&t.map);
    ui.same_line();
    let place = match (&tag, &source) {
        (Some(name), Some(s)) => format!("clds {name} \u{b7} {s}"),
        (Some(name), None) => format!("clds {name} \u{b7} no content/sky item gives it"),
        (None, Some(s)) => format!("{s} \u{b7} kept over the source until the map's next build"),
        (None, None) => String::new(),
    };
    controls::readout(ui, &place, None);
    if let Some(others) = t.item.as_ref().and_then(|i| i.shared(&t.map)) {
        ui.same_line();
        controls::readout(ui, &format!("\u{b7} shared with {others}"), Some(theme::WARN));
    }
    let pending = clouds::pending(app);
    // Undo and Save at the row's right end.
    ui.same_line();
    let room = ui.content_region_avail()[0];
    if room > 140.0 {
        ui.set_cursor_pos_x(ui.cursor_pos_x() + room - 140.0);
    }
    if controls::ghost(ui, "Undo", "clouds-editor-undo") && !clouds::undo(app) {
        st.said = Some("Nothing to undo".into());
    }
    ui.same_line();
    {
        let _off = ui.begin_disabled_with_cond(pending.is_err());
        if controls::action(ui, "Save", "clouds-editor-save") {
            st.said = Some(clouds::save(app).unwrap_or_else(|why| why));
        }
    }
    match &pending {
        Ok((file, fields)) => ui.set_item_tooltip(format!("Write {} into {}", fields.join(", "), file.display())),
        Err(why) => ui.set_item_tooltip(why),
    }
}

/// The style tiles, each its style drawn small with the map's light.
fn styles(ui: &Ui, app: &mut App, st: &mut CloudsEditorUi, gpu: &mut Gpu<'_>, layer: &SkyClouds, sun: [f32; 3]) {
    let tiles = st.tiles.get_or_insert_with(|| Tiles {
        preview: CloudPreview::new(gpu.device),
        tiles: Vec::new(),
    });
    if tiles.tiles.is_empty() {
        for _ in &STYLES {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("clouds style tile"),
                size: wgpu::Extent3d { width: THUMB[0], height: THUMB[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: native_render::frame_graph::targets::COLOUR_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let Ok(id) = gpu.renderer.register_external_texture(&texture.create_view(&Default::default())) else { return };
            tiles.tiles.push(Tile { texture, id, key: None });
        }
    }
    // One stale tile drawn a frame: its style over this layer's light.
    let sun_q = sun.map(|c| (c * 20.0).round() / 20.0);
    let orbit = Orbit { yaw: -2.4, pitch: 0.22, zoom: 1.5 };
    if let Some((i, styled, key)) = STYLES.iter().enumerate().find_map(|(i, s)| {
        let styled = clouds_style::styled(layer, s);
        let key = key_of(&styled, sun_q, &[]);
        (tiles.tiles[i].key.as_ref() != Some(&key)).then_some((i, styled, key))
    }) {
        let cam = cv::camera(&styled, &orbit, THUMB);
        let src = tiles.preview.draw(gpu.device, gpu.queue, &styled, sun_q, &cam, THUMB, 0.0, SETTLE);
        crate::app::clouds_render::copy(gpu.device, gpu.queue, src, &tiles.tiles[i].texture);
        tiles.tiles[i].key = Some(key);
        crate::perf::keep_drawing("clouds style tiles");
    }
    let now = clouds_style::matching(layer);
    let label_h = ui.text_line_height_with_spacing();
    for (i, s) in STYLES.iter().enumerate() {
        // The tiles wrap to the room there is (the Environment tool's
        // column takes two or three a line).
        if i > 0 {
            ui.same_line();
            if ui.content_region_avail()[0] < THUMB[0] as f32 {
                ui.new_line();
            }
        }
        let origin = ui.cursor_screen_pos();
        let w = [THUMB[0] as f32, THUMB[1] as f32 + label_h];
        let clicked = ui.invisible_button(format!("##clouds-style-{}", s.name), w);
        let hovered = ui.is_item_hovered();
        let dl = ui.get_window_draw_list();
        let pic_max = [origin[0] + w[0], origin[1] + THUMB[1] as f32];
        if let Some(t) = st.tiles.as_ref().and_then(|t| t.tiles.get(i)) {
            dl.add_image(t.id.texture_id(), origin, pic_max, [0.0, 0.0], [1.0, 1.0], [1.0; 4]);
        }
        let on = now == Some(s.name);
        let border = if on { theme::ACCENT } else if hovered { theme::BOX_HOVER } else { theme::INPUT };
        dl.add_rect(origin, pic_max, border).thickness(if on { 2.0 } else { 1.0 }).build();
        let tw = ui.calc_text_size(s.label)[0];
        dl.add_text([origin[0] + (w[0] - tw) * 0.5, pic_max[1] + 1.0], if on { theme::TEXT } else { theme::DIM }, s.label);
        drop(dl);
        ui.set_item_tooltip(s.about);
        if clicked {
            st.said = clouds_style::apply(app, s.name).err();
        }
    }
}

/// The picture with the volume and its handles over it, and the pointer's
/// drags; what the pointer is over, for the foot.
fn picture(ui: &Ui, app: &mut App, st: &mut CloudsEditorUi, gpu: &mut Gpu<'_>, layer: &SkyClouds, sun: [f32; 3], size: [f32; 2]) -> Option<Grab> {
    let px = [size[0].max(8.0) as u32, size[1].max(8.0) as u32];
    // A drag keeps the camera it started with, so the handle stays under
    // the pointer while the layer moves.
    let framed = st.drag.map_or(*layer, |d| d.start);
    let cam = cv::camera(&framed, &st.orbit, px);
    if st.playing {
        st.seconds += ui.io().delta_time();
    }
    let key = key_of(layer, sun, &[st.orbit.yaw, st.orbit.pitch, st.orbit.zoom, px[0] as f32, px[1] as f32, st.seconds, framed.altitude, framed.thickness]);
    if st.drawn.as_ref() != Some(&key) {
        st.drawn = Some(key);
        st.settled = 0;
    }
    let preview = st.preview.get_or_insert_with(|| CloudPreview::new(gpu.device));
    if st.settled < SETTLE || st.playing {
        preview.draw(gpu.device, gpu.queue, layer, sun, &cam, px, st.seconds, 1);
        st.settled += 1;
        crate::perf::keep_drawing("clouds editor");
    }
    if st.picture.is_none_or(|(_, g)| g != preview.generation)
        && let Some(texture) = preview.colour()
    {
        if let Some((old, _)) = st.picture.take() {
            let _ = gpu.renderer.unregister_external_texture(old);
        }
        if let Ok(id) = gpu.renderer.register_external_texture(&texture.create_view(&Default::default())) {
            st.picture = Some((id, preview.generation));
        }
    }

    let origin = ui.cursor_screen_pos();
    ui.invisible_button("##clouds-picture", size);
    let hovered = ui.is_item_hovered();
    let mouse = ui.io().mouse_pos();
    let uv = [((mouse[0] - origin[0]) / size[0]).clamp(0.0, 1.0), ((mouse[1] - origin[1]) / size[1]).clamp(0.0, 1.0)];
    let dl = ui.get_window_draw_list();
    let max = [origin[0] + size[0], origin[1] + size[1]];
    match st.picture {
        Some((id, _)) => dl.add_image(id.texture_id(), origin, max, [0.0, 0.0], [1.0, 1.0], [1.0; 4]),
        None => dl.add_rect(origin, max, theme::INPUT).filled(true).build(),
    }
    let at = |p: [f32; 3]| cv::project(&cam, p).map(|uv| [origin[0] + uv[0] * size[0], origin[1] + uv[1] * size[1]]);
    // The ground's grid, faint, in short pieces so a line half behind the
    // camera still draws its front.
    let line = |a: [f32; 3], b: [f32; 3], colour: [f32; 4], width: f32, pieces: usize| {
        for k in 0..pieces {
            let (s0, s1) = (k as f32 / pieces as f32, (k + 1) as f32 / pieces as f32);
            let p = |s: f32| [a[0] + (b[0] - a[0]) * s, a[1] + (b[1] - a[1]) * s, a[2] + (b[2] - a[2]) * s];
            if let (Some(x), Some(y)) = (at(p(s0)), at(p(s1))) {
                dl.add_line(x, y, colour).thickness(width).build();
            }
        }
    };
    for (a, b) in cv::grid(&framed) {
        line(a, b, [1.0, 1.0, 1.0, 0.10], 1.0, 16);
    }
    let gz = cv::Gizmo::of(layer);
    for (a, b) in gz.edges() {
        line(a, b, [1.0, 1.0, 1.0, 0.45], 1.0, 4);
    }
    let over = if let Some(d) = st.drag {
        Some(d.grab)
    } else if hovered {
        Some(cv::grab_at(&cam, layer, size, uv))
    } else {
        None
    };
    // The wind's arrow from the top's middle to its tip.
    let top = gz.handle(layer, Grab::Top);
    let tip = gz.handle(layer, Grab::Wind);
    if let (Some(a), Some(b)) = (at(top), at(tip)) {
        let colour = if over == Some(Grab::Wind) { theme::ACCENT } else { [0.95, 0.85, 0.5, 0.9] };
        dl.add_line(a, b, colour).thickness(2.0).build();
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy).max(1e-3);
        let (ux, uy) = (dx / l, dy / l);
        let head = 9.0;
        dl.add_triangle(b, [b[0] - ux * head - uy * head * 0.5, b[1] - uy * head + ux * head * 0.5], [b[0] - ux * head + uy * head * 0.5, b[1] - uy * head - ux * head * 0.5], colour)
            .filled(true)
            .build();
    }
    for h in [Grab::Top, Grab::Bottom, Grab::Extent, Grab::Stretch] {
        if let Some(p) = at(gz.handle(layer, h)) {
            let hot = over == Some(h);
            dl.add_circle(p, if hot { 7.0 } else { 5.5 }, if hot { theme::ACCENT } else { theme::TEXT }).filled(true).build();
            dl.add_circle(p, if hot { 7.0 } else { 5.5 }, [0.0, 0.0, 0.0, 0.6]).thickness(1.0).build();
        }
    }
    drop(dl);

    // Left: the handles, the volume and the sky. Right or middle: turn the
    // camera. The wheel: zoom.
    if hovered && ui.is_mouse_clicked(MouseButton::Left) {
        let grab = cv::grab_at(&cam, layer, size, uv);
        st.drag = Some(Drag { grab, start: *layer, from: uv, vertical: ui.io().key_shift() });
        st.drag_begun = false;
    }
    if let Some(d) = st.drag {
        if ui.is_mouse_down(MouseButton::Left) {
            let set = cv::drag(&cam, &d, size, uv);
            let changed = set.iter().any(|(f, v)| layer.field(f) != Some(*v));
            if changed {
                let fields: Vec<(&str, Option<f32>)> = set.iter().map(|(f, v)| (*f, Some(*v))).collect();
                let label = format!("clouds {}", grab_word(d.grab));
                match clouds::set_fields(app, &fields, &label, !st.drag_begun) {
                    Ok(_) => st.drag_begun = true,
                    Err(why) => st.said = Some(why),
                }
            }
        } else {
            st.drag = None;
        }
    }
    if hovered && (ui.is_mouse_dragging(MouseButton::Right) || ui.is_mouse_dragging(MouseButton::Middle)) {
        let [dx, dy] = ui.io().mouse_delta();
        st.orbit = st.orbit.turned(dx, dy);
    }
    let wheel = ui.io().mouse_wheel();
    if hovered && wheel != 0.0 {
        st.orbit = st.orbit.zoomed(wheel);
    }
    over
}

/// The words of an undo step a grab makes.
fn grab_word(g: Grab) -> &'static str {
    match g {
        Grab::Top => "depth",
        Grab::Bottom => "base",
        Grab::Extent => "size",
        Grab::Stretch => "stretch",
        Grab::Wind => "wind",
        Grab::Volume => "place",
        Grab::Sky => "cover",
    }
}

/// A bar of a cloud field: `labels` inside it (`"Billows|Wisps"` puts one
/// at each end), its fill the value between `lo` and `hi`. Dragging it
/// edits the tag; the number shows only while it is dragged; a
/// double-click types one.
fn bar(ui: &Ui, app: &mut App, st: &mut CloudsEditorUi, layer: &SkyClouds, field: &str, labels: &str, lo: f32, hi: f32, about: &str) {
    let Some(v) = layer.field(field) else { return };
    let id = format!("clouds-bar-{field}");
    let w = ui.content_region_avail()[0].max(60.0);
    let origin = ui.cursor_screen_pos();
    ui.invisible_button(format!("##{id}"), [w, BAR_H]);
    let active = ui.is_item_active();
    let hovered = ui.is_item_hovered();
    let mut next = None;
    if active {
        let x = ((ui.io().mouse_pos()[0] - origin[0]) / w).clamp(0.0, 1.0);
        next = Some(lo + (hi - lo) * x);
        ui.tooltip_text(format!("{:.3}", next.unwrap_or(v)));
    } else if !about.is_empty() {
        ui.set_item_tooltip(about);
    }
    let popup = format!("##{id}-exact");
    if hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
        ui.open_popup(&popup);
    }
    st.end(ui, &id);
    let dl = ui.get_window_draw_list();
    let max = [origin[0] + w, origin[1] + BAR_H];
    dl.add_rect(origin, max, theme::INPUT).rounding(3.0).filled(true).build();
    let f = if hi > lo { ((v - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 };
    let fill = [theme::ACCENT[0], theme::ACCENT[1], theme::ACCENT[2], if hovered || active { 0.55 } else { 0.4 }];
    if f > 0.0 {
        dl.add_rect(origin, [origin[0] + w * f, max[1]], fill).rounding(3.0).filled(true).build();
    }
    let border = if hovered || active { theme::BOX_HOVER } else { [1.0, 1.0, 1.0, 0.08] };
    dl.add_rect(origin, max, border).rounding(3.0).build();
    let text_y = origin[1] + (BAR_H - ui.text_line_height()) * 0.5;
    match labels.split_once('|') {
        Some((left, right)) => {
            dl.add_text([origin[0] + 6.0, text_y], theme::TEXT, left);
            let rw = ui.calc_text_size(right)[0];
            dl.add_text([max[0] - rw - 6.0, text_y], theme::TEXT, right);
        }
        None => dl.add_text([origin[0] + 6.0, text_y], theme::TEXT, labels),
    }
    drop(dl);
    if let Some(_open) = ui.begin_popup(&popup) {
        let mut x = v;
        ui.set_next_item_width(96.0);
        if ui.is_window_appearing() {
            ui.set_keyboard_focus_here();
        }
        if ui.input_float("##exact", &mut x) && x.is_finite() {
            next = Some(x.clamp(lo, hi));
        }
        if ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter) || ui.is_key_pressed(Key::Escape) {
            ui.close_current_popup();
        }
    }
    if let Some(x) = next.filter(|x| *x != v) {
        let begin = st.begin(&id);
        if let Err(why) = clouds::set_field(app, field, Some(x), begin) {
            st.said = Some(why);
        }
    }
}

/// A swatch of a colour field (`sun_tint`, `ambient`, a tone): a click
/// opens its picker; each change edits the tag's three parts at once.
fn swatch(ui: &Ui, app: &mut App, st: &mut CloudsEditorUi, layer: &SkyClouds, field: &str, label: &str, about: &str) {
    let parts = ["r", "g", "b"].map(|p| format!("{field}.{p}"));
    let Some(c) = parts.iter().map(|p| layer.field(p)).collect::<Option<Vec<f32>>>() else { return };
    let id = format!("clouds-swatch-{field}");
    let popup = format!("##{id}-pick");
    let shown = [c[0].clamp(0.0, 1.0), c[1].clamp(0.0, 1.0), c[2].clamp(0.0, 1.0), 1.0];
    ui.group(|| {
        if ui.color_button_config(format!("##{id}"), shown).size([BAR_H + 4.0, BAR_H + 4.0]).build() {
            ui.open_popup(&popup);
        }
        controls::readout(ui, label, None);
    });
    ui.set_item_tooltip(about);
    if let Some(_open) = ui.begin_popup(&popup) {
        let mut rgb = [c[0], c[1], c[2]];
        if ui.color_picker3("##picker", &mut rgb) {
            let begin = st.begin(&id);
            let set: Vec<(&str, Option<f32>)> = parts.iter().zip(rgb).map(|(p, v)| (p.as_str(), Some(v))).collect();
            if let Err(why) = clouds::set_fields(app, &set, &format!("clouds {field}"), begin) {
                st.said = Some(why);
            }
        }
        st.end(ui, &id);
    }
}

/// The body and the light, down the right.
fn side(ui: &Ui, app: &mut App, st: &mut CloudsEditorUi, layer: &SkyClouds) {
    theme::section(ui, "Body");
    bar(ui, app, st, layer, "coverage", "Cover", 0.0, 1.0, "How much of the sky is cloud; drag in empty sky on the picture too");
    if layer.opacity > 0.0 {
        bar(ui, app, st, layer, "opacity", "Opacity", 0.0, 0.95, "How opaque the fullest column is");
    } else {
        bar(ui, app, st, layer, "density", "Density", 0.002, 0.2, "How thick the cloud is inside");
    }
    bar(ui, app, st, layer, "cloud_type", "Flat|Towering", 0.0, 1.0, "Stratus sheets to cumulonimbus towers");
    bar(ui, app, st, layer, "style", "Billows|Wisps", 0.0, 1.0, "Dense billows to frayed strands");
    bar(ui, app, st, layer, "deck", "Towers|Decks", 0.0, 1.0, "Separate clouds to wide sheets with gaps");
    bar(ui, app, st, layer, "softness", "Softness", 0.1, 1.0, "A crisp rim to a soft veil");
    bar(ui, app, st, layer, "detail", "Detail", 0.0, 1.0, "How much the fine noise eats the edges");
    bar(ui, app, st, layer, "edge", "Fraying", 0.0, 1.0, "Rims and bases fraying into wisps");
    bar(ui, app, st, layer, "curl", "Curl", 0.0, 2.0, "Frayed edges swirling into strands");
    bar(ui, app, st, layer, "cirrus", "Cirrus", 0.0, 1.0, "A thin sheet of streaks high above the layer");
    theme::section(ui, "Wind");
    wind(ui, app, st, layer);
    theme::section(ui, "Light");
    swatch(ui, app, st, layer, "sun_tint", "Sun", "The sun's colour on the clouds");
    ui.same_line();
    swatch(ui, app, st, layer, "ambient", "Sky", "The sky's light on the clouds' tops");
    bar(ui, app, st, layer, "sun_strength", "Sunlight", 0.0, 4.0, "How strongly the sun lights the clouds");
    bar(ui, app, st, layer, "silver", "Silver lining", 0.0, 1.0, "The bright rim of a cloud in front of the sun");
    bar(ui, app, st, layer, "shafts", "Shafts", 0.0, 4.0, "The sun's rays through the gaps");
    theme::section(ui, "Painted tones");
    swatch(ui, app, st, layer, "shadow_tone", "Shadow", "The painted shadow tone");
    ui.same_line();
    swatch(ui, app, st, layer, "mid_tone", "Middle", "The painted middle tone");
    ui.same_line();
    swatch(ui, app, st, layer, "lit_tone", "Lit", "The painted lit tone");
    bar(ui, app, st, layer, "paint", "Lit|Painted", 0.0, 1.0, "The volumetric light graded to the painted tones");
}

/// The most wind the dial's speed takes, world units a second (the
/// fields' own range, `play::look`).
const WIND_MAX: f32 = 20.0;

/// The wind as a heading and a speed (`wind.x`, `wind.y` together): the
/// compass turns where the clouds drift to, the bar how fast; the picture's
/// wind arrow drags both.
fn wind(ui: &Ui, app: &mut App, st: &mut CloudsEditorUi, layer: &SkyClouds) {
    let [x, y] = layer.wind;
    let (heading, speed) = wind_polar(x, y);
    let mut h = heading;
    let mut v = speed;
    let turn = controls::Dial { label: "Heading", lo: 0.0, hi: 360.0, unit: "\u{b0}", decimals: 0, compass: true };
    let turned = controls::dial(ui, "clouds-wind-heading", &mut h, turn);
    ui.set_item_tooltip("Where the clouds drift to, degrees from +x");
    st.end(ui, "clouds-wind-heading");
    ui.same_line();
    let pace = controls::Dial { label: "Speed", lo: 0.0, hi: WIND_MAX, unit: "", decimals: 1, compass: false };
    let sped = controls::dial(ui, "clouds-wind-speed", &mut v, pace);
    ui.set_item_tooltip("How fast the clouds drift, world units a second");
    st.end(ui, "clouds-wind-speed");
    if turned || sped {
        let id = if turned { "clouds-wind-heading" } else { "clouds-wind-speed" };
        let [nx, ny] = wind_xy(h, v);
        let begin = st.begin(id);
        if let Err(why) = clouds::set_fields(app, &[("wind.x", Some(nx)), ("wind.y", Some(ny))], "clouds wind", begin) {
            st.said = Some(why);
        }
    }
}

/// The wind `(x, y)` as a heading (degrees from +x, 0 to 360) and a speed.
fn wind_polar(x: f32, y: f32) -> (f32, f32) {
    (y.atan2(x).to_degrees().rem_euclid(360.0), x.hypot(y))
}

/// A heading and a speed as the wind's `(x, y)`, the speed held to
/// [`WIND_MAX`].
fn wind_xy(heading: f32, speed: f32) -> [f32; 2] {
    let s = speed.clamp(0.0, WIND_MAX);
    let r = heading.to_radians();
    [s * r.cos(), s * r.sin()]
}

/// The foot: what the pointer is over, the wind's play, the view's reset
/// and the last word.
fn footer(ui: &Ui, st: &mut CloudsEditorUi, over: Option<Grab>) {
    let word = if st.playing { "Pause wind" } else { "Play wind" };
    if controls::ghost(ui, word, "clouds-editor-play") {
        st.playing = !st.playing;
        if !st.playing {
            st.seconds = 0.0;
        }
    }
    ui.same_line();
    if controls::ghost(ui, "Reset view", "clouds-editor-view") {
        st.orbit = Orbit::default();
    }
    ui.same_line();
    match (&st.said, over) {
        (Some(s), _) => controls::readout(ui, s, Some(theme::WARN)),
        (None, Some(g)) => controls::readout(ui, g.about(), None),
        (None, None) => controls::readout(ui, "Drag the clouds, their handles or the sky; right-drag to turn, the wheel to zoom", None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wind_turns_and_speeds_as_one_vector() {
        let (h, v) = wind_polar(0.0, 5.0);
        assert!((h - 90.0).abs() < 1e-4 && (v - 5.0).abs() < 1e-5);
        let (h, _) = wind_polar(-3.0, -3.0);
        assert!((h - 225.0).abs() < 1e-3, "{h}");
        let [x, y] = wind_xy(180.0, 4.0);
        assert!((x + 4.0).abs() < 1e-4 && y.abs() < 1e-4);
        let [x, y] = wind_xy(45.0, 100.0);
        assert!((x.hypot(y) - WIND_MAX).abs() < 1e-3, "held to the most");
        let (h, v) = wind_polar(wind_xy(300.0, 7.0)[0], wind_xy(300.0, 7.0)[1]);
        assert!((h - 300.0).abs() < 1e-3 && (v - 7.0).abs() < 1e-4);
    }
}
