//! An angle from a middle line, as a wedge seen from the side.

/// The widest a wedge is drawn to each side.
const WIDEST: f32 = std::f32::consts::FRAC_PI_2;

/// A wedge in a box: its point at the left, its middle line level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wedge {
    pub tip: [f32; 2],
    /// How long its sides are.
    pub long: f32,
}

impl Wedge {
    /// The largest wedge of half angle `angle` that a box holds with `room`
    /// round it.
    pub fn in_box(size: [f32; 2], room: f32, angle: f32) -> Self {
        let half = (size[1] * 0.5 - room).max(1.0);
        let wide = (size[0] - 2.0 * room).max(1.0);
        let up = angle.clamp(0.0, WIDEST).sin();
        let long = if up * wide > half { half / up } else { wide };
        Self { tip: [room, size[1] * 0.5], long }
    }

    /// Where the edge at `angle` ends; up the screen for a positive one.
    pub fn end(&self, angle: f32) -> [f32; 2] {
        let a = angle.clamp(-WIDEST, WIDEST);
        [self.tip[0] + self.long * a.cos(), self.tip[1] - self.long * a.sin()]
    }

    /// The far edge, from the lower end to the upper.
    pub fn arc(&self, angle: f32, parts: usize) -> Vec<[f32; 2]> {
        let parts = parts.max(1);
        (0..=parts).map(|i| self.end(angle * (2.0 * i as f32 / parts as f32 - 1.0))).collect()
    }

    /// The angle a handle at `at` makes with the middle line, in radians.
    pub fn angle(&self, at: [f32; 2]) -> f32 {
        let (dx, dy) = (at[0] - self.tip[0], (self.tip[1] - at[1]).abs());
        dy.atan2(dx.max(0.0)).clamp(0.0, WIDEST)
    }
}

/// How far from the middle line the edge is, `away` units out; none for a
/// right angle or more, which never gets there.
pub fn half_width(angle: f32, away: f32) -> Option<f32> {
    (angle.is_finite() && (0.0..WIDEST - 1e-3).contains(&angle)).then(|| angle.tan() * away)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_dragged_to_an_edge_gives_that_edge_back() {
        let wedge = Wedge::in_box([400.0, 150.0], 20.0, 0.2);
        for angle in [0.0, 0.07, 0.2] {
            assert!((wedge.angle(wedge.end(angle)) - angle).abs() < 1e-4);
        }
        // Below the middle line is the same angle, and behind the point is
        // as wide as it goes.
        assert!((wedge.angle(wedge.end(-0.2)) - 0.2).abs() < 1e-4);
        assert_eq!(wedge.angle([0.0, 0.0]), std::f32::consts::FRAC_PI_2);
    }

    #[test]
    fn a_wide_wedge_is_shorter_so_the_box_holds_it() {
        let size = [400.0, 150.0];
        for angle in [0.05, 0.5, 1.5] {
            let wedge = Wedge::in_box(size, 20.0, angle);
            for [x, y] in wedge.arc(angle, 12) {
                assert!((0.0..=size[0]).contains(&x) && (19.9..=130.1).contains(&y), "{angle}: {x} {y}");
            }
        }
    }

    #[test]
    fn the_width_is_the_true_one() {
        assert!((half_width(4f32.to_radians(), 10.0).unwrap() - 0.699).abs() < 1e-3);
        assert_eq!(half_width(2.0, 10.0), None);
    }
}
