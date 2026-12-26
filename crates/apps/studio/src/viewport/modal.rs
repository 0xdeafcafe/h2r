//! The modal transforms of the World's selection, as Blender has them
//! (docs/apps/studio/editor-scenario.md, "Blender keys"). With Move, Rotate
//! or Scale in hand, X, Y or Z begins one along that axis. While one runs
//! the mouse moves the selection, X, Y and Z lock an axis, typed digits
//! give an exact amount, Enter or a left click keeps it, Esc or a right
//! click puts it back.
//!
//! It adds no edit path of its own: every frame it pushes the gizmo's
//! [`StageAction::GestureSet`] and [`StageAction::GestureScale`], so the whole run
//! is one undo step ([`StageAction::EndGesture`]) and the paired game's sync
//! carries it live. A cancel ends the gesture and undoes it.

use dear_imgui_rs::{Key, MouseButton, Ui};
use scenario_edit::geometry::{self, Ray, Vec3};

use super::tools::Pointer;
use super::{StageAction, ViewportView};
use super::stage::Stage;

/// What the modal does to the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Grab,
    Rotate,
    Scale,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::Grab => "Grab",
            Kind::Rotate => "Rotate",
            Kind::Scale => "Scale",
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
    pub axis: Option<Axis>,
    /// The digits typed so far (`-` and `.` too).
    pub typed: String,
    /// The run grabs copies Shift+D just made: a cancel takes them away too.
    pub duplicated: bool,
    /// The frame the run began in: the click or key that began it (a pie
    /// slot's click) is not its Enter or click.
    fresh: bool,
    start_mouse: [f32; 2],
    /// The ray under the pointer at the first frame of the run.
    start_ray: Option<Ray>,
    pub start: Start,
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
    /// What the run is doing, as the status hint says it.
    pub fn hint(&self) -> String {
        let axis = self.axis.map_or(String::new(), |a| format!(" {}", a.name()));
        let typed = if self.typed.is_empty() { String::new() } else { format!(" {}", self.typed) };
        format!("{}{axis}{typed} · X Y Z lock an axis · type a number · Enter or click keeps · Esc or right click cancels", self.kind.word())
    }
}

impl ViewportView {
    /// Whether a modal transform is running: it has the keyboard and the
    /// mouse (`ui::Studio::shortcuts` stands down).
    pub fn modal_active(&self) -> bool {
        self.modal.is_some()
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
        self.modal = Some(Modal {
            kind,
            axis,
            typed: String::new(),
            duplicated: false,
            fresh: true,
            start_mouse: ui.io().mouse_pos(),
            start_ray: None,
            start: Start { position: transform.position, ypr: transform.ypr(), scale },
        });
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
        let pressed = |key| ui.is_key_pressed_with_repeat(key, false);
        let fresh = std::mem::take(&mut run.fresh);
        let keep = !fresh && (pressed(Key::Enter) || pressed(Key::KeypadEnter) || ui.is_mouse_clicked(MouseButton::Left));
        let cancel = !fresh && (pressed(Key::Escape) || ui.is_mouse_clicked(MouseButton::Right));
        for (key, axis) in [(Key::X, Axis::X), (Key::Y, Axis::Y), (Key::Z, Axis::Z)] {
            if !fresh && pressed(key) {
                run.axis = if run.axis == Some(axis) { None } else { Some(axis) };
            }
        }
        for (key, digit) in [
            (Key::Key0, '0'), (Key::Key1, '1'), (Key::Key2, '2'), (Key::Key3, '3'), (Key::Key4, '4'),
            (Key::Key5, '5'), (Key::Key6, '6'), (Key::Key7, '7'), (Key::Key8, '8'), (Key::Key9, '9'),
            (Key::Keypad0, '0'), (Key::Keypad1, '1'), (Key::Keypad2, '2'), (Key::Keypad3, '3'), (Key::Keypad4, '4'),
            (Key::Keypad5, '5'), (Key::Keypad6, '6'), (Key::Keypad7, '7'), (Key::Keypad8, '8'), (Key::Keypad9, '9'),
            (Key::Period, '.'),
        ] {
            if pressed(key) && !(digit == '.' && run.typed.contains('.')) {
                run.typed.push(digit);
            }
        }
        if pressed(Key::Minus) {
            if run.typed.starts_with('-') {
                run.typed.remove(0);
            } else {
                run.typed.insert(0, '-');
            }
        }
        if pressed(Key::Backspace) {
            run.typed.pop();
        }
        let start = run.start;
        if cancel {
            let session = stage.desk().session;
            let moved = session.selected_transform().is_some_and(|t| t.position != start.position || t.ypr() != start.ypr)
                || session.selected_scale() != start.scale;
            actions.push(StageAction::EndGesture);
            if moved {
                actions.push(StageAction::Undo);
            }
            if run.duplicated {
                actions.push(StageAction::Undo);
            }
            return true;
        }
        let mouse = io.mouse_pos();
        let dx = mouse[0] - run.start_mouse[0];
        match run.kind {
            Kind::Grab => {
                let (point, normal) = grab_plane(start.position, run.axis, &start_ray);
                let from = start_ray.plane(point, normal);
                let to = pointer.ray.plane(point, normal);
                let step = self.snap.grid.then_some(self.snap.grid_step);
                let position = grab_position(start.position, run.axis, &run.typed, from, to, step);
                actions.push(StageAction::GestureSet { position, ypr: start.ypr });
            }
            Kind::Rotate => {
                let step = self.snap.angle.then_some(self.snap.angle_step);
                let ypr = rotate_to(start.ypr, run.axis, &run.typed, dx, step);
                actions.push(StageAction::GestureSet { position: start.position, ypr });
            }
            Kind::Scale => {
                if let Some(from) = start.scale {
                    actions.push(StageAction::GestureScale(scale_to(from, &run.typed, dx)));
                }
            }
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
    fn a_z_lock_reads_the_rays_on_a_vertical_plane() {
        let ray = Ray { origin: [0.0; 3], dir: [3.0, 4.0, -1.0] };
        let (point, normal) = grab_plane([1.0, 1.0, 1.0], Some(Axis::Z), &ray);
        assert_eq!(point, [1.0, 1.0, 1.0]);
        assert!(normal[2] == 0.0 && (normal[0] * normal[0] + normal[1] * normal[1] - 1.0).abs() < 1e-5, "{normal:?}");
        let (_, flat) = grab_plane([0.0; 3], None, &ray);
        assert_eq!(flat, [0.0, 0.0, 1.0]);
    }
}
