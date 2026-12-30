//! The modal transforms of the World's selection, as Blender has them
//! (docs/apps/studio/editor-scenario.md, "Blender keys"). With
//! something selected G, R and S begin one at the pointer, as the pie does,
//! and with the tool in hand X, Y or Z begins one along that axis. While one
//! runs the mouse moves the selection, and its keys are the kit's
//! ([`run`]): the Rig, the Clip and a model's Wrap have the same.
//!
//! **Steer in 3D** (a placement's Properties) is one more: the keys or a
//! controller fly the selection through the level the way it is looked at,
//! and the camera goes along ([`steer_to`]).
//!
//! It adds no edit path of its own: every frame it pushes the gizmo's
//! [`StageAction::GestureSet`] and [`StageAction::GestureScale`], so the whole run
//! is one undo step ([`StageAction::EndGesture`]) and the paired game's sync
//! carries it live. A cancel ends the gesture and undoes it.

use dear_imgui_rs::{Key, Ui};
use geometry_edit::mesh_edit::ModalKind;
use scenario_edit::geometry::{self, Ray, Vec3};

use super::tools::Pointer;
use super::{StageAction, ViewportView, camera, standing_on};
use super::stage::Stage;
use crate::theme;
use crate::ui::kit::pad::{Has, want};
use crate::ui::kit::run::{self, Run, Takes, Went};
use crate::ui::kit::steer::{self, Pad};

/// What the modal does to the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Grab,
    Rotate,
    Scale,
    /// Flown through the level by the keys or a controller.
    Steer,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::Grab => "Move",
            Kind::Rotate => "Rotate",
            Kind::Scale => "Size",
            Kind::Steer => "Steer",
        }
    }

    /// What its keys take for it. One that steers reads its own.
    fn hand(self) -> ModalKind {
        match self {
            Kind::Grab | Kind::Steer => ModalKind::Move,
            Kind::Rotate => ModalKind::Rotate,
            Kind::Scale => ModalKind::Scale,
        }
    }
}

impl From<ModalKind> for Kind {
    fn from(kind: ModalKind) -> Self {
        match kind {
            ModalKind::Move => Kind::Grab,
            ModalKind::Rotate => Kind::Rotate,
            ModalKind::Scale => Kind::Scale,
        }
    }
}

/// A world axis a run is locked to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub const ALL: [Axis; 3] = [Axis::X, Axis::Y, Axis::Z];

    fn unit(self) -> Vec3 {
        match self {
            Axis::X => [1.0, 0.0, 0.0],
            Axis::Y => [0.0, 1.0, 0.0],
            Axis::Z => [0.0, 0.0, 1.0],
        }
    }

    fn name(self) -> &'static str {
        match self {
            Axis::X => "X",
            Axis::Y => "Y",
            Axis::Z => "Z",
        }
    }

    /// The index of the yaw, pitch and roll a rotation about this axis
    /// turns: Z is yaw, Y is pitch, X is roll.
    fn angle(self) -> usize {
        match self {
            Axis::Z => 0,
            Axis::Y => 1,
            Axis::X => 2,
        }
    }
}

/// Where the selection's primary stood when the run began.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    pub position: Vec3,
    pub ypr: Vec3,
    pub scale: Option<f32>,
}

/// A run in progress.
#[derive(Clone, Debug)]
pub struct Modal {
    pub kind: Kind,
    /// Its keys: the axis, the number, and where the pointer was.
    run: Run,
    /// The run grabs copies Shift+D just made: a cancel takes them away too.
    pub duplicated: bool,
    /// The ray under the pointer at the first frame of the run.
    start_ray: Option<Ray>,
    pub start: Start,
    /// Where it is steered to by now, before a snap.
    now: (Vec3, Vec3),
    /// Whose the controller is, for the hint.
    has: Has,
}

/// The keys that steer: ahead, back, left, right, up and down, then turned
/// left and right, tilted up and down.
const STEERS: [Key; 10] = [
    Key::W, Key::S, Key::A, Key::D, Key::E, Key::Q,
    Key::LeftArrow, Key::RightArrow, Key::UpArrow, Key::DownArrow,
];
/// How much of the way from the eye to it a second of steering goes, and
/// the shortest and the longest way that counts.
const PACE: f32 = 0.6;
const WAYS: [f32; 2] = [1.5, 60.0];
/// Radians a second an arrow turns it.
const TURN: f32 = 1.2;
/// What Shift makes of both.
const FINER: f32 = 0.1;

/// Where a run that steers takes what stands at `at`, turned by `ypr`, in a
/// view with its right at `across`: `go` ahead, left and up, `turn` turned
/// left, tilted down and leaned right.
pub fn steer_to((at, ypr): (Vec3, Vec3), across: Vec3, go: Vec3, turn: Vec3) -> (Vec3, Vec3) {
    use std::f32::consts::FRAC_PI_2;
    let right = geometry::normalize([across[0], across[1], 0.0]);
    let ahead = [-right[1], right[0], 0.0];
    let by = geometry::sub(geometry::scale(ahead, go[0]), geometry::scale(right, go[1]));
    let at = geometry::add(at, [by[0], by[1], go[2]]);
    (at, [ypr[0] + turn[0], (ypr[1] - turn[1]).clamp(-FRAC_PI_2, FRAC_PI_2), ypr[2] + turn[2]])
}

/// What the keys held ask for in `dt` seconds at `pace` world units a
/// second.
fn keyed(ui: &Ui, pace: f32, dt: f32) -> Pad {
    let k = |key| f32::from(u8::from(ui.is_key_down(key)));
    let fine = if ui.io().key_shift() { FINER } else { 1.0 };
    let [w, s, a, d, e, q, left, right, up, down] = STEERS.map(k);
    Pad {
        go: [w - s, a - d, e - q].map(|v| v * pace * dt * fine),
        turn: [left - right, down - up, 0.0].map(|v| v * TURN * dt * fine),
        ..Pad::default()
    }
}

/// Pixels of mouse travel across one turn of a rotate: a full width of
/// 720 pixels is a half turn.
const DEGREES_PER_PIXEL: f32 = 0.5;
/// Pixels of mouse travel that double a scale.
const PIXELS_PER_DOUBLING: f32 = 200.0;

/// The number typed so far, as the run reads it: `-`, `.` and `-.` alone
/// are not yet one.
pub fn parse_typed(typed: &str) -> Option<f32> {
    typed.parse::<f32>().ok().filter(|v| v.is_finite())
}

/// Where a grab puts the primary. `from` and `to` are where the pointer's
/// ray met the grab plane at the start and now (`None` when the ray
/// runs parallel to it), `typed` a distance along the locked axis (X when
/// none is locked). With `snap` the moved axes land on the grid.
pub fn grab_position(start: Vec3, axis: Option<Axis>, typed: &str, from: Option<Vec3>, to: Option<Vec3>, snap: Option<f32>) -> Vec3 {
    let mut moved = if !typed.is_empty() {
        let along = axis.unwrap_or(Axis::X);
        geometry::scale(along.unit(), parse_typed(typed).unwrap_or(0.0))
    } else {
        match (from, to) {
            (Some(from), Some(to)) => {
                let d = geometry::sub(to, from);
                match axis {
                    Some(a) => geometry::scale(a.unit(), geometry::dot(d, a.unit())),
                    None => d,
                }
            }
            _ => [0.0; 3],
        }
    };
    if let (Some(step), true) = (snap, typed.is_empty()) {
        // Only the horizontal axes the run moves land on the grid.
        let on_grid = |i: usize| match axis {
            None => i < 2,
            Some(Axis::X) => i == 0,
            Some(Axis::Y) => i == 1,
            Some(Axis::Z) => false,
        };
        for (i, v) in moved.iter_mut().enumerate().filter(|(i, _)| on_grid(*i)) {
            *v = super::gizmo_look::round_to(start[i] + *v, step) - start[i];
        }
    }
    geometry::add(start, moved)
}

/// The plane a grab slides the selection over, and so where the two rays
/// are read: horizontal through the start for a free grab or X and Y
/// locks, a vertical one facing the pointer's ray for a Z lock.
pub fn grab_plane(start: Vec3, axis: Option<Axis>, ray: &Ray) -> (Vec3, Vec3) {
    match axis {
        Some(Axis::Z) => {
            let flat = geometry::normalize([ray.dir[0], ray.dir[1], 0.0]);
            (start, flat)
        }
        _ => (start, [0.0, 0.0, 1.0]),
    }
}

/// The yaw, pitch and roll a rotate turns the primary to: `typed` degrees
/// about the locked axis (Z, yaw, when none is locked), else the mouse's
/// travel `dx` in pixels. With `snap` degrees the turn goes in steps.
pub fn rotate_to(start: Vec3, axis: Option<Axis>, typed: &str, dx: f32, snap: Option<f32>) -> Vec3 {
    let mut degrees = if typed.is_empty() { dx * DEGREES_PER_PIXEL } else { parse_typed(typed).unwrap_or(0.0) };
    if let (Some(step), true) = (snap, typed.is_empty()) {
        degrees = super::gizmo_look::round_to(degrees, step);
    }
    let mut out = start;
    out[axis.unwrap_or(Axis::Z).angle()] += degrees.to_radians();
    out
}

/// The scale a scale run gives the primary: `typed` times the start, else
/// the mouse's travel `dx` doubles it every [`PIXELS_PER_DOUBLING`].
pub fn scale_to(start: f32, typed: &str, dx: f32) -> f32 {
    let factor = if typed.is_empty() { (dx / PIXELS_PER_DOUBLING).exp2() } else { parse_typed(typed).unwrap_or(1.0) };
    (start * factor).max(0.01)
}

impl Modal {
    /// The axis it is locked to.
    fn axis(&self) -> Option<Axis> {
        self.run.axis().map(|k| Axis::ALL[k])
    }

    /// [`Self::axis`] as its place: X, Y, Z.
    pub(super) fn axis_index(&self) -> Option<usize> {
        self.run.axis()
    }

    /// The number typed so far.
    pub(super) fn typed(&self) -> &str {
        self.run.modal.typed_text()
    }

    /// What the run is doing, as the status hint says it.
    pub fn hint(&self) -> String {
        if self.kind == Kind::Steer {
            let how = match self.has {
                Has::Studio => "Sticks move and turn it, triggers lower and lift it · A keeps · B puts it back",
                Has::Nobody | Has::Game => "W A S D move it, Q and E down and up · arrows turn it · Shift is finer · Enter or click keeps · Esc or right click puts it back",
            };
            return format!("{} · {how}", self.kind.word());
        }
        let axis = self.axis().map_or(String::new(), |a| format!(" {}", a.name()));
        let typed = match self.run.modal.typed_text() {
            "" => String::new(),
            typed => format!(" {typed}"),
        };
        format!("{}{axis}{typed} · {}", self.kind.word(), run::HOW)
    }
}

impl ViewportView {
    /// Whether a modal transform is running: it has the keyboard and the
    /// mouse (`ui::Studio::shortcuts` stands down).
    pub fn modal_active(&self) -> bool {
        self.modal.is_some()
    }

    /// Whether the selection has the keyboard: a run goes, a handle is held
    /// and Escape is what puts it back, or a bridge or what Join made is shown.
    pub(crate) fn has_keys(&self, ui: &Ui) -> bool {
        if self.tools.slice.under_way() || self.tools.edges.is_trying() || self.tools.join.has_keys() {
            return true;
        }
        let held = self.let_go || self.drag.iter().any(Option::is_some);
        self.modal_active() || (held && ui.is_mouse_down(dear_imgui_rs::MouseButton::Left))
    }

    /// What the run that is going does.
    pub(crate) fn modal_kind(&self) -> Option<Kind> {
        self.modal.as_ref().map(|run| run.kind)
    }

    /// The status hint of the run, if one is going.
    pub(super) fn modal_hint(&self) -> Option<String> {
        self.modal.as_ref().map(Modal::hint)
    }

    /// Begin a grab, rotate or scale of the selection's primary, along
    /// `axis` when one was asked for. Refused,
    /// with the reason in the log, when nothing is selected or the
    /// placement has no scale.
    pub(crate) fn begin_modal(&mut self, ui: &Ui, stage: &mut dyn Stage, kind: Kind, axis: Option<Axis>) {
        let Some(transform) = stage.desk().session.selected_transform() else {
            return stage.desk_mut().info("select a placement first");
        };
        let scale = stage.desk().session.selected_scale();
        if kind == Kind::Scale && scale.is_none() {
            return stage.desk_mut().info("this placement has no scale");
        }
        self.disarm();
        if kind == Kind::Steer {
            // The pane it was asked from lets go of the arrows and Enter.
            crate::ui::kit::pane::window::release_focus();
        }
        // Its own maths are the World's, so where it is and who looks at it
        // are not asked.
        let mut run = Run::new(kind.hand(), [0.0; 3], [0.0, 0.0, 1.0], axis.map(|a| a as usize));
        run.began(ui.io().mouse_pos());
        self.begin_footing(stage);
        self.modal = Some(Modal {
            kind,
            run,
            duplicated: false,
            start_ray: None,
            start: Start { position: transform.position, ypr: transform.ypr(), scale },
            now: (transform.position, transform.ypr()),
            has: Has::Nobody,
        });
    }

    /// One frame of a run that steers: what the keys and a controller ask
    /// goes to the selection, and a free camera goes along. Whether the
    /// controller keeps it, and whether it puts it back.
    fn steer_input(&mut self, ui: &Ui, stage: &mut dyn Stage, run: &mut Modal, actions: &mut Vec<StageAction>) -> (bool, bool) {
        steer::claim(&STEERS);
        let camera = *stage.desk().session.camera();
        let way = geometry::sub(run.now.0, camera.eye());
        let pace = geometry::dot(way, way).sqrt().clamp(WAYS[0], WAYS[1]) * PACE;
        // A long frame is no leap.
        let keys = keyed(ui, pace, ui.io().delta_time().clamp(0.0, 0.1));
        run.has = want();
        let pad = if run.has == Has::Studio { steer::pad(ui, pace) } else { Pad::default() };
        let (go, turn) = (geometry::add(keys.go, pad.go), geometry::add(keys.turn, pad.turn));
        if go != [0.0; 3] || turn != [0.0; 3] {
            crate::perf::keep_drawing("steer");
            let was = run.now.0;
            run.now = steer_to(run.now, camera.basis()[1], go, turn);
            self.take_along(stage, geometry::sub(run.now.0, was));
            let position = grab_position(run.now.0, None, "", None, None, self.snap.grid.then_some(self.snap.grid_step));
            actions.push(StageAction::GestureSet { position, ypr: run.now.1 });
        }
        (pad.keep, pad.leave)
    }

    /// A free camera goes `by` as far as what is steered did.
    fn take_along(&mut self, stage: &mut dyn Stage, by: Vec3) {
        let mode = stage.live().map_or_else(Default::default, |live| live.camera_mode());
        if mode == camera::CameraMode::Free && !stage.desk().in_shot() {
            self.camera.carry(stage.desk_mut().session.camera_mut(), by);
        }
    }

    /// One frame of a run, over the picture `pointer` reads: keys, then
    /// the gizmo's actions for where the mouse is. Whether it ran (the
    /// frame's other pointer work stands down).
    pub(super) fn modal_input(&mut self, ui: &Ui, stage: &mut dyn Stage, pointer: &Pointer, actions: &mut Vec<StageAction>) -> bool {
        let Some(mut run) = self.modal.take() else {
            return false;
        };
        let io = ui.io();
        if stage.desk().session.selected_transform().is_none() {
            // The selection went away under it (an undo, a deleted entry).
            actions.push(StageAction::EndGesture);
            return true;
        }
        let start_ray = *run.start_ray.get_or_insert(pointer.ray);
        let steers = run.kind == Kind::Steer;
        // Alt and the left button orbit what is steered.
        let takes = Takes { axes: if steers { 0 } else { 3 }, planes: false, amount: !steers, click: !(steers && io.key_alt()) };
        let went = run.run.keys(ui, takes);
        let (mut keep, mut cancel) = (went == Went::Kept, went == Went::Back);
        if steers && !keep && !cancel {
            (keep, cancel) = self.steer_input(ui, stage, &mut run, actions);
        }
        let start = run.start;
        if run.kind == Kind::Grab && !keep && !cancel {
            self.footing_keys(ui, stage, actions);
        }
        if let Went::Over(kind) = went {
            if kind == ModalKind::Scale && start.scale.is_none() {
                stage.desk_mut().info("this placement has no scale");
            } else {
                // Each of several is as high as the ground made it.
                if self.footing.ground {
                    self.take_back(stage, actions);
                }
                // What it did until now goes back, in the same step.
                actions.push(StageAction::GestureSet { position: start.position, ypr: start.ypr });
                actions.extend(start.scale.map(StageAction::GestureScale));
                run.kind = kind.into();
                run.run.becomes(kind);
            }
        }
        if cancel {
            if steers {
                self.take_along(stage, geometry::sub(start.position, run.now.0));
            }
            self.take_back(stage, actions);
            if run.duplicated {
                actions.push(StageAction::Undo);
            }
            return true;
        }
        let mouse = io.mouse_pos();
        let dx = mouse[0] - run.run.began(mouse)[0];
        let (axis, typed) = (run.axis(), run.run.modal.typed_text());
        match run.kind {
            Kind::Grab => {
                let (point, normal) = grab_plane(start.position, axis, &start_ray);
                let from = start_ray.plane(point, normal);
                let to = pointer.ray.plane(point, normal);
                // Shift holds the steps off.
                let step = (self.snap.grid && !io.key_shift()).then_some(self.snap.grid_step);
                let position = grab_position(start.position, axis, typed, from, to, step);
                actions.push(StageAction::GestureSet { position, ypr: start.ypr });
                // Up and down is off the ground.
                if axis != Some(Axis::Z) {
                    let session = stage.desk().session;
                    let free = (axis.is_none() && typed.is_empty()).then(|| (pointer.ray, standing_on::grab(session, &start_ray, start.position)));
                    actions.extend(self.set_down(session, position, free, step));
                }
            }
            Kind::Rotate => {
                let step = (self.snap.angle && !io.key_shift()).then_some(self.snap.angle_step);
                let ypr = rotate_to(start.ypr, axis, typed, dx, step);
                actions.push(StageAction::GestureSet { position: start.position, ypr });
            }
            Kind::Scale => {
                if let Some(from) = start.scale {
                    actions.push(StageAction::GestureScale(scale_to(from, typed, dx)));
                }
            }
            // Its own step has asked already.
            Kind::Steer => {}
        }
        if keep {
            actions.push(StageAction::EndGesture);
            return true;
        }
        self.modal = Some(run);
        true
    }

}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    #[test]
    fn a_free_grab_follows_the_pointer_over_the_ground() {
        let at = grab_position([1.0, 2.0, 3.0], None, "", Some([0.0, 0.0, 3.0]), Some([4.0, -1.0, 3.0]), None);
        assert_eq!(at, [5.0, 1.0, 3.0]);
        // No hit on the plane: it stays.
        assert_eq!(grab_position([1.0, 2.0, 3.0], None, "", None, Some([4.0; 3]), None), [1.0, 2.0, 3.0]);
    }

    #[test]
    fn an_axis_lock_keeps_only_that_axis_of_the_travel() {
        let (from, to) = (Some([0.0; 3]), Some([4.0, -1.0, 2.0]));
        assert_eq!(grab_position([0.0; 3], Some(Axis::X), "", from, to, None), [4.0, 0.0, 0.0]);
        assert_eq!(grab_position([0.0; 3], Some(Axis::Y), "", from, to, None), [0.0, -1.0, 0.0]);
        assert_eq!(grab_position([0.0; 3], Some(Axis::Z), "", from, to, None), [0.0, 0.0, 2.0]);
    }

    #[test]
    fn a_typed_distance_goes_along_the_locked_axis_or_x() {
        assert_eq!(grab_position([1.0; 3], Some(Axis::Y), "2.5", None, None, None), [1.0, 3.5, 1.0]);
        assert_eq!(grab_position([1.0; 3], None, "-3", None, None, None), [-2.0, 1.0, 1.0]);
        // A half-typed number is no move.
        assert_eq!(grab_position([1.0; 3], Some(Axis::X), "-", None, None, None), [1.0; 3]);
    }

    #[test]
    fn a_grid_rounds_the_horizontal_travel_and_leaves_the_height() {
        let at = grab_position([0.1, 0.1, 5.0], None, "", Some([0.0; 3]), Some([1.2, 2.9, 0.7]), Some(0.5));
        assert!((at[0] - 1.5).abs() < 1e-5 && (at[1] - 3.0).abs() < 1e-5, "{at:?}");
        assert!((at[2] - 5.7).abs() < 1e-5, "{at:?}");
    }

    #[test]
    fn a_rotate_turns_yaw_by_default_and_the_locked_angle_otherwise() {
        let r = rotate_to([0.0; 3], None, "90", 0.0, None);
        assert!((r[0] - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        let r = rotate_to([0.0; 3], Some(Axis::X), "90", 0.0, None);
        assert!((r[2] - std::f32::consts::FRAC_PI_2).abs() < 1e-5 && r[0] == 0.0);
        let r = rotate_to([0.0; 3], Some(Axis::Y), "", 20.0, None);
        assert!((r[1] - 10f32.to_radians()).abs() < 1e-5);
        // Steps of 15 degrees: 40 pixels is 20 degrees, which rounds to 15.
        let r = rotate_to([0.0; 3], None, "", 40.0, Some(15.0));
        assert!((r[0] - 15f32.to_radians()).abs() < 1e-5, "{r:?}");
    }

    #[test]
    fn a_scale_doubles_every_two_hundred_pixels_or_takes_a_typed_factor() {
        assert!((scale_to(1.0, "", 200.0) - 2.0).abs() < 1e-5);
        assert!((scale_to(2.0, "", -200.0) - 1.0).abs() < 1e-5);
        assert!((scale_to(2.0, "1.5", 900.0) - 3.0).abs() < 1e-5);
        // Never to nothing or inside out.
        assert!(scale_to(1.0, "-4", 0.0) >= 0.01);
    }

    #[test]
    fn typed_numbers_read_only_when_whole() {
        assert_eq!(parse_typed("12"), Some(12.0));
        assert_eq!(parse_typed("-0.5"), Some(-0.5));
        assert_eq!(parse_typed("-"), None);
        assert_eq!(parse_typed(""), None);
    }

    #[test]
    fn what_is_steered_goes_the_way_it_is_looked_at() {
        use std::f32::consts::FRAC_PI_2;
        let close = |a: Vec3, b: Vec3| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
        // Looking along Y and down: ahead stays level.
        let start = ([1.0, 2.0, 3.0], [0.0; 3]);
        let (at, ypr) = steer_to(start, [1.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0; 3]);
        assert!(close(at, [1.0, 4.0, 3.0]) && ypr == [0.0; 3], "{at:?}");
        let (at, _) = steer_to(start, [1.0, 0.0, 0.0], [0.0, 1.0, 0.5], [0.0; 3]);
        assert!(close(at, [0.0, 2.0, 3.5]), "left and up: {at:?}");
        let (at, ypr) = steer_to(start, [1.0, 0.0, 0.0], [0.0; 3], [0.5, 0.25, 0.1]);
        assert!(at == start.0 && close(ypr, [0.5, -0.25, 0.1]), "turned left, nose down, leaned right: {ypr:?}");
        assert_eq!(steer_to(start, [1.0, 0.0, 0.0], [0.0; 3], [0.0, -9.0, 0.0]).1[1], FRAC_PI_2, "no further than straight up");
    }

    #[test]
    fn a_z_lock_reads_the_rays_on_a_vertical_plane() {
        let ray = Ray { origin: [0.0; 3], dir: [3.0, 4.0, -1.0] };
        let (point, normal) = grab_plane([1.0, 1.0, 1.0], Some(Axis::Z), &ray);
        assert_eq!(point, [1.0, 1.0, 1.0]);
        assert!(normal[2] == 0.0 && (normal[0] * normal[0] + normal[1] * normal[1] - 1.0).abs() < 1e-5, "{normal:?}");
        let (_, flat) = grab_plane([0.0; 3], None, &ray);
        assert_eq!(flat, [0.0, 0.0, 1.0]);
    }
}
