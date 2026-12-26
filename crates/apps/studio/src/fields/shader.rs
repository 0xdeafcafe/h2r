//! The Shader tab of a `shad` (docs/apps/studio/rich-editors.md, "Shaders",
//! slice S1): a header naming the template, the level of detail and
//! every refusal of the preview; the preview on a sphere, a flat square
//! or an object's model (a picker dialog chooses), with **In use**, the
//! objects of the map that draw the shader ([`shader_users`]); then the slots in
//! folding sections: **Bitmaps** with thumbnails and a bitmap picker that
//! shows them, **Colours** as the panel's own colour rows (the C1 dialog),
//! **Vectors** as four numbers, **Animation** as the preview clock and, per
//! animated property, its curve (the curve editor's plot and dialog), its
//! value at the clock and what it drives (slice S2), **Code** as each pass's vertex and pixel programs
//! (listing, translated WGSL and the translator's warnings; slice S4,
//! read only) and an **Override** per pass (slice S5: the linked WGSL edited, checked, pushed to the paired game and reverted). Each row has its `Used by` line.
//!
//! The tab reads through `app::shader` (the shown map with the
//! document's edits) and writes through the field panel's own commands:
//! a bitmap pick is `tag.set`'s write at the slot's path, a colour the
//! colour dialog's. It holds no document state: what it caches is keyed
//! by the document's revision.

use std::collections::HashMap;
use std::sync::Arc;

use dear_imgui_rs::{
    ColorButtonFlags, InputTextMultilineFlags, ListClipper, Ui,
};
use dear_imgui_wgpu::ExternalTextureId;
use map::{FourCC, TagId};
use scenario_edit::native_view::code::{PassCode, ProgramCode};
use scenario_edit::native_view::preview::{self as material, Shape};
use serde_json::{Value, json};

use super::rich::{DATA_TAB, ViewCx};
use super::{PanelState, colour, curve, picker};
use crate::App;
use crate::app::map_pack::Picture;
use crate::app::shader::{
    Animated, BACKGROUND, NAMES_NOT_READ, PreviewPasses, ShaderRead, Slot,
    SlotKind, SlotValue,
};
use crate::app::shader_override as ovr;
use crate::app::shader_users;
use crate::app::{Action, NavAction, TagAction, TagDoc, tag_api};
use crate::theme::{self, icon};
use crate::viewport::Gpu;
use crate::ui::controls;


const BITM: FourCC = FourCC(*b"bitm");
const OBJE: FourCC = FourCC(*b"obje");
/// A collection stands for its first entry, as the viewport draws it.
const COLLECTIONS: [FourCC; 2] = [FourCC(*b"itmc"), FourCC(*b"vehc")];

/// The preview picture's size, in pixels.
const PICTURE: [u32; 2] = [320, 240];
/// A thumbnail's side, in points.
const THUMB: f32 = 40.0;
/// The bitmap picker's width and the rows it shows before it scrolls.
const PICK_WIDTH: f32 = 460.0;
const PICK_ROWS: usize = 9;
/// Thumbnails decoded per frame while the picker scrolls.
const THUMBS_PER_FRAME: usize = 2;

/// What the cached read and picture are of.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    tag: TagId,
    rev: u64,
    map: Option<String>,
}

/// The drawn preview on the GPU.
struct Preview {
    id: ExternalTextureId,
    material: material::MaterialPreview,
    surface: material::MaterialSurface,
    passes: PreviewPasses,
}

/// The bitmap picker while open: the slot it writes.
struct Pick {
    slot: usize,
    query: String,
    opening: bool,
}

/// The shape picker while open.
struct ShapePick {
    query: String,
    opening: bool,
}

/// The tab's state: what it shows, never what the document holds.
#[derive(Default)]
pub struct ShaderUi {
    shape: Shape,
    read: Option<(Key, Result<ShaderRead, String>)>,
    preview: Option<(Key, Shape, Result<Preview, String>)>,
    thumbs: HashMap<TagId, Result<Arc<Picture>, String>>,
    thumbs_map: Option<String>,
    pick: Option<Pick>,
    shape_pick: Option<ShapePick>,
    /// The preview clock in seconds and the sample on the GPU.
    time: f64,
    playing: bool,
    drawn_time: f64,
    /// Whether the picture was drawn lit (`App::lit`).
    drawn_lit: bool,
    /// The Code section's passes read so far, by pass number
    /// (implementation 0), for one document revision.
    code: Option<(Key, HashMap<usize, Result<PassCode, String>>)>,
    /// The game's program id typed into the Override box (16 hex digits).
    program: String,
    /// **In use**: the shown map's models and objects, read once per map,
    /// and the objects drawing the shown shader.
    graph: Option<(Option<String>, Result<shader_users::Graph, String>)>,
    users: Option<(TagId, Option<String>, Result<Vec<shader_users::User>, String>)>,
}

/// The tab: [`super::rich::TagView::draw`] of the `shader` view.
pub fn draw(ui: &Ui, app: &App, tag: TagId, cx: &mut ViewCx<'_, '_>, actions: &mut Vec<Action>) {
    let doc = app.shown_tags();
    let key = Key {
        tag,
        rev: doc.rev(),
        map: app.shown_map_name().map(str::to_owned),
    };
    let st = &mut *cx.shader;
    if st.thumbs_map != key.map {
        st.thumbs.clear();
        st.thumbs_map = key.map.clone();
    }
    if st.read.as_ref().is_none_or(|(k, _)| *k != key) {
        st.read = Some((key.clone(), app.shader_read(tag)));
    }
    let read = match st.read.as_ref().map(|(_, r)| r) {
        Some(Ok(r)) => r.clone(),
        Some(Err(e)) => {
            ui.text_colored(theme::WARN, format!("{} {e}", icon::ALERT));
            ui.text_disabled("Tag data shows every field of this tag.");
            return;
        }
        None => return,
    };
    header(ui, app, &read, actions);
    if !read.animations.is_empty() {
        clock(ui, cx.shader, &read);
    }
    preview(ui, app, &read, &key, cx);
    if !read.names_known {
        ui.text_disabled(NAMES_NOT_READ);
    }
    if !read.bitmaps.is_empty()
        && theme::fold(ui, format!("Bitmaps ({})##shader-bitmaps", read.bitmaps.len()), true)
    {
        for s in &read.bitmaps {
            bitmap_row(ui, app, &read, s, cx.gpu, cx.pictures, cx.shader, actions);
        }
    }
    if !read.colours.is_empty()
        && theme::fold(ui, format!("Colours ({})##shader-colours", read.colours.len()), true)
    {
        for s in &read.colours {
            colour_row(ui, doc, &read, s, cx.panel);
        }
    }
    if !read.vectors.is_empty()
        && theme::fold(ui, format!("Vectors ({})##shader-vectors", read.vectors.len()), true)
    {
        for s in &read.vectors {
            vector_row(ui, &read, s, cx.panel, actions);
        }
    }
    if !read.animations.is_empty()
        && theme::fold(ui, format!("Animation ({})##shader-animation", read.animations.len()), false)
    {
        let values = read.values_at(cx.shader.time);
        for (a, v) in read.animations.iter().zip(&values) {
            animation_row(ui, doc, &read, a, v, cx.shader.time, cx.panel);
        }
    }
    code_section(ui, app, &read, &key, cx.shader, actions);
    bitmap_picker(ui, app, &read, cx, actions);
    shape_picker(ui, app, cx.shader);
    colour::draw(ui, doc, cx.panel, actions);
    curve::draw(ui, doc, cx.panel, actions);
}

/// The preview clock: play or pause, and the time in the loop. Dragging
/// it pauses playback at the sample under the slider.
fn clock(ui: &Ui, st: &mut ShaderUi, read: &ShaderRead) {
    let length = read.clock_length();
    if st.playing {
        st.time = (st.time + f64::from(ui.io().delta_time())) % length;
    } else {
        st.time = st.time.clamp(0.0, length);
    }
    if controls::action(ui, if st.playing { "Pause" } else { "Play" }, "shader-clock") {
        st.playing = !st.playing;
    }
    ui.same_line();
    let mut t = st.time as f32;
    if ui
        .slider_config("Preview clock (s)##shader-clock-time", 0.0, length as f32)
        .build(&mut t)
    {
        st.time = f64::from(t);
        st.playing = false;
    }
}

/// One animated property: what drives it, its curve (the small plot with
/// the clock's place marked, and **Edit curve...**), its value at the
/// clock, what it drives and any target the plan does not animate.
fn animation_row(
    ui: &Ui,
    doc: &TagDoc,
    read: &ShaderRead,
    a: &Animated,
    value: &Result<f32, String>,
    time: f64,
    panel: &mut PanelState,
) {
    let _id = ui.push_id(format!("shader-animation-{}", a.index).as_str());
    let input = match a.input {
        Some(s) => format!("driven by {}", doc.string(s).unwrap_or("an object function")),
        None => match a.period {
            Some(p) => format!("game time, every {p} s"),
            None => "game time".to_owned(),
        },
    };
    ui.text(format!("Property {}: {input}", a.index));
    let path = a.path();
    match tag_api::resolve(doc, read.tag, &path) {
        Ok((at, layout, field)) => {
            let address = at + field.offset;
            match curve::function(doc, read.tag, address) {
                Ok((_, _, f)) => {
                    let marker = a
                        .period
                        .filter(|p| p.is_finite() && *p > 0.0)
                        .map(|p| ((time / f64::from(p)) % 1.0) as f32);
                    curve::animation_plot(ui, &f, marker);
                    ui.same_line();
                    if crate::ui::controls::ghost(ui, "Edit curve...", "shader-curve") {
                        panel.curve = Some(curve::Open::new(
                            read.tag,
                            address,
                            &field,
                            &layout,
                            &format!("Property {}", a.index),
                        ));
                    }
                }
                Err(e) => ui.text_disabled(format!("    No curve: {e}")),
            }
        }
        Err(e) => ui.text_disabled(format!("    No curve: {e}")),
    }
    match value {
        Ok(v) => ui.text_disabled(format!("    {v:.3} at {time:.2} s")),
        Err(why) => ui.text_disabled(format!("    No value: {why}")),
    }
    for d in &a.drives {
        ui.text_disabled(format!("    drives {d}"));
    }
    if let Some(why) = a.refusal() {
        ui.text_colored(theme::WARN, format!("{} {why}", icon::ALERT));
    }
}

/// The **Code** section: a node per pass, read when it is opened.
fn code_section(
    ui: &Ui,
    app: &App,
    read: &ShaderRead,
    key: &Key,
    st: &mut ShaderUi,
    actions: &mut Vec<Action>,
) {
    let total: usize = read.passes.values().sum();
    if total == 0
        || !theme::fold(ui, format!("Code ({total})##shader-code"), false)
    {
        return;
    }
    ui.text_disabled(
        "What the renderer is given. The listings are read only and nothing here is written into the map; an Override edits the linked program for the game's renderer.",
    );
    if st.code.as_ref().is_none_or(|(k, _)| k != key) {
        st.code = Some((key.clone(), HashMap::new()));
    }
    let layers: Vec<usize> = read
        .passes
        .iter()
        .flat_map(|(&l, &n)| std::iter::repeat_n(l, n))
        .collect();
    for (pass, layer) in layers.into_iter().enumerate() {
        let Some(_node) = crate::theme::tree_node(ui, &format!("shader-code-{pass}"), &format!("Pass {pass} in layer {layer}"), dear_imgui_rs::TreeNodeFlags::empty())
        else {
            continue;
        };
        let Some((_, cache)) = st.code.as_mut() else {
            continue;
        };
        let code = cache
            .entry(pass)
            .or_insert_with(|| app.shader_code(read.tag, pass, 0));
        match code {
            Err(e) => ui.text_colored(theme::WARN, format!("{} {e}", icon::ALERT)),
            Ok(c) => {
                if c.implementations > 1 {
                    ui.text_disabled(format!(
                        "Implementation 0 of {}; `shader.code` reads the others.",
                        c.implementations
                    ));
                }
                program(ui, &format!("{pass}-vertex"), "Vertex program", &c.vertex);
                program(ui, &format!("{pass}-pixel"), "Pixel program", &c.pixel);
                let ok = OverrideKey {
                    key: ovr::Key { tag: read.tag, pass, implementation: 0 },
                    linked: &c.linked,
                };
                override_box(ui, app, &ok, &mut st.program, actions);
            }
        }
    }
}

/// The pass an override box is for and the text it starts from.
struct OverrideKey<'a> {
    key: ovr::Key,
    linked: &'a Result<String, String>,
}

/// The **Override** node of a pass: the linked program as editable text,
/// its check under it, and Push, Revert and Discard. The override changes
/// the game's renderer only; the map is not touched.
fn override_box(
    ui: &Ui,
    app: &App,
    o: &OverrideKey<'_>,
    program: &mut String,
    actions: &mut Vec<Action>,
) {
    let id = format!("shader-override-{}", o.key.pass);
    let Some(_node) = crate::theme::tree_node(ui, &id, "Override (WGSL)", dear_imgui_rs::TreeNodeFlags::empty()) else {
        return;
    };
    controls::note(ui, "Push writes a renderer override for the paired game. The map stays unchanged.", None);
    let draft = app.shader_overrides.draft(&o.key);
    let Some(start) = draft.or(o.linked.as_deref().ok()) else {
        if let Err(why) = o.linked {
            ui.text_colored(theme::WARN, format!("{} {why}", icon::ALERT));
        }
        return;
    };
    let mut text = start.to_owned();
    let lines = text.lines().count().clamp(4, 24) as f32;
    ui.input_text_multiline(
        format!("##{id}-text"),
        &mut text,
        [-1.0, lines * ui.text_line_height_with_spacing()],
    )
    .flags(InputTextMultilineFlags::ALLOW_TAB_INPUT)
    .build();
    if text != start {
        actions.push(Action::ShaderOverride(ovr::OverrideAction::Edit(o.key, text.clone())));
    }
    let checked = ovr::check(&text);
    if let Err(e) = &checked {
        controls::note(ui, &ovr::describe(e), Some(theme::WARN));
    }
    ui.text("Game program");
    ui.set_next_item_width(ui.content_region_avail()[0].max(1.0));
    ui.input_text(format!("##{id}-program"), program)
        .hint("16 hex digits from render.programs")
        .build();
    let parsed = ovr::parse_program(program.trim());
    let edited = draft.is_some() || text != start;
    let paired = app.pairing.link.as_ref().is_some_and(|link| link.paired);
    let pushed = app.shader_overrides.pushed_for(&o.key);
    let conflict = parsed.and_then(|p| app.shader_overrides.pushed(p)).is_some_and(|other| other.key != o.key);
    let push_off = push_reason(edited, checked.is_ok(), parsed.is_some(), conflict, paired);
    let revert_off = if pushed.is_empty() {
        Some("No override has been pushed from this pass")
    } else if pushed.iter().all(|(_, item)| item.state == ovr::State::Reverting) {
        Some("Waiting for the game to remove the override")
    } else {
        (!paired).then_some("Connect to the game to remove the override")
    };
    if let Some(why) = push_off && checked.is_ok() {
        controls::note(ui, why, None);
    }
    let confirm = format!("Discard shader edits?###discard-{}-{}", o.key.tag.0, o.key.pass);
    controls::action_group(ui, |row| {
        if row.primary_action_off("Push", &format!("{id}-push"), push_off)
            && let Some(p) = parsed
        {
            actions.push(Action::ShaderOverride(ovr::OverrideAction::Push(o.key, p)));
        }
        if row.action_off("Revert", &format!("{id}-revert"), revert_off) {
            actions.push(Action::ShaderOverride(ovr::OverrideAction::Revert(o.key)));
        }
        if row.action_off("Discard edits…", &format!("{id}-discard"), (!edited).then_some("No draft to discard")) {
            ui.open_popup(&confirm);
        }
    });
    if let Some(_modal) = controls::auto_dialog(ui, &confirm, None) {
        let wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + controls::dialog_width(ui, 360.0));
        ui.text(format!("Discard the WGSL draft for pass {}?", o.key.pass));
        ui.text_disabled("This cannot be undone. Any override already pushed stays in the game.");
        drop(wrap);
        let (cancel, discard) = controls::action_group(ui, |row| {
            (row.ghost("Cancel", "shader-discard-cancel"), row.button("Discard draft", theme::ButtonKind::Danger))
        });
        if cancel || ui.is_key_pressed(dear_imgui_rs::Key::Escape) {
            ui.close_current_popup();
        } else if discard {
            actions.push(Action::ShaderOverride(ovr::OverrideAction::Discard(o.key)));
            ui.close_current_popup();
        }
    }
    for (p, pushed) in pushed {
        let line = format!("{}: {}", ovr::program_text(p), pushed.state.id());
        match pushed.state.why() {
            Some(why) => ui.text_colored(theme::WARN, format!("{} {line} ({why})", icon::ALERT)),
            None => ui.text_disabled(line),
        }
    }
}

fn push_reason(edited: bool, valid: bool, program: bool, conflict: bool, paired: bool) -> Option<&'static str> {
    if !edited {
        Some("Edit the WGSL to create a draft")
    } else if !valid {
        Some("Fix the WGSL error before pushing")
    } else if !program {
        Some("Enter a program ID with 16 hexadecimal digits")
    } else if conflict {
        Some("Revert the other pass’s override for this program first")
    } else {
        (!paired).then_some("Connect to a running game to push this draft")
    }
}

/// One program: its warnings, then its listing and its WGSL, each in
/// a read-only box.
fn program(ui: &Ui, id: &str, title: &str, p: &ProgramCode) {
    let Some(_node) = crate::theme::tree_node(ui, &format!("shader-program-{id}"), title, dear_imgui_rs::TreeNodeFlags::empty())
    else {
        return;
    };
    for w in &p.warnings {
        ui.text_colored(theme::WARN, format!("{} {w}", icon::ALERT));
    }
    for (what, text) in [("Listing", &p.listing), ("WGSL", &p.wgsl)] {
        let Some(text) = text else {
            ui.text_disabled(format!("{what}: none"));
            continue;
        };
        ui.text(what);
        let lines = text.lines().count().clamp(2, 16) as f32;
        // A copy each frame: the box is for reading and selecting, and
        // what is typed into it is dropped.
        let mut shown = text.clone();
        ui.input_text_multiline(
            format!("##shader-{id}-{what}"),
            &mut shown,
            [-1.0, lines * ui.text_line_height_with_spacing()],
        )
        .read_only(true)
        .build();
    }
}

/// The template with **Open**, the level of detail, why the tag is
/// read-only, and what did not read.
fn header(ui: &Ui, app: &App, read: &ShaderRead, actions: &mut Vec<Action>) {
    let doc = app.shown_tags();
    ui.text(format!("Template  {}", doc.tag_label(read.template.0)));
    if read.template != TagId::NULL {
        ui.same_line();
        if crate::ui::controls::ghost(ui, "Open", "shader-template") {
            actions.push(Action::Navigate(NavAction::Go {
                tag: read.template,
                path: None,
                element: None,
            }));
        }
    }
    ui.text_disabled(format!(
        "Level of detail {} of {} (the one a near object draws)",
        read.lod + 1,
        read.lods.max(1)
    ));
    if let Some(why) = &read.read_only {
        ui.text_colored(
            theme::WARN,
            format!("{} {why}. The tab shows it and its preview works.", icon::ALERT),
        );
    }
    for p in &read.problems {
        ui.text_colored(theme::WARN, format!("{} {p}", icon::ALERT));
    }
}

/// The preview picture, redrawn when the document or the shape changes,
/// the shape's **Change...** and every refusal under it.
fn preview(
    ui: &Ui,
    app: &App,
    read: &ShaderRead,
    key: &Key,
    cx: &mut ViewCx<'_, '_>,
) {
    let st = &mut *cx.shader;
    let stale = st
        .preview
        .as_ref()
        .is_none_or(|(k, s, _)| k != key || *s != st.shape || st.drawn_lit != app.lit());
    if stale {
        if let Some((_, _, Ok(old))) = st.preview.take() {
            let _ = cx.gpu.renderer.unregister_external_texture(old.id);
        }
        let drawn = render(cx.gpu, app, read, st.shape, st.time);
        st.drawn_time = st.time;
        st.drawn_lit = app.lit();
        st.preview = Some((key.clone(), st.shape, drawn));
    } else if st.drawn_time != st.time {
        if let Some((_, _, Ok(p))) = &mut st.preview {
            p.surface.draw_at(cx.gpu.device, cx.gpu.queue, &p.material, BACKGROUND, st.time);
        }
        st.drawn_time = st.time;
    }
    ui.text(format!("Preview on {}", shape_words(app, st.shape)));
    ui.same_line();
    if crate::ui::controls::ghost(ui, "Change...", "shader-shape") {
        st.shape_pick = Some(ShapePick {
            query: String::new(),
            opening: true,
        });
    }
    in_use_row(ui, app, read.tag, st);
    match st.preview.as_ref().map(|(_, _, p)| p) {
        Some(Ok(p)) => {
            let texture = p.surface.color();
            let w = ui.content_region_avail()[0].clamp(64.0, texture.width() as f32);
            let h = w * texture.height() as f32 / texture.width() as f32;
            controls::media_image(ui, p.id.texture_id(), [w, h]);
            let n = p.passes.drawn;
            ui.text_disabled(format!(
                "{n} {} drawn, the game's own material path with no game",
                if n == 1 { "pass" } else { "passes" }
            ));
            for s in p.passes.sentences() {
                ui.text_colored(theme::WARN, format!("{} {s}", icon::ALERT));
            }
        }
        // A failed render draws its reason where the picture goes, never an
        // empty well; the textures, colours and vectors below stay.
        Some(Err(e)) => {
            let (title, hint) = crate::ui::tags::preview::no_preview(e);
            crate::ui::controls::view_state(ui, crate::ui::controls::ViewState::Failed, title, &hint, None);
        }
        None => {}
    }
}

/// **In use**: how many objects of the shown map draw the shader, the
/// first a click away (the shape picker lists the rest).
fn in_use_row(ui: &Ui, app: &App, shader: TagId, st: &mut ShaderUi) {
    let map = app.shown_map_name().map(str::to_owned);
    if st.graph.as_ref().is_none_or(|(m, _)| *m != map) {
        let graph = app.shown_map().and_then(|m| m.open()).and_then(|(mut m, _)| shader_users::graph(&mut m, Default::default()));
        st.graph = Some((map.clone(), graph));
        st.users = None;
    }
    if st.users.as_ref().is_none_or(|(t, m, _)| *t != shader || *m != map) {
        let users = match st.graph.as_ref().map(|(_, g)| g) {
            Some(Ok(g)) => Ok(shader_users::users_of(shader, g)),
            Some(Err(e)) => Err(e.clone()),
            None => Ok(Vec::new()),
        };
        st.users = Some((shader, map, users));
    }
    let Some((_, _, users)) = &st.users else {
        return;
    };
    match users {
        Err(e) => ui.text_disabled(format!("In use \u{b7} not read: {e}")),
        Ok(u) if u.is_empty() => {
            ui.text_disabled(crate::ui::tags::preview::drawn_by(0, ("object", "objects"), app.shown_map_name()));
        }
        Ok(u) => {
            let first = &u[0];
            ui.text(crate::ui::tags::preview::drawn_by(u.len(), ("object", "objects"), app.shown_map_name()));
            if !u.iter().any(|x| st.shape == Shape::Object(x.object)) {
                ui.same_line();
                if crate::ui::controls::ghost(ui, &format!("Show on {}", first.label()), "shader-in-use-first") {
                    st.shape = Shape::Object(first.object);
                }
            }
        }
    }
    if let Some((_, Shape::Object(_), Ok(p))) = &st.preview
        && let Some(c) = &p.material.coverage
    {
        ui.text_disabled(coverage_words(c));
    }
}

/// What an object preview draws the shader on: its own materials, or the
/// whole model as a test shape when none of them is the shader.
fn coverage_words(c: &material::Coverage) -> String {
    if c.isolated() {
        let list: Vec<String> = c.materials.iter().map(u16::to_string).collect();
        format!(
            "Only the shader's {} {} of this model: {} of {} triangles; the rest is not drawn",
            if c.materials.len() == 1 { "material" } else { "materials" },
            list.join(", "),
            c.painted,
            c.total
        )
    } else {
        format!(
            "Test shape: no material of this model is the shader, so it covers all {} triangles",
            c.total
        )
    }
}

/// The preview drawn and put on the GPU for the window.
fn render(
    gpu: &mut Gpu<'_>,
    app: &App,
    read: &ShaderRead,
    shape: Shape,
    time: f64,
) -> Result<Preview, String> {
    let p = app.shader_preview(read.tag, shape, time)?;
    let mut surface = material::MaterialSurface::new(gpu.device, gpu.queue, &p, PICTURE);
    surface.draw(gpu.device, gpu.queue, &p, BACKGROUND);
    let view = surface.color().create_view(&Default::default());
    let id = gpu
        .renderer
        .register_external_texture(&view)
        .map_err(|e| format!("{e}"))?;
    Ok(Preview {
        id,
        passes: PreviewPasses::of(read, &material::material_draws(&p)),
        material: p,
        surface,
    })
}

fn shape_words(app: &App, shape: Shape) -> String {
    match shape {
        Shape::Object(o) => app.shown_tags().tag_label(o.0),
        s => s.label().to_lowercase(),
    }
}

/// A row's `Used by` lines, dim under it.
fn used_by(ui: &Ui, s: &Slot) {
    if s.used_by.is_empty() {
        ui.text_disabled("    Used by nothing at this level of detail");
    }
    for u in &s.used_by {
        ui.text_disabled(format!("    Used by {}", u.text()));
    }
}

/// A bitmap's thumbnail, decoded once per map and kept.
fn thumb(
    app: &App,
    gpu: &mut Gpu<'_>,
    pictures: &mut crate::ui::map_list::MapListUi,
    st: &mut ShaderUi,
    id: TagId,
    decode: bool,
) -> Option<dear_imgui_rs::TextureId> {
    if let std::collections::hash_map::Entry::Vacant(e) = st.thumbs.entry(id) {
        if !decode {
            return None;
        }
        e.insert(app.bitmap_picture(id, 0).map(Arc::new));
    }
    let pic = st.thumbs.get(&id)?.as_ref().ok()?.clone();
    pictures.picture(gpu, &format!("shader-thumb-{:x}", id.0), &pic)
}

#[allow(clippy::too_many_arguments)]
fn bitmap_row(
    ui: &Ui,
    app: &App,
    read: &ShaderRead,
    s: &Slot,
    gpu: &mut Gpu<'_>,
    pictures: &mut crate::ui::map_list::MapListUi,
    st: &mut ShaderUi,
    actions: &mut Vec<Action>,
) {
    let SlotValue::Bitmap { bitmap, image } = s.value else {
        return;
    };
    let doc = app.shown_tags();
    let id = format!("shader-bitmap-{}", s.index);
    let _id = ui.push_id(&id);
    if bitmap != TagId::NULL {
        match thumb(app, gpu, pictures, st, bitmap, true) {
            Some(tex) => controls::media_image(ui, tex, [THUMB, THUMB]),
            None => ui.dummy([THUMB, THUMB]),
        }
        ui.same_line();
    }
    ui.group(|| {
        ui.text(s.label());
        let name = if bitmap == TagId::NULL {
            "No bitmap: the rasterizer's default texture".to_owned()
        } else if image != 0 {
            format!("{}, image {image}", doc.tag_label(bitmap.0))
        } else {
            doc.tag_label(bitmap.0)
        };
        ui.text_disabled(name);
        if bitmap != TagId::NULL {
            if crate::ui::controls::ghost(ui, "Open", "open") {
                actions.push(Action::Navigate(NavAction::Go {
                    tag: bitmap,
                    path: None,
                    element: None,
                }));
            }
            ui.same_line();
        }
        let _off = theme::off(ui, read.read_only.as_deref());
        if crate::ui::controls::ghost(ui, "Change...", "change") {
            st.pick = Some(Pick {
                slot: s.index,
                query: String::new(),
                opening: true,
            });
        }
    });
    used_by(ui, s);
}

/// A colour slot as the panel's own colour row: the swatch opens the
/// colour dialog on the slot's field.
fn colour_row(ui: &Ui, doc: &TagDoc, read: &ShaderRead, s: &Slot, panel: &mut PanelState) {
    let SlotValue::Colour(c) = s.value else {
        return;
    };
    let id = format!("shader-colour-{}", s.index);
    let _id = ui.push_id(&id);
    let rgba = [
        ((c >> 16) & 0xff) as f32 / 255.0,
        ((c >> 8) & 0xff) as f32 / 255.0,
        (c & 0xff) as f32 / 255.0,
        (c >> 24) as f32 / 255.0,
    ];
    let clicked = ui
        .color_button_config("##swatch", rgba)
        .flags(ColorButtonFlags::ALPHA_PREVIEW_HALF | ColorButtonFlags::NO_TOOLTIP)
        .size([THUMB, THUMB * 0.5])
        .build();
    if ui.is_item_hovered() {
        ui.set_item_tooltip(format!("#{c:08x}: click to pick"));
    }
    if clicked {
        let path = s.path();
        if let Ok((at, _, f)) = tag_api::resolve(doc, read.tag, &path) {
            panel.colour = colour::Open::new(doc, read.tag, at + f.offset, &f, &s.label());
        }
    }
    ui.same_line();
    ui.text(format!("{}  #{c:08x}", s.label()));
    used_by(ui, s);
}

/// A vector slot: its four numbers, and **Edit in Tag data**, which shows
/// the field focused in the Tag data tab.
fn vector_row(
    ui: &Ui,
    read: &ShaderRead,
    s: &Slot,
    panel: &mut PanelState,
    actions: &mut Vec<Action>,
) {
    let SlotValue::Vector(v) = s.value else {
        return;
    };
    let id = format!("shader-vector-{}", s.index);
    let _id = ui.push_id(&id);
    ui.text(s.label());
    ui.text(format!("    {} {} {} {}", v[0], v[1], v[2], v[3]));
    ui.same_line();
    if crate::ui::controls::ghost(ui, "Edit in Tag data", "edit-in-tag-data") {
        let mut settings = panel.settings.clone();
        settings.tab = DATA_TAB.to_owned();
        panel.set_settings(settings);
        actions.push(Action::Navigate(NavAction::Go {
            tag: read.tag,
            path: Some(s.path()),
            element: None,
        }));
    }
    used_by(ui, s);
}

/// The bitmap picker: **No bitmap**, then every bitmap of the map with
/// its thumbnail (decoded as rows scroll into view), narrowed by a
/// search. A pick is `tag.set`'s write at the slot's path, sealed.
fn bitmap_picker(
    ui: &Ui,
    app: &App,
    read: &ShaderRead,
    cx: &mut ViewCx<'_, '_>,
    actions: &mut Vec<Action>,
) {
    let (gpu, pictures, st) = (&mut *cx.gpu, &mut *cx.pictures, &mut *cx.shader);
    let Some(mut pick) = st.pick.take() else {
        return;
    };
    let title = format!("Bitmap {}###shader-bitmap-picker", pick.slot);
    if std::mem::take(&mut pick.opening) {
        ui.open_popup(&title);
    }
    let width = crate::ui::controls::dialog_width(ui, PICK_WIDTH);
    let mut shown = true;
    let Some(_modal) = crate::ui::controls::auto_dialog(ui, &title, Some(&mut shown)) else {
        return;
    };
    let doc = app.shown_tags();
    ui.set_next_item_width(width);
    ui.input_text("##shader-pick-search", &mut pick.query)
        .hint("Search")
        .build();
    let list = picker::tags(doc, &[BITM], None, &pick.query);
    let current = read
        .bitmaps
        .get(pick.slot)
        .and_then(|s| match s.value {
            SlotValue::Bitmap { bitmap, .. } => Some(bitmap),
            _ => None,
        })
        .unwrap_or(TagId::NULL);
    let mut chosen: Option<Value> = None;
    let height = THUMB + ui.clone_style().item_spacing()[1];
    let mut decoded = 0;
    theme::bounded_list(
        ui,
        "##shader-pick-list",
        width,
        height,
        list.len() + 1,
        PICK_ROWS,
        || {
            if ui
                .selectable_config("No bitmap##shader-pick-none")
                .selected(current == TagId::NULL)
                .build()
            {
                chosen = Some(Value::Null);
            }
            for i in ListClipper::new(list.len())
                .items_height(height)
                .begin(ui)
                .iter()
            {
                let t = list[i];
                let decode = decoded < THUMBS_PER_FRAME && !st.thumbs.contains_key(&t.id);
                if decode {
                    decoded += 1;
                }
                match thumb(app, gpu, pictures, st, t.id, decode) {
                    Some(tex) => controls::media_image(ui, tex, [THUMB, THUMB]),
                    None => ui.dummy([THUMB, THUMB]),
                }
                ui.same_line();
                let label = format!("{}##shader-pick-{i}", t.name);
                if ui
                    .selectable_config(label)
                    .selected(t.id == current)
                    .size([0.0, THUMB])
                    .build()
                {
                    chosen = Some(json!(format!("bitm:{}", t.name)));
                }
            }
        },
    );
    ui.separator();
    let cancel = theme::button(ui, "Cancel##shader-pick-cancel", theme::ButtonKind::Ghost);
    if let Some(v) = chosen {
        let path = SlotKind::Bitmap.path(pick.slot);
        match tag_api::set_field(doc, read.tag, &path, &v) {
            Ok(a) => {
                actions.push(Action::Tag(a));
                actions.push(Action::Tag(TagAction::Seal));
            }
            Err(e) => cx.panel.problem = Some(format!("{path}: {e}")),
        }
        ui.close_current_popup();
        return;
    }
    if cancel || ui.is_key_pressed(dear_imgui_rs::Key::Escape) {
        ui.close_current_popup();
        return;
    }
    st.pick = Some(pick);
}

/// The shape picker: the sphere, the flat square, or an object tag of the
/// map (its model in its rest pose), narrowed by a search.
fn shape_picker(ui: &Ui, app: &App, st: &mut ShaderUi) {
    let Some(mut pick) = st.shape_pick.take() else {
        return;
    };
    let title = "Preview on###shader-shape-picker";
    if std::mem::take(&mut pick.opening) {
        ui.open_popup(title);
    }
    let width = crate::ui::controls::dialog_width(ui, PICK_WIDTH);
    let mut shown = true;
    let Some(_modal) = crate::ui::controls::auto_dialog(ui, title, Some(&mut shown)) else {
        return;
    };
    let mut chosen = None;
    for s in [Shape::Sphere, Shape::Quad] {
        if ui
            .selectable_config(format!("{}##shape-{}", s.label(), s.id()))
            .selected(st.shape == s)
            .build()
        {
            chosen = Some(s);
        }
    }
    if let Some((_, _, Ok(users))) = &st.users
        && !users.is_empty()
    {
        ui.separator();
        ui.text_disabled("In use:");
        let height = ui.text_line_height_with_spacing();
        theme::bounded_list(ui, "##shader-in-use-list", width, height, users.len(), PICK_ROWS.min(8), || {
            for (i, u) in users.iter().enumerate() {
                let slots: Vec<String> = u.materials.iter().map(u16::to_string).collect();
                let label = format!(
                    "{}  (material {})##shape-u{i}",
                    u.name,
                    slots.join(", ")
                );
                if ui
                    .selectable_config(label)
                    .selected(st.shape == Shape::Object(u.object))
                    .build()
                {
                    chosen = Some(Shape::Object(u.object));
                }
            }
        });
    }
    ui.separator();
    ui.text_disabled("Or an object's model:");
    ui.set_next_item_width(width);
    ui.input_text("##shader-shape-search", &mut pick.query)
        .hint("Search")
        .build();
    let doc = app.shown_tags();
    let mut groups = vec![OBJE];
    groups.extend(COLLECTIONS);
    let list = picker::tags(doc, &groups, None, &pick.query);
    let height = ui.text_line_height_with_spacing();
    theme::bounded_list(ui, "##shader-shape-list", width, height, list.len(), PICK_ROWS, || {
        for i in ListClipper::new(list.len()).items_height(height).begin(ui).iter() {
            let t = list[i];
            let label = format!("{}##shape-o{i}", doc.tag_label(t.id.0));
            if ui
                .selectable_config(label)
                .selected(st.shape == Shape::Object(t.id))
                .build()
            {
                chosen = Some(Shape::Object(t.id));
            }
        }
    });
    ui.separator();
    let cancel = theme::button(ui, "Cancel##shader-shape-cancel", theme::ButtonKind::Ghost);
    if let Some(s) = chosen {
        st.shape = s;
        ui.close_current_popup();
        return;
    }
    if cancel || ui.is_key_pressed(dear_imgui_rs::Key::Escape) {
        ui.close_current_popup();
        return;
    }
    st.shape_pick = Some(pick);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shader_push_needs_a_valid_draft_program_and_link() {
        assert!(push_reason(false, true, true, false, true).unwrap().contains("draft"));
        assert!(push_reason(true, false, true, false, true).unwrap().contains("WGSL"));
        assert!(push_reason(true, true, false, false, true).unwrap().contains("16"));
        assert!(push_reason(true, true, true, true, true).unwrap().contains("Revert"));
        assert!(push_reason(true, true, true, false, false).unwrap().contains("Connect"));
        assert_eq!(push_reason(true, true, true, false, true), None);
    }

    #[test]
    fn coverage_words_name_the_materials_or_the_test_shape() {
        let isolated = material::Coverage { materials: vec![1, 2], painted: 632, total: 2394 };
        assert_eq!(
            coverage_words(&isolated),
            "Only the shader's materials 1, 2 of this model: 632 of 2394 triangles; the rest is not drawn"
        );
        let one = material::Coverage { materials: vec![3], painted: 10, total: 20 };
        assert!(coverage_words(&one).starts_with("Only the shader's material 3 "));
        let whole = material::Coverage { materials: Vec::new(), painted: 20, total: 20 };
        assert!(coverage_words(&whole).starts_with("Test shape:"));
    }
}
