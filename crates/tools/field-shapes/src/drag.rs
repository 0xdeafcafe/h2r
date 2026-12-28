//! What a drag of a part, or a key on it, makes of its number.

use std::f32::consts::{PI, TAU};

use crate::build::sizes;
use crate::space::{dot, out, sub};
use crate::{Frame, Grip, Ray, Shape, Stage, V3};

/// The least a drag or a key changes: a degree and a hundredth of a unit, and
/// a tenth of that when it is fine.
const TURN: f32 = 1.0;
const FAR: f32 = 0.01;
const FINER: f32 = 0.1;

fn step(shape: &Shape, grip: Grip, fine: bool) -> f32 {
    let step = if shape.is_angle(grip) { TURN } else { FAR };
    if fine { step * FINER } else { step }
}

/// `v` at a whole number of steps, in the unit it is shown in.
fn stepped(shape: &Shape, grip: Grip, v: f32, fine: bool) -> f32 {
    let step = step(shape, grip, fine);
    if shape.is_angle(grip) { ((v.to_degrees() / step).round() * step).to_radians() } else { (v / step).round() * step }
}

/// `shape` after `steps` presses of a key with the keyboard on `grip`.
#[must_use]
pub fn nudged(shape: &Shape, grip: Grip, steps: i32, fine: bool) -> Shape {
    let Some(was) = shape.value(grip) else { return *shape };
    let by = steps as f32 * step(shape, grip, fine);
    shape.with(grip, was + if shape.is_angle(grip) { by.to_radians() } else { by })
}

/// A part held by the pointer. What it is held by is kept, so a press beside
/// its middle moves nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    grip: Grip,
    was: Shape,
    /// Where the pointer last was, as the grip measures it.
    last: V3,
    sum: V3,
    /// The way the plane an offset is moved in faces.
    face: V3,
    /// Both ends of the fan were here: the way it goes says which it is.
    either: bool,
}

impl Drag {
    pub fn start(stage: &Stage, shape: &Shape, frame: &Frame, grip: Grip, ray: &Ray) -> Option<Self> {
        let either = matches!((*shape, grip), (Shape::Turn { lo, hi } | Shape::Tilt { lo, hi }, Grip::Lo | Grip::Hi) if lo == hi);
        let mut drag = Self { grip, was: *shape, last: [0.0; 3], sum: [0.0; 3], face: ray.way, either };
        drag.last[0] = shape.value(grip).unwrap_or(0.0);
        drag.last = drag.measured(stage, frame, ray)?;
        Some(drag)
    }

    pub fn grip(&self) -> Grip {
        self.grip
    }

    /// The shape before it was held.
    pub fn was(&self) -> Shape {
        self.was
    }

    /// The shape with the pointer along `ray` now.
    pub fn to(&mut self, stage: &Stage, frame: &Frame, ray: &Ray, fine: bool) -> Shape {
        if let Some(now) = self.measured(stage, frame, ray) {
            let mut by = sub(now, self.last);
            if self.was.is_angle(self.grip) {
                // The short way round.
                by[0] = (by[0] + PI).rem_euclid(TAU) - PI;
            }
            self.sum = out(self.sum, by, if fine { FINER } else { 1.0 });
            self.last = now;
        }
        if self.either && self.sum[0] != 0.0 {
            self.grip = if self.sum[0] > 0.0 { Grip::Hi } else { Grip::Lo };
        }
        if let (Shape::Offset { by }, Grip::Middle) = (self.was, self.grip) {
            let moved = frame.axes.map(|axis| dot(self.sum, axis));
            return (0..3u8).fold(self.was, |shape, n| {
                let i = usize::from(n);
                if moved[i].abs() < 1e-6 { shape } else { shape.with(Grip::Axis(n), stepped(&shape, Grip::Axis(n), by[i] + moved[i], fine)) }
            });
        }
        let Some(was) = self.was.value(self.grip) else { return self.was };
        if self.sum[0] == 0.0 {
            return self.was;
        }
        self.was.with(self.grip, stepped(&self.was, self.grip, was + self.sum[0], fine))
    }

    /// What `ray` points at, as the grip's number counts it.
    fn measured(&self, stage: &Stage, frame: &Frame, ray: &Ray) -> Option<V3> {
        let stands = self.was.stands(stage, frame);
        let one = |v: f32| [v, 0.0, 0.0];
        match (self.was, self.grip) {
            (_, Grip::Lo | Grip::Hi | Grip::Half) => self.angle(stage, &stands, ray).map(one),
            (Shape::Entry { .. }, _) => ray.plane(stands.at, stands.axes[2]).map(|p| {
                let from = sub(p, stands.at);
                one(from[0].hypot(from[1]))
            }),
            (Shape::Ball { .. }, _) => ray.along(stands.at, sizes(&stands)).map(one),
            (Shape::Cone { .. }, _) => ray.along(stands.at, stands.axes[0]).map(one),
            (Shape::Offset { by }, Grip::Axis(n)) => ray.along(stands.point(by), stands.axes[usize::from(n).min(2)]).map(one),
            (Shape::Offset { by }, _) => ray.plane(stands.point(by), self.face),
            _ => None,
        }
    }

    /// The angle under the pointer. Looked at from its edge the plane is no
    /// use, and the nearest place on the rim is taken instead.
    fn angle(&self, stage: &Stage, stands: &Frame, ray: &Ray) -> Option<f32> {
        const EDGE: f32 = 0.15;
        let [ahead, side] = [0.0, PI * 0.5].map(|a| self.was.way(stands, a));
        let face = self.was.face(stands);
        if ray.squarely(face) > EDGE
            && let Some(p) = ray.plane(stands.at, face)
        {
            let from = sub(p, stands.at);
            return Some(dot(from, side).atan2(dot(from, ahead)));
        }
        let rim = crate::space::long(sub(self.was.grip_at(stage, &Frame { ..*stands }, self.grip), stands.at));
        // Near where it was, so it does not leap to the far side.
        let off = |a: f32| ray.near(out(stands.at, self.was.way(stands, a), rim)).1;
        (-45..=45).map(|n| self.last[0] + (n as f32).to_radians()).min_by(|a, b| off(*a).total_cmp(&off(*b)))
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;

    const STAGE: Stage = Stage { unit: 0.4, floor: 0.0 };

    /// Down onto a place, from right over it.
    fn onto(x: f32, y: f32) -> Ray {
        Ray { from: [x, y, 9.0], way: [0.0, 0.0, -1.0] }
    }

    fn at(degrees: f32) -> Ray {
        let (sin, cos) = degrees.to_radians().sin_cos();
        onto(cos * 0.58, sin * 0.58)
    }

    fn degrees(shape: Shape, grip: Grip) -> f32 {
        shape.value(grip).unwrap().to_degrees()
    }

    #[test]
    fn a_drag_round_the_fan_turns_its_end_by_as_much() {
        let fan = Shape::Turn { lo: -FRAC_PI_2, hi: FRAC_PI_2 };
        // Held two degrees beside its middle: nothing moves till it does.
        let mut drag = Drag::start(&STAGE, &fan, &Frame::ROOT, Grip::Hi, &at(92.0)).unwrap();
        assert_eq!(drag.to(&STAGE, &Frame::ROOT, &at(92.0), false), fan);
        let now = drag.to(&STAGE, &Frame::ROOT, &at(122.2), false);
        assert!((degrees(now, Grip::Hi) - 120.0).abs() < 1e-3 && now.value(Grip::Lo) == Some(-FRAC_PI_2), "{now:?}");
        // Over the back it goes on, and stops at half a turn.
        let now = drag.to(&STAGE, &Frame::ROOT, &at(-170.0), false);
        assert!((degrees(now, Grip::Hi) - 180.0).abs() < 1e-3, "{now:?}");
        let now = drag.to(&STAGE, &Frame::ROOT, &at(92.0), false);
        assert!((degrees(now, Grip::Hi) - 90.0).abs() < 1e-3, "back again: {now:?}");
    }

    #[test]
    fn a_fine_drag_goes_a_tenth_as_far_in_tenths() {
        let fan = Shape::Turn { lo: -1.0, hi: 0.0 };
        let mut drag = Drag::start(&STAGE, &fan, &Frame::ROOT, Grip::Hi, &at(0.0)).unwrap();
        let now = drag.to(&STAGE, &Frame::ROOT, &at(13.0), true);
        assert!((degrees(now, Grip::Hi) - 1.3).abs() < 1e-3, "{now:?}");
    }

    #[test]
    fn two_ends_in_one_place_come_apart_the_way_they_are_dragged() {
        let free = Shape::Turn { lo: 0.0, hi: 0.0 };
        for (to, lo, hi) in [(40.0, 0.0, 40.0), (-40.0, -40.0, 0.0)] {
            let mut drag = Drag::start(&STAGE, &free, &Frame::ROOT, Grip::Lo, &at(0.0)).unwrap();
            let now = drag.to(&STAGE, &Frame::ROOT, &at(to), false);
            assert!((degrees(now, Grip::Lo) - lo).abs() < 1e-3 && (degrees(now, Grip::Hi) - hi).abs() < 1e-3, "{now:?}");
        }
    }

    #[test]
    fn an_upright_fan_is_dragged_from_its_side_and_from_its_edge() {
        let fan = Shape::Tilt { lo: 0.0, hi: 0.5 };
        let side = |a: f32| Ray { from: [a.cos() * 0.58, -9.0, a.sin() * 0.58], way: [0.0, 1.0, 0.0] };
        let mut drag = Drag::start(&STAGE, &fan, &Frame::ROOT, Grip::Hi, &side(0.5)).unwrap();
        let now = drag.to(&STAGE, &Frame::ROOT, &side(1.0), false);
        assert!((degrees(now, Grip::Hi) - 57.0).abs() < 0.6, "{now:?}");
        // From in front it is a line, and up it is still up.
        let front = |z: f32| Ray { from: [9.0, 0.0, z], way: [-1.0, 0.0, 0.0] };
        let mut drag = Drag::start(&STAGE, &fan, &Frame::ROOT, Grip::Hi, &front(0.58 * 0.5f32.sin())).unwrap();
        let now = drag.to(&STAGE, &Frame::ROOT, &front(0.58 * 1.0f32.sin()), false);
        assert!((degrees(now, Grip::Hi) - 57.0).abs() < 2.0, "{now:?}");
    }

    #[test]
    fn a_radius_goes_out_with_the_pointer_and_never_below_nothing() {
        let door = Shape::Entry { radius: 0.5, half: 1.0 };
        let mut drag = Drag::start(&STAGE, &door, &Frame::ROOT, Grip::Radius, &onto(0.5, 0.0)).unwrap();
        let now = drag.to(&STAGE, &Frame::ROOT, &onto(0.8, 0.0), false);
        assert!((now.value(Grip::Radius).unwrap() - 0.8).abs() < 1e-3, "{now:?}");
        assert_eq!(nudged(&door, Grip::Radius, -90, false).value(Grip::Radius), Some(0.0));
    }

    #[test]
    fn an_offset_moves_along_one_arrow_or_across_the_view() {
        let from = Shape::Offset { by: [0.0, 0.0, 0.35] };
        let mut drag = Drag::start(&STAGE, &from, &Frame::ROOT, Grip::Axis(0), &onto(0.2, 0.0)).unwrap();
        let now = drag.to(&STAGE, &Frame::ROOT, &onto(0.45, 3.0), false);
        assert!(matches!(now, Shape::Offset { by: [x, y, z] } if (x - 0.25).abs() < 1e-3 && y == 0.0 && z == 0.35), "{now:?}");
        let mut drag = Drag::start(&STAGE, &from, &Frame::ROOT, Grip::Middle, &onto(0.0, 0.0)).unwrap();
        let now = drag.to(&STAGE, &Frame::ROOT, &onto(0.1, -0.2), false);
        assert!(matches!(now, Shape::Offset { by: [x, y, z] } if (x - 0.1).abs() < 1e-3 && (y + 0.2).abs() < 1e-3 && z == 0.35), "{now:?}");
    }

    #[test]
    fn a_key_goes_a_step_and_shift_a_tenth_of_it() {
        let fan = Shape::Turn { lo: -1.0, hi: 0.0 };
        assert!((degrees(nudged(&fan, Grip::Hi, 1, false), Grip::Hi) - 1.0).abs() < 1e-4);
        assert!((degrees(nudged(&fan, Grip::Hi, 1, true), Grip::Hi) - 0.1).abs() < 1e-4);
        assert_eq!(nudged(&Shape::Ball { radius: 1.0 }, Grip::Radius, 2, false), Shape::Ball { radius: 1.02 });
    }
}
