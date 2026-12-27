//! The shapes a model falls and is pushed by: a physics model's balls,
//! capsules, boxes and hulls. A number that is dragged is written when it is
//! let go, so it is one step of Undo.

use dear_imgui_rs::Ui;
use map::TagId;
use tags::collision::shape_edit::ShapeEdit;
use tags::collision::{PhysicsModel, ShapeType};

use super::{ROWS, land};
use crate::app::{Action, TagAction};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Change, Number, Vector};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::live;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::screens::model::parts::{Names, Picking, find};
use crate::ui::shell::Cx;

/// One field of a shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Radius,
    Half,
    Bottom,
    Top,
    Place,
    Turn,
    Corner(usize),
}

impl Part {
    /// The edit that puts `v` there. A radius is the first of it.
    fn edit(self, v: [f32; 3]) -> ShapeEdit {
        match self {
            Part::Radius => ShapeEdit::Radius(v[0]),
            Part::Half => ShapeEdit::HalfExtents(v),
            Part::Bottom => ShapeEdit::Bottom(v),
            Part::Top => ShapeEdit::Top(v),
            Part::Place => ShapeEdit::Translation(v),
            Part::Turn => ShapeEdit::Rotation(rotation(v)),
            Part::Corner(index) => ShapeEdit::Vertex { index, position: v },
        }
    }

    fn face(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Part::Radius => ("physics-shape-radius", "Radius", "How far it goes from its middle, or how round its edges are"),
            Part::Half => ("physics-shape-half", "Half size", "From its middle to each side"),
            Part::Bottom => ("physics-shape-bottom", "One end", "The middle of the ball at one end"),
            Part::Top => ("physics-shape-top", "Other end", "The middle of the ball at the other end"),
            Part::Place => ("physics-shape-place", "Place", "Its middle, from the part of the model it moves with"),
            Part::Turn => ("physics-shape-turn", "Turned", "About X, Y and Z, in degrees"),
            Part::Corner(_) => ("physics-shape-corner", "Is at", "Where the corner is. The hull must stay without hollows"),
        }
    }
}

/// The rotation that turns by `degrees` about X, then Y, then Z: each row
/// gives one axis of what comes out, as the tag's is read.
fn rotation(degrees: [f32; 3]) -> [[f32; 3]; 3] {
    let [(sx, cx), (sy, cy), (sz, cz)] = degrees.map(|d| f64::from(d).to_radians().sin_cos());
    [[cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx], [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx], [-sy, cy * sx, cy * cx]]
        .map(|row| row.map(|v| v as f32))
}

/// The turn of `r` about X, Y and Z, in degrees.
fn turned(r: [[f32; 3]; 3]) -> [f32; 3] {
    let y = (-r[2][0]).clamp(-1.0, 1.0).asin();
    let (x, z) = if r[2][0].abs() > 0.9999 {
        // Straight up or down, X and Z are the same turn.
        (0.0, (-r[0][1]).atan2(r[1][1]))
    } else {
        (r[2][1].atan2(r[2][2]), r[1][0].atan2(r[0][0]))
    };
    // No turn at all is 0, not -0.
    [x, y, z].map(|a| (a.to_degrees() * 1e3).round() / 1e3 + 0.0)
}

type At = (ShapeType, usize);

/// Every shape of `model` that can be changed.
fn all(model: &PhysicsModel) -> Vec<At> {
    [(ShapeType::Sphere, model.spheres.len()), (ShapeType::Pill, model.pills.len()), (ShapeType::Box, model.boxes.len()), (ShapeType::Polyhedron, model.polyhedra.len())]
        .into_iter()
        .flat_map(|(kind, count)| (0..count).map(move |i| (kind, i)))
        .collect()
}

fn called(kind: ShapeType) -> (&'static str, Icon) {
    match kind {
        ShapeType::Sphere => ("Ball", Icon::Collide),
        ShapeType::Pill => ("Capsule", Icon::Collide),
        ShapeType::Box => ("Box", Icon::Volume),
        _ => ("Hull", Icon::Mesh),
    }
}

/// The fields of the shape `at`, and what each is. A hull has the corner
/// `corner` of it.
fn parts(model: &PhysicsModel, (kind, i): At, corner: usize) -> Vec<(Part, [f32; 3])> {
    let radius = |r: f32| (Part::Radius, [r, 0.0, 0.0]);
    match kind {
        ShapeType::Sphere => model.spheres.get(i).map(|s| vec![radius(s.radius), (Part::Place, s.transform.translation), (Part::Turn, turned(s.transform.rotation))]),
        ShapeType::Pill => model.pills.get(i).map(|s| vec![radius(s.radius), (Part::Bottom, s.bottom), (Part::Top, s.top)]),
        ShapeType::Box => model
            .boxes
            .get(i)
            .map(|s| vec![(Part::Half, s.half_extents), radius(s.radius), (Part::Place, s.transform.translation), (Part::Turn, turned(s.transform.rotation))]),
        _ => model.polyhedra.get(i).and_then(|s| s.vertices.get(corner)).map(|v| vec![(Part::Corner(corner), *v)]),
    }
    .unwrap_or_default()
}

/// A value on its way to a shape, which may no longer be the one shown.
struct Held {
    tag: TagId,
    at: At,
    part: Part,
    value: [f32; 3],
}

/// The model as it was read: from which map, at which change of its tags.
struct Read {
    of: (u64, u64, TagId),
    model: Result<PhysicsModel, String>,
}

#[derive(Default)]
pub(super) struct Shapes {
    pick: Picking,
    /// The physics model, as `phmo:path`.
    now: String,
    shape: usize,
    corner: usize,
    held: Option<Held>,
    read: Option<Read>,
}

impl Shapes {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        cx.app.sync_tags();
        if cx.app.browsing().is_some() {
            land::say(ui, Level::Info, "Another level's tags are in front. Close them to change this level's");
            return;
        }
        let tip = Tip::new("Model", "The physics model: what the game takes a thing to be when it falls, rolls or is hit");
        let mut picked = None;
        let now = self.now.clone();
        land::property(ui, "physics-model", tip, None, |w| {
            picked = self.pick.field(cx, Names { id: "physics-model", tip, now: &now, takes: &["phmo"], off: None }, w);
        });
        if let Some(to) = picked {
            self.now = to.unwrap_or_default();
            (self.shape, self.corner) = (0, 0);
        }
        // A tag that is not of the level open now is none.
        if let Some(tag) = find(&cx.app.tags, &self.now).map(|t| t.id) {
            self.of(cx, tag);
        } else {
            land::say(ui, Level::Info, "Pick one to see and change its shapes");
        }
        self.settle(cx);
    }

    fn of(&mut self, cx: &mut Cx<'_, '_>, tag: TagId) {
        let ui = cx.ui;
        let of = (cx.app.session.world_rev(), cx.app.tags.rev(), tag);
        if self.read.as_ref().is_none_or(|r| r.of != of) {
            self.read = Some(Read { of, model: cx.app.physics_model(tag) });
        }
        let model = match &self.read {
            Some(Read { model: Ok(model), .. }) => model,
            Some(Read { model: Err(why), .. }) => {
                land::say(ui, Level::Warning, why);
                return;
            }
            None => return,
        };
        let shapes = all(model);
        if shapes.is_empty() {
            land::say(ui, Level::Info, "It has no shapes that can be changed");
            return;
        }
        self.shape = self.shape.min(shapes.len() - 1);
        let mut chose = None;
        live::list(ui, "##physics-shape-rows", shapes.len().min(ROWS), shapes.len(), "", || {
            for (n, (kind, i)) in shapes.iter().enumerate() {
                let (name, icon) = called(*kind);
                let (id, name) = (format!("physics-shape-{n}"), format!("{name} {}", i + 1));
                let row = Row::new(&id, &name).list().icon(icon).selected(n == self.shape, cx.focused).does("Shows it, to change it");
                if row.show(ui).clicked {
                    chose = Some(n);
                }
            }
        });
        if let Some(n) = chose {
            (self.shape, self.corner) = (n, 0);
        }
        let at = shapes[self.shape];
        if at.0 == ShapeType::Polyhedron {
            let corners = model.polyhedra[at.1].vertices.len() as u32;
            if corners == 0 {
                land::say(ui, Level::Info, "This hull has no corners");
                return;
            }
            let tip = Tip::new("Corner", "Which of its corners is below");
            if let Some(n) = land::whole(ui, "physics-shape-which", tip, self.corner as u32 + 1, [1, corners], "") {
                self.corner = n as usize - 1;
            }
        }
        for (part, now) in parts(model, at, self.corner) {
            let mut value = self.held.as_ref().filter(|h| (h.tag, h.at, h.part) == (tag, at, part)).map_or(now, |h| h.value);
            if field(ui, part, &mut value) {
                self.held = Some(Held { tag, at, part, value });
            }
        }
        land::say(ui, Level::Info, "What the game makes from now on falls by a change. What is in the level already does not");
    }

    /// Writes what was let go of.
    fn settle(&mut self, cx: &mut Cx<'_, '_>) {
        if cx.ui.is_any_item_active() {
            return;
        }
        if let Some(Held { tag, at: (kind, index), part, value }) = self.held.take() {
            cx.actions.push(Action::Tag(TagAction::SetPhysicsShape { tag, kind, index, edit: part.edit(value) }));
        }
    }
}

/// The field of `part`. Whether it changed.
fn field(ui: &Ui, part: Part, value: &mut [f32; 3]) -> bool {
    let (id, name, does) = part.face();
    let tip = Tip::new(name, does);
    let mut changed = false;
    land::property(ui, id, tip, None, |width| {
        changed = if part == Part::Radius {
            Number::new(id, tip, width).ends([0.0, 100.0]).step(0.005, 3).unit("units").show(ui, &mut value[0])
        } else {
            let (speed, decimals, unit) = if part == Part::Turn { (0.5, 1, "\u{b0}") } else { (0.005, 3, "") };
            Vector { id, tip, width, speed, decimals, unit, steers: false, change: Change::None, off: None }.show(ui, value).changed
        };
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [[f32; 3]; 3], b: [[f32; 3]; 3]) -> bool {
        a.iter().flatten().zip(b.iter().flatten()).all(|(a, b)| (a - b).abs() < 1e-4)
    }

    #[test]
    fn a_turn_comes_back_as_it_was_set() {
        assert_eq!(turned([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]), [0.0; 3]);
        for set in [[30.0, 0.0, 0.0], [0.0, -45.0, 0.0], [0.0, 0.0, 120.0], [10.0, 20.0, -170.0]] {
            let back = turned(rotation(set));
            assert!(set.iter().zip(back).all(|(a, b)| (a - b).abs() < 0.01), "{set:?} came back as {back:?}");
        }
    }

    #[test]
    fn a_quarter_turn_about_z_takes_x_to_y() {
        let r = rotation([0.0, 0.0, 90.0]);
        // A row for each axis of what comes out: X goes in, Y comes out.
        assert!(near(r, [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]), "{r:?}");
    }

    #[test]
    fn a_shape_of_a_model_is_changed_through_its_fields() {
        let dir = crate::play::testing::Temp::new("world-physics-shapes");
        let map = dir.0.join("physics.map");
        std::fs::write(&map, scenario_edit::fixture::fixture_with_object_collision()).unwrap();
        let mut app = crate::app::App::new();
        app.set_data_root(dir.0.join("data"));
        app.dispatch(Action::OpenSource(map));
        app.sync_tags();
        let tag = app.tags.tags().iter().find(|t| t.group == tags::collision::PHMO && t.size != 0).unwrap().id;
        let at = all(&app.physics_model(tag).unwrap())[0];
        assert_eq!(at, (ShapeType::Sphere, 0));
        for (part, value) in [(Part::Radius, [1.25, 0.0, 0.0]), (Part::Turn, [0.0, 0.0, 30.0]), (Part::Place, [0.5, -1.0, 2.0])] {
            app.dispatch(Action::Tag(TagAction::SetPhysicsShape { tag, kind: at.0, index: at.1, edit: part.edit(value) }));
            let model = app.physics_model(tag).unwrap();
            let now = parts(&model, at, 0).into_iter().find(|(p, _)| *p == part).unwrap().1;
            assert!(now.iter().zip(value).all(|(a, b)| (a - b).abs() < 0.01), "{part:?} is {now:?}");
        }
        assert!(app.session.is_dirty());
    }

    #[test]
    fn straight_up_is_still_the_same_turn() {
        for set in [[0.0, 90.0, 35.0], [25.0, 90.0, 0.0], [25.0, -90.0, 10.0]] {
            let r = rotation(set);
            assert!(near(rotation(turned(r)), r), "{set:?}");
        }
    }
}
