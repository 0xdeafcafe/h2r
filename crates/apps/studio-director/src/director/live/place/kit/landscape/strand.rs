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

    // Break the nose into two oblique facets. The sand catches on a
    // narrow ridge above the broad shoulder, back from the landing line.
    let at = anchor(81.5, 79.5)?;
    let dip = rng.range(0.10, 0.16);
    let outline = [
        [-2.6, -0.12],
        [-0.75, -0.98],
        [0.99, -0.75],
        [1.62, -0.06],
        [0.86, 0.68],
        [-1.35, 0.96],
    ];
    let ring = |scale: f32, h: f32| {
        let mut points = outline.map(|[x, y]| {
            let u = scale * x + (1. - scale) * 0.42;
            let v = scale * y - (1. - scale) * 0.12;
            [u, side * v, h + dip * u - 0.08 * v]
        });
        if side < 0. {
            points.reverse();
        }
        points
    };
    let mut toe = ring(1., -0.45);
    let before = toe[0][2];
    bury_toe(ground, at, &mut toe)?;
    // As on the west bank, place the bands after burial. The steep
    // root stays under the sand; above it each band steps in farther
    // than the one below, so the nose tapers into the beach instead of
    // standing on a sheer wall with a square end. Burial only lowers
    // the toe, so the root band always rises.
    let low = -0.45 + toe[0][2] - before;
    let root = ring(0.95, -0.25_f32.max(low + 0.1));
    let mut shelf = loft(at, [toe, root, ring(0.57, 0.4), ring(0.21, 0.97)], &warm);
    shelf.faces[1].material = roles.resolve("role:ground.sand")?;
    // Keep one broken piece at the low end. The little wet stone
    // nestles under the nose, clear of the dry sidestep behind it.
    let hulls = vec![
        shelf,
        fragment(&mut rng, ground, anchor(79.4, 80.)?, 0.97, 0.53, &warm)?,
        fragment(&mut rng, ground, anchor(82.65, 79.9)?, 0.49, 0.34, &wet)?,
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
                // Seen from the wash the nose should recede towards
                // a small sand catch, with the wet chip at its foot.
                let shelf = &batch.hulls[0];
                let extent = |ring: &[[f32; 3]]| {
                    ring.iter().fold([f32::INFINITY, f32::NEG_INFINITY], |[a, b], p| {
                        [a.min(p[0]), b.max(p[0])]
                    })
                };
                let [left, tip] = extent(&shelf.faces[1].ring);
                assert!(tip - left < 1.1 && tip < layout.x + 82.4);
                let [_, toe] = extent(&shelf.faces[0].ring);
                assert!(toe > tip + 0.8);
                // No sheer slab above the sand: every exposed side leans
                // back at least 22 degrees from the vertical.
                assert_eq!(shelf.faces.len(), 20);
                let sides = shelf.faces.iter().zip(&shelf.planes).enumerate();
                for (i, (face, plane)) in sides.skip(2) {
                    let above = face.ring.iter().fold(f32::MIN, |top, &[x, y, z]| {
                        top.max(z - layout.ground_height(x - layout.x, y))
                    });
                    if above > 0. {
                        let [a, b, c, _] = *plane;
                        let lean = c / a.hypot(b);
                        assert!(lean > 0.4, "{side:?} {byte}: sheer face {i} {lean} {above}");
                    }
                }
                assert!(extent(&batch.hulls[2].faces[1].ring)[1] > tip);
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
