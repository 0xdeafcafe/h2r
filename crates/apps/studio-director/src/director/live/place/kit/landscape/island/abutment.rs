//! Studio briefs bfe84520e83a and 6bdfd9ea182e, forerunner-terrain and
//! forerunner-architecture. Carry the sloping soffits into the headland
//! on two offset fractures. Leave daylight under the outer turn.

use super::super::bury_toe;
use super::{CORE, EDGE, Ground, LOWER, SHELL, UPPER, loft, site};

// Two solids carry the gallery. The stone joint dips towards the grass
// on the approach, with its toe below the seabed. The pier opens toward
// the overhang and its collar rises into the flat part of the soffit.
pub(super) fn gallery(at: [f32; 3], side: f32, material: &str) -> [site::Hull; 2] {
    let position = |u, v, z| [u, side * (v + 0.19 * u), z];
    let layer = |r: f32, height: f32| {
        let mut ring = [
            [8.9, 5.5],
            [10.45, 2.4],
            [14.5, 2.85],
            [17.55, 4.75],
            [17.95, 8.5],
            [16.65, 10.45],
            [11.3, 11.3],
            [9.2, 9.3],
        ]
        .map(|[x, y]| {
            let u = 13. + r * (x - 13.);
            let v = 7.5 + r * (y - 7.5);
            position(u, v, height + 0.16 * (v - 7.) + 0.065 * (u - 13.))
        });
        if side < 0. {
            ring.reverse();
        }
        ring
    };
    let bed = loft(
        at,
        [layer(1., -2.25), layer(0.91, 4.1), layer(0.65, 5.82)],
        material,
    );

    let section = |x: f32, y: f32, r: f32, z| {
        let mut ring = [
            [-1., -0.38],
            [-0.75, -0.72],
            [-0.08, -1.],
            [0.25, -1.],
            [0.86, -0.57],
            [1., -0.24],
            [1., 0.58],
            [0.72, 1.],
            [-0.61, 1.],
            [-1., 0.54],
        ]
        .map(|[u, v]| position(x + 5.3 * r * u, y + 3.5 * r * v, z));
        if side < 0. {
            ring[1..].reverse();
        }
        ring
    };
    let mut pier = loft(
        at,
        [
            section(13.1, 7.18, 0.41, 4.61),
            section(10.6, 8., 1., 8.95),
            section(10.6, 8., 1., 9.72),
        ],
        CORE,
    );
    // Keep the collar dark. Frame the forward spine with two broad
    // sloping panels and a bevel on either side, mirrored with the bay.
    for (i, face) in pier.faces[2..12].iter_mut().enumerate() {
        face.material = match if side > 0. { i } else { 9 - i } {
            0 | 4 => EDGE,
            2 => CORE,
            _ => SHELL,
        }
        .into();
    }
    [bed, pier]
}

pub(super) fn stone(
    ground: &Ground,
    at: [f32; 3],
    side: f32,
    material: &str,
) -> Result<[site::Hull; 2], String> {
    // Scale each bed about an eccentric point inside its footprint, as
    // for the ledges on the opposite ridge. Shear the entire solid to
    // the grade of the slab so the bearing bites evenly into its base.
    let bed = |([a, b], [lo, hi]): ([f32; 2], [f32; 2]),
               outline: [[f32; 2]; 6],
               [x, y]: [f32; 2],
               drop: f32|
     -> Result<_, String> {
        let ring = |scale: f32, depth: f32| {
            let mut points = outline.map(|[u, v]| {
                let u = x + scale * (u - x);
                let v = y + scale * (v - y);
                let z = lo + (hi - lo) * (v - a) / (b - a);
                [u, side * (v + 0.19 * u), z - depth]
            });
            if side < 0. {
                points.reverse();
            }
            points
        };
        let mut toe = ring(1., drop);
        bury_toe(ground, at, &mut toe)?;
        let shoulder = ring(0.79, 0.23 * drop);
        let bearing = ring(0.41, 0.42);
        Ok(loft(at, [toe, shoulder, bearing], material))
    };
    Ok([
        // Wrap the existing narrow metal foot where it leaves the sand.
        bed(
            LOWER,
            [
                [2.6, 16.9],
                [3.5, 13.1],
                [5.3, 14.4],
                [6., 17.1],
                [5.16, 19.5],
                [3.24, 20.28],
            ],
            [4.23, 16.9],
            6.,
        )?,
        // The longer bed leans out towards the unsupported upper span.
        bed(
            UPPER,
            [
                [7.92, 16.62],
                [9.24, 12.93],
                [12.15, 13.24],
                [11.68, 17.38],
                [10.05, 21.5],
                [8.49, 20.1],
            ],
            [9.56, 18.55],
            10.,
        )?,
    ])
}

#[cfg(test)]
mod tests {
    use super::super::{ISLAND_U, ISLAND_V, Kit, Layout, dress, lookout};
    use crate::director::live::place::{Design, Environment, Kind, Side};
    use pathfind::incursion::intersects;

    #[test]
    fn lookout_pier_bears_on_stone_and_reaches_the_gallery_on_both_banks() {
        for side in [Side::North, Side::South] {
            for byte in [0, 128, 255] {
                let layout = Layout::destination(
                    4,
                    Design {
                        kind: Kind::Shore,
                        environment: Some(Environment::Island),
                        side,
                        shape: Some([byte; 8]),
                        ..Design::default()
                    },
                );
                let centre = [layout.x + ISLAND_U, layout.side() * ISLAND_V, 0.];
                let gallery = lookout(centre, layout.side(), 4. * f32::from(byte) / 255., "stone");
                assert_eq!(gallery.len(), 16);
                let (bed, pier, deck) = (&gallery[0], &gallery[1], &gallery[2]);
                let exposed = |&[x, y, z]: &[f32; 3]| z - layout.ground_height(x - layout.x, y);
                assert!(bed.faces[0].ring.iter().all(|p| exposed(p) < -0.5));
                assert!(bed.faces[1].ring.iter().any(|p| exposed(p) > 0.5));
                // Every corner bites into the bearing, including on the
                // short gallery where the bevel comes closest to the pier.
                for (ring, bearing) in [(&pier.faces[0].ring, bed), (&pier.faces[1].ring, deck)] {
                    for &p in ring {
                        for lift in [-0.1, 0.1] {
                            assert!(intersects(&bearing.planes, p, p, lift, 0., 0.));
                        }
                    }
                }
                // The walk around the outside of the wall stays open.
                let path = |v| [centre[0] + 18.6, centre[1] + layout.side() * v, 2.5];
                for h in [bed, pier] {
                    assert!(!intersects(&h.planes, path(3.), path(14.), 0., 3., 0.45));
                }
            }
        }
    }

    #[test]
    fn both_switchback_bearings_bridge_bed_to_slab() {
        for side in [Side::North, Side::South] {
            for byte in [0, 255] {
                let layout = Layout::destination(
                    4,
                    Design {
                        kind: Kind::Shore,
                        environment: Some(Environment::Island),
                        side,
                        shape: Some([byte; 8]),
                        ..Design::default()
                    },
                );
                let mut kit = Kit {
                    prefix: "terrain".into(),
                    origin: [layout.x, 0., 4.],
                    items: Vec::new(),
                };
                dress(&layout, &mut kit, &layout.ground().unwrap()).unwrap();
                let batch =
                    |id: &str| &kit.items.iter().find(|i| i.id.ends_with(id)).unwrap().hulls;
                let slabs = batch(".island_access:0");
                let stones = batch(".island_cache:0").last_chunk::<2>().unwrap();
                for (rock, slab) in stones.iter().zip(slabs) {
                    for &[x, y, z] in &rock.faces[0].ring {
                        assert!(z < layout.ground_height(x - layout.x, y) - 0.45);
                    }
                    // The whole cap overlaps the solid soffit while staying
                    // below the walking surface, even on the downhill edge.
                    for &p in &rock.faces[1].ring {
                        for lift in [-0.15, 0.38] {
                            assert!(intersects(&slab.planes, p, p, lift, 0., 0.));
                        }
                    }
                }
                // Keep a gap looking across the water below the outer turn.
                let view = |u| {
                    [
                        layout.x + ISLAND_U + u,
                        layout.side() * (ISLAND_V + 24.),
                        3.,
                    ]
                };
                for part in kit.items.iter().flat_map(|i| &i.hulls) {
                    assert!(!intersects(&part.planes, view(0.), view(12.), 0., 0., 0.));
                }
            }
        }
    }
}
