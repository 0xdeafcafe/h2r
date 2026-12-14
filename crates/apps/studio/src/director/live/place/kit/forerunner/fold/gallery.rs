use super::super::{BED, EDGE, Kit, Layout, MASS, PANEL, SLOT, Section};

impl Layout {
    pub(super) fn fork_gallery(&self, kit: &mut Kit, shape: [u8; 8]) {
        let [_, _, timing, _, relief, cut, _, vault] = shape.map(|n| f32::from(n) / 255.);
        let s = self.side();

        // Separate cantilevers above an open cut, or a continuous gallery
        // pierced by a short shaft of sky. Ends fall inside their chords
        // so no control value creates a sliver of collision.
        let runs = match shape[7] {
            0..=84 => return,
            85..=169 => {
                let t = (shape[7] - 85) as f32 / 84.;
                [
                    [27. - 2.5 * t, 29. + 2. * cut],
                    [39. - 2.5 * t, 45. + 2. * t],
                ]
            }
            _ => [[20., 32.5 + timing], [35.5 - cut, 48.]],
        };
        let deep = shape[7] >= 170;
        let height = 8.6 - 2.5 * vault + 0.8 * relief;

        // Follow every waypoint chord in both axes. Widen on the outside
        // of a bend to keep the normal clearance, including at the joints.
        for start in (20..48).step_by(4) {
            let u = start as f32;
            let [a, inner] = self.fork_roads(u);
            let [b, next_inner] = self.fork_roads(u + 4.);
            let slope = [(b[1] - a[1]) / 4., (b[2] - a[2]) / 4.];
            // The collision sweep can extend three units past either
            // end plane, where the neighbouring chord has another yaw.
            let before = (a[1] - self.fork_roads(u - 4.)[0][1]) / 4.;
            let after = (self.fork_roads(u + 8.)[0][1] - b[1]) / 4.;
            let turn = (before - slope[0]).abs().max((after - slope[0]).abs());
            let width = (3. * (slope[0].hypot(1.) + turn) + 0.75).max(5.5);
            let mut section = Section::default();
            let root = |offset: f32| {
                let y = (a[1] + b[1]) * 0.5 + s * offset;
                (self.ground_height(u + 2., y) - (a[2] + b[2]) * 0.5).min(0.) - 3.
            };
            let outside = -width;
            let depth = 8. + 9. * relief;
            let base = root(outside - 2.);
            // Unbroken rear wall. Its buried face continues well past
            // the exposed underside of both leaves.
            section.cut(
                MASS,
                [0., 4.],
                s,
                &[
                    [outside - depth, base],
                    [outside, base],
                    [outside, height + 1.],
                    [outside - 3., height + 5.],
                    [outside - depth, height + 5.],
                ],
            );
            let separation = ((inner[1] - a[1]) * s).min((next_inner[1] - b[1]) * s);
            for [from, to] in runs {
                if to <= u || from >= u + 4. {
                    continue;
                }
                // Recess the courses at the two exposed ends of each
                // leaf. Keep the roof continuous across chord joints.
                let inset = |depth: f32| [(from + depth - u).max(0.), (to - depth - u).min(4.)];
                // Leave the upstream mouth open while the drives are
                // still parting. A second wall grows into the median
                // only once there is room on both sides of its base.
                let enclosed = deep && separation > width + 10.;
                let lip = if deep { width + 1.5 } else { 1. + 2.5 * cut };
                if enclosed {
                    let sill = root(width + 1.);
                    section.cut(
                        PANEL,
                        inset(0.15),
                        s,
                        &[
                            [width, sill],
                            [width + 3., sill],
                            [width + 3., height + 1.5],
                            [width, height + 1.5],
                        ],
                    );
                }
                section.cut(
                    PANEL,
                    inset(0.06),
                    s,
                    &[
                        [outside - 2., height],
                        [lip - 1., height],
                        [lip, height + 1.],
                        [lip, height + 2.],
                        [outside - 2., height + 4.],
                    ],
                );
                // A dark bevel leads the eye into the daylight cut.
                section.cut(
                    SLOT,
                    inset(0.22),
                    s,
                    &[
                        [outside - 0.5, height - 1.8],
                        [outside, height - 1.8],
                        [outside + 2.5, height],
                        [outside + 2.5, height + 0.25],
                        [outside - 0.5, height + 0.25],
                    ],
                );
                section.cut(
                    EDGE,
                    inset(0.22),
                    s,
                    &[
                        [lip - 2.8, height + 0.15],
                        [lip - 2.4, height - 0.42],
                        [lip - 1.9, height - 0.42],
                        [lip - 1.6, height + 0.15],
                    ],
                );
            }
            section.on_grade(kit, &format!("fold.{start}"), [u, a[1], a[2] - BED], slope);
        }
    }
}
