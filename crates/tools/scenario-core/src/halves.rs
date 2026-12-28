//! The two halves of a level (docs/apps/studio/ground.md, "Mirror"): a line
//! across it, and where what is on the one side of it is on the other, as in
//! a mirror or turned half round.
use std::f32::consts::PI;

use crate::{Error, Result};

/// What is this near its own copy, in world units, stands on the line and is
/// in both halves.
pub const SAME: f32 = 0.5;

/// Which half something is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The one that is kept.
    Copied,
    /// On the line.
    Stays,
    /// The one that is made anew.
    Gone,
}

/// A line that makes two halves of a level.
#[derive(Clone, Copy, Debug)]
pub struct HalfPlane {
    from: [f32; 2],
    along: [f32; 2],
    middle: [f32; 2],
    turned: bool,
}

impl HalfPlane {
    /// The line through `line`'s two places. What is on its left, going from
    /// the first to the second, is kept. With `turned` the other half is that
    /// turned half round about the middle of the two, else as in a mirror.
    pub fn new([from, to]: [[f32; 2]; 2], turned: bool) -> Result<Self> {
        let d = [to[0] - from[0], to[1] - from[1]];
        let long = d[0].hypot(d[1]);
        if !(long.is_finite() && long > 1e-3) {
            return Err(Error::Declined("the line needs two places apart from each other".into()));
        }
        let middle = [0, 1].map(|a| (from[a] + to[a]) / 2.0);
        Ok(Self { from, along: d.map(|v| v / long), middle, turned })
    }

    /// Turned half round, not as in a mirror.
    pub fn turned(&self) -> bool {
        self.turned
    }

    /// How far left of the line `at` is.
    pub fn left(&self, at: [f32; 2]) -> f32 {
        let [x, y] = self.along;
        (at[1] - self.from[1]) * x - (at[0] - self.from[0]) * y
    }

    /// `way` across the level, on the other half.
    pub fn way(&self, way: [f32; 2]) -> [f32; 2] {
        if self.turned {
            return way.map(|v| -v);
        }
        let [x, y] = self.along;
        let left = way[1] * x - way[0] * y;
        [way[0] + 2.0 * left * y, way[1] - 2.0 * left * x]
    }

    /// Where `at` is on the other half.
    pub fn partner(&self, at: [f32; 2]) -> [f32; 2] {
        let [x, y] = self.way([0, 1].map(|a| at[a] - self.middle[a]));
        [self.middle[0] + x, self.middle[1] + y]
    }

    /// Which half a thing that stands at `at` is on.
    pub fn side(&self, at: [f32; 2]) -> Side {
        let q = self.partner(at);
        if (q[0] - at[0]).hypot(q[1] - at[1]) < SAME {
            return Side::Stays;
        }
        let [x, y] = self.along;
        let left = self.left(at);
        let ahead = (at[0] - self.middle[0]) * x + (at[1] - self.middle[1]) * y;
        // Turned round, one end of the line itself is the other's copy.
        if left > 1e-3 || (left > -1e-3 && ahead > 0.0) { Side::Copied } else { Side::Gone }
    }

    /// Which half what covers the ground inside `corners` is on, a box or
    /// another outline. What would lie over its own copy stays: it is over a
    /// mirror's line, or the middle of a half turn is in it.
    pub fn covers(&self, corners: &[[f32; 2]]) -> Side {
        if corners.is_empty() {
            return Side::Stays;
        }
        let over = if self.turned {
            inside(corners, self.middle)
        } else {
            let past = |far: f32| corners.iter().any(|p| self.left(*p) * far > SAME / 2.0);
            past(1.0) && past(-1.0)
        };
        if over {
            return Side::Stays;
        }
        let n = corners.len() as f32;
        self.side([0, 1].map(|a| corners.iter().map(|p| p[a]).sum::<f32>() / n))
    }

    /// The way round, in radians, on the other half.
    pub fn yaw(&self, yaw: f32) -> f32 {
        let next = if self.turned { yaw + PI } else { 2.0 * self.along[1].atan2(self.along[0]) - yaw };
        next.sin().atan2(next.cos())
    }
}

/// Whether `at` is inside the outline `corners`.
fn inside(corners: &[[f32; 2]], at: [f32; 2]) -> bool {
    let mut odd = false;
    let mut b = corners[corners.len() - 1];
    for &a in corners {
        if (a[1] > at[1]) != (b[1] > at[1]) && at[0] < (b[0] - a[0]) * (at[1] - a[1]) / (b[1] - a[1]) + a[0] {
            odd = !odd;
        }
        b = a;
    }
    odd
}

/// What the copy of `name` on the other half is called, in `most` bytes at the
/// most; a copy's own copy has the first name again.
pub fn partner_name(name: &str, most: usize) -> String {
    if let Some(first) = name.strip_suffix("_b").filter(|first| !first.is_empty()) {
        return first.to_owned();
    }
    let end = (0..=name.len().min(most.saturating_sub(2))).rev().find(|n| name.is_char_boundary(*n)).unwrap_or(0);
    format!("{}_b", &name[..end])
}

/// The copy's name for `name`, and another when something that stays has it.
pub fn free_partner(name: &str, most: usize, taken: impl Fn(&str) -> bool) -> String {
    let first = partner_name(name, most);
    if !taken(&first) {
        return first;
    }
    let end = (0..=first.len().min(most.saturating_sub(3))).rev().find(|n| first.is_char_boundary(*n)).unwrap_or(0);
    let stem = &first[..end];
    (2..1000).map(|n| format!("{stem}{n}")).find(|n| !taken(n)).unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: &[f32], b: &[f32]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
    }

    #[test]
    fn a_mirror_and_a_half_turn_take_places_and_ways_along() {
        let mirror = HalfPlane::new([[0.0, 0.0], [4.0, 4.0]], false).unwrap();
        assert!(near(&mirror.partner([0.0, 3.0]), &[3.0, 0.0]));
        assert!((mirror.yaw(0.0) - PI / 2.0).abs() < 1e-5);
        assert_eq!((mirror.side([0.0, 3.0]), mirror.side([3.0, 0.0]), mirror.side([1.0, 1.2])), (Side::Copied, Side::Gone, Side::Stays));
        let half = HalfPlane::new([[0.0, 0.0], [4.0, 0.0]], true).unwrap();
        assert!(near(&half.partner([1.0, 3.0]), &[3.0, -3.0]));
        assert_eq!((half.side([4.0, 0.0]), half.side([0.0, 0.0]), half.side([2.1, 0.0])), (Side::Copied, Side::Gone, Side::Stays));
        assert!(HalfPlane::new([[1.0; 2]; 2], true).is_err());
    }

    #[test]
    fn what_would_lie_over_its_own_copy_stays() {
        let box_at = |x: f32, y: f32| [[x - 2.0, y - 1.0], [x + 2.0, y - 1.0], [x + 2.0, y + 1.0], [x - 2.0, y + 1.0]];
        // The west is kept.
        let mirror = HalfPlane::new([[0.0, -9.0], [0.0, 9.0]], false).unwrap();
        assert_eq!(mirror.covers(&box_at(-2.1, 0.0)), Side::Copied);
        assert_eq!(mirror.covers(&box_at(-1.0, 5.0)), Side::Stays);
        assert_eq!(mirror.covers(&box_at(2.0, 5.0)), Side::Gone);
        let half = HalfPlane::new([[0.0, -9.0], [0.0, 9.0]], true).unwrap();
        assert_eq!(half.covers(&box_at(-1.0, 0.5)), Side::Stays);
        assert_eq!(half.covers(&box_at(-1.0, 5.0)), Side::Copied, "over the line, but not over its copy");
        assert_eq!(half.covers(&box_at(1.0, 5.0)), Side::Gone);
        assert_eq!(half.covers(&[]), Side::Stays);
    }

    #[test]
    fn a_copy_of_a_copy_has_the_first_name() {
        assert_eq!(partner_name("gate", 31), "gate_b");
        assert_eq!(partner_name("gate_b", 31), "gate");
        assert_eq!(partner_name(&"a".repeat(31), 31), format!("{}_b", "a".repeat(29)));
        assert_eq!(partner_name("_b", 31), "_b_b");
        assert_eq!(free_partner("gate", 31, |n| n == "gate_b"), "gate_b2");
        assert_eq!(free_partner(&"a".repeat(31), 31, |n| n.ends_with("_b")).len(), 29);
    }
}
