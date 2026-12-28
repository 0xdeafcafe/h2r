//! What a tag's numbers look like over its model
//! (docs/apps/studio/field-shapes.md): which field is which shape and what it
//! hangs from ([`table`]), the shape's triangles ([`Drawing`]), what is under
//! the pointer ([`Drawing::hit`]) and the value a drag makes ([`Drag`]).
//! World units and radians, Z up, X ahead, Y left.

mod build;
mod drag;
mod solid;
mod space;
pub mod table;

/// Corners as the bytes a buffer of them holds.
pub use bytemuck::cast_slice as bytes;
pub use build::{Chip, Drawing, Grab, Inks, Stage};
pub use drag::{Drag, nudged};
pub use solid::Vertex;
pub use space::{Frame, Ray};

pub type V3 = [f32; 3];

/// Numbers of a tag as a shape. Angles are radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// Looks from one side to the other: a level fan. Anticlockwise, which is
    /// to the left, is more.
    Turn { lo: f32, hi: f32 },
    /// Looks from down to up: an upright fan.
    Tilt { lo: f32, hi: f32 },
    /// Where one gets in: within `radius` of the marker, and up to `half` to
    /// either side of the way it faces.
    Entry { radius: f32, half: f32 },
    /// Within `half` of the way it faces, as far as `reach` where one is
    /// given.
    Cone { half: f32, reach: Option<f32> },
    Ball { radius: f32 },
    /// So far ahead, left and up of where it is from.
    Offset { by: V3 },
}

/// A part of a shape that changes one of its numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Grip {
    Lo,
    Hi,
    Radius,
    Half,
    Reach,
    /// All three of an offset at once.
    Middle,
    /// One of an offset: X, Y or Z.
    Axis(u8),
}

impl Grip {
    pub const ALL: [Self; 9] =
        [Self::Lo, Self::Hi, Self::Radius, Self::Half, Self::Reach, Self::Middle, Self::Axis(0), Self::Axis(1), Self::Axis(2)];

    pub fn id(self) -> &'static str {
        match self {
            Self::Lo => "low",
            Self::Hi => "high",
            Self::Radius => "radius",
            Self::Half => "angle",
            Self::Reach => "reach",
            Self::Middle => "middle",
            Self::Axis(0) => "x",
            Self::Axis(1) => "y",
            Self::Axis(_) => "z",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|g| g.id() == id)
    }
}

impl Shape {
    /// The parts that change it.
    pub fn grips(&self) -> &'static [Grip] {
        match self {
            Self::Turn { .. } | Self::Tilt { .. } => &[Grip::Lo, Grip::Hi],
            Self::Entry { .. } => &[Grip::Half, Grip::Radius],
            Self::Cone { reach: None, .. } => &[Grip::Half],
            Self::Cone { reach: Some(_), .. } => &[Grip::Half, Grip::Reach],
            Self::Ball { .. } => &[Grip::Radius],
            Self::Offset { .. } => &[Grip::Middle, Grip::Axis(0), Grip::Axis(1), Grip::Axis(2)],
        }
    }

    /// The number `grip` changes; none for one it has not, and for the middle,
    /// which changes three.
    pub fn value(&self, grip: Grip) -> Option<f32> {
        match (*self, grip) {
            (Self::Turn { lo, .. } | Self::Tilt { lo, .. }, Grip::Lo) => Some(lo),
            (Self::Turn { hi, .. } | Self::Tilt { hi, .. }, Grip::Hi) => Some(hi),
            (Self::Entry { radius, .. } | Self::Ball { radius }, Grip::Radius) => Some(radius),
            (Self::Entry { half, .. } | Self::Cone { half, .. }, Grip::Half) => Some(half),
            (Self::Cone { reach, .. }, Grip::Reach) => reach,
            (Self::Offset { by }, Grip::Axis(n)) => by.get(usize::from(n)).copied(),
            _ => None,
        }
    }

    /// With `grip` at `to`, held to what the number can be. The two ends of a
    /// fan do not pass each other.
    #[must_use]
    pub fn with(self, grip: Grip, to: f32) -> Self {
        use std::f32::consts::{FRAC_PI_2, PI};
        let long = |v: f32| v.max(0.0);
        match (self, grip) {
            (Self::Turn { hi, .. }, Grip::Lo) => Self::Turn { lo: to.clamp(-PI, hi.max(-PI)), hi },
            (Self::Turn { lo, .. }, Grip::Hi) => Self::Turn { lo, hi: to.clamp(lo.min(PI), PI) },
            (Self::Tilt { hi, .. }, Grip::Lo) => Self::Tilt { lo: to.clamp(-FRAC_PI_2, hi.max(-FRAC_PI_2)), hi },
            (Self::Tilt { lo, .. }, Grip::Hi) => Self::Tilt { lo, hi: to.clamp(lo.min(FRAC_PI_2), FRAC_PI_2) },
            (Self::Entry { half, .. }, Grip::Radius) => Self::Entry { radius: long(to), half },
            (Self::Entry { radius, .. }, Grip::Half) => Self::Entry { radius, half: to.clamp(0.0, PI) },
            (Self::Cone { reach, .. }, Grip::Half) => Self::Cone { half: to.clamp(0.0, PI), reach },
            (Self::Cone { half, reach: Some(_) }, Grip::Reach) => Self::Cone { half, reach: Some(long(to)) },
            (Self::Ball { .. }, Grip::Radius) => Self::Ball { radius: long(to) },
            (Self::Offset { mut by }, Grip::Axis(n)) => {
                if let Some(v) = by.get_mut(usize::from(n)) {
                    *v = to;
                }
                Self::Offset { by }
            }
            _ => self,
        }
    }

    /// `grip` turns something, rather than moving it.
    pub fn is_angle(&self, grip: Grip) -> bool {
        matches!(grip, Grip::Lo | Grip::Hi | Grip::Half)
    }

    /// What the number of `grip` is, in a word: `left`.
    pub fn word(&self, grip: Grip) -> &'static str {
        let side = |v: f32, more: &'static str, less: &'static str| match v {
            v if v > 0.0 => more,
            v if v < 0.0 => less,
            _ => "ahead",
        };
        match (*self, grip) {
            (Self::Turn { .. } | Self::Tilt { .. }, _) if self.is_free() => "no limit",
            (Self::Turn { .. }, _) => side(self.value(grip).unwrap_or(0.0), "left", "right"),
            (Self::Tilt { .. }, _) => side(self.value(grip).unwrap_or(0.0), "up", "down"),
            (Self::Entry { .. }, Grip::Half) => "to either side",
            (Self::Cone { .. }, Grip::Half) => "from the middle",
            (_, Grip::Axis(0)) => "x",
            (_, Grip::Axis(1)) => "y",
            (_, Grip::Axis(_)) => "z",
            _ => "units",
        }
    }

    /// The number of `grip` as a person reads it: `120°`, `0.50`.
    pub fn said(&self, grip: Grip) -> String {
        let v = self.value(grip).unwrap_or(0.0);
        if !self.is_angle(grip) {
            return format!("{v:.2}");
        }
        let tenths = (v.to_degrees() * 10.0).round();
        // No minus on nothing.
        let degrees = if tenths == 0.0 { 0.0 } else { tenths / 10.0 };
        format!("{degrees}\u{b0}")
    }

    /// A fan whose two ends are the same: both zero is no limit.
    pub fn is_free(&self) -> bool {
        matches!(*self, Self::Turn { lo, hi } | Self::Tilt { lo, hi } if lo == 0.0 && hi == 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ends_of_a_fan_do_not_pass_each_other() {
        let fan = Shape::Turn { lo: -1.0, hi: 0.5 };
        assert_eq!(fan.with(Grip::Lo, 2.0), Shape::Turn { lo: 0.5, hi: 0.5 });
        assert_eq!(fan.with(Grip::Hi, -2.0), Shape::Turn { lo: -1.0, hi: -1.0 });
        assert_eq!(fan.with(Grip::Hi, 9.0).value(Grip::Hi), Some(std::f32::consts::PI));
    }

    #[test]
    fn a_number_is_said_in_plain_words() {
        let fan = Shape::Turn { lo: -120f32.to_radians(), hi: 120f32.to_radians() };
        assert_eq!((fan.said(Grip::Lo).as_str(), fan.word(Grip::Lo)), ("-120\u{b0}", "right"));
        assert_eq!((fan.said(Grip::Hi).as_str(), fan.word(Grip::Hi)), ("120\u{b0}", "left"));
        let free = Shape::Turn { lo: 0.0, hi: 0.0 };
        assert_eq!((free.said(Grip::Lo).as_str(), free.word(Grip::Lo)), ("0\u{b0}", "no limit"));
        let door = Shape::Entry { radius: 0.5, half: 70f32.to_radians() };
        assert_eq!((door.said(Grip::Radius).as_str(), door.word(Grip::Radius)), ("0.50", "units"));
        assert_eq!(door.said(Grip::Half), "70\u{b0}");
    }

    #[test]
    fn every_grip_is_found_by_its_name_and_changes_its_own_number() {
        for grip in Grip::ALL {
            assert_eq!(Grip::parse(grip.id()), Some(grip));
        }
        for shape in [
            Shape::Turn { lo: -0.5, hi: 0.5 },
            Shape::Tilt { lo: -0.5, hi: 0.5 },
            Shape::Entry { radius: 1.0, half: 0.5 },
            Shape::Cone { half: 0.5, reach: Some(2.0) },
            Shape::Ball { radius: 1.0 },
            Shape::Offset { by: [1.0, 2.0, 3.0] },
        ] {
            for &grip in shape.grips().iter().filter(|g| **g != Grip::Middle) {
                assert_eq!(shape.with(grip, 0.25).value(grip), Some(0.25), "{shape:?} {grip:?}");
            }
        }
    }
}
