//! Two banks fold in over a passage. The slot between the blades continues
//! the axis of the walk, with the key visible deep inside it on the return.

use super::super::{BED, FLOOR, Face, Hull, Kit, Layout, MASS, PANEL, SLOT, Section};

impl Layout {
    pub(in super::super) fn spire(&self, kit: &mut Kit) {
        let at = [89., 0., self.ground_height(89., 0.) - BED];
        let mut foot = Section::default();
        let mut crown = Section::default();
        for s in [-1., 1.] {
            // Each row is height, leading and trailing edges, inside and
            // outside offsets from the walk. The toes reach up the bank
            // and turn back under the long outside folds.
            foot.0.push(fold(
                s,
                MASS,
                0.,
                &[
                    [-6., -16., 9., 3.2, 17.6],
                    [3.8, -14.2, 8.6, 4.1, 16.8],
                    [9.6, -8., 4.8, 7.6, 11.6],
                ],
            ));
            // Splay the lower reveal out from the path. Behind the knee
            // it runs all the way through to the far face of the pier.
            crown.0.push(fold(
                s,
                SLOT,
                0.,
                &[
                    [-7., -10., 11.8, 2.1, 14.8],
                    [2.4, -9., 11.4, 2.8, 14.],
                    [16., -2.4, 7.8, 7.25, 10.1],
                ],
            ));
            // The inner arris reverses over the driver sightline. Set
            // the heel well behind the outer fold to open a deep channel.
            crown.0.push(fold(
                s,
                MASS,
                0.,
                &[
                    [7.6, -6.4, 8., 7.65, 11.1],
                    [15., -8.7, 8.6, 4.48, 9.2],
                    [26., -4., 5., 0.3, 4.15],
                ],
            ));
            // The low bank has lost the upper half of its outer fin.
            // Break it across the same sloping faces, leaving the inside
            // bearing and the opening below the key untouched.
            let end = if s > 0. {
                [26., -4.85, -0.75, 5.95, 7.45]
            } else {
                [17.25, -7.325, 2.625, 7.825, 12.2]
            };
            crown.0.push(fold(
                s,
                PANEL,
                0.,
                &[
                    [-4., -10., 6., 13.1, 17.8],
                    [8.5, -9.8, 6., 9.7, 16.95],
                    end,
                ],
            ));
            // Leave daylight beyond the key. Opposite rakes cut the
            // tips at different heights and expose a second edge in profile.
            let (top, rake) = if s > 0. { (50., 0.58) } else { (44., -0.58) };
            crown.0.push(fold(
                s,
                PANEL,
                rake,
                &[
                    [21., -6.8, 4.8, 1.2, 5.15],
                    [35., -5.6, 5.7, 1.18, 4.75],
                    [top, -0.5, 5.9, 1.45, 2.84],
                ],
            ));
        }
        // Set the bridge back into the shadow between the two corbels.
        crown.0.push(fold(
            1.,
            SLOT,
            0.,
            &[
                [17.6, -1.8, 6.4, -1.15, 1.15],
                [22.2, -3., 7.8, -3.75, 3.75],
                [31., 0.6, 5.4, -0.65, 0.65],
            ],
        ));
        foot.place(kit, "plinth", at, 0.);
        crown.place(kit, "crown", at, 0.);
    }
}

// Parallel plan edges keep the faces between stations planar even as
// the stone changes both depth and width. Shear the entire section for
// the blade rake so the underside and the tip share the same cut.
fn fold(side: f32, skin: &str, rake: f32, stations: &[[f32; 5]]) -> Hull {
    let ring = |[z, front, back, inner, outer]: [f32; 5]| {
        let w = outer - inner;
        [
            [front + 0.68 * w, inner],
            [back - 0.42 * w, inner],
            [back, inner + 0.24 * w],
            [back, outer - 0.30 * w],
            [back - 0.52 * w, outer],
            [front + 0.54 * w, outer],
            [front + 0.06 * w, inner + 0.72 * w],
            [front, inner + 0.615 * w],
            [front, inner + 0.50 * w],
            [front + 0.13 * w, inner + 0.275 * w],
        ]
        .map(|[x, y]| [x, side * y, z + rake * x])
    };
    let mut hull = Hull {
        faces: vec![],
        planes: vec![],
    };
    let mut face = |material: &str, mut ring: Vec<[f32; 3]>| {
        if side < 0. {
            ring.reverse();
        }
        let [x, y, z] = ring[0];
        let delta = |[u, v, w]: [f32; 3]| [u - x, v - y, w - z];
        let [a, b, c] = delta(ring[1]);
        let [d, e, f] = delta(ring[2]);
        let n = [b * f - c * e, c * d - a * f, a * e - b * d];
        let len = n[0].hypot(n[1]).hypot(n[2]);
        let [u, v, w] = n.map(|q| q / len);
        hull.planes.push([u, v, w, u * x + v * y + w * z]);
        hull.faces.push(Face {
            material: material.into(),
            ring,
        });
    };
    let mut low = ring(stations[0]);
    face(skin, low.into_iter().rev().collect());
    for &station in &stations[1..] {
        let high = ring(station);
        for i in 0..low.len() {
            let j = (i + 1) % low.len();
            let finish = match (skin, i) {
                (PANEL | MASS, 0 | 3) => SLOT,
                (PANEL, 4 | 8) => MASS,
                _ => skin,
            };
            face(finish, vec![low[i], low[j], high[j], high[i]]);
        }
        low = high;
    }
    face(FLOOR, low.to_vec());
    hull
}
