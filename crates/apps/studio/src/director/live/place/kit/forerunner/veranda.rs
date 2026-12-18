//! Ick brief bfe84520e83a, valley-landmarks, forerunner-architecture and
//! forerunner-terrain (articles only). The rim looks under the projecting
//! shelf. Its inner bearing separates the drive from the walk to dispatch.

use super::{Kit, Layout, MASS, PANEL, SLOT, Section};

mod footing;

impl Layout {
    pub(super) fn veranda(&self, kit: &mut Kit, shape: [u8; 8], rock: &str) {
        let s = -self.side();
        let rim = self.line(64., self.design.approach == super::Approach::Split)[1].abs();
        let unit = |i: usize| f32::from(shape[i]) / 255.;
        let lip = rim * 0.8;
        let half = 1.15 + 0.65 * unit(1);
        let roof = 3.05 + 0.8 * unit(7);
        let mut cut = Section::default();
        // Looking from the high road, turn inward between the two piers,
        // then downstream behind the second one. The wash passes outside
        // the continuous back wall. Local heights are relative to the yard.
        cut.cut(
            rock,
            [56., 64. - half],
            s,
            &[
                [3., -3.],
                [rim - 4., -3.],
                [rim - 4., 4.],
                [lip - 3., 12.],
                [8., 14.],
                [3., 7.],
            ],
        );
        cut.cut(
            rock,
            [61., 74.],
            s,
            &[
                [2.8, -2.],
                [9. - half, -2.],
                [9. - half, 5.],
                [5., 8.],
                [2.8, 6.],
            ],
        );
        cut.cut(
            MASS,
            [64. + half, 71.5],
            s,
            &[
                [9. + half, -2.],
                [lip, -2.],
                [lip, 4.8],
                [lip - 2., 8.],
                [12., 8.],
                [9. + half, 6.],
            ],
        );
        // The narrow opening steps up into a light well before the last
        // low lintel. Carry the rock through to the face above the road.
        cut.cut(
            rock,
            [58.5, 68.],
            s,
            &[
                [3., roof + 2.],
                [6., roof],
                [lip, roof],
                [rim - 2., roof + 3.],
                [lip - 2., 13. + 4. * unit(4)],
                [7., 11.],
            ],
        );
        cut.cut(
            PANEL,
            [69. + unit(5), 74.],
            s,
            &[
                [5., 3.6],
                [7., 2.35],
                [12., 2.35],
                [15., 4.],
                [15., 6.],
                [5., 6.],
            ],
        );
        // Cantilever with a deep recessed soffit and two inclined knees.
        // Leave the road open to the sky on the approach and the far side.
        let tip = rim + 5. + 3. * unit(2);
        cut.cut(
            PANEL,
            [65., 73.],
            s,
            &[
                [12., 7.],
                [tip - 2., 7.],
                [tip, 8.5],
                [tip, 11.],
                [tip - 3., 12.],
                [16., 12.],
                [12., 10.],
            ],
        );
        cut.cut(
            SLOT,
            [65.6, 72.4],
            s,
            &[
                [lip - 2., 5.8],
                [tip - 4., 5.8],
                [tip - 2., 7.2],
                [lip - 2., 7.2],
            ],
        );
        // The outside front corner of a vehicle enters the next chord
        // before its centre does. Pull both knees back into the bearing.
        for x in [66., 68.2] {
            cut.cut(
                MASS,
                [x, x + 1.4],
                s,
                &[
                    [lip - 4., 0.],
                    [lip - 2.5, 0.],
                    [rim - 1., 6.2],
                    [rim - 3., 6.2],
                    [lip - 4., 2.],
                ],
            );
            cut.cut(
                SLOT,
                [x, x + 0.7],
                s,
                &[
                    [rim + 0.5, 6.],
                    [rim + 2.5, 4.6],
                    [tip - 2., 7.1],
                    [rim + 0.5, 7.1],
                ],
            );
        }
        // A broken return at the mouth turns the last few steps towards
        // the ramp. The outer headland masks the same exit from the rim.
        cut.cut(
            MASS,
            [77.25, 78.25],
            s,
            &[[5., -1.], [10., -1.], [10., 4.], [8., 5.5], [5., 3.]],
        );
        cut.cut(
            rock,
            [85., 92.],
            s,
            &[
                [13., -7.],
                [rim + 3., -7.],
                [rim + 5., 5.],
                [rim - 3., 13. + unit(4) * 5.],
                [15., 9.],
                [13., 4.],
            ],
        );
        footing::seat(&mut cut, s, rock);
        cut.place(kit, "veranda", [0.; 3], 0.);
    }
}
