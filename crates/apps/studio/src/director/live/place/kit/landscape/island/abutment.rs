//! Studio briefs bfe84520e83a and 6bdfd9ea182e, forerunner-terrain and
//! forerunner-architecture. Carry the sloping soffits into the headland
//! on two offset fractures. Leave daylight under the outer turn.

use super::super::bury_toe;
use super::{Ground, LOWER, UPPER, loft, site};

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
    use super::super::{ISLAND_U, ISLAND_V, Kit, Layout, dress};
    use crate::director::live::place::{Design, Environment, Kind, Side};
    use pathfind::incursion::intersects;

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
