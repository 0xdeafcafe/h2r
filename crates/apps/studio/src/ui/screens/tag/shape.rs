//! The Preview's **Shape** view (docs/apps/studio/field-shapes.md): the
//! numbers of the seat, the target or the light open in the form as shapes
//! over the model, hidden by it where it is in front. The field pointed at or
//! picked is the one drawn whole, with its balls and its numbers; a ball
//! dragged changes the field.
//!
//! ```text
//! balls, items of their own      before the picture: they take the press
//! the model's picture            [`model_view::look`]
//! the shapes                     [`ShapeGpu`], same camera, same size
//! numbers, why one is missing    the kit's chips
//! ```
//!
//! Shapes are read again when the tag, the entry or the model is another, and
//! built again when they or the one drawn whole are.

use dear_imgui_rs::{Key, MouseButton, MouseCursor, Ui};
use field_shapes::{Drag, Drawing, Frame, Grab, Grip, Inks, Ray, Shape, Stage as Ground, nudged, table};
use map::{FourCC, TagId};
use scenario_edit::geometry::Camera;

use crate::app::App;
use crate::app::model_view::Posed;
use crate::app::shape_gpu::{Of, ShapeGpu, stamp as stamped};
use crate::app::steer::{Drawn, Entry, Shapes, entry_of};
use crate::app::tag_structure;
use crate::fields::model_view;
use crate::theme;
use crate::ui::interact;
use crate::ui::kit::feedback;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Area;
use crate::ui::kit::pad::Does;
use crate::ui::kit::stage::Stage;
use crate::ui::kit::steer::Lens;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::{Touch, posed as is_posed};
use crate::ui::shell::Cx;
use crate::viewport::Gpu;

/// How to use it, for the status bar and the picture's tip.
const HINT: &str = "Drag a ball to change it. Drag anywhere else to look round. The wheel moves closer.";
const DOES: &str = "Drag it, or the arrows. Shift is finer, Escape puts it back";
/// The most balls one shape has: an offset's middle and its three arrows.
const BALLS: usize = 4;
const KEYS: [Key; 6] = [Key::LeftArrow, Key::RightArrow, Key::UpArrow, Key::DownArrow, Key::PageUp, Key::PageDown];

/// What of the tag is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Show {
    /// All of the entry open in the form.
    #[default]
    Open,
    /// Only the field pointed at or picked.
    Field,
    Nothing,
}

const SHOWS: [Show; 3] = [Show::Open, Show::Field, Show::Nothing];

/// What the shapes were read from.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Source {
    tag: TagId,
    rev: u64,
    entry: Option<Entry>,
    model: u64,
}

/// The model as the picture last had it.
#[derive(Clone, Copy, Debug)]
struct Model {
    serial: u64,
    stamp: u64,
    ground: Ground,
}

/// A ball the pointer has.
#[derive(Clone, Copy, Debug)]
struct Held {
    item: usize,
    drag: Drag,
    ground: Ground,
    frame: Frame,
    /// How many steps there were to undo before it.
    mark: usize,
}

#[derive(Default)]
pub(super) struct ShapeUi {
    show: Show,
    gpu: ShapeGpu,
    model: Option<Model>,
    from: Option<Source>,
    shapes: Shapes,
    /// The one drawn whole.
    strong: Option<usize>,
    /// What `drawing` is of, besides the shapes.
    built: Option<(Option<usize>, Show)>,
    drawing: Drawing,
    /// Another when `drawing` is.
    serial: u64,
    /// What each ball is called: `120° left`.
    names: Vec<String>,
    /// What the one drawn whole hangs from.
    hangs: String,
    /// What is said at the foot of the picture.
    note: String,
    held: Option<Held>,
    /// The arrows are changing it, and how many steps there were before.
    keyed: Option<usize>,
    /// The keyboard is on one of the balls.
    focused: bool,
    /// The pointer or the keyboard is on the picture.
    here: bool,
}

/// One of the tag itself, not of the entry that is open.
fn whole_tags(tag: TagId, item: &Drawn) -> bool {
    item.tag == tag && item.row.list.is_empty()
}

/// Shared by the picker and the note: `a seat`.
fn thing(group: FourCC) -> Option<(&'static str, &'static str)> {
    let (_, this) = table::lists(group.0).next()?;
    Some((this, this.split_once(' ').map_or(this, |(_, thing)| thing)))
}

fn label(grip: Grip) -> &'static str {
    match grip {
        Grip::Lo => "##tag-shape-low",
        Grip::Hi => "##tag-shape-high",
        Grip::Radius => "##tag-shape-radius",
        Grip::Half => "##tag-shape-angle",
        Grip::Reach => "##tag-shape-reach",
        Grip::Middle => "##tag-shape-middle",
        Grip::Axis(0) => "##tag-shape-x",
        Grip::Axis(1) => "##tag-shape-y",
        Grip::Axis(_) => "##tag-shape-z",
    }
}

/// Which number `key` changes with the keyboard on `grip`, and which way.
/// More of a fan is to the left, and so is more of Y.
fn arrow(shape: &Shape, grip: Grip, key: Key) -> Option<(Grip, i32)> {
    let sides = matches!((shape, grip), (Shape::Turn { .. }, _) | (_, Grip::Axis(1)));
    let way = match key {
        Key::UpArrow => 1,
        Key::DownArrow => -1,
        Key::LeftArrow => if sides { 1 } else { -1 },
        Key::RightArrow => if sides { -1 } else { 1 },
        Key::PageUp => 1,
        Key::PageDown => -1,
        _ => return None,
    };
    let pages = matches!(key, Key::PageUp | Key::PageDown);
    if grip != Grip::Middle {
        return (!pages).then_some((grip, way));
    }
    Some(match key {
        Key::UpArrow | Key::DownArrow => (Grip::Axis(0), way),
        // Y is to the left.
        Key::LeftArrow | Key::RightArrow => (Grip::Axis(1), -way),
        _ => (Grip::Axis(2), way),
    })
}

fn inks() -> Inks {
    let three = |c: [f32; 4]| {
        let [r, g, b, _] = theme::look_colour(c);
        [r, g, b]
    };
    let [x, y, z, _] = theme::AXES;
    Inks { accent: three(theme::ACCENT_BRIGHT), axes: [three(x), three(y), three(z)] }
}

/// What the pointer at `at` points along.
fn ray(camera: &Camera, on: &Touch, at: [f32; 2]) -> Ray {
    let room = [0, 1].map(|i| (on.max[i] - on.min[i]).max(1.0));
    let [u, v] = [0, 1].map(|i| (at[i] - on.min[i]) / room[i]);
    let ray = camera.ray(u, v, room[0] / room[1]);
    Ray { from: ray.origin, way: ray.dir }
}

/// The picker over the picture: what of the tag is shown.
pub(super) fn picker(ui: &Ui, st: &mut ShapeUi, group: FourCC, width: f32) {
    let all = thing(group).map_or("The whole tag", |(this, _)| this);
    let options = [all, "Picked field", "Nothing"];
    let on = SHOWS.iter().position(|s| *s == st.show).unwrap_or_default();
    let tip = Tip::new("Show", "Which of its numbers are drawn over the model");
    if let Some(n) = Combo::new("tag-shape-show", tip, options[on], width).bar().choose(ui, &options, on) {
        st.show = SHOWS[n];
    }
}

/// How wide [`picker`] is.
pub(super) fn picker_width() -> f32 {
    size::dialog_label()
}

impl ShapeUi {
    /// Lets go of the picture.
    pub(super) fn free(&mut self, gpu: &mut Gpu<'_>) {
        self.gpu.free(gpu);
    }

    /// Another tab is in front.
    pub(super) fn away(&mut self) {
        self.here = false;
    }

    /// What the status bar says while the pointer is on it.
    pub(super) fn hint(&self) -> Option<&'static str> {
        self.here.then_some(HINT)
    }

    fn strong(&self) -> Option<&Drawn> {
        self.shapes.drawn.get(self.strong?)
    }

    /// Reads the shapes again if they can be others, and builds the drawing
    /// again if it would be another.
    fn follow(&mut self, app: &App, (tag, group): (TagId, FourCC), (posed, serial): (&Posed, u64), pointed: Option<&str>, picked: Option<&str>) {
        let model = match self.model {
            Some(model) if model.serial == serial => model,
            was => {
                // Looked at from elsewhere it is the same model.
                let floor = was.map_or(0.0, |m| m.ground.floor);
                let stamp = stamped(posed, floor);
                match was {
                    Some(was) if was.stamp == stamp => Model { serial, ..was },
                    _ => {
                        let ground = Ground::of(posed.visible_bounds());
                        Model { serial, stamp: stamped(posed, ground.floor), ground }
                    }
                }
            }
        };
        self.model = Some(model);
        let doc = app.shown_tags();
        let form = &app.tag_fields.form;
        let open = |(list, n): &Entry| form.is_open(tag, list) && form.element(tag, list) == *n;
        let entry = if self.held.is_some() || self.keyed.is_some() {
            self.from.and_then(|from| from.entry)
        } else {
            let of = |path: Option<&str>| path.and_then(|path| entry_of(group, path)).filter(open);
            let first = || table::lists(group.0).find(|(list, _)| form.is_open(tag, list)).map(|(list, _)| (list, form.element(tag, list)));
            of(pointed).or_else(|| of(picked)).or_else(first)
        };
        let from = Source { tag, rev: doc.rev(), entry, model: model.stamp };
        let mut fresh = false;
        if self.from != Some(from) {
            // An empty list has an entry in front all the same.
            let entry = entry.filter(|(list, n)| tag_structure::list(doc, tag, list).is_ok_and(|list| list.count > *n));
            let shapes = app.steer_shapes(tag, entry, posed);
            if self.from.is_none_or(|was| (was.tag, was.entry) != (from.tag, from.entry)) {
                self.strong = None;
            }
            self.from = Some(from);
            fresh = shapes != self.shapes || self.built.is_none();
            if fresh {
                self.shapes = shapes;
            }
        }
        let items = &self.shapes.drawn;
        let field = |path: Option<&str>| path.and_then(|path| items.iter().position(|d| d.tag == tag && d.paths.iter().any(|p| p == path)));
        let kept = self.strong.filter(|n| *n < items.len());
        self.strong = match (&self.held, self.keyed) {
            (Some(held), _) => Some(held.item),
            (None, Some(_)) => kept,
            _ => field(pointed)
                .or_else(|| kept.filter(|_| self.focused))
                .or_else(|| field(picked))
                .or(kept)
                .or((!items.is_empty()).then_some(0)),
        };
        if fresh || self.built != Some((self.strong, self.show)) {
            self.build(tag, group, &model.ground);
        }
    }

    fn build(&mut self, tag: TagId, group: FourCC, ground: &Ground) {
        let inks = inks();
        self.drawing.clear();
        let entry = self.shapes.drawn.iter().any(|d| !whole_tags(tag, d));
        for (n, item) in self.shapes.drawn.iter().enumerate() {
            let strong = self.strong == Some(n);
            // The tag's own are over an open entry only once they are asked
            // for: they are round all of it.
            let shown = match self.show {
                Show::Open => strong || !entry || !whole_tags(tag, item),
                Show::Field => strong,
                Show::Nothing => false,
            };
            if shown {
                self.drawing.add(n, ground, &item.shape, &item.frame, strong, &inks);
            }
        }
        self.names.clear();
        self.names.extend(self.drawing.grabs.iter().map(|grab| {
            let shape = self.shapes.drawn[grab.item].shape;
            if grab.grip == Grip::Middle { "Offset".to_owned() } else { format!("{} {}", shape.said(grab.grip), shape.word(grab.grip)) }
        }));
        self.hangs = self.strong().map(|d| format!("It hangs from {}", d.from)).unwrap_or_default();
        self.note.clear();
        let open = self.from.and_then(|from| from.entry).is_some();
        if self.show != Show::Nothing {
            if let Some(why) = self.strong().and_then(|d| d.off.clone()) {
                self.note = why;
            } else if !self.shapes.missing.is_empty() {
                self.note = self.shapes.missing.join(". ");
            } else if let Some((_, thing)) = thing(group).filter(|_| !open) {
                self.note = format!("Open a {thing} in the form to see it here");
            }
        }
        self.built = Some((self.strong, self.show));
        self.serial += 1;
    }

    /// The balls, as items of their own. Draw them before the picture, which
    /// has the pointer everywhere else.
    fn balls(&self, ui: &Ui, lens: &Lens) -> [Option<Touch>; BALLS] {
        let off = self.strong().and_then(|d| d.off.as_deref());
        let mut out = [None; BALLS];
        for (n, (grab, name)) in self.drawing.grabs.iter().zip(&self.names).enumerate().take(BALLS) {
            let middle = grab.to.map_or(grab.at, |to| std::array::from_fn(|i| (grab.at[i] + to[i]) * 0.5));
            out[n] = lens.ball(ui, label(grab.grip), middle, grab.r, &Tip::new(name, off.unwrap_or(DOES)).note(&self.hangs));
        }
        lens.back(ui);
        out
    }

    /// What the pointer does to a ball. Whether it has one.
    fn drag(&mut self, ui: &Ui, app: &mut App, camera: &Camera, balls: &[Option<Touch>; BALLS], on: &Touch) -> bool {
        let pointer = ray(camera, on, ui.io().mouse_pos());
        let Some(mut held) = self.held.take() else {
            let ball = balls.iter().position(|b| b.is_some_and(|b| b.pressed)).and_then(|n| self.drawing.grabs.get(n)).copied();
            let under = if on.hovered { self.drawing.hit(&pointer) } else { None };
            if under.is_some() || balls.iter().flatten().any(|b| b.hovered) {
                ui.set_mouse_cursor(Some(MouseCursor::Hand));
            }
            let Some(grab) = ball.or(under.filter(|_| on.pressed)) else { return false };
            return self.take(app, grab, &pointer);
        };
        if ui.is_key_pressed_with_repeat(Key::Escape, false) {
            interact::consume_escape();
            app.steer_shape_back(held.mark);
            crate::perf::keep_drawing("a shape was put back");
            return true;
        }
        if !ui.is_mouse_down(MouseButton::Left) {
            app.steer_shape_kept();
            return true;
        }
        ui.set_mouse_cursor(Some(MouseCursor::Hand));
        let now = held.drag.to(&held.ground, &held.frame, &pointer, ui.io().key_shift());
        let Some(item) = self.shapes.drawn.get(held.item) else {
            app.steer_shape_kept();
            return true;
        };
        if now != item.shape {
            if let Err(why) = app.steer_shape_write(item, &now) {
                app.error(why);
                app.steer_shape_kept();
                return true;
            }
            crate::perf::keep_drawing("a shape is dragged");
        }
        self.held = Some(held);
        true
    }

    /// Takes hold of `grab`. Whether it was there to take.
    fn take(&mut self, app: &mut App, grab: Grab, pointer: &Ray) -> bool {
        let (Some(item), Some(model)) = (self.shapes.drawn.get(grab.item), self.model) else { return false };
        if let Some(why) = &item.off {
            app.error(why.clone());
            return true;
        }
        let Some(drag) = Drag::start(&model.ground, &item.shape, &item.frame, grab.grip, pointer) else { return true };
        self.held = Some(Held { item: grab.item, drag, ground: model.ground, frame: item.frame, mark: app.steer_shape_held() });
        true
    }

    /// What the keyboard does to the ball it is on. A run of presses is one
    /// step to undo.
    fn keys(&mut self, ui: &Ui, app: &mut App, balls: &[Option<Touch>; BALLS]) {
        if let Some(mark) = self.keyed {
            if ui.is_key_pressed_with_repeat(Key::Escape, false) {
                interact::consume_escape();
                app.steer_shape_back(mark);
                self.keyed = None;
                crate::perf::keep_drawing("a shape was put back");
                return;
            }
            if !KEYS.iter().any(|key| ui.is_key_down(*key)) {
                app.steer_shape_kept();
                self.keyed = None;
            }
        }
        let Some((n, ball)) = balls.iter().enumerate().find_map(|(n, b)| Some((n, b.filter(|b| b.focused)?))) else { return };
        let Some(grab) = self.drawing.grabs.get(n).copied() else { return };
        let Some(item) = self.shapes.drawn.get(grab.item) else { return };
        for key in KEYS {
            let Some((grip, way)) = arrow(&item.shape, grab.grip, key) else { continue };
            if !ball.key(ui, key) {
                continue;
            }
            if let Some(why) = &item.off {
                return app.error(why.clone());
            }
            if self.keyed.is_none() {
                self.keyed = Some(app.steer_shape_held());
            }
            if let Err(why) = app.steer_shape_write(item, &nudged(&item.shape, grip, way, ui.io().key_shift())) {
                app.error(why);
            }
            // One a frame: the next is from what this one made.
            return crate::perf::keep_drawing("a shape is changed by the keys");
        }
    }

    /// The numbers beside the balls, and what is to be said of it all.
    fn words(&self, ui: &Ui, lens: &Lens) {
        let room = [lens.min, lens.max];
        for chip in &self.drawing.chips {
            lens.chip(ui, chip.at, &chip.number, chip.word);
        }
        if !self.note.is_empty() {
            lens.foot(ui, &self.note);
        }
    }
}

/// The view, of the tag `id`.
pub(super) fn draw(cx: &mut Cx<'_, '_>, st: &mut ShapeUi, id: TagId, room: [f32; 2]) {
    let ui = cx.ui;
    cx.app.model_view.state_for(id);
    let setup = match cx.app.model_setup(id) {
        Ok(setup) => setup,
        Err(why) if crate::app::art_reads::is_reading(&why) => {
            feedback::quiet(ui, "The model is being read", room);
            return;
        }
        Err(why) => {
            feedback::empty(ui, "tag-shape-none", Icon::Warning, "There is no picture of it", &why, None, room);
            return;
        }
    };
    let (min, _) = Area::here(ui, room).corners();
    let studio = &mut *cx.studio;
    let look = model_view::look(ui, cx.app, (id, &setup), cx.gpu, &mut studio.map_list, &mut studio.tags.model, room);
    let look = match look {
        Ok(look) => look,
        Err(why) if crate::app::art_reads::is_reading(&why) => {
            feedback::quiet(ui, "The model is being read", room);
            return;
        }
        Err(why) => {
            feedback::empty(ui, "tag-shape-none", Icon::Warning, "There is no picture of it", &why, None, room);
            return;
        }
    };
    let Some(group) = cx.app.shown_tags().tag(id).map(|t| t.group) else { return };
    let panel = &studio.tags.panel;
    let picked = panel.selected.as_ref().filter(|s| s.tag == id).map(|s| s.path.as_str());
    let Some((posed, camera, size, serial)) = studio.tags.model.stands() else { return };
    st.follow(cx.app, (id, group), (posed, serial), panel.hovered(ui, id), picked);

    let lens = super::steer::lens(&camera, min, room);
    let balls = st.balls(ui, &lens);
    let stage = Stage { id: "tag-shape-model", tip: Tip::new("The model", HINT), picture: Some(look.picture), icon: Icon::Mesh, words: "", busy: false };
    let hit = stage.show_as(ui, room, &[], Some(Does { slides: true, picked: Some("Shows it whole") }));
    if let Some(model) = st.model.filter(|_| !st.drawing.solid.is_empty()) {
        let of = Of { model: model.stamp, shapes: st.serial, camera, size };
        if let Some(over) = st.gpu.picture(cx.gpu, of, posed, &model.ground, &st.drawing) {
            lens.lay(ui, over);
        }
    }
    st.words(ui, &lens);
    for ball in balls.iter().flatten() {
        ball.ring(ui, &theme::paint(), false);
    }
    if is_posed().is_some() {
        return;
    }
    st.focused = balls.iter().flatten().any(|b| b.focused);
    st.here = hit.touch.hovered || hit.touch.focused || balls.iter().flatten().any(|b| b.hovered || b.focused);
    if !st.drag(ui, cx.app, &camera, &balls, &hit.touch) {
        st.keys(ui, cx.app, &balls);
        if hit.moved() {
            model_view::turn(&mut cx.app.model_view.state.orbit, camera, look.bounds, room, &hit, hit.turn, ui);
        }
    }
    if hit.picked || hit.touch.key(ui, Key::F) {
        cx.app.model_view.state.orbit = Default::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_arrow_moves_a_ball_the_way_it_points() {
        let fan = Shape::Turn { lo: -1.0, hi: 1.0 };
        assert_eq!(arrow(&fan, Grip::Hi, Key::LeftArrow), Some((Grip::Hi, 1)), "more is to the left");
        assert_eq!(arrow(&fan, Grip::Hi, Key::RightArrow), Some((Grip::Hi, -1)));
        let ball = Shape::Ball { radius: 1.0 };
        assert_eq!(arrow(&ball, Grip::Radius, Key::RightArrow), Some((Grip::Radius, 1)));
        assert_eq!(arrow(&ball, Grip::Radius, Key::PageUp), None);
        let offset = Shape::Offset { by: [0.0; 3] };
        assert_eq!(arrow(&offset, Grip::Middle, Key::UpArrow), Some((Grip::Axis(0), 1)));
        assert_eq!(arrow(&offset, Grip::Middle, Key::LeftArrow), Some((Grip::Axis(1), 1)));
        assert_eq!(arrow(&offset, Grip::Middle, Key::PageDown), Some((Grip::Axis(2), -1)));
        assert_eq!(arrow(&offset, Grip::Axis(1), Key::LeftArrow), Some((Grip::Axis(1), 1)));
    }

    #[test]
    fn every_ball_has_a_name_of_its_own() {
        let labels: std::collections::HashSet<_> = Grip::ALL.into_iter().map(label).collect();
        assert_eq!(labels.len(), Grip::ALL.len());
        assert!(Grip::ALL.into_iter().all(|g| label(g).ends_with(g.id())));
    }
}
