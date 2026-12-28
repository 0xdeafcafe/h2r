//! Where the character's picture goes so that he stands on the person: the
//! size and the shift that bring his joints nearest to the person's. He is
//! never tilted or stretched.

/// A picture is `scale` times as large, its top left at `shift`. Both ends
/// are in one unit, such as points of the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub scale: f32,
    pub shift: [f32; 2],
}

/// Too few or too close together to say how large he is.
const LEAST: usize = 3;
const SPREAD: f32 = 1e-4;

impl Fit {
    pub const SAME: Self = Self { scale: 1.0, shift: [0.0; 2] };

    /// The best one for pairs of his joint and the person's, each with how
    /// much it counts. `None` when they do not say.
    pub fn of(pairs: &[([f32; 2], [f32; 2], f32)]) -> Option<Self> {
        let used: Vec<_> = pairs.iter().filter(|(a, b, w)| *w > 0.0 && a.iter().chain(b).all(|v| v.is_finite())).collect();
        let all: f32 = used.iter().map(|p| p.2).sum();
        if used.len() < LEAST || all <= 0.0 {
            return None;
        }
        let mean = |of: fn(&([f32; 2], [f32; 2], f32)) -> [f32; 2]| {
            [0, 1].map(|k| used.iter().map(|p| of(p)[k] * p.2).sum::<f32>() / all)
        };
        let (from, to) = (mean(|p| p.0), mean(|p| p.1));
        let (mut along, mut spread) = (0.0, 0.0);
        for (a, b, w) in used {
            for k in 0..2 {
                along += w * (a[k] - from[k]) * (b[k] - to[k]);
                spread += w * (a[k] - from[k]).powi(2);
            }
        }
        let scale = along / spread;
        if spread / all < SPREAD || !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        Some(Self { scale, shift: [0, 1].map(|k| to[k] - from[k] * scale) })
    }

    pub fn put(&self, p: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|k| p[k] * self.scale + self.shift[k])
    }

    /// Part of the way to `next`, so that he does not shake with the camera's
    /// guesses.
    pub fn eased(self, next: Self, by: f32) -> Self {
        let by = by.clamp(0.0, 1.0);
        let mix = |a: f32, b: f32| a + (b - a) * by;
        Self { scale: mix(self.scale, next.scale), shift: [0, 1].map(|k| mix(self.shift[k], next.shift[k])) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn he_stands_where_the_person_does() {
        let his = [[10.0, 0.0], [10.0, 50.0], [0.0, 100.0], [20.0, 100.0]];
        let want = Fit { scale: 2.5, shift: [300.0, 40.0] };
        let pairs = his.map(|p| (p, want.put(p), 1.0));
        let got = Fit::of(&pairs).unwrap();
        assert!(near(got.scale, 2.5) && near(got.shift[0], 300.0) && near(got.shift[1], 40.0), "{got:?}");
    }

    #[test]
    fn a_joint_that_is_not_seen_does_not_pull() {
        let mut pairs: Vec<_> = [[0.0, 0.0], [0.0, 10.0], [5.0, 20.0]].map(|p| (p, p, 1.0)).into();
        pairs.push(([5.0, 5.0], [900.0, 900.0], 0.0));
        pairs.push(([5.0, 5.0], [f32::NAN, 0.0], 1.0));
        assert_eq!(Fit::of(&pairs).map(|f| near(f.scale, 1.0)), Some(true));
    }

    #[test]
    fn too_little_to_go_by_says_so() {
        assert_eq!(Fit::of(&[]), None);
        assert_eq!(Fit::of(&[([0.0; 2], [1.0; 2], 1.0); 5]), None, "all in one spot");
        let turned = [[0.0, 0.0], [0.0, 10.0], [0.0, 20.0]].map(|p| (p, [0.0, -p[1]], 1.0));
        assert_eq!(Fit::of(&turned), None, "upside down is no size");
    }

    #[test]
    fn it_eases() {
        let half = Fit::SAME.eased(Fit { scale: 3.0, shift: [10.0, -10.0] }, 0.5);
        assert_eq!(half, Fit { scale: 2.0, shift: [5.0, -5.0] });
    }
}
