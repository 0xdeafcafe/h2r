//! The effects family's tag views (docs/apps/studio/rich-editors.md,
//! "Effects, particles, decals and sky"): the **Effect** tab of an `effe`
//! (the events as a track view, each part's type and tag, the particle
//! systems and their emitters, a preview that plays it), the **Particle**
//! tab of a `prt3` (its curves over a particle's life, its bitmap, its own
//! systems), and in [`look`] the **Decal**, **Sky**, **Flare** and
//! **Light** tabs.
//!
//! The model is `app::fx` (read by offset from the document, edits
//! applied); every write is the field panel's own: a number is
//! `tag_api::set_field` at the field's `+0x` path, a curve opens the
//! panel's curve dialog on the property's function field, a colour the
//! panel's colour dialog. So undo, save and the paired game's live
//! refresh are the panel's. The preview is **Rendered** by default
//! (`app::fx::render`): the game's GPU particle draw, each system built
//! from its `prt3` as the game builds it, sprites, curves, blending and
//! all, with Studio's emitter model placing the particles. **Schematic**
//! keeps the diagnostic view (`app::fx::preview`): the tag's curves
//! through the engine's evaluator, drawn as dots. A newly opened effect
//! starts at its first visible burst ([`first_burst`]), since many start
//! late. The Particle tab's **In use** draws the particle in an effect
//! that emits it, or alone across one life.

use std::collections::HashMap;
use std::sync::Arc;

use dear_imgui_rs::{MouseButton, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;
use serde_json::{Value, json};

use super::rich::ViewCx;
use super::{PanelState, colour, curve};
use crate::App;
use crate::app::fx::{self, Effect, Emitter, Particle, Prop, Read, preview, render};
use crate::app::map_pack::Picture;
use crate::app::{Action, NavAction, TagAction, TagDoc, tag_api};
use crate::theme::{self, icon};
use crate::ui::controls;
use crate::viewport::Gpu;
use native_render::particle_system::Spawn;

pub mod look;

mod hover;

/// A thumbnail's side, in points.
const THUMB: f32 = 40.0;
/// The preview stage's height, in points.
const STAGE: f32 = 240.0;
/// A track row's height and the label column's width, in points.
const ROW: f32 = 20.0;
const LABELS: f32 = 200.0;

/// What a read is of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Key {
    tag: TagId,
    rev: u64,
    map: Option<String>,
}

/// What the effect and particle stages show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StageView {
    /// The game's particle draw (`app::fx::render`).
    #[default]
    Rendered,
    /// The curves as dots (`app::fx::preview`): a diagnostic.
    Schematic,
}

/// The rendered stage on the GPU, the window's texture of it, and what it
/// last drew.
struct RenderedStage {
    stage: render::Stage,
    id: ExternalTextureId,
    drawn: Option<Vec<u32>>,
}

/// The sky's dome picture on the GPU.
pub(super) struct Dome {
    id: ExternalTextureId,
    _texture: wgpu::Texture,
    size: [u32; 2],
}

/// The views' state: what they show, never what the document holds.
pub struct FxUi {
    read: Option<(Key, Result<Read, String>)>,
    /// The particles a shown effect's systems draw, read once per revision.
    particles: HashMap<TagId, Option<Particle>>,
    particles_rev: u64,
    thumbs: HashMap<TagId, Result<Arc<Picture>, String>>,
    thumbs_map: Option<String>,
    /// The preview clock in seconds, playing, looping, its speed.
    pub time: f32,
    pub playing: bool,
    pub looping: bool,
    pub speed: f32,
    /// The stage's orbit camera.
    yaw: f32,
    pitch: f32,
    distance: f32,
    /// The track view's selection: an event, and a system of it.
    event: Option<usize>,
    system: Option<usize>,
    /// The decal preview's tint blend (lower to upper colour).
    pub(super) tint: f32,
    /// The decal at 64 points a world unit, not fitted to the view.
    pub(super) decal_true_scale: bool,
    pub(super) dome: Option<(Key, Result<Dome, String>)>,
    /// Rendered or Schematic.
    pub view: StageView,
    /// The rendered stage on a light grey, not a dark one.
    pub light_stage: bool,
    rendered: Option<RenderedStage>,
    /// Each particle built for the rendered stage, per document revision
    /// and map.
    built: HashMap<TagId, Result<Arc<render::System>, String>>,
    built_key: Option<(u64, Option<String>)>,
    /// The Particle tab's **In use**: the effect it is drawn in (none:
    /// alone across one life), and the effects of the map that emit it.
    pub in_use: Option<TagId>,
    uses: Option<(TagId, Option<String>, Vec<render::Use>)>,
}

impl Default for FxUi {
    fn default() -> Self {
        Self {
            read: None,
            particles: HashMap::new(),
            particles_rev: u64::MAX,
            thumbs: HashMap::new(),
            thumbs_map: None,
            time: 0.0,
            playing: true,
            looping: true,
            speed: 1.0,
            yaw: 0.6,
            pitch: 0.35,
            distance: 4.0,
            event: None,
            system: None,
            tint: 0.5,
            decal_true_scale: false,
            dome: None,
            view: StageView::Rendered,
            light_stage: false,
            rendered: None,
            built: HashMap::new(),
            built_key: None,
            in_use: None,
            uses: None,
        }
    }
}

impl FxUi {
    /// The read of `tag` at the document's revision, cached.
    fn read(&mut self, app: &App, tag: TagId) -> Option<&Result<Read, String>> {
        let doc = app.shown_tags();
        let key = Key {
            tag,
            rev: doc.rev(),
            map: app.shown_map_name().map(str::to_owned),
        };
        if self.thumbs_map != key.map {
            self.thumbs.clear();
            self.thumbs_map = key.map.clone();
        }
        if self.read.as_ref().is_none_or(|(k, _)| *k != key) {
            let another = self.read.as_ref().is_none_or(|(k, _)| k.tag != tag || k.map != key.map);
            let read = fx::read(doc, tag);
            if another {
                // Another tag: its own clock and selection, an effect's
                // from where there is something to see.
                self.time = match &read {
                    Ok(Read::Effect(e)) => first_burst(e).unwrap_or(0.0),
                    _ => 0.0,
                };
                self.event = None;
                self.system = None;
                self.in_use = None;
            }
            self.read = Some((key, read));
        }
        self.read.as_ref().map(|(_, r)| r)
    }

    /// `ids` built for the rendered stage, those not yet built this
    /// revision read from the shown map with the document's edits, the
    /// map opened once for them all.
    fn build(&mut self, app: &App, ids: &[TagId]) {
        let key = (app.shown_tags().rev(), app.shown_map_name().map(str::to_owned));
        if self.built_key.as_ref() != Some(&key) {
            self.built.clear();
            self.built_key = Some(key);
        }
        let missing: Vec<TagId> = ids.iter().copied().filter(|t| !self.built.contains_key(t)).collect();
        if missing.is_empty() {
            return;
        }
        let mut opened = app
            .open_shown_map_edited()
            .and_then(|map| app.shown_raw_files().map(|files| (map, files)));
        for t in missing {
            let built = match &mut opened {
                Ok((map, files)) => render::build(map, files, t).map(Arc::new),
                Err(e) => Err(format!("the map does not open: {e}")),
            };
            self.built.insert(t, built);
        }
    }

    /// The systems of the shown map's effects that emit `particle`, read
    /// once per particle and map (an effect newly pointed at it shows on
    /// the next map load).
    fn uses(&mut self, app: &App, particle: TagId) -> Vec<render::Use> {
        let map = app.shown_map_name().map(str::to_owned);
        if self.uses.as_ref().is_none_or(|(t, m, _)| *t != particle || *m != map) {
            let doc = app.shown_tags();
            let effects: Vec<(TagId, Effect)> = doc
                .tags()
                .iter()
                .filter(|t| t.group == fx::EFFE)
                .filter_map(|t| match fx::read(doc, t.id) {
                    Ok(Read::Effect(e)) => Some((t.id, e)),
                    _ => None,
                })
                .collect();
            self.uses = Some((particle, map, render::uses(particle, &effects)));
        }
        self.uses.as_ref().map(|(_, _, u)| u.clone()).unwrap_or_default()
    }

    /// The particle a system draws, read from the document.
    fn particle(&mut self, doc: &TagDoc, id: TagId) -> Option<&Particle> {
        if self.particles_rev != doc.rev() {
            self.particles.clear();
            self.particles_rev = doc.rev();
        }
        self.particles
            .entry(id)
            .or_insert_with(|| match fx::read(doc, id) {
                Ok(Read::Particle(p)) => Some(p),
                _ => None,
            })
            .as_ref()
    }
}

/// The first time `effect`'s preview shows a particle, within its length
/// (at most 20 s of it).
fn first_burst(effect: &Effect) -> Option<f32> {
    if effect.events.iter().all(|e| e.systems.is_empty()) {
        return None;
    }
    let ticks = (effect.length().min(20.0) / preview::TICK).ceil() as u32;
    (0..=ticks)
        .map(|i| i as f32 * preview::TICK)
        .find(|&t| !preview::effect(effect, t).is_empty())
}

// ---- shared rows -----------------------------------------------------

/// A bitmap's thumbnail as a texture, decoded once per map.
pub(super) fn thumb(
    app: &App,
    gpu: &mut Gpu<'_>,
    pictures: &mut crate::ui::map_list::MapListUi,
    st: &mut FxUi,
    id: TagId,
) -> Option<dear_imgui_rs::TextureId> {
    if id == TagId::NULL {
        return None;
    }
    let pic = st
        .thumbs
        .entry(id)
        .or_insert_with(|| app.bitmap_picture(id, 0).map(Arc::new))
        .as_ref()
        .ok()?
        .clone();
    pictures.picture(gpu, &format!("fx-thumb-{:x}", id.0), &pic)
}

/// A tag reference as words and **Open**: `label  name  [Open]`.
pub(super) fn tag_row(ui: &Ui, doc: &TagDoc, label: &str, id: TagId, actions: &mut Vec<Action>) {
    let _id = ui.push_id(format!("fx-ref-{label}-{:x}", id.0).as_str());
    ui.text_disabled(label);
    ui.same_line();
    ui.text(doc.tag_label(id.0));
    if id != TagId::NULL {
        ui.same_line();
        if controls::ghost(ui, "Open", "open") {
            open(actions, id);
        }
    }
}

/// Show tag `id` (its own view).
pub(super) fn open(actions: &mut Vec<Action>, id: TagId) {
    actions.push(Action::Navigate(NavAction::Go {
        tag: id,
        path: None,
        element: None,
    }));
}

/// Write `v` at `path` of `tag` as one undo step, as the panel writes a
/// typed value; a refusal is the panel's problem line.
pub(super) fn write(
    doc: &TagDoc,
    tag: TagId,
    path: &str,
    v: &Value,
    panel: &mut PanelState,
    actions: &mut Vec<Action>,
) {
    match tag_api::set_field(doc, tag, path, v) {
        Ok(a) => {
            actions.push(Action::Tag(a));
            actions.push(Action::Tag(TagAction::Seal));
        }
        Err(e) => panel.problem = Some(format!("{path}: {e}")),
    }
}

/// A number field: written when typing ends.
#[allow(clippy::too_many_arguments)]
pub(super) fn number_row(
    ui: &Ui,
    doc: &TagDoc,
    tag: TagId,
    path: &str,
    label: &str,
    value: f32,
    panel: &mut PanelState,
    actions: &mut Vec<Action>,
) {
    let mut v = value;
    ui.set_next_item_width(120.0);
    ui.input_float(format!("{label}##{path}"), &mut v);
    if ui.is_item_deactivated_after_edit() && v.is_finite() && v != value {
        write(doc, tag, path, &json!(v), panel, actions);
    }
}

/// A pair of numbers (bounds): written when typing ends.
#[allow(clippy::too_many_arguments)]
pub(super) fn pair_row(
    ui: &Ui,
    doc: &TagDoc,
    tag: TagId,
    path: &str,
    label: &str,
    value: [f32; 2],
    panel: &mut PanelState,
    actions: &mut Vec<Action>,
) {
    let mut v = value;
    ui.set_next_item_width(200.0);
    ui.input_float2(format!("{label}##{path}"), &mut v).build();
    if ui.is_item_deactivated_after_edit() && v.iter().all(|x| x.is_finite()) && v != value {
        write(doc, tag, path, &json!(v), panel, actions);
    }
}

/// A colour field as a swatch: a click opens the panel's colour dialog
/// on it (`element`, `offset` name the field).
#[allow(clippy::too_many_arguments)]
pub(super) fn swatch(
    ui: &Ui,
    doc: &TagDoc,
    tag: TagId,
    element: &[(u32, u32)],
    offset: u32,
    label: &str,
    rgb: [f32; 3],
    panel: &mut PanelState,
) {
    let _id = ui.push_id(format!("fx-swatch-{}", fx::path(element, offset)).as_str());
    let shown = rgb.map(|x| if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.0 });
    let clicked = ui
        .color_button_config("##swatch", [shown[0], shown[1], shown[2], 1.0])
        .flags(dear_imgui_rs::ColorButtonFlags::NO_TOOLTIP)
        .size([THUMB * 0.75, THUMB * 0.5])
        .build();
    if ui.is_item_hovered() {
        ui.set_item_tooltip(format!(
            "{label}: {:.3}, {:.3}, {:.3}. Click to pick",
            rgb[0], rgb[1], rgb[2]
        ));
    }
    if clicked
        && let Some((at, layout)) = doc.resolve(tag, element)
        && let Some(f) = layout.field_at(offset)
    {
        let f = f.clone();
        panel.colour = colour::Open::new(doc, tag, at + f.offset, &f, label);
    }
    ui.same_line();
    ui.text_disabled(label);
}

/// A property as a curve row: its name, the small plot with a marker at
/// `marker` (an input in 0 to 1), its output range, and **Edit curve...**
/// (the panel's curve dialog on its function field).
pub(super) fn prop_row(
    ui: &Ui,
    doc: &TagDoc,
    tag: TagId,
    p: &Prop,
    marker: Option<f32>,
    panel: &mut PanelState,
) {
    let _id = ui.push_id(fx::path(&p.element, p.offset).as_str());
    ui.text(p.name);
    match &p.function {
        Ok(f) => {
            curve::animation_plot(ui, f, marker);
            ui.same_line();
            ui.group(|| {
                let [lo, hi] = p.range();
                ui.text_disabled(format!("{} from {lo:.3} to {hi:.3}", f.kind.word()));
                ui.text_disabled(format!("input {}, range input {}", p.record.input, p.record.range_input));
                if controls::ghost(ui, "Edit curve...", "curve")
                    && let Some((at, layout)) = doc.resolve(tag, &p.element)
                    && let Some(field) = layout.field_at(p.function_offset())
                {
                    let field = field.clone();
                    panel.curve = Some(curve::Open::new(
                        tag,
                        at + field.offset,
                        &field,
                        &layout,
                        p.name,
                    ));
                }
            });
        }
        Err(why) => ui.text_disabled(format!("    No curve: {why}")),
    }
}

// ---- the stage -------------------------------------------------------

/// The preview clock: play or pause, restart, loop, speed and the time.
fn clock(ui: &Ui, st: &mut FxUi, length: f32) {
    let length = length.max(preview::TICK);
    if st.playing {
        st.time += ui.io().delta_time() * st.speed;
        if st.time > length {
            if st.looping {
                st.time %= length;
            } else {
                st.time = length;
                st.playing = false;
            }
        }
    }
    if controls::ghost(ui, if st.playing { "Pause" } else { "Play" }, "fx-play") {
        st.playing = !st.playing;
    }
    ui.same_line();
    if controls::ghost(ui, "Restart", "fx-restart") {
        st.time = 0.0;
        st.playing = true;
    }
    ui.same_line();
    crate::theme::checkbox(ui, "Loop##fx-loop", &mut st.looping);
    ui.same_line();
    ui.set_next_item_width(110.0);
    ui.slider_config("Speed##fx-speed", 0.1, 2.0).build(&mut st.speed);
    ui.same_line();
    ui.set_next_item_width(-1.0);
    let mut t = st.time;
    if ui.slider_config("##fx-time", 0.0, length).build(&mut t) {
        st.time = t;
        st.playing = false;
    }
}

/// A screen rectangle: origin and size.
#[derive(Clone, Copy)]
pub(super) struct Canvas {
    pub origin: [f32; 2],
    pub size: [f32; 2],
}

impl Canvas {
    /// A well as wide as the pane and `height` high, taking its place.
    pub(super) fn take(ui: &Ui, id: &str, height: f32) -> (Canvas, bool, bool) {
        let width = ui.content_region_avail()[0].max(120.0);
        let origin = ui.cursor_screen_pos();
        ui.invisible_button(id, [width, height]);
        let hovered = ui.is_item_hovered();
        let active = ui.is_item_active();
        let c = Canvas {
            origin,
            size: [width, height],
        };
        let dl = ui.get_window_draw_list();
        dl.add_rect(origin, c.corner(), theme::INPUT)
            .rounding(theme::control_r(6.0))
            .filled(true)
            .build();
        (c, hovered, active)
    }
    pub(super) fn corner(self) -> [f32; 2] {
        [self.origin[0] + self.size[0], self.origin[1] + self.size[1]]
    }
    /// A point of the `[0, 1]` square to the screen.
    pub(super) fn at(self, p: [f32; 2]) -> [f32; 2] {
        [self.origin[0] + p[0] * self.size[0], self.origin[1] + p[1] * self.size[1]]
    }
}

/// An ARGB word as an ImGui colour.
pub(super) fn argb(c: u32) -> [f32; 4] {
    [
        ((c >> 16) & 0xff) as f32 / 255.0,
        ((c >> 8) & 0xff) as f32 / 255.0,
        (c & 0xff) as f32 / 255.0,
        (c >> 24) as f32 / 255.0,
    ]
}

/// The orbit stage: the ground grid, the axes, each emitter's shape and
/// the particles, each coloured and sized by its particle's curves.
/// Dragging orbits, the wheel zooms.
fn stage(
    ui: &Ui,
    doc: &TagDoc,
    st: &mut FxUi,
    systems: &[(&fx::System, [f32; 2], usize)],
    dots: &[preview::Dot],
) {
    let (c, hovered, active) = Canvas::take(ui, "##fx-stage", STAGE);
    orbit(ui, st, hovered, active);
    let aspect = c.size[0] / c.size[1].max(1.0);
    let (yaw, pitch, distance) = (st.yaw, st.pitch, st.distance);
    // The picture's square is the height; the width is wider.
    let to_screen = move |p: [f32; 3]| {
        preview::project(p, yaw, pitch, distance).map(|([x, y], z)| {
            let x = 0.5 + (x - 0.5) / aspect;
            (c.at([x, y]), z)
        })
    };
    let dl = ui.get_window_draw_list();
    let _clip = dl.push_clip_rect(c.origin, c.corner(), true);
    // The ground grid, a world unit a square.
    for i in -4..=4 {
        let k = i as f32 * 0.5;
        for (a, b) in [([k, -2.0, 0.0], [k, 2.0, 0.0]), ([-2.0, k, 0.0], [2.0, k, 0.0])] {
            if let (Some((a, _)), Some((b, _))) = (to_screen(a), to_screen(b)) {
                dl.add_line(a, b, theme::RULE).build();
            }
        }
    }
    for (axis, colour) in [
        ([1.0, 0.0, 0.0], theme::AXIS_X),
        ([0.0, 1.0, 0.0], theme::AXIS_Y),
        ([0.0, 0.0, 1.0], theme::AXIS_Z),
    ] {
        if let (Some((a, _)), Some((b, _))) = (to_screen([0.0; 3]), to_screen(axis.map(|x: f32| x * 0.5))) {
            dl.add_line(a, b, colour).thickness(1.5).build();
        }
    }
    // Each emitter's shape, the selected system's bright.
    for (s, _, event) in systems {
        let picked = st.event == Some(*event) && st.system == Some(s.index as usize);
        let colour = if picked { theme::ACCENT } else { theme::DIM };
        for e in &s.emitters {
            for [a, b] in shape_lines(e) {
                if let (Some((a, _)), Some((b, _))) = (to_screen(a), to_screen(b)) {
                    dl.add_line(a, b, colour).build();
                }
            }
        }
    }
    // The particles, far first, each in its system's particle's look.
    let looks: Vec<Option<Particle>> = systems
        .iter()
        .map(|(s, _, _)| st.particle(doc, s.particle).cloned())
        .collect();
    let scale = c.size[1] / (2.0 * 0.577_35);
    let mut drawn: Vec<([f32; 2], f32, f32, [f32; 4])> = Vec::with_capacity(dots.len());
    for d in dots {
        let particle = systems
            .iter()
            .position(|(s, _, ev)| *ev == d.event && s.index as usize == d.system)
            .and_then(|k| looks[k].as_ref());
        let (colour, size) = preview::look(particle, d);
        if let Some((p, z)) = to_screen(d.position) {
            let r = (size * 0.5 * scale / z).clamp(1.0, 40.0);
            drawn.push((p, z, r, argb(colour)));
        }
    }
    drawn.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (p, _, r, colour) in &drawn {
        dl.add_circle(*p, *r, *colour).filled(true).build();
    }
    dl.add_text(
        [c.origin[0] + 8.0, c.origin[1] + 6.0],
        theme::WARN,
        format!("Schematic  \u{b7}  {} particles at {:.2} s", dots.len(), st.time),
    );
    let note = if systems.is_empty() {
        "No particle systems: sounds, decals and lights are not drawn here"
    } else {
        "Curves as dots: no movement, sprites, blending or lighting. Judge the look in the game"
    };
    dl.add_text(
        [c.origin[0] + 8.0, c.corner()[1] - 6.0 - ui.text_line_height()],
        theme::DIM,
        note,
    );
}

/// The stage's orbit camera driven by the pointer: a drag turns and
/// tilts, the wheel zooms.
fn orbit(ui: &Ui, st: &mut FxUi, hovered: bool, active: bool) {
    if active && ui.is_mouse_dragging(MouseButton::Left) {
        let d = ui.io().mouse_delta();
        st.yaw -= d[0] * 0.01;
        st.pitch = (st.pitch + d[1] * 0.01).clamp(-1.4, 1.4);
    }
    if hovered {
        let w = ui.io().mouse_wheel();
        if w != 0.0 {
            st.distance = (st.distance * (1.0 - 0.1 * w)).clamp(0.5, 200.0);
        }
    }
}

/// **Rendered** or **Schematic**, and the rendered stage's background.
fn view_switch(ui: &Ui, st: &mut FxUi) {
    let selected = match st.view {
        StageView::Rendered => 0,
        StageView::Schematic => 1,
    };
    if let Some(i) = controls::segmented(ui, &["Rendered", "Schematic"], "fx-view", selected) {
        st.view = if i == 0 { StageView::Rendered } else { StageView::Schematic };
    }
    if st.view == StageView::Rendered {
        ui.same_line();
        controls::toggle(ui, "Light stage", "fx-light-stage", &mut st.light_stage);
    }
}

/// The rendered stage's backgrounds (sRGB-encoded, as the picture).
const DARK_STAGE: [f64; 3] = [0.07, 0.08, 0.1];
const LIGHT_STAGE: [f64; 3] = [0.6, 0.62, 0.64];

/// How a rendered stage is framed: the orbit camera, or a particle alone
/// side on across one life (`n` births `spacing` apart, the clock's age
/// marked).
#[derive(Clone, Copy)]
enum Framing {
    Orbit,
    Strip { n: usize, spacing: f32, age: f32 },
}

/// The picture's size in pixels for a canvas of `points`: twice the
/// points (sharp on a Retina screen), in steps of 16 so a resize by a
/// point keeps the picture, at most 4096.
fn picture_size(points: [f32; 2]) -> [u32; 2] {
    points.map(|p| (((p * 2.0).max(16.0) as u32).div_ceil(16) * 16).min(4096))
}

/// The **Rendered** stage: `draws` (each particle tag's births) through the
/// game's particle draw (`app::fx::render`), what it is and is not under
/// it, and each system the game would not draw with why.
fn rendered(ui: &Ui, app: &App, gpu: &mut Gpu<'_>, st: &mut FxUi, draws: &[(TagId, Vec<Spawn>)], framing: Framing) {
    render_picture(ui, app, gpu, st, draws, framing, None);
}

/// Hover and the full editor share the game particle resources and camera.
/// The tooltip reserves pixels with a dummy so it cannot intercept input.
fn render_picture(
    ui: &Ui, app: &App, gpu: &mut Gpu<'_>, st: &mut FxUi, draws: &[(TagId, Vec<Spawn>)],
    framing: Framing, hover: Option<[f32; 2]>,
) {
    let doc = app.shown_tags();
    let (c, hovered, active) = if let Some(size) = hover {
        let origin = ui.cursor_screen_pos();
        ui.dummy(size);
        (Canvas { origin, size }, false, false)
    } else {
        Canvas::take(ui, "##fx-rendered", STAGE)
    };
    if matches!(framing, Framing::Orbit) {
        orbit(ui, st, hovered, active);
    }
    let size = picture_size(c.size);
    if st.rendered.as_ref().is_none_or(|r| r.stage.size() != size) {
        if let Some(old) = st.rendered.take() {
            let _ = gpu.renderer.unregister_external_texture(old.id);
        }
        let stage = render::Stage::new(gpu.device, size);
        match gpu.renderer.register_external_texture(stage.colour_view()) {
            Ok(id) => st.rendered = Some(RenderedStage { stage, id, drawn: None }),
            Err(e) => {
                ui.text_colored(theme::WARN, format!("{} No picture: {e}", icon::ALERT));
                return;
            }
        }
    }
    let tags: Vec<TagId> = draws.iter().map(|(t, _)| *t).collect();
    st.build(app, &tags);
    let rev = doc.rev();
    let Some(r) = st.rendered.as_mut() else {
        return;
    };
    let mut refused: Vec<(TagId, String)> = Vec::new();
    let mut drawn: Vec<(TagId, &'static str)> = Vec::new();
    for t in &tags {
        match st.built.get(t) {
            Some(Ok(system)) => match r.stage.prepare(gpu.device, gpu.queue, rev, system) {
                Ok(()) => drawn.push((*t, system.template)),
                Err(e) => refused.push((*t, e)),
            },
            Some(Err(e)) => refused.push((*t, e.clone())),
            None => {}
        }
    }
    let camera = match framing {
        Framing::Orbit => render::orbit_camera(st.yaw, st.pitch, st.distance, size),
        Framing::Strip { n, spacing, .. } => render::strip_camera(n, spacing, size),
    };
    let background = if st.light_stage { LIGHT_STAGE } else { DARK_STAGE };
    // What the picture shows: redrawn only when it changes.
    let mut key: Vec<u32> = vec![rev as u32, (rev >> 32) as u32, st.light_stage as u32];
    key.extend(camera.position.iter().chain(&camera.forward).map(|f| f.to_bits()));
    for (t, births) in draws {
        key.push(t.0);
        key.push(births.len() as u32);
        key.extend(births.iter().take(64).flat_map(|b| [b.age.to_bits(), b.position[0].to_bits()]));
    }
    key.push(drawn.len() as u32);
    if r.drawn.as_ref() != Some(&key) {
        r.stage.draw(gpu.device, gpu.queue, &camera, background, draws);
        r.drawn = Some(key);
    }
    let dl = ui.get_window_draw_list();
    {
        let _clip = dl.push_clip_rect(c.origin, c.corner(), true);
        dl.add_image_rounded(r.id.texture_id(), c.origin, c.corner(), [0.0, 0.0], [1.0, 1.0], [1.0; 4], theme::container_r(0.0), dear_imgui_rs::DrawFlags::ROUND_ALL);
        if hover.is_some() {
            drop(_clip);
            if let Some((_, reason)) = refused.first() {
                let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + c.size[0]);
                ui.text_wrapped(reason);
            } else {
                ui.text_disabled("GPU particles · studio motion · unlit");
            }
            return;
        }
        if let Framing::Strip { n, spacing, age } = framing {
            // The clock's age along the strip.
            let y = render::strip_y(age * (n.max(2) - 1) as f32, n, spacing);
            let m = camera.view_projection();
            let v = frame_scene::transform(&m, [0.0, y, 0.0, 1.0]);
            if v[3] > 0.0 {
                let x = c.at([0.5 + 0.5 * v[0] / v[3], 0.0])[0];
                dl.add_line([x, c.origin[1]], [x, c.corner()[1]], theme::WARN).build();
            }
            dl.add_text([c.origin[0] + 8.0, c.corner()[1] - 6.0 - ui.text_line_height()], theme::DIM, "birth");
            dl.add_text([c.corner()[0] - 48.0, c.corner()[1] - 6.0 - ui.text_line_height()], theme::DIM, "death");
        }
        let count: usize = draws.iter().map(|(_, b)| b.len()).sum();
        let head = match framing {
            Framing::Orbit => format!("Rendered  \u{b7}  {count} particles at {:.2} s  \u{b7}  the game's particle draw", st.time),
            Framing::Strip { .. } => "Rendered  \u{b7}  one life of 1 s, birth to death  \u{b7}  the game's particle draw".to_owned(),
        };
        dl.add_text([c.origin[0] + 8.0, c.origin[1] + 6.0], if st.light_stage { theme::INPUT } else { theme::TEXT }, head);
    }
    if draws.is_empty() {
        ui.text_disabled("No particle systems at this time: sounds, decals, lights and other parts are not drawn here");
    }
    for (t, template) in &drawn {
        let short = template.rsplit('\\').next().unwrap_or(template);
        ui.text_disabled(format!("{}  \u{b7}  {short}", doc.tag_label(t.0)));
    }
    for (t, why) in &refused {
        ui.text_colored(theme::WARN, format!("{} {} not drawn: {why}", icon::ALERT, doc.tag_label(t.0)));
    }
    ui.text_wrapped(render::APPROXIMATIONS);
}

/// An emitter's shape as lines in its space: a sprayer's cone, a ring, a
/// globe's three circles, a rectangle or a line, from its radius and
/// angle at the middle of their inputs.
fn shape_lines(e: &Emitter) -> Vec<[[f32; 3]; 2]> {
    let mid = preview::inputs(0.5, 0.0, [0.5; 4], 0.0, 0.0);
    let r2 = e.prop(0x7c).map_or(0.0, |p| p.value(&mid));
    let r1 = e.prop(0x8c).map_or(0.0, |p| p.value(&mid)).to_radians();
    let r2 = if r2.is_finite() { r2 } else { 0.0 };
    let r1 = if r1.is_finite() { r1 } else { 0.0 };
    let o = e.offset;
    let at = |p: [f32; 3]| [o[0] + p[0], o[1] + p[1], o[2] + p[2]];
    let circle = |f: &dyn Fn(f32) -> [f32; 3]| -> Vec<[[f32; 3]; 2]> {
        (0..32)
            .map(|i| {
                let a = i as f32 / 32.0 * std::f32::consts::TAU;
                let b = (i + 1) as f32 / 32.0 * std::f32::consts::TAU;
                [at(f(a)), at(f(b))]
            })
            .collect()
    };
    let ring = |r: f32| circle(&move |a: f32| [0.0, r * a.sin(), r * a.cos()]);
    let cone = |t: f32| -> Vec<[[f32; 3]; 2]> {
        let mut v: Vec<[[f32; 3]; 2]> = (0..8)
            .map(|i| {
                let a = i as f32 / 8.0 * std::f32::consts::TAU;
                [at([0.0; 3]), at([t.cos(), a.sin() * t.sin(), a.cos() * t.sin()])]
            })
            .collect();
        v.push([at([0.0; 3]), at([1.0, 0.0, 0.0])]);
        v
    };
    match e.shape {
        0 => cone(r1),
        1 | 8 => ring(r2.max(0.05)),
        4 => {
            let mut v = ring(r2.max(0.05));
            v.extend(cone(r1));
            v
        }
        2 | 3 | 5 => {
            let r = r2.max(0.05);
            let mut v = ring(r);
            v.extend(circle(&move |a: f32| [r * a.cos(), 0.0, r * a.sin()]));
            v.extend(circle(&move |a: f32| [r * a.cos(), r * a.sin(), 0.0]));
            v
        }
        6 | 7 => {
            let c = [[0.0, -1.0, -1.0], [0.0, 1.0, -1.0], [0.0, 1.0, 1.0], [0.0, -1.0, 1.0]];
            (0..4).map(|i| [at(c[i]), at(c[(i + 1) % 4])]).collect()
        }
        9 => vec![[at([0.0, -r2, 0.0]), at([0.0, r2, 0.0])]],
        _ => Vec::new(),
    }
}

// ---- Effect ----------------------------------------------------------

/// The **Effect** tab: [`super::rich::TagView::draw`] of the `effect` view.
pub fn draw_effect(ui: &Ui, app: &App, tag: TagId, cx: &mut ViewCx<'_, '_>, actions: &mut Vec<Action>) {
    let doc = app.shown_tags();
    let st = &mut *cx.fx;
    let e = match st.read(app, tag) {
        Some(Ok(Read::Effect(e))) => e.clone(),
        Some(Err(why)) => {
            refused(ui, why);
            return;
        }
        _ => return,
    };
    if let Some(why) = doc.refusal(tag) {
        ui.text_colored(theme::WARN, format!("{} Read only: {why}", icon::ALERT));
    }
    // Header: the locations and the looping sound.
    if e.locations.is_empty() {
        ui.text_disabled("Locations: none (every part plays at the object's origin)");
    } else {
        ui.text_disabled(format!("Locations: {}", e.locations.join(", ")));
    }
    tag_row(ui, doc, "Looping sound", e.looping_sound, actions);
    // The preview.
    let length = e.length();
    clock(ui, st, length);
    let timeline = e.timeline();
    let systems: Vec<(&fx::System, [f32; 2], usize)> = e
        .events
        .iter()
        .zip(&timeline)
        .enumerate()
        .flat_map(|(i, (ev, w))| ev.systems.iter().map(move |s| (s, *w, i)))
        .collect();
    let dots = preview::effect(&e, st.time);
    view_switch(ui, st);
    match st.view {
        StageView::Rendered => {
            let draws = render::births_by_particle(&e, &dots, st.time);
            rendered(ui, app, &mut *cx.gpu, st, &draws, Framing::Orbit);
        }
        StageView::Schematic => stage(ui, doc, st, &systems, &dots),
    }
    if dots.is_empty()
        && let Some(t) = first_burst(&e)
        && controls::ghost(ui, "Go to first burst", "fx-first-burst")
    {
        st.time = t;
        st.playing = false;
    }
    // The track view.
    tracks(ui, doc, &e, &timeline, st, actions);
    // The selection.
    let _off = theme::off(ui, doc.refusal(tag));
    if let Some(i) = st.event
        && let Some(ev) = e.events.get(i)
    {
        ui.separator();
        ui.text(format!("Event {i}"));
        pair_row(ui, doc, tag, &fx::path(&ev.element, 0x8), "Delay (s)", ev.delay, cx.panel, actions);
        pair_row(ui, doc, tag, &fx::path(&ev.element, 0x10), "Duration (s)", ev.duration, cx.panel, actions);
        number_row(ui, doc, tag, &fx::path(&ev.element, 0x4), "Skip fraction", ev.skip_fraction, cx.panel, actions);
        if ev.beams + ev.accelerations > 0 {
            ui.text_disabled(format!(
                "{} beams and {} accelerations (Tag data shows them; no consumer is traced)",
                ev.beams, ev.accelerations
            ));
        }
        for p in &ev.parts {
            let _id = ui.push_id(format!("fx-part-{}", p.index).as_str());
            ui.text(format!("Part {}: {}", p.index, part_word(p.group)));
            ui.same_line();
            ui.text_disabled(doc.tag_label(p.reference.0));
            if p.reference != TagId::NULL {
                ui.same_line();
                if controls::ghost(ui, "Open", "open") {
                    open(actions, p.reference);
                }
            }
            ui.text_disabled(format!(
                "    at {}",
                location_name(&e, i32::from(p.location))
            ));
            pair_row(ui, doc, tag, &fx::path(&p.element, 0x14), "Velocity", p.velocity, cx.panel, actions);
        }
        if let Some(s) = st.system.and_then(|k| ev.systems.get(k)) {
            let marker = (st.time / length).clamp(0.0, 1.0);
            system_detail(ui, doc, tag, &e, s, Some(marker), cx.panel, actions);
        }
    }
    drop(_off);
    colour::draw(ui, doc, cx.panel, actions);
    curve::draw(ui, doc, cx.panel, actions);
}

/// Why the tag has no view, with **Tag data** to fall back on.
fn refused(ui: &Ui, why: &str) {
    ui.text_colored(theme::WARN, format!("{} {why}", icon::ALERT));
    ui.text_disabled("Tag data shows every field of this tag.");
}

/// A part's type group in words.
pub(super) fn part_word(group: map::FourCC) -> String {
    match &group.0 {
        b"snd!" => "sound".into(),
        b"deca" => "decal".into(),
        b"ligh" => "light".into(),
        b"jpt!" => "damage".into(),
        b"effe" => "effect".into(),
        b"obje" => "object".into(),
        b"MGS2" => "light volume".into(),
        b"tdtl" => "liquid".into(),
        b"cont" => "contrail".into(),
        b"lens" => "lens flare".into(),
        b"\xff\xff\xff\xff" => "none".into(),
        _ => tags::defs::fourcc_text(group),
    }
}

fn location_name(e: &Effect, i: i32) -> String {
    usize::try_from(i)
        .ok()
        .and_then(|i| e.locations.get(i))
        .map_or_else(|| "no location (the origin)".to_owned(), |l| format!("location {i} ({l})"))
}

/// The events as tracks: a ruler, then per event its bar (its delay
/// faint), a row per part (a mark at the event's start, the part's type
/// and tag; a click opens the tag) and a row per particle system (a bar
/// over the event; a click shows it below). Clicking the ruler moves the
/// clock.
fn tracks(
    ui: &Ui,
    doc: &TagDoc,
    e: &Effect,
    timeline: &[[f32; 2]],
    st: &mut FxUi,
    actions: &mut Vec<Action>,
) {
    let rows: usize = 1 + e
        .events
        .iter()
        .map(|ev| 1 + ev.parts.len() + ev.systems.len())
        .sum::<usize>();
    let height = rows as f32 * ROW + 4.0;
    let width = ui.content_region_avail()[0].max(LABELS + 120.0);
    let origin = ui.cursor_screen_pos();
    let dl = ui.get_window_draw_list();
    dl.add_rect(origin, [origin[0] + width, origin[1] + height], theme::INPUT)
        .rounding(theme::control_r(6.0))
        .filled(true)
        .build();
    let length = e.length() * 1.05;
    let x0 = origin[0] + LABELS;
    let span = width - LABELS - 8.0;
    let x = move |t: f32| x0 + (t / length).clamp(0.0, 1.0) * span;
    // The ruler: a tick every tenth of the length, rounded.
    let step = nice_step(length / 8.0);
    let mut t = 0.0;
    while t <= length {
        let px = x(t);
        dl.add_line([px, origin[1] + 2.0], [px, origin[1] + height - 2.0], theme::RULE).build();
        dl.add_text([px + 2.0, origin[1] + 3.0], theme::DIM, format!("{t:.2}"));
        t += step;
    }
    ui.set_cursor_screen_pos([x0, origin[1]]);
    ui.invisible_button("##fx-ruler", [span.max(1.0), ROW]);
    if ui.is_item_active() {
        let mx = ui.io().mouse_pos()[0];
        st.time = ((mx - x0) / span).clamp(0.0, 1.0) * length;
        st.playing = false;
    }
    let mut row = 1usize;
    let row_y = |r: usize| origin[1] + 2.0 + r as f32 * ROW;
    // One draw list at a time: the labels draw through the one above.
    let label = |ui: &Ui, r: usize, id: String, text: &str, colour: [f32; 4]| -> bool {
        let y = row_y(r);
        ui.set_cursor_screen_pos([origin[0] + 4.0, y]);
        let clicked = ui.invisible_button(id, [LABELS - 8.0, ROW - 2.0]);
        let hot = ui.is_item_hovered();
        dl.add_text(
            [origin[0] + 8.0, y + 3.0],
            if hot { theme::TEXT } else { colour },
            text,
        );
        clicked
    };
    for (i, (ev, [start, end])) in e.events.iter().zip(timeline).enumerate() {
        let y = row_y(row);
        let picked = st.event == Some(i) && st.system.is_none();
        let wait = start - ev.delay_mid();
        dl.add_rect([x(wait), y + 6.0], [x(*start), y + ROW - 6.0], theme::RULE)
            .filled(true)
            .build();
        dl.add_rect([x(*start), y + 3.0], [x(*end).max(x(*start) + 2.0), y + ROW - 3.0], if picked { theme::ACCENT } else { theme::DIM })
            .filled(true)
            .build();
        let looped = if i as i16 == e.loop_start_event { "  (loops from here)" } else { "" };
        if label(ui, row, format!("##fx-ev-{i}"), &format!("Event {i}{looped}"), if picked { theme::ACCENT } else { theme::TEXT }) {
            st.event = Some(i);
            st.system = None;
        }
        row += 1;
        for p in &ev.parts {
            let y = row_y(row);
            let px = x(*start);
            dl.add_triangle([px, y + 4.0], [px + 5.0, y + ROW * 0.5], [px, y + ROW - 4.0], theme::WARN)
                .filled(true)
                .build();
            dl.add_text([px + 8.0, y + 3.0], theme::DIM, doc.tag_label(p.reference.0));
            let text = format!("  {}", part_word(p.group));
            if label(ui, row, format!("##fx-part-{i}-{}", p.index), &text, theme::DIM) && p.reference != TagId::NULL {
                open(actions, p.reference);
            }
            if ui.is_item_hovered() {
                ui.set_item_tooltip(format!("{}: click to open", doc.tag_label(p.reference.0)));
            }
            row += 1;
        }
        for s in &ev.systems {
            let y = row_y(row);
            let picked = st.event == Some(i) && st.system == Some(s.index as usize);
            let colour = if picked { theme::ACCENT } else { theme::OK };
            dl.add_rect([x(*start), y + 5.0], [x(*end).max(x(*start) + 2.0), y + ROW - 5.0], colour)
                .filled(true)
                .build();
            dl.add_text([x(*start) + 4.0, y + 3.0], theme::INPUT, doc.tag_label(s.particle.0));
            let text = format!("  particles ({} emitters)", s.emitters.len());
            if label(ui, row, format!("##fx-sys-{i}-{}", s.index), &text, colour) {
                st.event = Some(i);
                st.system = Some(s.index as usize);
            }
            row += 1;
        }
    }
    // The clock.
    let px = x(st.time);
    dl.add_line([px, origin[1]], [px, origin[1] + height], theme::WARN).thickness(1.5).build();
    ui.set_cursor_screen_pos([origin[0], origin[1] + height + 4.0]);
    ui.dummy([width, 0.0]);
}

/// A ruler step of 1, 2 or 5 times a power of ten near `raw`.
fn nice_step(raw: f32) -> f32 {
    if !(raw.is_finite() && raw > 0.0) {
        return 1.0;
    }
    let p = 10f32.powf(raw.log10().floor());
    [1u8, 2, 5, 10]
        .into_iter()
        .map(|k| f32::from(k) * p)
        .find(|s| *s >= raw)
        .unwrap_or(10.0 * p)
}

/// A particle system: its particle, location and emitters, each with its
/// shape and its properties as curves.
#[allow(clippy::too_many_arguments)]
fn system_detail(
    ui: &Ui,
    doc: &TagDoc,
    tag: TagId,
    e: &Effect,
    s: &fx::System,
    marker: Option<f32>,
    panel: &mut PanelState,
    actions: &mut Vec<Action>,
) {
    ui.separator();
    ui.text(format!("Particle system {}", s.index));
    tag_row(ui, doc, "Particle", s.particle, actions);
    ui.text_disabled(format!("At {}", location_name(e, s.location)));
    emitters(ui, doc, tag, &s.emitters, marker, panel, actions);
}

/// Each emitter's shape, movement, offset and curves.
pub(super) fn emitters(
    ui: &Ui,
    doc: &TagDoc,
    tag: TagId,
    list: &[Emitter],
    marker: Option<f32>,
    panel: &mut PanelState,
    actions: &mut Vec<Action>,
) {
    for em in list {
        let _id = ui.push_id(fx::path(&em.element, 0).as_str());
        if !theme::fold(ui, format!("Emitter {}: {}", em.index, fx::shape_name(em.shape)), true) {
            continue;
        }
        // The shape as its index; the names are the PRTM definition's (S).
        let mut shape = em.shape as i32;
        ui.set_next_item_width(120.0);
        if ui.input_int(format!("Shape ({})", fx::shape_name(em.shape)), &mut shape)
            && (0..10).contains(&shape)
        {
            write(doc, tag, &fx::path(&em.element, 0x78), &json!(shape), panel, actions);
        }
        tag_row(ui, doc, "Movement", em.movement, actions);
        let mut offset = em.offset;
        ui.set_next_item_width(240.0);
        ui.input_float3("Offset##fx-offset", &mut offset).build();
        if ui.is_item_deactivated_after_edit() && offset != em.offset {
            write(doc, tag, &fx::path(&em.element, 0x9c), &json!(offset), panel, actions);
        }
        for p in &em.props {
            prop_row(ui, doc, tag, p, marker, panel);
        }
    }
}

// ---- Particle --------------------------------------------------------

/// The **Particle** tab: the sprite (the first bitmap parameter) with its
/// thumbnail, the shader template, the curves over a particle's life with
/// a strip of how it looks at each age, the collision and death effects,
/// and the particle's own systems.
pub fn draw_particle(ui: &Ui, app: &App, tag: TagId, cx: &mut ViewCx<'_, '_>, actions: &mut Vec<Action>) {
    let doc = app.shown_tags();
    let p = match cx.fx.read(app, tag) {
        Some(Ok(Read::Particle(p))) => p.clone(),
        Some(Err(why)) => {
            refused(ui, why);
            return;
        }
        _ => return,
    };
    if let Some(why) = doc.refusal(tag) {
        ui.text_colored(theme::WARN, format!("{} Read only: {why}", icon::ALERT));
    }
    // In use: an effect that emits it, or the particle alone.
    let uses = cx.fx.uses(app, tag);
    in_use(ui, doc, cx.fx, &uses, actions);
    let effect = cx.fx.in_use.and_then(|id| match fx::read(doc, id) {
        Ok(Read::Effect(e)) => Some(e),
        _ => None,
    });
    // A clock over the effect, or over one life.
    clock(ui, cx.fx, effect.as_ref().map_or(1.0, Effect::length));
    let age = cx.fx.time.clamp(0.0, 1.0);
    view_switch(ui, cx.fx);
    match (cx.fx.view, &effect) {
        (StageView::Rendered, Some(e)) => {
            let dots = preview::effect(e, cx.fx.time);
            let draws = render::births_by_particle(e, &dots, cx.fx.time);
            rendered(ui, app, &mut *cx.gpu, cx.fx, &draws, Framing::Orbit);
        }
        (StageView::Rendered, None) => {
            let n = 8;
            let spacing = strip_spacing(&p);
            let draws = vec![(tag, render::strip(n, 1.0, spacing))];
            rendered(ui, app, &mut *cx.gpu, cx.fx, &draws, Framing::Strip { n, spacing, age });
        }
        (StageView::Schematic, Some(e)) => {
            let timeline = e.timeline();
            let systems: Vec<(&fx::System, [f32; 2], usize)> = e
                .events
                .iter()
                .zip(&timeline)
                .enumerate()
                .flat_map(|(i, (ev, w))| ev.systems.iter().map(move |s| (s, *w, i)))
                .collect();
            let dots = preview::effect(e, cx.fx.time);
            stage(ui, doc, cx.fx, &systems, &dots);
        }
        (StageView::Schematic, None) => life_strip(ui, &p, age),
    }
    tag_row(ui, doc, "Shader template", p.template, actions);
    if p.sequence_count > 0 {
        ui.text_disabled(format!(
            "Sprites {} to {} of the bitmap",
            p.first_sequence,
            i32::from(p.first_sequence) + i32::from(p.sequence_count) - 1
        ));
    }
    if theme::fold(ui, format!("Bitmaps and values ({})##fx-params", p.parameters.len()), true) {
        for x in &p.parameters {
            let _id = ui.push_id(format!("fx-param-{}", x.index).as_str());
            if let Some(tex) = thumb(app, cx.gpu, cx.pictures, cx.fx, x.bitmap) {
                controls::media_image(ui, tex, [THUMB, THUMB]);
                ui.same_line();
            }
            ui.group(|| {
                ui.text(&x.name);
                if x.bitmap != TagId::NULL {
                    tag_row(ui, doc, "Bitmap", x.bitmap, actions);
                } else {
                    ui.text_disabled(format!(
                        "value {:.3}, colour {:.2} {:.2} {:.2}",
                        x.value, x.colour[0], x.colour[1], x.colour[2]
                    ));
                }
            });
        }
    }
    let _off = theme::off(ui, doc.refusal(tag));
    if theme::fold(ui, "Over a particle's life##fx-life", true) {
        for prop in &p.props {
            prop_row(ui, doc, tag, prop, Some(age), cx.panel);
        }
    }
    tag_row(ui, doc, "Collision effect", p.collision_effect, actions);
    tag_row(ui, doc, "Death effect", p.death_effect, actions);
    if !p.systems.is_empty() && theme::fold(ui, format!("Systems ({})##fx-own", p.systems.len()), false) {
        for s in &p.systems {
            ui.text(format!("System {}", s.index));
            tag_row(ui, doc, "Particle", s.particle, actions);
            emitters(ui, doc, tag, &s.emitters, None, cx.panel, actions);
        }
    }
    drop(_off);
    colour::draw(ui, doc, cx.panel, actions);
    curve::draw(ui, doc, cx.panel, actions);
}

/// The **In use** row of a particle: the effects of the map whose
/// systems emit it, each drawing it there when picked, and **Alone**.
fn in_use(ui: &Ui, doc: &TagDoc, st: &mut FxUi, uses: &[render::Use], actions: &mut Vec<Action>) {
    let mut effects: Vec<TagId> = Vec::new();
    for u in uses {
        if !effects.contains(&u.effect) {
            effects.push(u.effect);
        }
    }
    if effects.is_empty() {
        ui.text_disabled("In use \u{b7} no effect of this map emits it: drawn alone");
        st.in_use = None;
        return;
    }
    let shown = st.in_use.filter(|e| effects.contains(e));
    if shown != st.in_use {
        st.in_use = shown;
    }
    ui.text(format!(
        "In use \u{b7} {} {} \u{b7} {}",
        effects.len(),
        if effects.len() == 1 { "effect" } else { "effects" },
        shown.map_or_else(|| "drawn alone".to_owned(), |e| format!("drawn in {}", doc.tag_label(e.0)))
    ));
    if let Some(e) = shown {
        ui.same_line();
        if controls::ghost(ui, "Open effect", "fx-in-use-open") {
            open(actions, e);
        }
    }
    let height = ui.text_line_height_with_spacing();
    let rows = effects.len() + 1;
    theme::bounded_list(ui, "##fx-in-use", ui.content_region_avail()[0], height, rows, 5, || {
        if controls::option_row(ui, "Alone, across one life##fx-in-use-alone", shown.is_none()) {
            st.in_use = None;
            st.time = 0.0;
        }
        for (i, e) in effects.iter().enumerate() {
            let n = uses.iter().filter(|u| u.effect == *e).count();
            let label = format!(
                "{}  ({n} {})##fx-in-use-{i}",
                doc.tag_label(e.0),
                if n == 1 { "system" } else { "systems" }
            );
            if controls::option_row(ui, label, shown == Some(*e)) {
                st.in_use = Some(*e);
                st.time = match fx::read(doc, *e) {
                    Ok(Read::Effect(effect)) => first_burst(&effect).unwrap_or(0.0),
                    _ => 0.0,
                };
            }
        }
    });
}

/// How far apart a particle alone is drawn across its life: its quad is
/// twice its size across (`particle_definition`'s corners), so a little
/// over twice the largest size its curve reaches.
fn strip_spacing(p: &Particle) -> f32 {
    let biggest = (0..12)
        .map(|i| preview::look(Some(p), &dot_at(i as f32 / 11.0)).1)
        .fold(0.0f32, f32::max);
    (2.2 * biggest).clamp(0.02, 50.0)
}

/// Twelve particles across a life (birth left, death right), each in its
/// colour, alpha and size at that age, the clock's age marked.
fn life_strip(ui: &Ui, p: &Particle, age: f32) {
    let (c, _, _) = Canvas::take(ui, "##fx-life-strip", 72.0);
    let dl = ui.get_window_draw_list();
    let n = 12;
    let sizes: Vec<f32> = (0..n)
        .map(|i| {
            let d = dot_at(i as f32 / (n - 1) as f32);
            preview::look(Some(p), &d).1
        })
        .collect();
    let biggest = sizes.iter().copied().fold(0.0f32, f32::max).max(1e-6);
    for i in 0..n {
        let a = i as f32 / (n - 1) as f32;
        let (colour, size) = preview::look(Some(p), &dot_at(a));
        let r = (size / biggest * 26.0).clamp(1.0, 26.0);
        let centre = c.at([0.04 + 0.92 * a, 0.5]);
        dl.add_circle(centre, r, argb(colour)).filled(true).build();
    }
    let x = c.at([0.04 + 0.92 * age, 0.0])[0];
    dl.add_line([x, c.origin[1]], [x, c.origin[1] + c.size[1]], theme::WARN).build();
    dl.add_text([c.origin[0] + 6.0, c.origin[1] + 4.0], theme::DIM, "birth");
    dl.add_text([c.corner()[0] - 40.0, c.origin[1] + 4.0], theme::DIM, "death");
}

fn dot_at(age: f32) -> preview::Dot {
    preview::Dot {
        position: [0.0; 3],
        age,
        random: [0.5; 4],
        ..Default::default()
    }
}

#[cfg(test)]
mod burst_tests {
    use super::*;

    #[test]
    fn an_effect_with_no_particle_systems_has_no_burst() {
        let e = Effect {
            locations: Vec::new(),
            loop_start_event: -1,
            looping_sound: TagId::NULL,
            events: Vec::new(),
        };
        assert_eq!(first_burst(&e), None);
    }

    #[test]
    fn the_rendered_picture_is_twice_the_points_in_steps_of_sixteen() {
        assert_eq!(picture_size([300.0, 240.0]), [608, 480]);
        // A point either way keeps the picture: no new texture a resize.
        assert_eq!(picture_size([300.4, 240.0]), picture_size([303.0, 240.0]));
        assert_eq!(picture_size([0.0, 3000.0]), [16, 4096]);
    }
}
