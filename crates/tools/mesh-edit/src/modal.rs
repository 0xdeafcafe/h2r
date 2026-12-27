//! Blender's modal transform as a value (docs/tools/mesh-edit/modeling.md, "Keys"):
//! G, R or S starts one on the selection; X, Y or Z constrains it to that
//! axis, Shift with the key to the plane without it, and the same key again
//! frees it; a typed number sets its amount; until then the pointer drives
//! it. Confirmed, it is one `MeshOp::Transform` about the pivot it started
//! at, so it is one undo step. Nothing here reads input or draws: a
//! viewport (the model editor's, the level's) feeds the pointer in with
//! [`Modal::pointer`] and shows [`Modal::label`]. The model and level
//! editors share it.

use crate::math::{self, Vec3};
use crate::MeshOp;
use crate::Affine;

/// What G, R and S start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModalKind {
    Move,
    Rotate,
    Scale,
}

impl ModalKind {
    pub fn name(self) -> &'static str {
        match self {
            ModalKind::Move => "Move",
            ModalKind::Rotate => "Rotate",
            ModalKind::Scale => "Scale",
        }
    }
}

/// The axes a transform keeps to: all, one (`Axis(k)`, X is 0), or the
/// plane of the two others (`Plane(k)` leaves axis `k` alone).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Constraint {
    Free,
    Axis(usize),
    Plane(usize),
}

const AXES: [&str; 3] = ["X", "Y", "Z"];

/// The view a pointer drives the transform in: the camera's right and up
/// and the direction from the pivot toward the eye (unit vectors), and how
/// many world units one pixel is at the pivot's depth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModalView {
    pub right: Vec3,
    pub up: Vec3,
    pub toward: Vec3,
    pub units_per_px: f32,
}

/// One modal transform in progress.
#[derive(Clone, Debug, PartialEq)]
pub struct Modal {
    pub kind: ModalKind,
    pub constraint: Constraint,
    /// The selection's centre when it started; it stays there.
    pub pivot: Vec3,
    /// The view's axis toward the eye: a free rotation turns about it.
    pub toward: Vec3,
    /// What the pointer gives: a world offset (move), radians about the
    /// rotation axis seen from the eye (rotate), a factor (scale).
    offset: Vec3,
    angle: f32,
    factor: f32,
    /// The number typed so far; while it reads, it sets the amount.
    typed: String,
    /// What the pointer gives goes in whole steps of this: world units,
    /// degrees or a share of the size. A typed number does not.
    pub step: Option<f32>,
}

fn unit(k: usize) -> Vec3 {
    let mut e = [0.0; 3];
    e[k] = 1.0;
    e
}

impl Modal {
    /// A transform about `pivot`, nothing moved yet, seen along `toward`.
    pub fn new(kind: ModalKind, pivot: Vec3, toward: Vec3) -> Modal {
        Modal {
            kind,
            constraint: Constraint::Free,
            pivot,
            toward: math::normalize(toward),
            offset: [0.0; 3],
            angle: 0.0,
            factor: 1.0,
            typed: String::new(),
            step: None,
        }
    }

    /// `v` at the nearest whole step.
    fn stepped(&self, v: f32) -> f32 {
        self.step.filter(|s| *s > 0.0).map_or(v, |s| (v / s).round() * s)
    }

    /// The turn the pointer gives, in degrees.
    pub fn degrees(&self) -> f32 {
        self.turned().to_degrees()
    }

    /// The turn the pointer gives, in radians.
    fn turned(&self) -> f32 {
        if self.step.is_some() { self.stepped(self.angle.to_degrees()).to_radians() } else { self.angle }
    }

    /// Where the pointer has moved it.
    fn moved(&self) -> Vec3 {
        self.offset.map(|v| self.stepped(v))
    }

    /// X, Y or Z (`k`), with Shift for the plane: that constraint, or free
    /// again when it is the one already set.
    pub fn axis_key(&mut self, k: usize, shift: bool) {
        let want = if shift { Constraint::Plane(k.min(2)) } else { Constraint::Axis(k.min(2)) };
        self.constraint = if self.constraint == want { Constraint::Free } else { want };
    }

    /// A key typed while the transform runs: a digit or `.` grows the
    /// number, `-` negates it, anything else is ignored. Answers whether it
    /// was taken.
    pub fn type_char(&mut self, c: char) -> bool {
        match c {
            '0'..='9' => self.typed.push(c),
            '.' if !self.typed.contains('.') => self.typed.push(c),
            '-' => {
                if let Some(rest) = self.typed.strip_prefix('-') {
                    self.typed = rest.to_owned();
                } else {
                    self.typed.insert(0, '-');
                }
            }
            _ => return false,
        }
        true
    }

    /// Backspace: the number's last character.
    pub fn backspace(&mut self) {
        self.typed.pop();
    }

    /// It is another of the three from here on: the axis and the pointer
    /// stay, a number meant something else.
    pub fn becomes(&mut self, kind: ModalKind) {
        self.kind = kind;
        self.typed.clear();
    }

    /// The number typed, when it reads as one.
    pub fn typed(&self) -> Option<f32> {
        self.typed.parse::<f32>().ok().filter(|v| v.is_finite())
    }

    /// The text typed so far, as it is.
    pub fn typed_text(&self) -> &str {
        &self.typed
    }

    /// Drive the amount by the pointer: it went down at `start` and is at
    /// `now`, with the pivot drawn at `pivot_px` (pixels, y down). Move
    /// follows the pointer in the view's plane; rotate turns by the angle
    /// swept round the pivot; scale by how much nearer or further from the
    /// pivot the pointer is.
    pub fn pointer(&mut self, view: &ModalView, pivot_px: [f32; 2], start: [f32; 2], now: [f32; 2]) {
        self.toward = math::normalize(view.toward);
        let (dx, dy) = (now[0] - start[0], now[1] - start[1]);
        self.offset = math::add(
            math::scale(view.right, dx * view.units_per_px),
            math::scale(view.up, -dy * view.units_per_px),
        );
        let at = |p: [f32; 2]| (p[1] - pivot_px[1]).atan2(p[0] - pivot_px[0]);
        // Screen y runs down, so a sweep the eye sees counter-clockwise
        // has a falling atan2.
        self.angle = -(at(now) - at(start));
        let reach = |p: [f32; 2]| ((p[0] - pivot_px[0]).powi(2) + (p[1] - pivot_px[1]).powi(2)).sqrt();
        self.factor = reach(now) / reach(start).max(1.0);
    }

    /// The first axis the constraint lets move: a typed number on a free
    /// move or a plane goes along it, as in Blender.
    fn first_free(&self) -> usize {
        match self.constraint {
            Constraint::Axis(k) => k,
            Constraint::Plane(0) => 1,
            _ => 0,
        }
    }

    /// The rotation axis: the constrained one, or the view's own. The
    /// pointer turns it as the eye sees it, so then the axis faces the eye;
    /// a number turns the same way from wherever it is seen.
    fn rotation_axis(&self) -> Vec3 {
        match self.constraint {
            Constraint::Axis(k) | Constraint::Plane(k) => {
                let e = unit(k);
                let away = self.typed().is_none() && math::dot(e, self.toward) < 0.0;
                if away { math::scale(e, -1.0) } else { e }
            }
            Constraint::Free => self.toward,
        }
    }

    /// The map the transform is now, about the origin: the linear part
    /// and the move.
    pub fn affine(&self) -> Affine {
        let typed = self.typed();
        match self.kind {
            ModalKind::Move => {
                let d = match typed {
                    Some(v) => math::scale(unit(self.first_free()), v),
                    None => match self.constraint {
                        Constraint::Free => self.moved(),
                        Constraint::Axis(k) => math::scale(unit(k), self.moved()[k]),
                        Constraint::Plane(k) => {
                            let mut d = self.moved();
                            d[k] = 0.0;
                            d
                        }
                    },
                };
                Affine::translate(d)
            }
            ModalKind::Rotate => {
                let angle = typed.map_or_else(|| self.turned(), f32::to_radians);
                Affine::rotate(self.rotation_axis(), angle)
            }
            ModalKind::Scale => {
                let f = typed.unwrap_or_else(|| self.stepped(self.factor));
                let s = match self.constraint {
                    Constraint::Free => [f; 3],
                    Constraint::Axis(k) => {
                        let mut s = [1.0; 3];
                        s[k] = f;
                        s
                    }
                    Constraint::Plane(k) => {
                        let mut s = [f; 3];
                        s[k] = 1.0;
                        s
                    }
                };
                Affine::scale(s)
            }
        }
    }

    /// Where a point the transform moves ends up now (for a preview).
    pub fn apply(&self, p: Vec3) -> Vec3 {
        self.affine().about(self.pivot).apply(p)
    }

    /// The transform confirmed: one op about the pivot it started at.
    pub fn op(&self) -> MeshOp {
        MeshOp::Transform {
            matrix: self.affine().rows,
            pivot: Some(self.pivot),
        }
    }

    /// The header a viewport shows: `Move along Z: 0.5`.
    pub fn label(&self) -> String {
        let along = match self.constraint {
            Constraint::Free => String::new(),
            Constraint::Axis(k) => format!(" along {}", AXES[k]),
            Constraint::Plane(k) => format!(" in the plane without {}", AXES[k]),
        };
        let amount = if !self.typed.is_empty() {
            format!("{} (typed)", self.typed)
        } else {
            match self.kind {
                ModalKind::Move => {
                    let d = self.affine().rows;
                    format!("{:.3}, {:.3}, {:.3}", d[0][3], d[1][3], d[2][3])
                }
                ModalKind::Rotate => format!("{:.1} deg", self.turned().to_degrees()),
                ModalKind::Scale => format!("{:.3}", self.stepped(self.factor)),
            }
        };
        format!("{}{along}: {amount}", self.kind.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-4)
    }

    const VIEW: ModalView = ModalView {
        right: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        toward: [0.0, -1.0, 0.0],
        units_per_px: 0.01,
    };

    #[test]
    fn a_step_rounds_what_the_pointer_gives_and_not_what_is_typed() {
        let mut m = Modal { step: Some(0.25), ..Modal::new(ModalKind::Move, [0.0; 3], VIEW.toward) };
        m.pointer(&VIEW, [0.0, 0.0], [0.0, 0.0], [110.0, -40.0]);
        assert!(close(m.apply([0.0; 3]), [1.0, 0.0, 0.5]));
        m.axis_key(0, false);
        for c in "0.3".chars() {
            m.type_char(c);
        }
        assert!(close(m.apply([0.0; 3]), [0.3, 0.0, 0.0]));
        let mut turn = Modal { step: Some(15.0), ..Modal::new(ModalKind::Rotate, [0.0; 3], [0.0, 0.0, 1.0]) };
        // Screen y runs down: up from the right is a turn the eye sees as left.
        turn.pointer(&VIEW, [0.0, 0.0], [100.0, 0.0], [100.0, -90.0]);
        assert_eq!(turn.label(), "Rotate: 45.0 deg");
    }

    #[test]
    fn a_typed_move_goes_along_the_axis_and_the_pointer_in_the_view() {
        let mut m = Modal::new(ModalKind::Move, [1.0, 1.0, 1.0], VIEW.toward);
        // 100 px right and 50 px up: one unit along +x, half along +z.
        m.pointer(&VIEW, [0.0, 0.0], [10.0, 10.0], [110.0, -40.0]);
        assert!(close(m.apply([0.0; 3]), [1.0, 0.0, 0.5]));
        m.axis_key(2, false);
        assert!(close(m.apply([0.0; 3]), [0.0, 0.0, 0.5]));
        m.axis_key(2, true);
        assert_eq!(m.constraint, Constraint::Plane(2));
        assert!(close(m.apply([0.0; 3]), [1.0, 0.0, 0.0]));
        // Z again (with Shift) frees it.
        m.axis_key(2, true);
        assert_eq!(m.constraint, Constraint::Free);
        m.axis_key(2, false);
        for c in "1.5".chars() {
            assert!(m.type_char(c));
        }
        assert!(m.type_char('-'));
        assert_eq!(m.typed(), Some(-1.5));
        assert!(close(m.apply([2.0, 2.0, 2.0]), [2.0, 2.0, 0.5]));
        assert_eq!(m.label(), "Move along Z: -1.5 (typed)");
        m.backspace();
        m.backspace();
        m.backspace();
        assert_eq!(m.typed_text(), "-");
        assert_eq!(m.typed(), None, "a lone sign is no number: the pointer drives again");
        assert!(!m.type_char('x'));
    }

    #[test]
    fn a_typed_rotation_is_degrees_about_the_axis_through_the_pivot() {
        let mut m = Modal::new(ModalKind::Rotate, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        m.axis_key(2, false);
        for c in "90".chars() {
            m.type_char(c);
        }
        // A quarter turn about +z through (1, 0, 0).
        assert!(close(m.apply([2.0, 0.0, 0.0]), [1.0, 1.0, 0.0]));
        let MeshOp::Transform { pivot, .. } = m.op() else {
            panic!("a transform");
        };
        assert_eq!(pivot, Some([1.0, 0.0, 0.0]));
        // Seen from below, a number still turns it the same way.
        m.toward = [0.0, 0.0, -1.0];
        assert!(close(m.apply([2.0, 0.0, 0.0]), [1.0, 1.0, 0.0]));
        m.becomes(ModalKind::Move);
        assert_eq!((m.typed_text(), m.constraint), ("", Constraint::Axis(2)), "degrees are no way to go");
    }

    #[test]
    fn the_pointer_sweeps_a_rotation_the_eye_sees_counter_clockwise() {
        // Looking down -z from above: +x right, +y up on the screen.
        let view = ModalView { right: [1.0, 0.0, 0.0], up: [0.0, 1.0, 0.0], toward: [0.0, 0.0, 1.0], units_per_px: 1.0 };
        let mut m = Modal::new(ModalKind::Rotate, [0.0; 3], view.toward);
        // From the right of the pivot to above it (screen y down): a
        // quarter turn counter-clockwise.
        m.pointer(&view, [100.0, 100.0], [200.0, 100.0], [100.0, 0.0]);
        assert!(close(m.apply([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]), "{:?}", m.apply([1.0, 0.0, 0.0]));
    }

    #[test]
    fn scale_follows_the_pointer_and_keeps_to_its_axes() {
        let mut m = Modal::new(ModalKind::Scale, [0.0; 3], VIEW.toward);
        m.pointer(&VIEW, [0.0, 0.0], [10.0, 0.0], [20.0, 0.0]);
        assert!(close(m.apply([1.0, 1.0, 1.0]), [2.0, 2.0, 2.0]));
        m.axis_key(0, true);
        assert!(close(m.apply([1.0, 1.0, 1.0]), [1.0, 2.0, 2.0]));
        m.axis_key(1, false);
        m.type_char('3');
        assert!(close(m.apply([1.0, 1.0, 1.0]), [1.0, 3.0, 1.0]));
    }

    #[test]
    fn the_confirmed_op_moves_the_selection_once() {
        let mut mesh = crate::fixtures::cube(2.0);
        mesh.apply(&MeshOp::Mode { mode: crate::SelectMode::Face }).unwrap();
        mesh.apply(&MeshOp::Select { ids: vec![1], how: crate::SelectHow::Set }).unwrap();
        let mut m = Modal::new(ModalKind::Move, [0.0, 0.0, 1.0], VIEW.toward);
        m.axis_key(2, false);
        m.type_char('2');
        mesh.apply(&m.op()).unwrap();
        mesh.assert_valid();
        let top: Vec<f32> = mesh.vert_ids().map(|v| mesh.position(v)[2]).filter(|z| *z > 0.0).collect();
        assert_eq!(top, vec![3.0; 4]);
    }
}
