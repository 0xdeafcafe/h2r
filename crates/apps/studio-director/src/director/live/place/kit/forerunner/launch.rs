//! Ick reference.brief 9cb6015894474f0dd1626d55ba12549ba500487e5fa7d88f97f4d1b1ccbf5a80.
//! Forerunner terrain, valley landmarks and architecture. No cards.
//! Carry the passage section back to the pad. On the terrace only the
//! uphill bank remains and the driver can see under the projecting lip.

use super::{BED, Kit, Layout, MASS, Opening, PANEL, SLOT, Section};

impl Section {
    pub(super) fn passage_wall(&mut self, x: [f32; 2], s: f32, h: f32) {
        self.cut(
            MASS,
            x,
            s,
            &[[7.4, -1.], [9.8, -1.], [9.8, 2.3], [8.3, 2.3], [7.4, 0.74]],
        );
        self.cut(PANEL, x, s, &[[8.3, 2.3], [10., 2.3], [10., h], [8.3, h]]);
        self.cut(
            SLOT,
            [x[0] + 0.45, x[1] - 0.45],
            s,
            &[[8.13, 2.5], [8.32, 2.5], [8.32, 3.3], [8.13, 3.3]],
        );
    }
}

impl Layout {
    pub(super) fn launch(&self, kit: &mut Kit) {
        let shape = self.design.shape.expect("shaped opening");
        let unit = |i: usize| f32::from(shape[i]) / 255.;
        let h = 9.5 + 2. * unit(3);
        let mut hall = Section::default();
        let end = 9. + 2. * unit(2);
        let span = [-16., end + 8.];
        hall.passage_wall(span, 1., h);
        if matches!(self.opening(), Some(Opening::Facility)) {
            hall.passage_wall(span, -1., h);
            // Keep the braced bays off both ends of the vehicle pad.
            for (id, x) in [("stern", -16.), ("mouth", end)] {
                self.tunnel_bay(3, h, shape)
                    .place(kit, id, [x, 0., -BED], 0.);
            }
            for s in [-1., 1.] {
                hall.cut(
                    MASS,
                    [-8., end],
                    s,
                    &[
                        [4.7, h - 0.3],
                        [8.4, h - 3.],
                        [9.4, h - 3.],
                        [9.4, h + 2.],
                        [4.7, h + 2.],
                    ],
                );
            }
            // Leave a narrow daylight cut across the road ahead of the driver.
            hall.cut(
                PANEL,
                [-8., end - 1. - 2. * unit(5)],
                1.,
                &[[-5., h], [5., h], [5., h + 1.65], [-5., h + 1.65]],
            );
            hall.place(kit, "hall", [0., 0., -BED], 0.);
        } else {
            let lip = -1. - 2. * unit(4);
            hall.cut(
                MASS,
                span,
                1.,
                &[
                    [lip, h - 1.],
                    [6., h - 3.],
                    [9.4, h - 3.],
                    [9.4, h + 1.],
                    [lip, h + 1.],
                ],
            );
            for x in [-12., end + 3.] {
                hall.cut(
                    PANEL,
                    [x - 1., x + 1.],
                    1.,
                    &[
                        [lip + 0.5, h - 1.],
                        [7.4, 3.8],
                        [8.6, 3.8],
                        [8.6, h],
                        [lip + 0.5, h],
                    ],
                );
            }
            // A low folded rim and a deep fascia where terrain falls away.
            hall.cut(
                PANEL,
                span,
                -1.,
                &[
                    [7.5, -4.],
                    [10., -4.],
                    [12., -1.],
                    [12., -0.08],
                    [7.5, -0.08],
                ],
            );
            hall.bevel(SLOT, span, -1., [8.4, 9.3], [-0.5, 0.42], 0.19);
            hall.place(kit, "veranda", [0., 0., -BED], 0.);
        }
    }
}
