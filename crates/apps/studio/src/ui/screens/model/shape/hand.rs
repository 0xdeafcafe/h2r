//! The pointer and the keys over the picture while a part's shape is worked
//! on: picking by a click or a box, the arms and rings that move, turn and
//! size, the moves a key starts and the pointer carries on, the brushes, the
//! measure, and what of the mesh is drawn over the picture.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use dear_imgui_rs::{Key, MouseButton, MouseCursor, Ui};
use geometry_edit::mesh_edit::math::{self, Vec3};
use geometry_edit::mesh_edit::{Affine, Brush, EdgeId, FaceId, Falloff, Mesh, MeshOp, Modal, ModalKind, ModalView, SelectHow, SelectMode, Stroke, VertId};
use scenario_edit::geometry::{Camera, Ray};

use super::super::Desk;
use super::ops::{self, Op, Seed, Slot};
use super::{About, Hand, Now, Shape, step};
use crate::app::mesh_tool::{self, Chord, KEYMAP, ToolKey, adjust_drag};
use crate::app::model_view::depth::{Depth, Place};
use crate::app::model_view::project;
use crate::app::modeling::ModelAction;
use crate::app::{Action, Doc};
use crate::theme;
use crate::ui::kit::marks::{self, Arms, Edge, Over};
use crate::ui::kit::touch::Touch;
use crate::ui::shell::Cx;
use crate::viewport::mesh_tool::imgui_key;

/// A drag shorter than this, in points, is a click.
const SLACK: f32 = 4.0;
/// How long the arms are and how wide the rings, in points.
pub(in crate::ui::screens::model) const ARM: f32 = 70.0;
const RING: f32 = 60.0;
const ROUND: usize = 48;
/// A point nearer to the pointer than this is measured from exactly.
const SNAP: f32 = 9.0;
/// Frames an operation has to show before its number stops following.
const WAITS: u8 = 6;
/// A stroke is one step of Undo.
const BRUSH_RUN: u64 = 0x4d42_5255;

/// The keys that are not the mesh tools' own: the plain numbers are the
/// benches', and F fits the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ours {
    Tool(ToolKey),
    Op(Op),
    Select,
}

const fn chord(key: &'static str, shift: bool) -> Chord {
    Chord { key, ctrl: false, shift, alt: false }
}

pub(super) const OURS: [(Chord, Ours); 5] = [
    (chord("1", true), Ours::Tool(ToolKey::Vert)),
    (chord("2", true), Ours::Tool(ToolKey::Edge)),
    (chord("3", true), Ours::Tool(ToolKey::Face)),
    (chord("J", false), Ours::Op(Op::Join)),
    (chord("Q", false), Ours::Select),
];

/// The mesh tools' keys that mean something else on this screen.
fn is_the_screens(c: Chord) -> bool {
    !(c.ctrl || c.shift || c.alt) && matches!(c.key, "1" | "2" | "3" | "F")
}

/// Where the picture is looked at from, and where it lies.
#[derive(Clone, Copy)]
pub(in crate::ui::screens::model) struct Eye {
    pub camera: Camera,
    pub aspect: f32,
    pub corner: [f32; 2],
    pub room: [f32; 2],
    /// The box the model is in.
    pub bounds: (Vec3, Vec3),
}

impl Eye {
    /// Where `p` is in the picture, 0 to 1 from the top left.
    pub(in crate::ui::screens::model) fn at(&self, p: Vec3) -> Option<[f32; 2]> {
        self.camera.project(p, self.aspect)
    }

    /// The same, on the screen.
    fn point(&self, p: Vec3) -> Option<[f32; 2]> {
        self.at(p).map(|uv| [0, 1].map(|i| self.corner[i] + uv[i] * self.room[i]))
    }

    fn within(&self, p: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| (p[i] - self.corner[i]) / self.room[i].max(1.0))
    }

    fn ray(&self, p: [f32; 2]) -> Ray {
        let [u, v] = self.within(p);
        self.camera.ray(u, v, self.aspect)
    }

    /// The plane a drag goes in, as far away as `pivot`.
    pub(in crate::ui::screens::model) fn view(&self, pivot: Vec3) -> ModalView {
        let [f, right, up] = self.camera.basis();
        let depth = math::dot(math::sub(pivot, self.camera.eye()), f).max(0.01);
        let units_per_px = 2.0 * depth * (self.camera.fov_y * 0.5).tan() / self.room[1].max(1.0);
        ModalView { right, up, toward: math::scale(f, -1.0), units_per_px }
    }

    /// The same for a drag that goes along axis `k` only, however it lies in
    /// the picture. `None` for one that points at the eye.
    fn along(&self, pivot: Vec3, k: usize) -> Option<ModalView> {
        self.along_line(pivot, axis(k))
    }

    /// The same along `line`, one unit long.
    pub(in crate::ui::screens::model) fn along_line(&self, pivot: Vec3, line: Vec3) -> Option<ModalView> {
        let view = self.view(pivot);
        let long = view.units_per_px * ARM;
        let (a, b) = (self.point(pivot)?, self.point(math::add(pivot, math::scale(line, long)))?);
        let d = [0, 1].map(|i| (b[i] - a[i]) / long);
        let l2 = d[0] * d[0] + d[1] * d[1];
        // An arm shorter than a few points can't be drawn along.
        (l2.sqrt() * long > 4.0).then(|| ModalView {
            right: math::scale(line, d[0] / l2),
            up: math::scale(line, -d[1] / l2),
            toward: view.toward,
            units_per_px: 1.0,
        })
    }
}

fn axis(k: usize) -> Vec3 {
    let mut e = [0.0; 3];
    e[k] = 1.0;
    e
}

/// Points round `at` in the plane across `up`, the first one twice.
fn ring(at: Vec3, up: Vec3, radius: f32) -> impl Iterator<Item = Vec3> {
    let side = if up[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    let a = math::normalize(math::cross(up, side));
    let b = math::cross(up, a);
    (0..=ROUND).map(move |n| {
        let (s, c) = (std::f32::consts::TAU * n as f32 / ROUND as f32).sin_cos();
        math::add(at, math::add(math::scale(a, c * radius), math::scale(b, s * radius)))
    })
}

/// A move, turn or size under way.
pub(super) struct Grab {
    modal: Modal,
    /// Along one axis: the arm that is held, and the view it goes by.
    arm: Option<(usize, ModalView)>,
    start: [f32; 2],
    /// A key began it: it follows the pointer with no button held.
    keyed: bool,
    /// New faces are pulled out.
    pull: bool,
}

pub(super) enum Drag {
    Box { from: [f32; 2], twice: bool },
    /// The picture is turned.
    Look,
    Grab(Box<Grab>),
    /// The number of the operation just done follows the pointer.
    Follow { op: Op, start: [f32; 2], from: f32, waited: u8 },
    Brush { last: Option<Vec3>, axis: Vec3, level: f32, lower: bool },
}

impl Drag {
    /// It changes the mesh as it goes.
    pub(super) fn edits(&self) -> bool {
        matches!(self, Self::Follow { .. } | Self::Brush { .. })
    }

    pub(super) fn hint(&self) -> &'static str {
        match self {
            Self::Box { .. } => "Everything all in the box is picked. Shift adds, Command takes away.",
            Self::Look => "Let go to stop turning. Shift and the middle button move the picture.",
            Self::Grab(g) if g.keyed => "X, Y and Z keep it to a line, with Shift to a plane. Type a number, then click or Return. Escape takes it back.",
            Self::Grab(_) => "Let go where it should be. Escape takes it back.",
            Self::Follow { .. } => "Move right for more. Click or Return keeps it, Escape takes it back.",
            Self::Brush { .. } => "One stroke is one step of Undo.",
        }
    }
}

enum Handles {
    Arms(Arms),
    Rings([Vec<[f32; 2]>; 3]),
}

impl Shape {
    /// The picture is being turned by the left button.
    pub(in crate::ui::screens::model) fn turns(&self) -> bool {
        matches!(self.drag, Some(Drag::Look))
    }

    /// The point the arms stand on.
    pub(super) fn stands(&self, mesh: &Mesh) -> Option<Vec3> {
        let middle = mesh_tool::selection_centre(mesh)?;
        Some(match self.about {
            About::Middle => middle,
            About::Lowest => [middle[0], middle[1], ops::extent(mesh)?.0[2]],
            About::Model => [0.0; 3],
        })
    }

    fn handles(&self, eye: &Eye, at: Vec3) -> Option<Handles> {
        let long = eye.view(at).units_per_px;
        match self.hand {
            Hand::Move | Hand::Size => {
                let ends = [0, 1, 2].map(|k| eye.at(math::add(at, math::scale(axis(k), long * ARM))));
                Some(Handles::Arms(Arms { at: eye.at(at)?, ends, square: self.hand == Hand::Size }))
            }
            Hand::Turn => Some(Handles::Rings([0, 1, 2].map(|k| ring(at, axis(k), long * RING).filter_map(|p| eye.at(p)).collect()))),
            _ => None,
        }
    }

    /// Everything over the picture: what the pointer and the keys do, then
    /// the mesh as that leaves it. `under` is the part the pointer is on.
    pub(in crate::ui::screens::model) fn draw(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, eye: &Eye, touch: &Touch, over: &Over, under: Option<String>) {
        let ui = cx.ui;
        let Some(now) = self.now() else {
            if let Some(not) = self.not() {
                over.hint(ui, not.words);
            }
            return;
        };
        if touch.held && !self.turns() {
            ui.set_mouse_cursor(Some(MouseCursor::Arrow));
        }
        let idle = self.drag.is_none();
        let at = self.stands(&now.mesh);
        let handles = at.filter(|_| idle).and_then(|at| self.handles(eye, at));
        let mouse = ui.io().mouse_pos();
        let hot = match &handles {
            Some(Handles::Arms(arms)) if touch.hovered => over.arm_at(arms, mouse),
            Some(Handles::Rings(rings)) if touch.hovered => over.ring_at(rings, mouse),
            _ => None,
        };
        if theme::posed().is_none() {
            self.input(cx, &now, desk, eye, touch, under, at.zip(hot));
            if idle && self.drag.is_none() {
                self.menu(cx, &now, touch);
            }
        }
        self.paint(ui, &now.mesh, eye, touch, over);
        // While one arm is held it goes along, and the others are gone.
        let held = match &self.drag {
            Some(Drag::Grab(g)) => g.arm.map(|(k, _)| (k, g.modal.apply(g.modal.pivot))),
            _ => None,
        };
        match held.and_then(|(k, at)| Some((k, self.handles(eye, at)?))) {
            Some((k, Handles::Arms(mut arms))) => {
                arms.ends = [0, 1, 2].map(|n| arms.ends[n].filter(|_| n == k));
                over.arms(&arms, Some(k));
            }
            Some((k, Handles::Rings(rings))) => over.rings(&rings, Some(k)),
            None => match &handles {
                Some(Handles::Arms(arms)) if self.drag.is_none() => over.arms(arms, hot),
                Some(Handles::Rings(rings)) if self.drag.is_none() => over.rings(rings, hot),
                _ => {}
            },
        }
        match &self.drag {
            Some(Drag::Grab(g)) => over.hint(ui, &g.modal.label()),
            Some(Drag::Follow { op, .. }) => {
                if let Some((slot, _)) = op.follows() {
                    over.hint(ui, &format!("{}  {:.3}", op.words(), self.numbers.get(slot)));
                }
            }
            _ => {}
        }
        cx.app.shape_in_hand(now.target, touch.hovered || self.drag.is_some());
    }

    #[allow(clippy::too_many_arguments)]
    fn input(&mut self, cx: &mut Cx<'_, '_>, now: &Now, desk: &mut Desk, eye: &Eye, touch: &Touch, under: Option<String>, held: Option<(Vec3, usize)>) {
        let ui = cx.ui;
        let io = ui.io();
        let mouse = io.mouse_pos();
        if let Some(drag) = self.drag.take() {
            self.drag = self.dragged(cx, now, desk, eye, touch, under, drag);
            return;
        }
        if !touch.hovered {
            self.near = None;
            if cx.focused {
                self.keys(cx, now, eye, None);
            }
            return;
        }
        let [dx, dy] = io.mouse_delta();
        if ui.is_mouse_down(MouseButton::Middle) && (dx != 0.0 || dy != 0.0) {
            self.look_round(cx, eye, [dx, dy]);
        }
        self.near = mesh_tool::pick(&now.mesh, SelectMode::Edge, &eye.ray(mouse)).map(EdgeId);
        if touch.pressed {
            self.drag = self.press(cx, now, eye, held);
        } else {
            self.keys(cx, now, eye, Some(mouse));
        }
    }

    /// The middle button turns the picture, and with Shift moves it.
    fn look_round(&mut self, cx: &mut Cx<'_, '_>, eye: &Eye, [dx, dy]: [f32; 2]) {
        const TURN: f32 = 0.01;
        let orbit = &mut cx.app.model_view.state.orbit;
        if !cx.ui.io().key_shift() {
            orbit.yaw -= dx * TURN;
            orbit.pitch = (orbit.pitch + dy * TURN).clamp(-1.5, 1.5);
            return;
        }
        let (lo, hi) = orbit.on.unwrap_or(eye.bounds);
        let view = eye.view(math::scale(math::add(lo, hi), 0.5));
        let by = math::add(math::scale(view.right, -dx * view.units_per_px), math::scale(view.up, dy * view.units_per_px));
        orbit.on = Some((math::add(lo, by), math::add(hi, by)));
    }

    /// The left button goes down: what it began.
    fn press(&mut self, cx: &mut Cx<'_, '_>, now: &Now, eye: &Eye, held: Option<(Vec3, usize)>) -> Option<Drag> {
        let ui = cx.ui;
        let io = ui.io();
        let mouse = io.mouse_pos();
        let mesh = &now.mesh;
        if io.key_alt() {
            return Some(Drag::Look);
        }
        if let Some((at, k)) = held {
            let kind = match self.hand {
                Hand::Turn => ModalKind::Rotate,
                Hand::Size => ModalKind::Scale,
                _ => ModalKind::Move,
            };
            let view = if kind == ModalKind::Move { eye.along(at, k)? } else { eye.view(at) };
            let mut modal = Modal::new(kind, at, view.toward);
            modal.axis_key(k, false);
            let pull = kind == ModalKind::Move && io.key_shift() && Op::Pull.off(mesh, None).is_none();
            return Some(Drag::Grab(Box::new(Grab { modal, arm: Some((k, view)), start: mouse, keyed: false, pull })));
        }
        let ray = eye.ray(mouse);
        let hit = mesh.raycast(ray.origin, ray.dir).map(|(t, f)| (math::add(ray.origin, math::scale(ray.dir, t)), f));
        match self.hand {
            hand if hand.brushes() => {
                let (p, face) = hit?;
                let axis = mesh.face_normal(face);
                cx.actions.push(Action::Model(ModelAction::Seal));
                let drag = Drag::Brush { last: None, axis, level: math::dot(p, axis), lower: io.key_shift() };
                Some(self.brushed(cx, now, eye, drag))
            }
            Hand::Measure => {
                let p = self.exactly(mesh, eye, mouse)?;
                if self.measured.len() > 1 {
                    self.measured.clear();
                }
                self.measured.push(p);
                None
            }
            Hand::Take => {
                let (_, face) = hit?;
                self.why = mesh.selection().faces().next().is_none().then(|| "Pick the faces that should have it first".to_owned());
                if self.why.is_none() {
                    step(cx, now.target, vec![MeshOp::SetMaterial { material: mesh.face_material(face) }]);
                }
                None
            }
            _ => Some(Drag::Box { from: mouse, twice: ui.is_mouse_double_clicked(MouseButton::Left) }),
        }
    }

    /// A place on the part under `mouse`: the corner there, when one is near.
    fn exactly(&self, mesh: &Mesh, eye: &Eye, mouse: [f32; 2]) -> Option<Vec3> {
        let ray = eye.ray(mouse);
        let corner = mesh_tool::pick(mesh, SelectMode::Vert, &ray).map(|v| mesh.position(VertId(v)));
        let near = corner.filter(|p| eye.point(*p).is_some_and(|q| (q[0] - mouse[0]).hypot(q[1] - mouse[1]) <= SNAP));
        near.or_else(|| mesh.raycast(ray.origin, ray.dir).map(|(t, _)| math::add(ray.origin, math::scale(ray.dir, t))))
    }

    /// A frame of `drag`. What is left of it.
    #[allow(clippy::too_many_arguments)]
    fn dragged(&mut self, cx: &mut Cx<'_, '_>, now: &Now, desk: &mut Desk, eye: &Eye, touch: &Touch, under: Option<String>, drag: Drag) -> Option<Drag> {
        let ui = cx.ui;
        let down = ui.is_mouse_down(MouseButton::Left);
        let back = ui.is_key_pressed_with_repeat(Key::Escape, false) || ui.is_mouse_clicked(MouseButton::Right);
        match drag {
            Drag::Look => down.then_some(Drag::Look),
            Drag::Box { .. } if back => None,
            Drag::Box { from, twice } if down => Some(Drag::Box { from, twice }),
            Drag::Box { from, twice } => {
                self.boxed(cx, now, desk, eye, touch, under, from, twice);
                None
            }
            Drag::Grab(grab) => self.grabbed(cx, now, eye, *grab, down, back).map(|g| Drag::Grab(Box::new(g))),
            Drag::Follow { op, start, from, waited } => self.followed(cx, now, eye, (op, start, from, waited), back),
            Drag::Brush { .. } if down && !back => Some(self.brushed(cx, now, eye, drag)),
            Drag::Brush { .. } => {
                cx.actions.push(Action::Model(ModelAction::Seal));
                if back {
                    cx.actions.push(Action::UndoDoc(Doc::Map));
                }
                None
            }
        }
    }

    /// A box, or a click, is let go of.
    #[allow(clippy::too_many_arguments)]
    fn boxed(&mut self, cx: &mut Cx<'_, '_>, now: &Now, desk: &mut Desk, eye: &Eye, touch: &Touch, under: Option<String>, from: [f32; 2], twice: bool) {
        let io = cx.ui.io();
        let (mouse, mesh) = (io.mouse_pos(), &now.mesh);
        let (adds, takes) = (io.key_shift(), io.key_ctrl() || io.key_super());
        self.why = None;
        if (0..2).any(|i| (mouse[i] - from[i]).abs() > SLACK) {
            let (a, b) = (eye.within(from), eye.within(mouse));
            let ops = if takes {
                let ids = mesh_tool::box_ids(mesh, mesh.selection().mode(), |p| eye.at(p), a, b);
                vec![MeshOp::Select { ids, how: SelectHow::Remove }]
            } else {
                mesh_tool::box_ops(mesh, &eye.camera, eye.aspect, a, b, adds)
            };
            return step(cx, now.target, ops);
        }
        if !touch.hovered {
            return;
        }
        if let Some(part) = under.filter(|p| *p != now.part) {
            return desk.pick(Some(part));
        }
        let ray = eye.ray(mouse);
        let edge = mesh_tool::pick(mesh, SelectMode::Edge, &ray).map(EdgeId).filter(|_| twice);
        let ops = match edge {
            Some(edge) => mesh_tool::loop_ops(mesh, edge, false, adds),
            None => mesh_tool::click_ops(mesh, &ray, adds),
        };
        step(cx, now.target, ops);
    }

    /// A move, turn or size goes on, ends, or is taken back.
    fn grabbed(&mut self, cx: &mut Cx<'_, '_>, now: &Now, eye: &Eye, mut grab: Grab, down: bool, back: bool) -> Option<Grab> {
        let ui = cx.ui;
        let io = ui.io();
        if back {
            return None;
        }
        grab.modal.step = self.steps.then_some(match grab.modal.kind {
            ModalKind::Move => 0.01,
            ModalKind::Rotate => 5.0,
            ModalKind::Scale => 0.1,
        });
        let pivot = grab.modal.pivot;
        let view = grab.arm.map_or_else(|| eye.view(pivot), |(_, view)| view);
        grab.modal.pointer(&view, eye.point(pivot).unwrap_or(grab.start), grab.start, io.mouse_pos());
        if grab.keyed {
            for (k, key) in [Key::X, Key::Y, Key::Z].into_iter().enumerate() {
                if ui.is_key_pressed_with_repeat(key, false) {
                    grab.modal.axis_key(k, io.key_shift());
                }
            }
        }
        typed(ui, &mut grab.modal);
        let done = [Key::Enter, Key::KeypadEnter].iter().any(|k| ui.is_key_pressed_with_repeat(*k, false));
        let done = done || if grab.keyed { ui.is_mouse_clicked(MouseButton::Left) } else { !down };
        if !done {
            return Some(grab);
        }
        self.put(cx, now, &grab);
        None
    }

    /// What was dragged stays where it is.
    fn put(&mut self, cx: &mut Cx<'_, '_>, now: &Now, grab: &Grab) {
        let mesh = &now.mesh;
        let map = grab.modal.affine();
        if map.rows == Affine::IDENTITY.rows {
            return;
        }
        if !grab.pull {
            let mut ops = vec![grab.modal.op()];
            if self.both {
                let moves = ops::other_side(mesh, |p| grab.modal.apply(p));
                if !moves.is_empty() {
                    ops.push(MeshOp::MoveVerts { moves });
                }
            }
            return step(cx, now.target, ops);
        }
        let by = [0, 1, 2].map(|i| map.rows[i][3]);
        let mut seed = Seed::of(mesh, None);
        seed.out = math::normalize(by);
        for (slot, v) in [(Slot::Pull, math::length(by)), (Slot::Narrower, 0.0), (Slot::Steps, 1.0)] {
            self.numbers.set(slot, v);
        }
        (self.op, self.did) = (Op::Pull, Some((Op::Pull, seed)));
        step(cx, now.target, Op::Pull.build(&self.numbers, &seed));
    }

    /// The number of the operation just done goes after the pointer.
    fn followed(&mut self, cx: &mut Cx<'_, '_>, now: &Now, eye: &Eye, (op, start, from, waited): (Op, [f32; 2], f32, u8), back: bool) -> Option<Drag> {
        let ui = cx.ui;
        let (slot, unit) = op.follows()?;
        let Some((_, seed)) = self.again(cx.app, now.target) else {
            // It is not done yet, or it was refused.
            return (waited < WAITS).then_some(Drag::Follow { op, start, from, waited: waited + 1 });
        };
        if back {
            self.did = None;
            self.numbers.set(slot, from);
            cx.actions.push(Action::UndoDoc(Doc::Map));
            return None;
        }
        let enter = [Key::Enter, Key::KeypadEnter].iter().any(|k| ui.is_key_pressed_with_repeat(*k, false));
        if enter || ui.is_mouse_clicked(MouseButton::Left) {
            return None;
        }
        let at = mesh_tool::selection_centre(&now.mesh).unwrap_or(eye.bounds.0);
        let mut v = adjust_drag(from, unit, ui.io().mouse_pos()[0] - start[0], eye.view(at).units_per_px);
        // Only a pull goes the other way.
        if op != Op::Pull {
            v = v.max(0.0);
        }
        if v != self.numbers.get(slot) {
            self.numbers.set(slot, v);
            cx.actions.push(Action::Model(ModelAction::RedoLast { ops: op.build(&self.numbers, &seed) }));
        }
        Some(Drag::Follow { op, start, from, waited })
    }

    /// The brush goes over the part: a dab each quarter of its reach.
    fn brushed(&mut self, cx: &mut Cx<'_, '_>, now: &Now, eye: &Eye, drag: Drag) -> Drag {
        let Drag::Brush { last, axis, level, lower } = drag else { return drag };
        let ray = eye.ray(cx.ui.io().mouse_pos());
        let hit = now.mesh.raycast(ray.origin, ray.dir).map(|(t, _)| math::add(ray.origin, math::scale(ray.dir, t)));
        let Some(p) = hit.filter(|p| last.is_none_or(|l| math::dist2(l, *p).sqrt() >= self.wide * 0.25)) else {
            return Drag::Brush { last, axis, level, lower };
        };
        let (brush, strength, detail) = match self.hand {
            Hand::Flatten => (Brush::Flatten, self.strong, self.wide),
            Hand::Smooth => (Brush::Smooth, self.strong, self.wide),
            _ => (if lower { Brush::Lower } else { Brush::Raise }, self.strong * self.wide * 0.1, self.wide * 0.5),
        };
        let height = (self.hand == Hand::Flatten).then_some(level);
        let stroke = |points: Vec<Vec3>, axis: Vec3| {
            MeshOp::Sculpt(Stroke { brush, points, radius: self.wide, strength, falloff: Falloff::Smooth, height, axis: Some(axis), detail: Some(detail) })
        };
        let mut ops = vec![stroke(vec![p], axis)];
        if self.both {
            let (points, axis) = ops::stroke_over(&[p], axis);
            ops.push(stroke(points, axis));
        }
        cx.actions.push(Action::Model(ModelAction::Apply { target: now.target, ops, merge: Some(BRUSH_RUN) }));
        Drag::Brush { last: Some(p), axis, level, lower }
    }

    /// The keys, while nothing is dragged. `at` is the pointer over the
    /// picture.
    fn keys(&mut self, cx: &mut Cx<'_, '_>, now: &Now, eye: &Eye, at: Option<[f32; 2]>) {
        let ui = cx.ui;
        if !super::super::free(ui) {
            return;
        }
        let io = ui.io();
        let held = (io.key_ctrl() || io.key_super(), io.key_shift(), io.key_alt());
        let pressed = |c: &Chord| (c.ctrl, c.shift, c.alt) == held && imgui_key(c.key).is_some_and(|k| ui.is_key_pressed_with_repeat(k, false));
        if let Some((_, ours)) = OURS.iter().find(|(c, _)| pressed(c)) {
            match ours {
                Ours::Tool(key) => self.plain(cx, now, *key),
                Ours::Op(op) => {
                    self.run(cx, now, *op);
                }
                Ours::Select => self.take(Hand::Select),
            }
            return;
        }
        let Some((_, key)) = KEYMAP.iter().find(|(c, _)| !is_the_screens(*c) && pressed(c)) else { return };
        let op = match key {
            ToolKey::Move | ToolKey::Rotate | ToolKey::Scale => {
                let (hand, kind) = match key {
                    ToolKey::Move => (Hand::Move, ModalKind::Move),
                    ToolKey::Rotate => (Hand::Turn, ModalKind::Rotate),
                    _ => (Hand::Size, ModalKind::Scale),
                };
                self.take(hand);
                return self.grab(now, eye, kind, at);
            }
            ToolKey::Duplicate => {
                self.plain(cx, now, *key);
                // The copy is where it was made from: the pointer takes it.
                return self.grab(now, eye, ModalKind::Move, at);
            }
            ToolKey::Extrude => Op::Pull,
            ToolKey::Inset => Op::Inset,
            ToolKey::Bevel => Op::Bevel,
            ToolKey::LoopCut => Op::Cut,
            ToolKey::Subdivide => Op::Divide,
            ToolKey::Merge => Op::Merge,
            ToolKey::Weld => Op::Weld,
            ToolKey::TrisToQuads => Op::Quads,
            _ => return self.plain(cx, now, *key),
        };
        if self.run(cx, now, op)
            && let (Some((slot, _)), Some(start)) = (op.follows(), at)
        {
            self.drag = Some(Drag::Follow { op, start, from: self.numbers.get(slot), waited: 0 });
        }
    }

    /// A key takes hold of what is picked.
    fn grab(&mut self, now: &Now, eye: &Eye, kind: ModalKind, at: Option<[f32; 2]>) {
        if let (Some(pivot), Some(start)) = (self.stands(&now.mesh), at) {
            let modal = Modal::new(kind, pivot, eye.view(pivot).toward);
            self.drag = Some(Drag::Grab(Box::new(Grab { modal, arm: None, start, keyed: true, pull: false })));
        }
    }

    /// The mesh over the picture, as what is under way leaves it.
    fn paint(&self, ui: &Ui, mesh: &Mesh, eye: &Eye, touch: &Touch, over: &Over) {
        let sel = mesh.selection();
        let mut moved: BTreeMap<u32, Vec3> = BTreeMap::new();
        if let Some(Drag::Grab(g)) = &self.drag {
            moved.extend(sel.verts().filter(|&v| mesh.is_vert(v)).map(|v| (v.0, g.modal.apply(mesh.position(v)))));
            if self.both && !g.pull {
                moved.extend(ops::other_side(mesh, |p| g.modal.apply(p)));
            }
        }
        let place = |v: VertId| project(&eye.camera, eye.aspect, moved.get(&v.0).copied().unwrap_or_else(|| mesh.position(v)));
        let places: HashMap<u32, Place> = mesh.vert_ids().filter_map(|v| Some((v.0, place(v)?))).collect();
        let at = |v: VertId| places.get(&v.0).map(|(p, _)| *p);
        // What is behind the part is left out: through it the lines of its
        // far side would cover the picture.
        let triangles = mesh.face_ids().flat_map(|f| {
            let corners: Option<Vec<Place>> = mesh.face_verts(f).iter().map(|v| places.get(&v.0).copied()).collect();
            let c = corners.unwrap_or_default();
            (2..c.len()).map(|n| [c[0], c[n - 1], c[n]]).collect::<Vec<_>>()
        });
        let depth = Depth::new(eye.aspect, triangles);
        let shows = |of: &[VertId]| {
            let corners: Option<Vec<Place>> = of.iter().map(|v| places.get(&v.0).copied()).collect();
            corners.is_some_and(|c| depth.sees_middle(&c))
        };
        let line = |e: EdgeId| -> Option<Edge> {
            let [a, b] = mesh.edge_verts(e);
            Some([at(a)?, at(b)?])
        };
        let mode = sel.mode();
        let all = mesh.edge_count() <= mesh_tool::OVERLAY_LIMIT;
        let edges: Vec<Edge> = if all { mesh.edge_ids().filter(|e| shows(&mesh.edge_verts(*e))).filter_map(line).collect() } else { Vec::new() };
        let points: Vec<[f32; 2]> = if all && mode == SelectMode::Vert { mesh.vert_ids().filter(|v| shows(&[*v])).filter_map(at).collect() } else { Vec::new() };
        let held: BTreeSet<u32> = if mode == SelectMode::Face { sel.faces().filter(|&f| mesh.is_face(f)).map(|f| f.0).collect() } else { BTreeSet::new() };
        let picked_faces: Vec<Vec<[f32; 2]>> = held.iter().map(|f| mesh.face_verts(FaceId(*f))).filter(|v| shows(v)).filter_map(|v| v.into_iter().map(at).collect()).collect();
        let picked_edges: Vec<Edge> = match mode {
            SelectMode::Vert => Vec::new(),
            SelectMode::Edge => sel.edges().filter(|&e| mesh.is_edge(e)).filter_map(line).collect(),
            // The line round them: a side both of whose faces are picked is
            // inside, and the tint says it.
            SelectMode::Face => {
                let sides: BTreeSet<u32> = held.iter().flat_map(|f| mesh.face_edges(FaceId(*f))).map(|e| e.0).collect();
                let round = |e: &EdgeId| {
                    let faces = mesh.edge_faces(*e);
                    faces.len() < 2 || faces.iter().any(|f| !held.contains(&f.0))
                };
                sides.into_iter().map(EdgeId).filter(round).filter(|e| shows(&mesh.edge_verts(*e))).filter_map(line).collect()
            }
        };
        let picked_points: Vec<[f32; 2]> = match mode {
            SelectMode::Vert => sel.verts().filter(|&v| mesh.is_vert(v)).filter_map(at).collect(),
            _ => Vec::new(),
        };
        let near = self.near.filter(|&e| mode == SelectMode::Edge && self.drag.is_none() && mesh.is_edge(e)).and_then(line);
        over.mesh(ui, &marks::Mesh { edges: &edges, points: &points, picked_faces: &picked_faces, picked_edges: &picked_edges, picked_points: &picked_points, near });

        let mouse = ui.io().mouse_pos();
        match &self.drag {
            Some(Drag::Box { from, .. }) if (0..2).any(|i| (mouse[i] - from[i]).abs() > SLACK) => over.boxed(eye.within(*from), eye.within(mouse)),
            _ => {}
        }
        if self.hand.brushes() && touch.hovered {
            let ray = eye.ray(mouse);
            if let Some((t, face)) = mesh.raycast(ray.origin, ray.dir) {
                let p = math::add(ray.origin, math::scale(ray.dir, t));
                let round: Vec<[f32; 2]> = ring(p, mesh.face_normal(face), self.wide).filter_map(|p| eye.at(p)).collect();
                over.brush(&round);
            }
        }
        if self.hand == Hand::Measure
            && let Some(&a) = self.measured.first()
        {
            let b = self.measured.get(1).copied().or_else(|| self.exactly(mesh, eye, mouse).filter(|_| touch.hovered));
            if let Some(b) = b
                && let (Some(p), Some(q)) = (eye.at(a), eye.at(b))
            {
                over.measure(ui, p, q, &format!("{:.3} units", math::length(math::sub(b, a))));
            }
        }
    }
}

/// The digits of a number for a move under way.
pub(in crate::ui::screens::model) fn typed(ui: &Ui, modal: &mut Modal) {
    const DIGITS: [(Key, Key, char); 10] = [
        (Key::Key0, Key::Keypad0, '0'),
        (Key::Key1, Key::Keypad1, '1'),
        (Key::Key2, Key::Keypad2, '2'),
        (Key::Key3, Key::Keypad3, '3'),
        (Key::Key4, Key::Keypad4, '4'),
        (Key::Key5, Key::Keypad5, '5'),
        (Key::Key6, Key::Keypad6, '6'),
        (Key::Key7, Key::Keypad7, '7'),
        (Key::Key8, Key::Keypad8, '8'),
        (Key::Key9, Key::Keypad9, '9'),
    ];
    let marks = [(Key::Period, Key::KeypadDecimal, '.'), (Key::Minus, Key::KeypadSubtract, '-')];
    for (key, pad, c) in DIGITS.into_iter().chain(marks) {
        if ui.is_key_pressed(key) || ui.is_key_pressed(pad) {
            modal.type_char(c);
        }
    }
    if ui.is_key_pressed(Key::Backspace) {
        modal.backspace();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::model_view::Orbit;

    fn eye() -> Eye {
        let bounds = ([-1.0, -1.0, 0.0], [1.0, 1.0, 1.0]);
        let camera = Orbit::default().camera(bounds, [800, 600]);
        Eye { camera, aspect: 800.0 / 600.0, corner: [100.0, 50.0], room: [800.0, 600.0], bounds }
    }

    #[test]
    fn a_place_goes_to_the_screen_and_its_ray_comes_back_through_it() {
        let eye = eye();
        let p = [0.3, -0.2, 0.4];
        let ray = eye.ray(eye.point(p).unwrap());
        let to = math::sub(p, ray.origin);
        let off = math::length(math::sub(to, math::scale(ray.dir, math::dot(to, ray.dir))));
        assert!(off < 1e-3, "{off}");
    }

    #[test]
    fn an_arm_is_dragged_as_far_as_the_pointer_goes_along_it() {
        let eye = eye();
        let at = [0.1, 0.2, 0.3];
        for k in 0..3 {
            let view = eye.along(at, k).unwrap();
            let mut modal = Modal::new(ModalKind::Move, at, view.toward);
            modal.axis_key(k, false);
            let to = math::add(at, math::scale(axis(k), 0.05));
            let (a, b) = (eye.point(at).unwrap(), eye.point(to).unwrap());
            modal.pointer(&view, a, a, b);
            let went = modal.apply(at);
            assert!(math::length(math::sub(went, to)) < 0.01, "axis {k}: {went:?} for {to:?}");
        }
    }

    #[test]
    fn a_ring_is_round_and_flat_and_closes() {
        let up = math::normalize([1.0, 2.0, 0.5]);
        let points: Vec<Vec3> = ring([1.0; 3], up, 0.5).collect();
        assert_eq!(points.len(), ROUND + 1);
        assert!(math::length(math::sub(points[0], points[ROUND])) < 1e-4);
        for p in points {
            let d = math::sub(p, [1.0; 3]);
            assert!((math::length(d) - 0.5).abs() < 1e-4 && math::dot(d, up).abs() < 1e-4);
        }
    }
}
