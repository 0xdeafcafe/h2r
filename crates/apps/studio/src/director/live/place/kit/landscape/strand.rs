//! Studio briefs bfe84520e83a and 6bdfd9ea182e, article guidance only.
//! A single bed of sandstone breaks through the west wash between the
//! bluff and the water-worn fragments. Its high end faces the drive.
use super::{Ground, Kit, Layout, Stream, bury_toe, loft, shorefront::fragment, site, templates};

pub(super) fn dress(layout: &Layout, kit: &mut Kit, ground: &Ground) -> Result<(), String> {
    let shape = layout.design.shape.ok_or("strand needs a terrain shape")?;
    let mut rng = Stream::new(u32::from_le_bytes([shape[1], shape[3], shape[5], shape[7]]));
    let roles = templates::roles_for("incursion");
    let warm = roles.resolve("role:cliff.rock")?;
    let wet = roles.resolve("role:ground.rock")?;
    let side = layout.side();
    let anchor = |u: f32, v: f32| {
        let x = layout.x + u;
        let y = side * v;
        ground
            .sample(x, y)
            .map(|z| [x, y, z])
            .ok_or_else(|| format!("missing terrain below the strand at {x},{y}"))
    };

    // The clipped nose stops west of the landing line at u=85.5. Keep
    // the same dip in all three sections so every exposed joint is planar.
    let at = anchor(81.5, 79.5)?;
    let dip = rng.range(0.10, 0.16);
    let outline = [
        [-2.6, -0.12],
        [-0.95, -0.92],
        [0.96, -0.73],
        [1.72, -0.34],
        [1.54, 0.56],
        [-1., 0.98],
    ];
    let ring = |scale: f32, h: f32| {
        let mut points = outline.map(|[x, y]| {
            let u = scale * x + (1. - scale) * 0.63;
            let v = scale * y - (1. - scale) * 0.05;
            [u, side * v, h + dip * u - 0.08 * v]
        });
        if side < 0. {
            points.reverse();
        }
        points
    };
    let mut toe = ring(1., -0.45);
    bury_toe(ground, at, &mut toe)?;
    let mut shelf = loft(at, [toe, ring(0.93, 0.62), ring(0.66, 0.92)], &warm);
    shelf.faces[1].material = roles.resolve("role:ground.sand")?;
    // Two pieces of the seaward break, deliberately tucked against the
    // low end. Leave the opposite end clear to step out of cover.
    let hulls = vec![
        shelf,
        fragment(&mut rng, ground, anchor(79.4, 80.)?, 0.97, 0.53, &warm)?,
        fragment(&mut rng, ground, anchor(80.4, 80.6)?, 0.49, 0.24, &wet)?,
    ];
    kit.items.push(site::Instance {
        id: format!("{}.dune_shelf:0", kit.prefix),
        hulls,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Design, Environment, Kind, Side};
    use crate::director::terrain::Z_UNITS;
    use agent_proto::hot::{BEACH_SAND, ISLAND_U, ISLAND_V, SEA_LEVEL, SHOAL_Z};
    use pathfind::incursion::{blocks_walk, intersects, obscures_posts};

    #[test]
    fn strand_screens_a_dry_sidestep_west_of_the_dune_landing() {
        for side in [Side::North, Side::South] {
            for (env, byte) in [
                (Environment::Island, 0),
                (Environment::Seafront, 128),
                (Environment::Island, 255),
            ] {
                let layout = Layout::destination(
                    4,
                    Design {
                        kind: Kind::Shore,
                        environment: Some(env),
                        side,
                        shape: Some([byte; 8]),
                        ..Design::default()
                    },
                );
                // Include the seabed, which has its own strand instance.
                let (items, _) = layout.structures(&layout.ground().unwrap()).unwrap();
                let mut ids = std::collections::BTreeSet::new();
                for item in &items {
                    assert!(ids.insert(&item.id), "duplicate instance {}", item.id);
                }
                let batch = items
                    .iter()
                    .find(|i| i.id.ends_with(".dune_shelf:0"))
                    .unwrap();
                assert_eq!(batch.hulls.len(), 3);
                assert_eq!(batch.hulls[0].faces[1].material, BEACH_SAND);
                let foot = |u, v| {
                    let y = layout.side() * v;
                    let z = (layout.ground_height(u, y) * Z_UNITS).round() / Z_UNITS;
                    [layout.x + u, y, z]
                };
                let cover = foot(82., 77.5);
                let peek = foot(85., 77.5);
                let target = foot(82.5, 82.);
                assert!(cover[2] > SEA_LEVEL && peek[2] > SEA_LEVEL);
                assert!(obscures_posts(&batch.hulls[0].planes, [cover, target]));
                for hull in &batch.hulls {
                    for &[x, y, z] in &hull.faces[0].ring {
                        assert!(z < layout.ground_height(x - layout.x, y));
                    }
                    for &[x, y, z] in hull.faces.iter().flat_map(|f| &f.ring) {
                        assert!(x < layout.x + 83.3);
                        assert!(
                            hull.planes
                                .iter()
                                .all(|&[a, b, c, d]| { a * x + b * y + c * z <= d + 0.002 })
                        );
                    }
                    // Offset the planes as the vehicle sweep does, including
                    // the buried toe. Check the jump and the nearest wheels.
                    for u in [85.5, 89.5] {
                        let at = |v| [layout.x + u, layout.side() * v, SHOAL_Z];
                        assert!(!intersects(&hull.planes, at(60.), at(96.), 0., 2.5, 1.5));
                    }
                    let landing = [layout.x + ISLAND_U, layout.side() * ISLAND_V, 0.];
                    assert!(!obscures_posts(&hull.planes, [foot(96., 42.), landing]));
                }
                // Include the neighbouring headland and tidal scatter.
                for hull in items.iter().flat_map(|i| &i.hulls) {
                    assert!(!blocks_walk(&hull.planes, cover, peek));
                    assert!(!obscures_posts(&hull.planes, [peek, target]));
                }
            }
        }
    }
}
