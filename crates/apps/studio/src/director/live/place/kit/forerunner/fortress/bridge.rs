//! A single continuous dark keel with wider stone haunches at the banks.
//! Only the end piers break the skyline above the low parapet. The centre
//! carries the removable leaves, and stays open when the next place arrives.
use super::{LIGHT, MASS, PANEL, SLOT, Section, TRIM, blade};

pub(super) fn edge(i: usize, flank: f32, toe: f32) -> Section {
    let mut edge = Section::default();
    let span = [0., 8.];
    for s in [-1., 1.] {
        edge.cut(
            SLOT,
            span,
            s,
            &[[2., -0.62], [2.78, -2.13], [3.45, -2.13], [4.67, -0.56]],
        );
        edge.cut(
            TRIM,
            span,
            s,
            &[[3.44, -1.96], [3.62, -2.03], [4.83, -0.49], [4.4, -0.49]],
        );
        edge.bevel(PANEL, span, s, [4.35, 4.96], [-0.12, 0.44], 0.18);
        // Keep the side light near the wheel line, below the view out over
        // the water. Its slot and backing remain continuous in both bends.
        edge.cut(
            SLOT,
            [1.24, 6.72],
            s,
            &[[4.18, 0.06], [4.53, 0.06], [4.53, 0.38], [4.18, 0.28]],
        );
        edge.bevel(LIGHT, [1.48, 3.08], s, [4.13, 4.23], [0.12, 0.22], 0.03);
        if i == 6 {
            for x in [[0., 1.26], [6.68, 8.]] {
                edge.cut(
                    PANEL,
                    x,
                    s,
                    &[
                        [3.15, -1.82],
                        [4.04, -2.74],
                        [5.45, -0.28],
                        [5.45, 0.53],
                        [4.51, 1.12],
                        [4.03, 1.12],
                    ],
                );
            }
            // The middle wedge is visible from the ravine, below the
            // bridge. Keep the centre of the gap free under the road.
            edge.cut(
                MASS,
                [2.94, 5.06],
                s,
                &[
                    [2.58, -1.72],
                    [3.21, -3.48],
                    [4.48, -1.14],
                    [4.48, -0.64],
                    [3., -0.64],
                ],
            );
            continue;
        }
        let (base, rake) = if i == 5 {
            ([0., 6.15], [0., 0.77])
        } else {
            ([1.85, 8.], [-0.77, 0.])
        };
        blade(
            &mut edge,
            MASS,
            base,
            rake,
            s,
            &[
                [1.5, -0.58],
                [2.33, -6.68],
                [4.42, -6.68],
                [5.62, -1.17],
                [5.62, -0.56],
            ],
        );
        // On the return the taller pier marks the side with a walk-in
        // chamber. Splice the lower end into the haunch, inside this chord.
        let (x, rake, h) = if i == 5 {
            ([0.05, 2.98], [0.035, -0.2], 7.7)
        } else {
            ([4.54, 7.88], [0.24, -0.06], 4.75 + (5.4 - toe))
        };
        let h = if s == flank { h + 1.85 } else { h };
        blade(
            &mut edge,
            PANEL,
            x,
            rake,
            s,
            &[
                [4.42, -1.22],
                [5.63, -1.22],
                [6.24, h - 1.6],
                [5.12, h],
                [4.12, 1.08],
            ],
        );
        // A separate dark channel climbs the outward face, finishing in
        // the stone rather than sticking out past its sloping tip.
        blade(
            &mut edge,
            SLOT,
            [x[0] + 0.36, x[1] - 0.36],
            rake,
            s,
            &[
                [5.52, -0.95],
                [5.8, -0.95],
                [6.32, h - 1.9],
                [5.87, h - 1.9],
            ],
        );
    }
    edge
}

/// A recessed keystone with two angled returns. Its lowest point leaves
/// the full opening underneath the lintel clear from either direction.
pub(super) fn arch(hall: &mut Section, toe: f32) {
    for s in [-1., 1.] {
        hall.cut(
            TRIM,
            [7.78, 8.27],
            s,
            &[
                [toe - 0.18, -0.24],
                [toe + 0.51, -0.24],
                [toe + 0.86, 3.16],
                [toe + 0.22, 3.16],
            ],
        );
        hall.cut(
            PANEL,
            [7.74, 8.42],
            s,
            &[
                [2.05, 5.18],
                [toe - 0.12, 2.62],
                [toe + 1.28, 2.62],
                [7.92, 6.43],
                [7.92, 8.68],
                [5.2, 8.68],
            ],
        );
        hall.cut(
            TRIM,
            [8.36, 8.61],
            s,
            &[
                [2.66, 5.25],
                [toe + 0.16, 3.12],
                [toe + 0.67, 3.21],
                [3.09, 5.65],
            ],
        );
    }
    hall.cut(
        PANEL,
        [7.91, 8.51],
        1.,
        &[[-4.38, 9.84], [-1.56, 6.44], [1.56, 6.44], [4.38, 9.84]],
    );
    hall.cut(
        TRIM,
        [8.43, 8.72],
        1.,
        &[[-1.27, 8.89], [0., 6.59], [1.27, 8.89]],
    );
    hall.bevel(LIGHT, [7.86, 8.16], 1., [-1.56, 1.56], [5.31, 5.5], 0.08);
}
