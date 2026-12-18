//! Studio model 7046b6de02e5 and material f71a6b8f5188 (articles only,
//! Forerunner architecture, lighting, materials and glyphs). The tower
//! frames a split of sky. The empty socket below repeats that silhouette
//! at hand scale, with daylight behind the physical objective.
use super::{GLASS, MASS, PANEL, SLOT, Section, TRIM, blade};

// A cut facing the approach to the relic. Turn the whole extrusion,
// including both caps and the collision planes, toward the inland aisle.
fn relief(room: &mut Section, mat: &str, s: f32, depth: [f32; 2], xz: &[[f32; 2]]) {
    room.cut(mat, depth, -s, xz);
    let hull = room.0.last_mut().unwrap();
    for p in hull.faces.iter_mut().flat_map(|f| &mut f.ring) {
        *p = [-s * p[1], s * p[0], p[2]];
    }
    for [a, b, _, _] in &mut hull.planes {
        (*a, *b) = (-s * *b, s * *a);
    }
}

// The gunner stands off the walking line at the crest. Carry the wider
// opening through the backing, inset and lip on both sides of the nave.
pub(super) const RECESS: f32 = 0.36;

// Carry the fork through the gateway. A sloping return on the inner
// face of each pier tucks behind a projecting, chamfered lip.
pub(in super::super) fn throat(nave: &mut Section, s: f32, top: f32) {
    let setback = |[v, z]: [f32; 2]| [v + RECESS, z];
    for side in [-s, s] {
        let span = [-10.65, -4.92];
        nave.cut(
            SLOT,
            span,
            side,
            &[
                [2.67, top - 0.1],
                [3.25, top - 0.1],
                [3.25, top + 3.9],
                [2.42, top + 3.9],
                [2.42, top + 1.15],
            ]
            .map(setback),
        );
        nave.cut(
            PANEL,
            [-10.58, -5.04],
            side,
            &[
                [2.36, top + 1.13],
                [2.75, top + 1.13],
                [2.75, top + 3.46],
                [2.04, top + 3.46],
                [2.04, top + 3.03],
            ]
            .map(setback),
        );
        nave.cut(
            TRIM,
            [-10.76, -4.88],
            side,
            &[
                [2.32, top + 0.85],
                [2.75, top + 0.85],
                [2.75, top + 1.14],
                [2.24, top + 1.14],
            ]
            .map(setback),
        );
    }
}

// The two halves of the roof have independent edges. Ribs return toward
// the rafters on both sides of the break, never bridging the walk to sea.
pub(in super::super) fn lantern(nave: &mut Section, s: f32, top: f32, eaves: f32, gap: f32) {
    for edge in [-s, s] {
        // A high transom leaves a clear opening for fire below. Its ends
        // run into the existing angled piers of the eastern bay.
        nave.cut(
            GLASS,
            [5.12, 9.04],
            edge,
            &[
                [4.27, top + 2.03],
                [4.36, top + 2.03],
                [4.66, eaves - 0.22],
                [4.57, eaves - 0.22],
            ],
        );
        nave.bevel(
            SLOT,
            [5.02, 9.13],
            edge,
            [4.04, 4.7],
            [top + 1.78, top + 2.13],
            0.14,
        );
        nave.cut(
            TRIM,
            [5., 9.2],
            edge,
            &[
                [3.94, top + 1.93],
                [4.2, top + 1.93],
                [4.2, top + 2.08],
                [4.02, top + 2.08],
            ],
        );
        for range in [[-3.62, -2.83], [4.32, 5.1]] {
            nave.cut(
                PANEL,
                range,
                edge,
                &[
                    [3.8, top + 2.24],
                    [4.34, top + 2.24],
                    [4.34, eaves + 0.16],
                    [0.7, eaves + 0.16],
                    [0.7, eaves - 0.42],
                ],
            );
            nave.cut(
                TRIM,
                [range[0] - 0.11, range[1] + 0.11],
                edge,
                &[
                    [0.74, eaves - 0.58],
                    [3.87, top + 2.04],
                    [4.01, top + 2.29],
                    [0.74, eaves - 0.32],
                ],
            );
        }
    }
    // Raised lips shade the two separate banks of the roof cut. In plan
    // the inner edges coincide with the drawn slot rather than filling it.
    for range in [[1.48 - gap, 2. - gap], [2. + gap, 2.52 + gap]] {
        nave.bevel(
            SLOT,
            range,
            s,
            [-3.6, 3.6],
            [eaves - 0.31, eaves + 0.32],
            0.21,
        );
    }
}

pub(in super::super) fn reliquary(room: &mut Section, s: f32, top: f32) {
    // Replace the seaward wall with two actual openings. The long low
    // one lights the flank, the tall one silhouettes the pickup at (6,3.5).
    for range in [[-9.5, -5.6], [-1.3, 4.], [8., 9.5]] {
        room.bevel(MASS, range, s, [5.35, 5.95], [-0.55, top - 0.38], 0.22);
    }
    for (range, sill, head) in [([-5.6, -1.3], 1.28, 3.36), ([4., 8.], 0.54, 4.52)] {
        room.cut(
            MASS,
            range,
            s,
            &[
                [4.99, -0.55],
                [5.95, -0.55],
                [5.95, sill],
                [5.21, sill],
                [4.99, sill - 0.23],
            ],
        );
        room.cut(
            PANEL,
            range,
            s,
            &[
                [5.09, head + 0.4],
                [5.49, head],
                [5.95, head],
                [5.95, top - 0.38],
                [5.09, top - 0.38],
            ],
        );
        room.cut(
            GLASS,
            range,
            s,
            &[[5.58, sill], [5.68, sill], [5.68, head], [5.58, head]],
        );
        room.bevel(
            SLOT,
            range,
            s,
            [4.88, 5.52],
            [sill - 0.28, sill + 0.03],
            0.1,
        );
    }
    blade(
        room,
        TRIM,
        [-4.8, -4.46],
        [0.31; 2],
        s,
        &[[5.3, 1.14], [5.62, 1.14], [5.62, 3.61], [5.3, 3.61]],
    );

    // Two pairs of stone and metal jaws frame a vacant centre. Keep
    // everything below head height behind the pickup's interaction radius.
    for sign in [-1., 1.] {
        let x = |v: f32| 6. + sign * v;
        let a = if sign < 0. { 3.32 } else { 8. };
        room.bevel(
            MASS,
            [a, a + 0.68],
            s,
            [4.22, 5.49],
            [-0.06, top - 0.42],
            0.48,
        );
        relief(
            room,
            PANEL,
            s,
            [4.34, 5.44],
            &[
                [x(2.24), 0.38],
                [x(2.24), 4.6],
                [x(1.09), 4.6],
                [x(1.67), 0.38],
            ],
        );
        relief(
            room,
            SLOT,
            s,
            [4.91, 5.53],
            &[
                [x(0.11), 0.34],
                [x(0.78), 0.34],
                [x(1.71), 2.15],
                [x(1.03), 2.15],
            ],
        );
        relief(
            room,
            SLOT,
            s,
            [4.91, 5.53],
            &[
                [x(1.03), 2.15],
                [x(1.71), 2.15],
                [x(0.96), 4.65],
                [x(0.29), 4.65],
            ],
        );
        relief(
            room,
            TRIM,
            s,
            [4.79, 4.96],
            &[
                [x(0.22), 0.41],
                [x(0.38), 0.41],
                [x(1.25), 2.13],
                [x(1.09), 2.13],
            ],
        );
        relief(
            room,
            TRIM,
            s,
            [4.79, 4.96],
            &[
                [x(1.09), 2.13],
                [x(1.25), 2.13],
                [x(0.53), 4.58],
                [x(0.37), 4.58],
            ],
        );
    }
    room.cut(
        PANEL,
        [3.23, 8.77],
        s,
        &[
            [3.82, 4.56],
            [4.91, 4.28],
            [5.43, 4.28],
            [5.43, 5.38],
            [3.82, 5.02],
        ],
    );
    // Studio brief 9348a871adef, holograms (article only). The projection
    // rises from a lens cantilevered off the sill behind the relic.
    room.bevel(SLOT, [5.82, 6.18], s, [4.74, 5.32], [0.36, 0.61], 0.08);
    room.cut(
        "starter/forerunner_light",
        [5.91, 6.09],
        s,
        &[[4.79, 0.6], [4.97, 0.6], [4.97, 0.65], [4.79, 0.65]],
    );
    let lens = room
        .0
        .last_mut()
        .unwrap()
        .faces
        .iter_mut()
        .find(|f| f.ring.iter().all(|p| p[2] == 0.65))
        .unwrap();
    lens.material = "incursion/relic_projection".into();

    // Under the flat deck, two folded soffits bring the eye from the
    // face of the central divider into the brighter east bay.
    for range in [[-1.11, 1.66], [3.36, 4.01]] {
        room.cut(
            SLOT,
            range,
            s,
            &[
                [-4.6, top - 1.46],
                [2.7, top - 2.03],
                [4.7, top - 2.03],
                [4.7, top - 0.65],
                [-4.6, top - 0.65],
            ],
        );
        room.bevel(TRIM, range, s, [2.57, 4.74], [top - 2.12, top - 1.94], 0.06);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Design, Environment, Layout, Side};
    use pathfind::incursion::{blocks_walk, intersects};

    #[test]
    fn daylight_reaches_the_relic_and_the_relay_above_the_firing_lane() {
        for side in [Side::North, Side::South] {
            for (height, gap) in [(0, 0), (0, 255), (255, 0), (255, 255)] {
                let mut shape = [height; 8];
                shape[5] = gap;
                let layout = Layout::destination(
                    4,
                    Design {
                        side,
                        environment: Some(Environment::Island),
                        shape: Some(shape),
                        ..Default::default()
                    },
                );
                let mut kit = super::super::Kit {
                    origin: [0.; 3],
                    prefix: "window".into(),
                    items: vec![],
                };
                layout.station(&mut kit, Environment::Island).unwrap();
                for name in [".temple_crypt:", ".temple_nave:"] {
                    assert!(kit.items.iter().filter(|i| i.id.contains(name)).count() <= 3);
                }
                let solids: Vec<_> = kit.items.iter().flat_map(|i| &i.hulls).collect();
                let mut lenses = solids
                    .iter()
                    .flat_map(|h| &h.faces)
                    .filter(|f| f.material == "incursion/relic_projection");
                assert_eq!(lenses.next().unwrap().ring.len(), 4);
                assert!(lenses.next().is_none());
                let p = |x: f32, v: f32, z: f32| {
                    [layout.x + 180. + x, layout.side() * (56. + v), 4. + z]
                };
                let window = |x, z| {
                    let through: Vec<_> = solids
                        .iter()
                        .filter(|h| intersects(&h.planes, p(x, 3.55, z), p(x, 7., z), 0., 0., 0.))
                        .collect();
                    assert_eq!(through.len(), 1, "window at {x},{z}");
                    assert!(through[0].faces.iter().all(|face| face.material == GLASS));
                };
                window(-2.65, 2.);
                window(6., 2.15);
                window(7., 9.85);
                let relic = p(6., 3.5, 0.03);
                for h in &solids {
                    assert!(!intersects(&h.planes, relic, relic, 0.12, 1.6, 1.2));
                    assert!(!blocks_walk(&h.planes, p(-2.65, 3.45, 0.03), relic));
                    assert!(!intersects(
                        &h.planes,
                        p(7., 0., 8.46),
                        p(7., 6., 8.46),
                        0.,
                        0.,
                        0.
                    ));
                }
            }
        }
    }
}
