//! The **Model** tab of `hlmt`, `mode`, `bipd`, `vehi` and `weap` tags
//! (docs/apps/studio/model-tab.md): the picture with its Camera and View
//! menus, **Model Setup** (variants and region picks), the **Animation
//! Player** and **Port animations**. The state is the app's
//! (`app::model_view`), shared with `model.setup.*`, `anim.play` and
//! `anim.port`; this file keeps only what the window alone needs (the
//! uploaded picture, text being typed, the port form).
//!
//! The tab reads and caches the model as it draws, so `ui/tags.rs` calls
//! [`draw`] with the app mutable; its [`super::rich::TAG_VIEWS`] row
//! ([`placeholder`]) only gives the tab its place in the bar.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use anim_edit::NodeMapping;
use dear_imgui_rs::{MouseButton, TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use map::{FourCC, TagId};

use super::rich::ViewCx;
use crate::App;
use crate::app::Action;
use crate::app::anim::player::{Entry, PortRequest};
use crate::app::anim::{HZ, Transport};
use crate::app::map_pack::Picture;
use crate::app::model_view::{self, Posed, Preset, Setup, SetupEdit, Shading};
use crate::theme::{self, icon};
use crate::ui::controls;
use crate::ui::map_list::MapListUi;
use crate::viewport::Gpu;

/// The tab's id (`tag.view`'s `tab`).
pub const ID: &str = "model";

/// The most animation rows the dropdown lists before asking for a search.
const LIST_CAP: usize = 400;

/// The mapping table's target column.
const MAP_COLUMN: f32 = 200.0;

/// A colour of the raster's (8-bit sRGB) for the draw list.
fn ink(c: [u8; 4]) -> [f32; 4] {
    c.map(|v| f32::from(v) / 255.0)
}

/// The tab's row in the views table: the drawing is [`draw`]'s.
pub fn placeholder(_: &Ui, _: &App, _: TagId, _: &mut ViewCx<'_, '_>, _: &mut Vec<Action>) {}

/// The picture uploaded, and what it was drawn from.
enum Texture {
    Gpu { id: ExternalTextureId, _texture: wgpu::Texture },
    Cpu(Arc<Picture>),
}

/// One drawn picture: the overlays in 0..1 picture coordinates.
struct Drawn {
    texture: Texture,
    bones: Vec<([f32; 2], [f32; 2])>,
    joints: Vec<[f32; 2]>,
    markers: Vec<(String, [f32; 2])>,
    vertices: usize,
    triangles: usize,
    notes: Vec<String>,
}

/// The port form (docs/apps/studio/model-tab.md, "Porting").
#[derive(Default)]
struct PortForm {
    open: bool,
    from: Option<TagId>,
    /// The source graph's animation names, read once per graph.
    names: Option<(TagId, Result<Vec<String>, String>)>,
    picked: BTreeSet<String>,
    filter: String,
    /// One picked clip's new name (the label rename); empty keeps it.
    rename: String,
    /// Mapping rows the user set: source node to target node or none.
    map: BTreeMap<usize, Option<usize>>,
    /// The last port's node table: rows and the target's node names.
    table: Option<(Vec<(usize, String, Option<usize>)>, Vec<String>)>,
    said: Option<Result<String, String>>,
}

/// The window's own state of the tab.
#[derive(Default)]
pub struct ModelUi {
    shown: Option<(String, Result<Drawn, String>)>,
    map: Option<String>,
    forms: std::collections::HashMap<TagId, ModelForm>,
}

#[derive(Default)]
struct ModelForm {
    target_graph: Option<TagId>,
    search: String,
    new_name: String,
    rename: String,
    said: Option<Result<String, String>>,
    port: PortForm,
}

impl ModelUi {
    fn form(&mut self, map: Option<&str>, tag: TagId, graph: Option<TagId>) -> &mut ModelForm {
        if self.map.as_deref() != map {
            self.map = map.map(str::to_owned);
            self.forms.clear();
        }
        let form = self.forms.entry(tag).or_default();
        if form.target_graph != graph {
            form.port = PortForm::default();
            form.target_graph = graph;
        }
        form
    }

    fn forget(&mut self, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        if let Some((_, Ok(drawn))) = self.shown.take() {
            match drawn.texture {
                Texture::Gpu { id, .. } => {
                    let _ = gpu.renderer.unregister_external_texture(id);
                }
                Texture::Cpu(_) => pictures.forget(gpu, "model-view"),
            }
        }
    }
}

/// The tab: picture, setup, player and port.
pub fn draw(ui: &Ui, app: &mut App, tag: TagId, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, st: &mut ModelUi) {
    app.model_view.state_for(tag);
    let setup = match app.model_setup(tag) {
        Ok(s) => s,
        Err(e) => {
            crate::ui::states::failed(ui, "The model could not be read", e);
            return;
        }
    };
    let animations = app.model_view_animations(tag);
    let frames = {
        let state = &app.model_view.state;
        state
            .animation
            .as_deref()
            .and_then(|n| animations.as_ref().ok()?.iter().find(|e| e.name == n))
            .map_or(1, |e| e.frames.max(1))
    };
    app.model_view.state.transport.advance(ui.io().delta_time(), frames);

    theme::panel_body(ui, "##model-tab", || {
        view_bar(ui, app, st);
        picture(ui, app, tag, gpu, pictures, st);
        let st = st.form(app.shown_map_name(), tag, setup.target.graph);
        theme::section(ui, "Model Setup");
        model_setup(ui, app, tag, &setup, st);
        theme::section(ui, "Animation Player");
        match &animations {
            Ok(list) if list.is_empty() => ui.text_disabled("The model names no animation graph."),
            Ok(list) => player(ui, app, tag, list, frames, st),
            Err(e) => crate::ui::states::failed(ui, "The animations could not be read", e),
        }
        for note in app.model_view_chain_notes(tag) {
            ui.text_disabled(note);
        }
        if let Some(graph) = setup.target.graph {
            port(ui, app, graph, st);
        }
    });
}

/// Camera and View, the counts at the right end.
fn view_bar(ui: &Ui, app: &mut App, st: &ModelUi) {
    let state = &mut app.model_view.state;
    if let Some(_menu) = controls::menu(ui, "Camera", "model-camera", "Where the model is seen from") {
        for p in Preset::ALL {
            if ui.selectable_config(format!("{}##model-preset-{}", p.label(), p.id())).build() {
                state.orbit = p.into();
            }
        }
        ui.separator();
        if ui.selectable_config("Frame the model##model-frame").build() {
            state.orbit.zoom = 1.0;
        }
    }
    ui.same_line();
    if let Some(_menu) = controls::menu(ui, "View", "model-view", "How the model is drawn") {
        for s in Shading::ALL {
            if ui
                .selectable_config(format!("{}##model-shading-{}", s.label(), s.id()))
                .selected(state.shading == s)
                .build()
            {
                state.shading = s;
            }
        }
        ui.separator();
        theme::checkbox(ui, "Bones##model-bones", &mut state.bones);
        theme::checkbox(ui, "Markers##model-markers", &mut state.markers);
    }
    if let Some((_, Ok(d))) = &st.shown {
        let counts = format!("{} vertices · {} triangles", thousands(d.vertices), thousands(d.triangles));
        let w = ui.calc_text_size(&counts)[0];
        ui.same_line();
        let room = ui.content_region_avail()[0] - w;
        if room > 0.0 {
            ui.set_cursor_pos([ui.cursor_pos()[0] + room, ui.cursor_pos()[1]]);
        }
        ui.align_text_to_frame_padding();
        ui.text_disabled(counts);
    }
}

fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The model posed for a well `view` points wide and high, drawn again only
/// when anything it shows changes.
fn redraw(ui: &Ui, app: &mut App, tag: TagId, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, st: &mut ModelUi, view: [f32; 2]) {
    let scale = ui.io().display_framebuffer_scale();
    let size = [0, 1].map(|i| (view[i] * scale[i]).round().max(1.0) as u32);
    let state = app.model_view.state.clone();
    let lit = app.lit();
    let key = format!(
        "{tag:?}|{}|{}|{lit}|{:?}|{:?}|{:?}|{:?}|{}|{:?}|{:?}|{}|{}|{}|{size:?}",
        app.shown_tags().rev(),
        app.model_view_revision(),
        state.variant,
        state.overrides,
        state.animation,
        state.overlay,
        state.transport.frame.to_bits(),
        state.shading,
        state.orbit,
        state.root_motion,
        state.bones,
        state.markers,
    );
    if st.shown.as_ref().map(|(k, _)| k) != Some(&key) {
        st.forget(gpu, pictures);
        let drawn = app.model_view_pose(tag).map(|posed| render(gpu, &posed, &state, size, lit));
        st.shown = Some((key, drawn));
    }
}

/// The picture of `drawn`, uploaded.
fn uploaded(drawn: &Drawn, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) -> Option<TextureId> {
    match &drawn.texture {
        Texture::Gpu { id, .. } => Some(id.texture_id()),
        Texture::Cpu(pic) => pictures.picture(gpu, "model-view", pic),
    }
}

/// The model as the Tag screen's Preview pane shows it ([`look`]).
pub(crate) struct Look {
    pub(crate) picture: TextureId,
    pub(crate) triangles: usize,
}

/// The picture of `tag`'s model in the pose and the variant picked for it,
/// `view` points wide and high, or why there is none.
pub(crate) fn look(
    ui: &Ui, app: &mut App, tag: TagId, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, st: &mut ModelUi, view: [f32; 2],
) -> Result<Look, String> {
    redraw(ui, app, tag, gpu, pictures, st, view);
    match &st.shown {
        Some((_, Ok(drawn))) => {
            let picture = uploaded(drawn, gpu, pictures).ok_or("The picture did not upload")?;
            Ok(Look { picture, triangles: drawn.triangles })
        }
        Some((_, Err(why))) => Err(why.clone()),
        None => Err("There is no picture of it".to_owned()),
    }
}

/// Look at the model from `by` further round and up, `nearer` times as near.
pub(crate) fn turn(app: &mut App, by: [f32; 2], nearer: f32) {
    let orbit = &mut app.model_view.state.orbit;
    orbit.yaw -= by[0];
    orbit.pitch = (orbit.pitch + by[1]).clamp(-1.5, 1.5);
    orbit.zoom = (orbit.zoom / nearer.max(0.01)).clamp(0.05, 20.0);
}

/// The picture's well: orbit with a drag, zoom with the wheel.
fn picture(ui: &Ui, app: &mut App, tag: TagId, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, st: &mut ModelUi) {
    let avail = ui.content_region_avail();
    let view = [avail[0].max(64.0), (avail[0] * 0.66).clamp(240.0, 520.0)];
    redraw(ui, app, tag, gpu, pictures, st, view);
    let origin = ui.cursor_screen_pos();
    ui.invisible_button("##model-well", view);
    let hovered = ui.is_item_hovered();
    let active = ui.is_item_active();
    let dl = ui.get_window_draw_list();
    dl.add_rect(origin, [origin[0] + view[0], origin[1] + view[1]], theme::WELL).rounding(theme::CONTAINER_R).filled(true).build();
    let Some((_, drawn)) = &st.shown else { return };
    let drawn = match drawn {
        Ok(d) => d,
        Err(e) => {
            dl.add_text([origin[0] + 10.0, origin[1] + 10.0], theme::DIM, format!("Not drawn: {e}"));
            return;
        }
    };
    if let Some(id) = uploaded(drawn, gpu, pictures) {
        dl.add_image_rounded(id, origin, [origin[0] + view[0], origin[1] + view[1]], [0.0, 0.0], [1.0, 1.0], [1.0; 4], theme::CONTAINER_R, dear_imgui_rs::DrawFlags::ROUND_ALL);
    }
    let at = |uv: [f32; 2]| [origin[0] + uv[0] * view[0], origin[1] + uv[1] * view[1]];
    let bone = ink(model_view::raster::BONE);
    let marker = ink(model_view::raster::MARKER);
    for (a, b) in &drawn.bones {
        dl.add_line(at(*a), at(*b), bone).thickness(1.5).build();
    }
    for j in &drawn.joints {
        dl.add_circle(at(*j), 2.5, bone).filled(true).build();
    }
    let mouse = ui.io().mouse_pos();
    let mut near: Option<(&str, f32)> = None;
    for (name, m) in &drawn.markers {
        let p = at(*m);
        dl.add_circle(p, 3.5, marker).filled(true).build();
        let d = (p[0] - mouse[0]).hypot(p[1] - mouse[1]);
        if d < 8.0 && near.is_none_or(|(_, best)| d < best) {
            near = Some((name, d));
        }
    }
    for (i, note) in drawn.notes.iter().enumerate() {
        dl.add_text([origin[0] + 8.0, origin[1] + 8.0 + i as f32 * 16.0], theme::DIM, note);
    }
    drop(dl);
    if hovered && let Some((name, _)) = near {
        ui.tooltip_text(name);
    }
    // Orbit: a left drag; zoom: the wheel over the well.
    let dragged = active && ui.is_mouse_dragging(MouseButton::Left);
    let by = if dragged { ui.io().mouse_delta().map(|d| d * 0.01) } else { [0.0; 2] };
    let wheel = if hovered { ui.io().mouse_wheel() } else { 0.0 };
    turn(app, by, 1.1f32.powf(wheel));
}

/// The posed model drawn for the well: Textured on the GPU, Shaded and
/// Wireframe on the CPU (`model_view::raster`).
fn render(gpu: &mut Gpu<'_>, posed: &Posed, state: &model_view::ViewState, size: [u32; 2], lit: bool) -> Drawn {
    let camera = model_view::camera_for(posed, &state.orbit, size);
    let aspect = size[0] as f32 / size[1].max(1) as f32;
    let mut notes = posed.notes.clone();
    let texture = match state.shading {
        Shading::Textured => {
            let texture = model_view::textured(gpu.device, gpu.queue, posed, &camera, size, lit);
            let view = texture.create_view(&Default::default());
            match gpu.renderer.register_external_texture(&view) {
                Ok(id) => Texture::Gpu { id, _texture: texture },
                Err(_) => {
                    notes.push("the textured picture did not upload: drawn shaded".into());
                    cpu(model_view::shaded(posed, &camera, size, false))
                }
            }
        }
        Shading::Shaded => cpu(model_view::shaded(posed, &camera, size, false)),
        Shading::Wireframe => cpu(model_view::shaded(posed, &camera, size, true)),
    };
    Drawn {
        texture,
        bones: if state.bones { model_view::bones(posed, &camera, aspect) } else { Vec::new() },
        joints: if state.bones { model_view::joints(posed, &camera, aspect) } else { Vec::new() },
        markers: if state.markers { model_view::marker_points(posed, &camera, aspect) } else { Vec::new() },
        vertices: posed.piece.model.model.vertices.len(),
        triangles: posed.piece.triangles(),
        notes,
    }
}

fn cpu(canvas: model_view::raster::Canvas) -> Texture {
    Texture::Cpu(Arc::new(Picture {
        width: canvas.width,
        height: canvas.height,
        rgba: canvas.rgba,
    }))
}

/// Applies a setup change and keeps what it said for the line below.
fn edit(app: &mut App, tag: TagId, st: &mut ModelForm, e: SetupEdit) {
    st.said = Some(app.model_setup_edit(tag, e));
}

fn model_setup(ui: &Ui, app: &mut App, tag: TagId, setup: &Setup, st: &mut ModelForm) {
    if setup.variants.is_empty() {
        ui.text_disabled(if setup.target.hlmt.is_some() {
            "The model has no variant: each region draws its first permutation."
        } else {
            "A render model alone has no variants."
        });
    } else {
        let shown = setup.variant.unwrap_or(0);
        let name = |i: usize| {
            let v = &setup.variants[i];
            let n = if v.name.is_empty() { "(unnamed)" } else { v.name.as_str() };
            format!("{i}. {n} ({})", v.regions.len())
        };
        ui.align_text_to_frame_padding();
        ui.text_disabled("Variant");
        ui.same_line();
        if let Some(_c) = theme::combo(ui, "##model-variant", &name(shown), 220.0) {
            for i in 0..setup.variants.len() {
                if controls::option_row(ui, format!("{}##model-variant-{i}", name(i)), i == shown) {
                    edit(app, tag, st, SetupEdit::Select(Some(i)));
                }
            }
        }
        ui.same_line();
        let edited = setup.regions.iter().any(|r| r.overridden);
        if controls::ghost(ui, &format!("{} Save", icon::SAVE), "model-variant-save") {
            edit(app, tag, st, SetupEdit::Save { index: shown });
        }
        if ui.is_item_hovered() {
            ui.tooltip_text(if edited {
                "Write the picks into this variant. Regions you did not pick keep their choices"
            } else {
                "Nothing is picked over this variant"
            });
        }
        ui.same_line();
        if controls::ghost(ui, &format!("{} Delete", icon::TRASH), "model-variant-delete") {
            edit(app, tag, st, SetupEdit::Delete { index: shown });
        }
        ui.same_line();
        if controls::ghost(ui, &format!("{} Reset", icon::UNDO), "model-variant-reset") {
            edit(app, tag, st, SetupEdit::Reset);
        }
        if ui.is_item_hovered() {
            ui.tooltip_text("Drop the picks: the variant's permutations again");
        }
        ui.same_line();
        if let Some(_m) = controls::menu(ui, "More", "model-variant-more", "New, Copy and Rename") {
            ui.text_disabled("New variant with these picks");
            ui.set_next_item_width(200.0);
            ui.input_text("##model-new-name", &mut st.new_name).hint("name").build();
            ui.same_line();
            if controls::action(ui, "New", "model-variant-new") {
                let name = std::mem::take(&mut st.new_name);
                edit(app, tag, st, SetupEdit::New { name });
            }
            ui.same_line();
            if controls::action(ui, "Copy", "model-variant-copy") {
                let name = std::mem::take(&mut st.new_name);
                edit(app, tag, st, SetupEdit::Copy { index: shown, name });
            }
            if ui.is_item_hovered() {
                ui.tooltip_text("Copy this variant with every choice, chance and damage state");
            }
            ui.separator();
            ui.text_disabled("Rename this variant");
            ui.set_next_item_width(200.0);
            ui.input_text("##model-rename", &mut st.rename).hint(&setup.variants[shown].name).build();
            ui.same_line();
            if controls::action(ui, "Rename", "model-variant-rename") {
                let name = std::mem::take(&mut st.rename);
                edit(app, tag, st, SetupEdit::Rename { index: shown, name });
            }
        }
    }
    // One row a region: shown, then its permutations as chips.
    for row in &setup.regions {
        let mut visible = row.picked.is_some();
        if theme::checkbox(ui, &format!("##model-region-{}", row.name), &mut visible) {
            edit(app, tag, st, SetupEdit::Show { region: row.name.clone(), visible });
        }
        ui.same_line();
        ui.align_text_to_frame_padding();
        if row.overridden {
            ui.text(&row.name);
        } else {
            ui.text_disabled(&row.name);
        }
        ui.same_line_with_pos(160.0);
        for (i, perm) in row.permutations.iter().enumerate() {
            if i > 0 {
                ui.same_line();
            }
            let on = row.picked.as_deref() == Some(perm.as_str());
            let mark = (row.variant.as_deref() == Some(perm.as_str()) && !on).then_some((icon::EYE, theme::DIM));
            if controls::filter_chip(ui, mark, perm, &format!("model-chip-{}-{perm}", row.name), on) {
                edit(app, tag, st, SetupEdit::Pick { region: row.name.clone(), permutation: Some(perm.clone()) });
            }
        }
    }
    said(ui, &st.said);
}

fn said(ui: &Ui, said: &Option<Result<String, String>>) {
    match said {
        Some(Ok(s)) => ui.text_disabled(s),
        Some(Err(e)) => crate::ui::message::line(ui, "model_view-1", e, theme::ERROR),
        None => {}
    }
}

/// The player: the animation dropdown, the transport and the scrub bar.
fn player(ui: &Ui, app: &mut App, tag: TagId, list: &[Entry], frames: usize, st: &mut ModelForm) {
    let state = &mut app.model_view.state;
    let current = state.animation.clone().unwrap_or_else(|| "Rest pose".into());
    let preview = format!("{current}  ({})", list.len());
    let width = (ui.content_region_avail()[0] - 8.0).clamp(160.0, 520.0);
    if let Some(_c) = theme::combo(ui, "##model-animation", &preview, width) {
        theme::search(ui, "model-anim-search", "Search animations", &mut st.search, width - 20.0);
        if controls::option_row(ui, "Rest pose##model-rest", state.animation.is_none()) {
            state.animation = None;
            state.transport = Transport { looping: state.transport.looping, ..Transport::default() };
        }
        // Grouped by mode then class, labels under them.
        let needle = st.search.to_lowercase();
        let mut groups: BTreeMap<(String, String), Vec<&Entry>> = BTreeMap::new();
        for e in list.iter().filter(|e| needle.is_empty() || e.name.to_lowercase().contains(&needle)) {
            let (mode, class, _) = e.groups();
            groups.entry((mode.to_owned(), class.to_owned())).or_default().push(e);
        }
        let mut shown = 0;
        'groups: for ((mode, class), rows) in &groups {
            ui.text_disabled(format!("{mode} · {class}"));
            for e in rows {
                if shown == LIST_CAP {
                    ui.text_disabled("More: search to narrow the list");
                    break 'groups;
                }
                shown += 1;
                let (_, _, label) = e.groups();
                let from = if e.inherited { format!("  · {}", e.graph_name) } else { String::new() };
                let text = format!("    {label}  {} f · {}{from}##model-anim-{}", e.frames, e.kind, e.name);
                if controls::option_row(ui, text, state.animation.as_deref() == Some(e.name.as_str())) {
                    state.animation = Some(e.name.clone());
                    state.transport.frame = 0.0;
                }
            }
        }
    }
    let state = &mut app.model_view.state;
    let t = &mut state.transport;
    let playing = t.playing;
    if theme::icon_button(ui, icon::PLAY, "model-play", if playing { "Pause" } else { "Play" }, playing) && state.animation.is_some() {
        t.toggle(frames);
    }
    ui.same_line();
    if theme::icon_button(ui, icon::STOP, "model-stop", "Stop: back to the first frame", false) {
        t.scrub(0.0, frames);
    }
    ui.same_line();
    if theme::icon_button(ui, icon::SKIP_BACK, "model-step-back", "Step back one frame", false) {
        t.step(-1, frames);
    }
    ui.same_line();
    if theme::icon_button(ui, icon::SKIP_FORWARD, "model-step-on", "Step on one frame", false) {
        t.step(1, frames);
    }
    ui.same_line();
    theme::checkbox(ui, "Loop##model-loop", &mut t.looping);
    ui.same_line();
    theme::checkbox(ui, "Root motion##model-root", &mut state.root_motion);
    if ui.is_item_hovered() {
        ui.tooltip_text("Off holds the root nodes at their rest position");
    }
    ui.same_line();
    let t = &mut state.transport;
    if let Some(_c) = theme::combo(ui, "##model-speed", &format!("{:.2}x", t.speed), 96.0) {
        for speed in Transport::SPEEDS {
            if controls::option_row(ui, format!("{speed:.2}x##model-speed-{speed}"), t.speed == speed) {
                t.speed = speed;
            }
        }
    }
    let last = frames.saturating_sub(1);
    let caption = format!("frame {} / {last} · {:.2} s", t.frame.round() as usize, t.frame / HZ);
    let caption_w = ui.calc_text_size(&caption)[0];
    let spacing = ui.clone_style().item_spacing()[0];
    if let Some(f) = scrub(ui, t.frame, last as f32, ui.content_region_avail()[0] - caption_w - spacing) {
        t.scrub(f, frames);
    }
    ui.same_line();
    ui.align_text_to_frame_padding();
    ui.text_disabled(caption);
    // An overlay over it at a weight: a second animation blended in.
    let overlays: Vec<&Entry> = list.iter().filter(|e| e.kind == "overlay").collect();
    if !overlays.is_empty() {
        ui.align_text_to_frame_padding();
        ui.text_disabled("Overlay");
        ui.same_line();
        let shown = state.overlay.as_ref().map_or("None".to_owned(), |(n, _)| n.clone());
        if let Some(_c) = theme::combo(ui, "##model-overlay", &shown, 260.0) {
            if controls::option_row(ui, "None##model-overlay-none", state.overlay.is_none()) {
                state.overlay = None;
            }
            for e in &overlays {
                let on = state.overlay.as_ref().is_some_and(|(n, _)| n == &e.name);
                if controls::option_row(ui, format!("{}##model-overlay-{}", e.name, e.name), on) {
                    state.overlay = Some((e.name.clone(), state.overlay.as_ref().map_or(1.0, |(_, w)| *w)));
                }
            }
        }
        if let Some((_, w)) = &mut state.overlay {
            ui.same_line();
            ui.set_next_item_width(140.0);
            ui.slider_config("Weight##model-overlay-weight", 0.0, 1.0).build(w);
        }
    }
    let _ = tag;
}

/// The scrub bar (the Animation window's look): the frame dragged to.
fn scrub(ui: &Ui, at: f32, last: f32, width: f32) -> Option<f32> {
    let h = theme::control_h();
    ui.invisible_button("##model-scrub", [width.max(40.0), h]);
    let [x, y] = ui.item_rect_min();
    let (x, w) = (x + 5.0, (ui.item_rect_size()[0] - 10.0).max(1.0));
    let cy = y + h * 0.5;
    let frac = if last > 0.0 { (at / last).clamp(0.0, 1.0) } else { 0.0 };
    let dl = ui.get_window_draw_list();
    dl.add_rect([x, cy - 2.0], [x + w, cy + 2.0], theme::WELL).rounding(theme::pill_r(4.0)).filled(true).build();
    dl.add_rect([x, cy - 2.0], [x + w * frac, cy + 2.0], theme::ACCENT).rounding(theme::pill_r(4.0)).filled(true).build();
    dl.add_circle([x + w * frac, cy], 5.0, theme::TEXT).filled(true).build();
    (ui.is_item_active() && last > 0.0).then(|| {
        let f = ((ui.io().mouse_pos()[0] - x) / w).clamp(0.0, 1.0);
        (f * last).round()
    })
}

/// **Port animations**: from another graph onto this model's (`to`).
fn port(ui: &Ui, app: &mut App, to: TagId, st: &mut ModelForm) {
    theme::section(ui, "Port animations");
    let f = &mut st.port;
    controls::toggle(ui, "Show", "model-port-open", &mut f.open);
    if !f.open {
        return;
    }
    let graphs: Vec<(TagId, String)> = app
        .shown_tags()
        .tags()
        .iter()
        .filter(|t| t.group == FourCC(*b"jmad"))
        .map(|t| (t.id, t.name.clone()))
        .collect();
    let from_name = f
        .from
        .and_then(|id| graphs.iter().find(|(g, _)| *g == id))
        .map_or("Pick a source graph".to_owned(), |(_, n)| n.clone());
    ui.align_text_to_frame_padding();
    ui.text_disabled("From");
    ui.same_line();
    if let Some(_c) = theme::combo(ui, "##model-port-from", &from_name, 320.0) {
        for (id, name) in &graphs {
            if controls::option_row(ui, format!("{name}##model-port-from-{}", id.0), f.from == Some(*id)) {
                f.from = Some(*id);
                f.picked.clear();
                f.map.clear();
                f.table = None;
            }
        }
    }
    let Some(from) = f.from else {
        ui.text_disabled("The clips are retargeted onto this model's skeleton: nodes match by name, and the table below changes any pair.");
        return;
    };
    if f.names.as_ref().is_none_or(|(g, _)| *g != from) {
        let names = app
            .anim_info(from)
            .map(|info| info.animations.into_iter().map(|a| a.name).collect())
            .map_err(|e| e.to_string());
        f.names = Some((from, names));
    }
    let names = match &f.names {
        Some((_, Ok(n))) => n.clone(),
        Some((_, Err(e))) => {
            crate::ui::states::failed(ui, "The source graph could not be read", e);
            return;
        }
        None => return,
    };
    theme::search(ui, "model-port-filter", "Filter clips", &mut f.filter, 260.0);
    ui.same_line();
    ui.text_disabled(format!("{} of {} picked", f.picked.len(), names.len()));
    let needle = f.filter.to_lowercase();
    let row_h = ui.text_line_height_with_spacing().max(theme::control_h());
    theme::bounded_list(ui, "##model-port-clips", 0.0, row_h, names.len(), 8, || {
        for name in names.iter().filter(|n| needle.is_empty() || n.to_lowercase().contains(&needle)).take(LIST_CAP) {
            let mut on = f.picked.contains(name);
            if theme::checkbox(ui, &format!("{name}##model-port-{name}"), &mut on) {
                if on {
                    f.picked.insert(name.clone());
                } else {
                    f.picked.remove(name);
                }
            }
        }
    });
    if f.picked.len() == 1 {
        ui.align_text_to_frame_padding();
        ui.text_disabled("New name");
        ui.same_line();
        ui.set_next_item_width(260.0);
        let first = f.picked.iter().next().cloned().unwrap_or_default();
        ui.input_text("##model-port-rename", &mut f.rename).hint(&first).build();
    }
    let package = app.edit_target();
    let mut run = None;
    if controls::ghost(ui, "Preview", "model-port-preview") {
        run = Some((true, None));
    }
    if ui.is_item_hovered() {
        ui.tooltip_text("The node table only: nothing is made");
    }
    ui.same_line();
    if controls::action(ui, "Port", "model-port-run") {
        run = Some((false, None));
    }
    if ui.is_item_hovered() {
        ui.tooltip_text("Make the clips as documents on this model's graph and play the first");
    }
    ui.same_line();
    // With no package chosen the port goes to Unsorted; nothing asks.
    let save_tip = match package.as_deref() {
        Some(p) => format!("Port and write them into {p}"),
        None => "Port and save to Unsorted".to_owned(),
    };
    if controls::action(ui, "Port to package", "model-port-save") {
        match app.save_package(None) {
            Ok(p) => run = Some((false, Some(p))),
            Err(why) => f.said = Some(Err(why)),
        }
    }
    if ui.is_item_hovered() {
        ui.tooltip_text(save_tip);
    }
    if let Some((preview, package)) = run {
        let animations: Vec<String> = f.picked.iter().cloned().collect();
        let labels: Vec<(String, String)> = match (animations.as_slice(), f.rename.trim()) {
            ([one], to) if !to.is_empty() => vec![(one.clone(), to.to_owned())],
            _ => Vec::new(),
        };
        let mapping: Vec<NodeMapping> = f.map.iter().map(|(&source, &target)| NodeMapping { source, target }).collect();
        let done = app.anim_port(PortRequest {
            from,
            to,
            animations: &animations,
            mapping: &mapping,
            labels: &labels,
            from_model: None,
            to_model: None,
            preview,
            package: package.as_deref(),
        });
        f.said = Some(match done {
            Ok(port) => {
                let t = &port.transfer;
                let rows = t
                    .report
                    .nodes
                    .iter()
                    .map(|r| (r.source, t.source[r.source].name.clone().unwrap_or_else(|| format!("node {}", r.source)), r.target))
                    .collect();
                let targets = t
                    .target
                    .iter()
                    .enumerate()
                    .map(|(i, n)| n.name.clone().unwrap_or_else(|| format!("node {i}")))
                    .collect();
                f.table = Some((rows, targets));
                // The first clip made plays on the model at once.
                if let Some(first) = port.clips.iter().find(|c| c.doc.is_some()) {
                    app.model_view.state.animation = Some(first.name.clone());
                    app.model_view.state.transport.frame = 0.0;
                }
                let mut said = match (preview, package.as_deref()) {
                    (true, _) => format!("{} of {} source nodes map", t.report.nodes.iter().filter(|r| r.target.is_some()).count(), t.source.len()),
                    (false, None) => format!("{} clips made: play them above; Port to package writes them", port.clips.len()),
                    (false, Some(p)) => format!("{} clips written into {p}", port.clips.len()),
                };
                for n in &port.notes {
                    said.push_str(" · ");
                    said.push_str(n);
                }
                Ok(said)
            }
            Err(e) => Err(e.to_string()),
        });
    }
    said(ui, &f.said);
    // The node table: each source node and the target node it drives.
    if let Some((rows, targets)) = &f.table {
        ui.text_disabled("Source node");
        ui.same_line_with_pos(MAP_COLUMN);
        ui.text_disabled("Target node");
        {
            for (source, name, target) in rows {
                ui.align_text_to_frame_padding();
                ui.text(name);
                ui.same_line_with_pos(MAP_COLUMN);
                let chosen = f.map.get(source).copied().unwrap_or(*target);
                let shown = chosen.and_then(|i| targets.get(i)).map_or("(dropped)", String::as_str);
                let edited = f.map.contains_key(source);
                let preview = if edited { format!("{shown} ·") } else { shown.to_owned() };
                if let Some(_c) = theme::combo(ui, &format!("##model-port-target-{source}"), &preview, 200.0) {
                    if controls::option_row(ui, format!("(dropped)##model-port-drop-{source}"), chosen.is_none()) {
                        f.map.insert(*source, None);
                    }
                    for (i, t) in targets.iter().enumerate() {
                        if controls::option_row(ui, format!("{t}##model-port-{source}-{i}"), chosen == Some(i)) {
                            f.map.insert(*source, Some(i));
                        }
                    }
                }
            }
        }
        if !f.map.is_empty() && controls::ghost(ui, "Match by name again", "model-port-clear-map") {
            f.map.clear();
        }
    }
}

#[cfg(test)]
mod form_tests {
    use super::*;

    #[test]
    fn model_port_drafts_belong_to_the_map_tag_and_target_graph() {
        let mut ui = ModelUi::default();
        let draft = ui.form(Some("a"), TagId(1), Some(TagId(5)));
        draft.rename = "red".to_owned();
        draft.port.map.insert(3, Some(7));
        let next = ui.form(Some("a"), TagId(2), Some(TagId(5)));
        assert!(next.rename.is_empty() && next.port.map.is_empty());
        assert_eq!(ui.form(Some("a"), TagId(1), Some(TagId(5))).port.map[&3], Some(7));
        let changed = ui.form(Some("a"), TagId(1), Some(TagId(6)));
        assert!(changed.port.map.is_empty());
        assert_eq!(changed.rename, "red");
        assert!(ui.form(Some("b"), TagId(1), Some(TagId(6))).rename.is_empty());
    }
}
