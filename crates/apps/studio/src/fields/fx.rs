//! What a card shows of an effect, a particle or a decal ([`FxUi::hover`]),
//! and the **Sky** view ([`sky`]) with the rows it is made of. An effect and
//! the kinds beside it open in a screen of their own
//! (docs/apps/studio/design/effect.md).

use crate::ui::kit::field::{Change, Number, TagField, TagHit};
use crate::ui::kit::form::{Property, sheet::Grid};
use crate::ui::kit::icon::Icon;
use crate::ui::tags::{class, preview as peek};
use tags::repo::TagKey;
use std::collections::HashMap;
use std::sync::Arc;

use dear_imgui_rs::Ui;
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;
use serde_json::{Value, json};

use super::rich::ViewCx;
use super::{PanelState, colour};
use crate::ui::kit::colour::ColourField;
use crate::ui::kit::tips;
use tips::Tip;
use crate::App;
use crate::app::fx::{self, Effect, Particle, Read, preview, render};
use crate::app::map_pack::Picture;
use crate::app::{Action, NavAction, TagAction, TagDoc, tag_api};
use crate::theme;
use crate::viewport::Gpu;

pub mod sky;

mod hover;

/// A thumbnail's side, in points.
const THUMB: f32 = 40.0;

/// What a read is of.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    tag: TagId,
    rev: u64,
    map: Option<String>,
}

/// The card's picture on the GPU, the window's texture of it, and what it
/// last drew.
struct Rendered {
    stage: render::Stage,
    id: ExternalTextureId,
    drawn: Option<Vec<u32>>,
}

/// The sky's dome picture on the GPU.
struct Dome {
    id: ExternalTextureId,
    _texture: wgpu::Texture,
    size: [u32; 2],
}

/// What a card or the sky's view shows, never what the document holds.
#[derive(Default)]
pub struct FxUi {
    read: Option<(Key, Result<Read, String>)>,
    thumbs: HashMap<TagId, Result<Arc<Picture>, String>>,
    thumbs_map: Option<String>,
    /// The card's clock, in seconds.
    time: f32,
    dome: Option<(Key, Result<Dome, String>)>,
    rendered: Option<Rendered>,
    /// Each particle built for the card, per document revision and map.
    built: HashMap<TagId, Result<Arc<render::System>, String>>,
    built_key: Option<(u64, Option<String>)>,
}

impl FxUi {
    /// The read of `tag` at the document's revision, cached.
    fn read(&mut self, app: &App, tag: TagId) -> Option<&Result<Read, String>> {
        let doc = app.shown_tags();
        let key = Key { tag, rev: doc.rev(), map: app.shown_map_name().map(str::to_owned) };
        if self.thumbs_map != key.map {
            self.thumbs.clear();
            self.thumbs_map = key.map.clone();
        }
        if self.read.as_ref().is_none_or(|(k, _)| *k != key) {
            let another = self.read.as_ref().is_none_or(|(k, _)| k.tag != tag || k.map != key.map);
            let read = fx::read(doc, tag);
            if another {
                // An effect starts where there is something to see.
                self.time = match &read {
                    Ok(Read::Effect(e)) => first_burst(e).unwrap_or(0.0),
                    _ => 0.0,
                };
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

/// Material, Effect and Model have screens of their own. The registry
/// requires a panel callback too. A panel without that screen uses Form.
pub(super) fn show_fields(_: &Ui, _: &App, _: TagId, cx: &mut ViewCx<'_, '_>, _: &mut Vec<Action>) {
    cx.panel.settings.tab = super::rich::DATA_TAB.to_owned();
}

pub(super) use self::show_fields as placeholder;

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

/// Align every value in this view. In a narrow pane use inspector labels.
fn row(ui: &Ui, id: &str, tip: Tip<'_>, field: impl FnOnce(f32)) {
    let property = Property { id, tip, fixed: true, ..Default::default() };
    if Grid::inset(ui.content_region_avail()[0], 0.0).stacked {
        property.show(ui, |w, _| field(w));
    } else {
        property.form(ui, |w, _| field(w));
    }
}

/// One reference with Open and the same hover card as the form.
pub(super) fn tag_row(ui: &Ui, doc: &TagDoc, label: &str, id: TagId, actions: &mut Vec<Action>) {
    tag_row_with_thumb(ui, doc, label, id, actions, None);
}

/// A bitmap's thumbnail belongs to the tooltip, never a second line.
pub(super) fn tag_row_with_thumb(
    ui: &Ui, doc: &TagDoc, label: &str, id: TagId, actions: &mut Vec<Action>, thumb: Option<(dear_imgui_rs::TextureId, f32)>,
) {
    let _id = ui.push_id(format!("fx-ref-{label}-{:x}", id.0).as_str());
    let tag = doc.tag(id);
    let missing = id != TagId::NULL && tag.is_none();
    let path = tag.map_or(if missing { "Missing tag" } else { "" }, |t| t.name.as_str());
    let class = tag.map(|t| tags::defs::fourcc_text(t.group)).unwrap_or_default();
    let tip = Tip::new(label, "Open the referenced tag").note(path).picture(thumb.map(|(texture, _)| texture));
    row(ui, "fx-reference", tip, |width| {
        let hit = TagField {
            id: "fx-tag",
            tip,
            icon: tag.map_or(Icon::Label, |t| class::icon(t.group)),
            path,
            class: &class,
            missing,
            takes: &[],
            width,
            change: Change::None,
            off: Some("Choose another tag in Form"),
        }.show(ui);
        if let Some(tag) = tag {
            peek::offer(ui, &TagKey::new(tag.group, &tag.name), "Open the referenced tag");
        }
        if tag.is_some() && hit == Some(TagHit::Open) {
            open(actions, id);
        }
    });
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

/// Dragging previews each change and makes one undo step on release.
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
    let (name, unit) = label.strip_suffix(" (wu)").map_or((label, ""), |name| (name, "wu"));
    let tip = Tip::new(name, "Drag to change the value or type a number and press Return");
    row(ui, path, tip, |width| {
        let field = Number::new(path, tip, width).step(0.01, 3).unit(unit).off(doc.refusal(tag));
        if field.show(ui, &mut v) && v.is_finite() && v != value {
            match tag_api::set_field(doc, tag, path, &json!(v)) {
                Ok(edit) => actions.push(Action::Tag(edit)),
                Err(why) => panel.problem = Some(why),
            }
        }
        if ui.is_item_deactivated_after_edit() || crate::ui::kit::number::number_settled() {
            actions.push(Action::Tag(TagAction::Seal));
        }
    });
}

/// A tag's colour field (`element`, `offset` name the field).
#[allow(clippy::too_many_arguments)]
pub(super) fn colour_row(
    ui: &Ui,
    doc: &TagDoc,
    tag: TagId,
    element: &[(u32, u32)],
    offset: u32,
    label: &str,
    actions: &mut Vec<Action>,
) {
    let Some((at, layout)) = doc.resolve(tag, element) else { return };
    let Some((field, form)) = layout.field_at(offset).and_then(|f| Some((f, colour::form(f)?))) else { return };
    let address = at + field.offset;
    let Some(bytes) = doc.read(tag, address, colour::width(form) as u32) else { return };
    let id = format!("fx-colour-{}", fx::path(element, offset));
    let tip = Tip::new(label, field.doc.as_deref().unwrap_or("Choose a colour"));
    row(ui, &id, tip, |width| {
        let of = ColourField::new(&id, tip, width, colour::kept(field)).off(doc.refusal(tag));
        let (wrote, done) = colour::edit(ui, of, form, &bytes);
        if let Some(bytes) = wrote {
            actions.push(super::write_action(tag, address, bytes, &field.name));
        }
        if done {
            actions.push(Action::Tag(TagAction::Seal));
        }
    });
}

/// A screen rectangle: origin and size.
#[derive(Clone, Copy)]
pub(super) struct Canvas {
    pub origin: [f32; 2],
    pub size: [f32; 2],
}

impl Canvas {
    /// A well as wide as the pane and `height` high, taking its place.
    pub(super) fn take(ui: &Ui, id: &str, height: f32, does: &str) -> (Canvas, bool, bool) {
        let width = ui.content_region_avail()[0].max(120.0);
        let origin = ui.cursor_screen_pos();
        let hit = crate::ui::kit::touch::touch(ui, id, [width, height], &crate::ui::kit::tips::Tip::new("Preview", does));
        let hovered = hit.hovered;
        let active = ui.is_item_active();
        let c = Canvas {
            origin,
            size: [width, height],
        };
        crate::ui::kit::card::picture::frame(ui, [origin, c.corner()], theme::WELL, None);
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

/// The picture's size in pixels for a canvas of `points`: twice the
/// points (sharp on a Retina screen), in steps of 16 so a resize by a
/// point keeps the picture, at most 4096.
fn picture_size(points: [f32; 2]) -> [u32; 2] {
    points.map(|p| (((p * 2.0).max(16.0) as u32).div_ceil(16) * 16).min(4096))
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

fn dot_at(age: f32) -> preview::Dot {
    preview::Dot {
        position: [0.0; 3],
        age,
        random: [0.5; 4],
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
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
