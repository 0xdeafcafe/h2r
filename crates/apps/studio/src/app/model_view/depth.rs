//! What of a model is in front, on a coarse grid over its picture: the lines
//! and the faces drawn over the picture leave out what the model itself
//! hides (docs/apps/studio/design/model.md, "Shape"). It asks nothing of
//! which way a face winds.

/// The cells across the picture's longer side.
const CELLS: f32 = 320.0;
/// How far behind what is in front a place still counts as on it, as a share
/// of how near it is: a cell is wider than a pixel.
const SLACK: f32 = 0.006;

/// A place in the picture, 0 to 1 from the top left, and how far off it is.
pub type Place = ([f32; 2], f32);

/// How near the nearest face is, cell by cell.
#[derive(Clone, Debug, Default)]
pub struct Depth {
    size: [usize; 2],
    /// One over how far off. Nought where there is nothing.
    near: Vec<f32>,
}

impl Depth {
    /// The grid of a picture `aspect` as wide as it is high.
    pub fn new(aspect: f32, faces: impl IntoIterator<Item = [Place; 3]>) -> Self {
        let aspect = if aspect.is_finite() { aspect.clamp(0.05, 20.0) } else { 1.0 };
        let size = if aspect >= 1.0 { [CELLS, CELLS / aspect] } else { [CELLS * aspect, CELLS] };
        let size = size.map(|v| (v.round() as usize).max(1));
        let mut out = Self { size, near: vec![0.0; size[0] * size[1]] };
        for face in faces {
            out.lay(face);
        }
        out
    }

    /// The same picture with `faces` in it too.
    pub fn with(&self, faces: impl IntoIterator<Item = [Place; 3]>) -> Self {
        let mut out = self.clone();
        for face in faces {
            out.lay(face);
        }
        out
    }

    fn lay(&mut self, face: [Place; 3]) {
        if face.iter().any(|(p, far)| !(p[0].is_finite() && p[1].is_finite() && *far > 0.0)) {
            return;
        }
        let p = face.map(|(p, _)| [p[0] * self.size[0] as f32, p[1] * self.size[1] as f32]);
        let near = face.map(|(_, far)| 1.0 / far);
        let side = |a: [f32; 2], b: [f32; 2], at: [f32; 2]| (b[0] - a[0]) * (at[1] - a[1]) - (b[1] - a[1]) * (at[0] - a[0]);
        let area = side(p[0], p[1], p[2]);
        if area.abs() < 1e-9 {
            return;
        }
        let span = |i: usize| {
            let (lo, hi) = (p[0][i].min(p[1][i]).min(p[2][i]), p[0][i].max(p[1][i]).max(p[2][i]));
            let most = self.size[i] as f32;
            (lo.floor().clamp(0.0, most) as usize, hi.ceil().clamp(0.0, most) as usize)
        };
        let ((left, right), (top, foot)) = (span(0), span(1));
        for y in top..foot {
            for x in left..right {
                let at = [x as f32 + 0.5, y as f32 + 0.5];
                let share = [side(p[1], p[2], at) / area, side(p[2], p[0], at) / area, side(p[0], p[1], at) / area];
                if share.iter().all(|s| *s >= 0.0) {
                    let here = (0..3).map(|k| near[k] * share[k]).sum::<f32>();
                    let cell = &mut self.near[y * self.size[0] + x];
                    *cell = cell.max(here);
                }
            }
        }
    }

    /// Whether nothing stands before a place. One off the picture is seen.
    pub fn sees(&self, (at, far): Place) -> bool {
        if far <= 0.0 || !(0..2).all(|i| (0.0..1.0).contains(&at[i])) {
            return far > 0.0;
        }
        let cell = [0, 1].map(|i| ((at[i] * self.size[i] as f32) as usize).min(self.size[i] - 1));
        let round = |i: usize| cell[i].saturating_sub(1)..(cell[i] + 2).min(self.size[i]);
        // The farthest of the cells round it: a line along a face's side is
        // not hidden by the face it is a side of.
        let least = round(1).flat_map(|y| round(0).map(move |x| (x, y))).map(|(x, y)| self.near[y * self.size[0] + x]).fold(f32::MAX, f32::min);
        1.0 / far >= least * (1.0 - SLACK)
    }

    /// Whether the middle of a line or a face is seen, by its corners.
    pub fn sees_middle(&self, corners: &[Place]) -> bool {
        let n = corners.len().max(1) as f32;
        let sum = corners.iter().fold(([0.0f32; 2], 0.0f32), |(p, far), (q, f)| ([p[0] + q[0], p[1] + q[1]], far + f));
        self.sees(([sum.0[0] / n, sum.0[1] / n], sum.1 / n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square over the middle of the picture, `far` off.
    fn square(far: f32) -> [[Place; 3]; 2] {
        let c = [[0.25, 0.25], [0.75, 0.25], [0.75, 0.75], [0.25, 0.75]].map(|p| (p, far));
        [[c[0], c[1], c[2]], [c[0], c[2], c[3]]]
    }

    #[test]
    fn what_is_behind_a_face_is_not_seen_and_what_is_beside_it_is() {
        let depth = Depth::new(1.6, square(2.0));
        assert!(depth.sees(([0.5, 0.5], 2.0)), "the face itself");
        assert!(depth.sees(([0.5, 0.5], 1.0)), "before it");
        assert!(!depth.sees(([0.5, 0.5], 3.0)), "behind it");
        assert!(depth.sees(([0.1, 0.5], 3.0)), "beside it");
        assert!(depth.sees(([0.25, 0.5], 2.0)), "along its side");
        assert!(depth.sees(([1.4, 0.5], 3.0)) && !depth.sees(([0.1, 0.1], -1.0)));
    }

    #[test]
    fn what_stands_round_a_part_hides_it_too() {
        let round = Depth::new(1.6, square(2.0));
        let behind = ([0.5, 0.5], 3.0);
        assert!(!round.with(square(3.0)).sees(behind));
        assert!(!round.sees(behind) && round.with(square(1.0)).sees(([0.5, 0.5], 1.0)));
        assert!(!round.with(square(1.0)).sees(([0.5, 0.5], 2.0)));
    }

    #[test]
    fn it_does_not_matter_which_way_a_face_winds() {
        let turned = square(2.0).map(|[a, b, c]| [c, b, a]);
        for faces in [square(2.0), turned] {
            let depth = Depth::new(0.5, faces);
            let line = [([0.3, 0.5], 4.0), ([0.7, 0.5], 4.0)];
            assert!(!depth.sees_middle(&line));
            assert!(depth.sees_middle(&line.map(|(p, _)| (p, 2.0))));
        }
        assert!(Depth::new(f32::NAN, []).sees_middle(&[([0.5; 2], 1.0)]), "nothing hides nothing");
    }
}
