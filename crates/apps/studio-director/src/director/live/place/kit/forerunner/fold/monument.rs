//! Two leaves of a buried machine. The tall one reaches upstream over the
//! rim, the short one exposes its socket to the wash. Both have an open
//! triangle between the outboard bearing and the blade.
//!
//! Studio model 8f2a8ae236371ffe1c9bc280d1da3cfc0672576fb9d47dbc472bab55350c4a08
//! and material ae2a51dd8260f6805038f78dd6314fe6c84d65f9cc5ef7ee206b099da6cd6df5
//! with the buried works brief in fold.rs. No approved cards.

use super::super::{BED, Kit, Layout, MASS, PANEL, SLOT, Section};

impl Layout {
    pub(super) fn fork_cleft(&self, kit: &mut Kit, shape: [u8; 8]) {
        let [_, _, timing, _, relief, cut, link, vault] = shape.map(|n| f32::from(n) / 255.);
        let s = self.side();
        let [rim, wash] = self.fork_roads(44.);
        let median = (rim[1] + wash[1]) * 0.5;
        let crown = self.ground_height(44., median).max(rim[2]);
        let reach = s * (wash[1] - rim[1]) * 0.5 - 5.8;
        let gap = 0.85 + 1.65 * link;
        let peak = 29. + 12. * relief + 5. * vault;
        let mut end = Section::default();
        for rim_side in [true, false] {
            let side = if rim_side { -s } else { s };
            let toe = self.ground_height(44., median + side * reach);
            let blade = Blade {
                side,
                gap,
                width: reach - gap,
                height: if rim_side {
                    peak
                } else {
                    peak * (0.50 + 0.24 * cut)
                },
                rake: if rim_side {
                    7. + 2. * timing
                } else {
                    4. + timing
                },
                setback: if rim_side { -1.6 } else { 0. },
            };
            blade.carve(&mut end, toe.min(wash[2]) - crown - 2., rim_side);
        }
        // Where the ridge is intact the buried throat closes at eye level.
        // Leave the sky slit above it and the crosslink at station 52 clear.
        if shape[6] < 128 {
            let seat = gap + 0.34 * (reach - gap);
            end.cut(
                SLOT,
                [-1.6, 1.],
                s,
                &[
                    [-seat, -3.],
                    [seat, -3.],
                    [seat * 0.72, peak * 0.2],
                    [-seat * 0.72, peak * 0.2],
                ],
            );
        }
        end.place(kit, "cleft", [44., median, crown - BED], 0.);
    }
}

struct Blade {
    side: f32,
    gap: f32,
    width: f32,
    height: f32,
    rake: f32,
    setback: f32,
}

impl Blade {
    // Profiles are fractions of the available bank and rise. Depth is in
    // world units so even a narrow fork retains the full recessed section.
    fn carve(&self, end: &mut Section, root: f32, intact: bool) {
        let start = end.0.len();
        let mut cut = |mat: &str, depth: [f32; 2], profile: &[[f32; 2]]| {
            let points: Vec<_> = profile
                .iter()
                .map(|&[r, t]| [self.gap + self.width * r, self.height * t])
                .collect();
            end.cut(mat, depth, self.side, &points);
        };
        // The dark load path continues from the sediment to the tip.
        // The two lips turn inwards at different heights, leaving a long
        // diagonal well visible from the approach.
        cut(
            SLOT,
            [-1.6, 1.4],
            &[
                [0.19, -0.07],
                [0.51, -0.07],
                [0.56, 0.48],
                [0.38, 0.86],
                [0.16, 0.975],
                [0.04, 0.94],
                [0.015, 0.73],
            ],
        );
        cut(
            PANEL,
            [-4.25, 0.5],
            &[
                [0.15, 0.09],
                [0.28, 0.24],
                [0.15, 0.93],
                [0.06, 1.],
                [0., 0.975],
                [0., 0.74],
            ],
        );
        // On the wash side the outer plate has sheared off at the
        // shoulder, exposing the dark core all the way up to the tip.
        let shoulder = if intact {
            [[0.36, 0.89], [0.22, 0.96], [0.27, 0.68]]
        } else {
            [[0.49, 0.69], [0.31, 0.62], [0.30, 0.56]]
        };
        cut(
            MASS,
            [-4.9, -1.3],
            &[
                [0.39, 0.19],
                [0.59, 0.35],
                [0.57, 0.56],
                shoulder[0],
                shoulder[1],
                shoulder[2],
            ],
        );
        // On return the casing splits below the shoulder. Its long tongue
        // runs past the joint, leaving a dark step down to the bearing.
        cut(
            PANEL,
            [0.65, 2.45],
            &[
                [0.09, 0.57],
                [0.25, 0.13],
                [0.42, 0.28],
                [0.33, 0.78],
                [0.16, 0.96],
                [0.09, 0.91],
            ],
        );
        cut(
            MASS,
            [1.1, 2.8],
            &[[0.39, 0.29], [0.52, 0.37], [0.49, 0.52], [0.36, 0.74]],
        );
        // Splay in plan as well as leaning upstream. The shear leaves the
        // lateral planes unchanged. Transform the end planes with the
        // inverse transpose so the swept collision follows both faces.
        let dy = self.side * 2.2 / self.width;
        let dz = -self.rake / self.height;
        let shift = self.setback - 2.2 * self.gap / self.width;
        for hull in &mut end.0[start..] {
            for p in hull.faces.iter_mut().flat_map(|f| &mut f.ring) {
                p[0] += shift + dy * p[1] + dz * p[2];
            }
            for plane in &mut hull.planes[..2] {
                let [a, _, _, d] = *plane;
                let len = 1_f32.hypot(dy).hypot(dz);
                *plane = [a, -a * dy, -a * dz, d + a * shift].map(|v| v / len);
            }
        }

        // The foot breaks the rake. A pair of descending diagonal cheeks
        // straddle the dark bearing and step out into separate buried toes.
        let bottom = root / self.height;
        let mut foot = |mat: &str, depth: [f32; 2], profile: &[[f32; 2]]| {
            let points: Vec<_> = profile
                .iter()
                .map(|&[r, t]| [self.gap + self.width * r, self.height * t])
                .collect();
            end.cut(mat, depth, self.side, &points);
        };
        foot(
            SLOT,
            [-3., 1.7],
            &[
                [0.82, -0.035],
                [0.95, -0.035],
                [0.95, 0.12],
                [0.57, 0.51],
                [0.42, 0.39],
            ],
        );
        foot(
            PANEL,
            [-5.7, -1.2],
            &[
                [0.84, -0.055],
                [1., -0.055],
                [1., 0.095],
                [0.62, 0.48],
                [0.48, 0.405],
            ],
        );
        foot(
            MASS,
            [-2.8, 3.5],
            &[
                [0.86, -0.05],
                [0.99, -0.05],
                [0.99, 0.04],
                [0.58, 0.36],
                [0.47, 0.29],
            ],
        );
        foot(
            SLOT,
            [-4.7, 3.15],
            &[
                [0.775, bottom],
                [0.98, bottom],
                [0.98, 0.02],
                [0.89, 0.086],
                [0.775, 0.045],
            ],
        );
        foot(
            MASS,
            [-5.8, -2.7],
            &[
                [0.8, bottom],
                [0.975, bottom],
                [0.975, 0.035],
                [0.875, 0.118],
                [0.8, 0.075],
            ],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_shoulders_frame_a_recess_with_a_solid_bearing() {
        for intact in [true, false] {
            let blade = Blade {
                side: if intact { -1. } else { 1. },
                gap: 1.,
                width: 8.,
                height: if intact { 40. } else { 20. },
                rake: if intact { 9. } else { 5. },
                setback: if intact { -1.6 } else { 0. },
            };
            let mut section = Section::default();
            blade.carve(&mut section, -6., intact);
            // Measure across the swept face, just below half height.
            let contacts = |r: f32, depth: f32| {
                let x = depth + blade.setback + 2.2 * r - blade.rake * 0.45;
                let y = blade.side * (blade.gap + blade.width * r);
                let z = 0.45 * blade.height;
                section
                    .0
                    .iter()
                    .filter(|h| {
                        h.planes
                            .iter()
                            .all(|&[a, b, c, d]| a * x + b * y + c * z <= d)
                    })
                    .count()
            };
            assert!(contacts(0.2, -3.) > 0);
            assert_eq!(contacts(0.3, -3.), 0);
            assert!(contacts(0.3, -1.5) > 0);
            assert!(contacts(0.4, -3.) > 0);
            assert!(contacts(0.4, -1.5) >= 2);
        }
    }
}
