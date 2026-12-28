//! Objects in Game content. The large picture uses the same scene and
//! lights as Model. Only a picture of each small model survives its read.

use std::collections::HashMap;

use dear_imgui_rs::{Key, TextureId};
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;
use scenario_edit::native_view::preview::{self, Matrix, Piece};

use crate::app::App;
use crate::app::art_reads::Again;
use crate::app::model_damage::plan::{Plan, State};
use crate::app::model_view::{Orbit, read_variants};
use crate::app::object_picture::{Floor, ObjectPicture, Shot, Stands, Stood};
use crate::ui::kit::bar;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::marks::Over;
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::screens::lit_by;
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct Preview {
    picture: ObjectPicture,
    cameras: HashMap<u32, Orbit>,
    look: Option<(TagId, Look)>,
    small: HashMap<u32, Option<ExternalTextureId>>,
    reading: Again<Piece>,
    pending: Option<TagId>,
    frame: Option<usize>,
}

impl Preview {
    /// Called by the catalogue when the source or its revision changes.
    pub(super) fn reset(&mut self, cx: &mut Cx<'_, '_>) {
        let old = std::mem::take(self);
        old.picture.free(cx.gpu);
        for id in old.small.into_values().flatten() {
            let _ = cx.gpu.renderer.unregister_external_texture(id);
        }
    }

    pub(super) fn turn_to(&mut self, id: TagId, degrees: f32) {
        self.cameras.entry(id.0).or_default().yaw = degrees.to_radians();
    }

    pub(super) fn fit(&mut self, id: TagId) {
        self.cameras.entry(id.0).or_default().go_to(None);
    }

    fn read_look(&mut self, app: &App, id: TagId, model: Option<TagId>) -> &mut Look {
        if self.look.as_ref().is_none_or(|(of, _)| *of != id) {
            self.look = Some((id, model.and_then(|m| Look::read(app, m)).unwrap_or_default()));
        }
        &mut self.look.as_mut().unwrap().1
    }

    pub(super) fn controls(&mut self, cx: &mut Cx<'_, '_>, id: TagId, model: Option<TagId>) {
        bar::next(cx.ui);
        lit_by::light_tools(cx, ["content-lit", "content-light"], [Bound::Panel("Toggle model lighting"), Bound::Panel("Cycle model lights")], false);
        self.read_look(cx.app, id, model).controls(cx);
    }

    /// One visible request per frame, one read at a time. Finish an
    /// outstanding read even if the row has since scrolled out of view.
    pub(super) fn thumb(&mut self, cx: &mut Cx<'_, '_>, id: TagId) -> Option<TextureId> {
        if !cx.ui.is_rect_visible([size::ROW; 2]) {
            return None;
        }
        let frame = cx.ui.frame_count();
        if self.frame != Some(frame) && (self.pending.is_some() || !self.small.contains_key(&id.0)) {
            self.frame = Some(frame);
            let want = *self.pending.get_or_insert(id);
            if let Some((_, piece)) = self.reading.poll(cx.app, u64::from(want.0), true, || {
                let map = cx.app.shown_map()?;
                Ok(move || {
                    let (mut map, mut files) = map.open()?;
                    let ctx = tags::object::Context::read(&mut map).map_err(|e| e.to_string())?;
                    preview::object(&mut map, &ctx, &mut files, want, None)
                })
            }) {
                self.pending = None;
                let texture = piece.ok().and_then(|piece| {
                    let piece = piece.lock().unwrap_or_else(|e| e.into_inner());
                    let size = [96, 96];
                    let camera = Orbit::default().camera(piece.bounds()?, size);
                    let surface = preview::render(cx.gpu.device, cx.gpu.queue, &[(&*piece, Matrix::IDENTITY)], &camera, size, preview::WELL_BACKGROUND, true);
                    cx.gpu.renderer.register_external_texture(&surface.create_view(&Default::default())).ok()
                });
                self.small.insert(want.0, texture);
            }
        }
        if self.pending.is_some() || !self.small.contains_key(&id.0) {
            crate::perf::keep_drawing("reading object thumbnails");
        }
        self.small.get(&id.0).copied().flatten().map(|t| t.texture_id())
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, id: TagId, name: &str, model: Option<TagId>) {
        let ui = cx.ui;
        self.read_look(cx.app, id, model);
        let (_, look) = self.look.as_mut().unwrap();
        let orbit = self.cameras.entry(id.0).or_default();
        let area = cx.room.map(|n| n.max(1.0));
        let scale = ui.io().display_framebuffer_scale();
        let pixels = [0, 1].map(|i| (area[i] * scale[i]).round().max(1.0) as u32);
        let mut fit = false;
        let (busy, why) = match self.picture.follow(cx.app, &[id], cx.gpu.ctx) {
            Stands::Reading => (true, None),
            Stands::Ready { fresh } => (!fresh, None),
            Stands::Refused(why) => (false, Some(why.to_owned())),
        };
        let picture = self.picture.bounds().and_then(|bounds| {
            let shot = Shot {
                camera: orbit.camera(bounds, pixels),
                size: pixels,
                seconds: None,
                flat: !cx.app.lit(),
                background: preview::WELL_BACKGROUND,
                floor: Floor::Under,
                backdrop: Some(cx.app.model_view.backdrop),
            };
            let mut stood = Stood::alone(id);
            if !look.picks.is_empty() {
                stood.wears.get_or_insert_with(Default::default).picks.clone_from(&look.picks);
            }
            self.picture.draw(cx.app, cx.gpu, shot, &[stood])
        });
        let words = if busy { "Reading the model" } else if picture.is_none() { "This object has no preview here" } else { "" };
        let details = why.or_else(|| self.picture.said(picture.is_some())).unwrap_or_default();
        let tip = Tip::new(name, "Drag or use the arrows to turn. Scroll or press + and - to zoom. F fits the whole model").note(&details);
        let stage = Stage { id: "content-orbit", tip, picture, icon: Icon::Volume, words, busy };
        let hit = stage.show(ui, area);
        let io = ui.io();
        if hit.touch.focused && !io.want_text_input() && !io.key_ctrl() && !io.key_super() && !io.key_alt() {
            fit |= ui.is_key_pressed_with_repeat(Key::F, false);
            if ui.is_key_pressed_with_repeat(Key::L, false) {
                if io.key_shift() {
                    cx.app.step_object_light(false);
                } else {
                    cx.actions.push(cx.app.other_light());
                }
            }
        }
        if hit.moved() {
            orbit.turn(hit.turn, hit.nearer);
            crate::perf::keep_drawing("turning the object");
        }
        if fit || hit.picked {
            orbit.go_to(None);
            crate::perf::keep_drawing("fitting the object");
        }
        if picture.is_some() {
            let angle = orbit.yaw.to_degrees().rem_euclid(360.0).round() as u32 % 360;
            let look = look.labels.get(look.selected).map_or("Standard", String::as_str);
            Over::new(hit.touch.min, area).facts(ui, name, &format!("{look}, {angle}°"));
        }
    }
}

/// Read the same variants and region damage states as Model without
/// borrowing its current selection, pose, overrides or undo history.
#[derive(Default)]
struct Look {
    model: Option<TagId>,
    labels: Vec<String>,
    selected: usize,
    damage: State,
    states: Vec<State>,
    plan: Option<Plan>,
    picks: Vec<(String, Option<String>)>,
}

impl Look {
    fn read(app: &App, model: TagId) -> Option<Self> {
        let doc = app.shown_tags();
        let (variants, _) = read_variants(doc, model).ok()?;
        let mut labels = vec!["Standard".to_owned()];
        for variant in variants {
            let name = variant.name.replace('_', " ");
            let mut letters = name.chars();
            labels.push(match letters.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), letters.as_str()),
                None => format!("Look {}", variant.index + 1),
            });
        }
        Some(Self { model: Some(model), labels, ..Self::default() })
    }

    fn controls(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(model) = self.model else { return };
        bar::gap(cx.ui);
        let names: Vec<_> = self.labels.iter().map(String::as_str).collect();
        let tip = Tip::new("Look", "Shows this model's parts in a saved look");
        bar::said(cx.ui, "Look");
        bar::next(cx.ui);
        let look = Combo::new("content-look", tip, names[self.selected], size::DIALOG_LABEL).bar().off((names.len() <= 1).then_some("The model has one look"));
        if let Some(n) = look.choose(cx.ui, &names, self.selected) {
            self.selected = n;
            self.damage = State::New;
            self.plan = n.checked_sub(1).and_then(|v| Plan::read(cx.app.shown_tags(), model, Some(v)).ok());
            self.states = State::ALL.into_iter().filter(|&state| {
                state == State::New || self.plan.as_ref().is_some_and(|p| p.parts.iter().any(|part| part.version(None, state).is_some()))
            }).collect();
            self.dress();
        }
        bar::next(cx.ui);
        bar::said(cx.ui, "Damage");
        bar::next(cx.ui);
        let labels: Vec<_> = self.states.iter().map(|s| if *s == State::New { "None" } else { s.label() }).collect();
        let at = self.states.iter().position(|&s| s == self.damage).unwrap_or(0);
        let tip = Tip::new("Damage", "Shows the damaged versions this look defines");
        let damage = Combo::new("content-damage", tip, labels.get(at).copied().unwrap_or("None"), size::LABEL_W).bar()
            .off((labels.len() <= 1).then_some("This look has no damage states"));
        if let Some(n) = damage.choose(cx.ui, &labels, at) {
            self.damage = self.states[n];
            self.dress();
        }
    }

    fn dress(&mut self) {
        self.picks.clear();
        let Some(plan) = &self.plan else { return };
        for part in &plan.parts {
            let Some(choice) = part.choice(None) else { continue };
            let version = part.version(None, self.damage).map_or(&choice.shows, |v| &v.shows);
            self.picks.push((part.name.clone(), version.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::model_damage::plan::{Choice, Part, Version};

    #[test]
    fn returning_to_an_object_keeps_its_view() {
        let mut preview = Preview::default();
        preview.turn_to(TagId(7), 32.0);
        preview.turn_to(TagId(2), -15.0);
        assert_eq!(preview.cameras[&7].yaw, 32.0_f32.to_radians());
        assert_eq!(preview.cameras[&2].yaw, (-15.0_f32).to_radians());
    }

    #[test]
    fn a_destroyed_part_can_disappear_without_losing_its_intact_look() {
        let mut hurt = std::array::from_fn(|_| None);
        hurt[State::Destroyed as usize] = Some(Version {
            shows: None, keeps_playing: None, keeps_at: None, path: String::new(),
        });
        let choice = Choice { shows: Some("painted".into()), chance: 1.0, path: String::new(), hurt };
        let mut plan = Plan::default();
        plan.parts.push(Part { name: "door".into(), section: None, versions: Vec::new(), choices: vec![choice] });
        let mut look = Look { plan: Some(plan), damage: State::Destroyed, ..Look::default() };
        look.dress();
        assert_eq!(look.picks, vec![("door".to_owned(), None)]);
        look.damage = State::New;
        look.dress();
        assert_eq!(look.picks, vec![("door".to_owned(), Some("painted".to_owned()))]);
    }
}
