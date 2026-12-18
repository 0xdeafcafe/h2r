//! Studio plan bfe84520e83a and material 6bdfd9ea182e, articles only.
//! Valley landmarks, Forerunner terrain and architecture. Let the shelf
//! fragment down to wet stone, with open sand between the two headlands.
use super::{Ground, Kit, Layout, Stream, TAU, bury_toe, ledge, loft, shore_bed, site, templates};
use agent_proto::hot::{COAST_BOUNDS, SEA_LEVEL};

// On stones rooted in the tide, follow the first natural fracture
// around the foot. The bevel and crown retain the dry sandstone.
pub(super) fn tidal_foot(mut hull: site::Hull, wet: &str) -> site::Hull {
    let toe = &hull.faces[0].ring;
    let sides = toe.len();
    if hull.faces[1].material != wet && toe.iter().all(|p| p[2] < SEA_LEVEL) {
        // loft emits both caps, then one band per successive pair of rings.
        for face in &mut hull.faces[2..2 + sides] {
            face.material = wet.into();
        }
    }
    hull
}

// Break up the long sandstone joints with water-worn fragments. Successive
// rings contract faster towards an eccentric crown. The common tilt is a
// shear of every section so the broad sloping faces stay planar and convex.
pub(in crate::director::live::place) fn fragment(
    rng: &mut Stream,
    ground: &Ground,
    at: [f32; 3],
    span: f32,
    rise: f32,
    mat: &str,
) -> Result<site::Hull, String> {
    fractured(rng, ground, at, span, rise, mat, Exposure::Beach)
}

enum Exposure {
    Beach,
    WestBank,
}

fn fractured(
    rng: &mut Stream,
    ground: &Ground,
    at: [f32; 3],
    span: f32,
    rise: f32,
    mat: &str,
    profile: Exposure,
) -> Result<site::Hull, String> {
    let (sin, cos) = (at[1].signum() * rng.range(-0.74, 0.96)).sin_cos();
    let depth = rng.range(0.44, 0.82);
    let lean = rng.range(-0.39, 0.39);
    let dip = rng.range(-0.43, 0.36);
    let points: [_; 6] =
        std::array::from_fn(|i| ((i as f32 + rng.signed() * 0.18) * (TAU / 6.)).sin_cos());
    let ring = |r: f32, h: f32| {
        points.map(|(v, u)| {
            let x = r * u + (1. - r) * lean;
            let y = depth * (r * v + (1. - r) * 0.23);
            [
                span * (cos * x - sin * y),
                span * (sin * x + cos * y),
                rise * (h + dip * x + 0.22 * y),
            ]
        })
    };
    let mut toe = ring(1., -0.5);
    let before = toe[0][2];
    bury_toe(ground, at, &mut toe)?;
    if let Exposure::WestBank = profile {
        // The root sits high on the bank while the nose reaches the
        // strand. Divide the full drop after burial, so both fractures
        // follow the cliff down instead of leaving a tall vertical slab.
        let low = -0.5 + (toe[0][2] - before) / rise;
        let shoulder = rng.range(0.53, 0.59);
        let top = rng.range(0.13, 0.26);
        let band = |t, inset| ring(1. - inset * (1. - top), low + t * (0.94 - low));
        return Ok(loft(
            at,
            [toe, band(0.28, 0.18), band(0.68, shoulder), ring(top, 0.94)],
            mat,
        ));
    }
    let bevel = ring(rng.range(0.49, 0.64), 0.69);
    let crown = ring(rng.range(0.13, 0.26), 0.94);
    Ok(loft(at, [toe, ring(0.88, 0.16), bevel, crown], mat))
}

pub(super) fn dress(layout: &Layout, kit: &mut Kit, ground: &Ground) -> Result<(), String> {
    let shape = layout
        .design
        .shape
        .ok_or("seafront needs a terrain shape")?;
    let relief = f32::from(shape[4]) / 255.;
    let cut = f32::from(shape[5]) / 255.;
    // An island leg often has the seafront's shape: draw its stones from a
    // stream of its own so the two shores don't repeat stone for stone.
    let island = layout.design.environment == Some(crate::director::live::place::Environment::Island);
    let salt = if island { 0x5eaf_57ac } else { 0 };
    let mut rng = Stream::new(u32::from_le_bytes([shape[0], shape[2], shape[4], shape[5]]) ^ salt);
    let roles = templates::roles_for("incursion");
    let warm = roles.resolve("role:cliff.rock")?;
    let wet = roles.resolve("role:ground.rock")?;
    let anchor = |u: f32, v: f32| {
        let x = layout.x + u;
        let y = layout.side() * v;
        ground
            .sample(x, y)
            .map(|z| [x, y, z])
            .ok_or_else(|| format!("missing seafront below {x},{y}"))
    };

    // The high west shoulder breaks across the prevailing joint. Opposite
    // it a low stair of sandstone leads the eye back towards the temple.
    let mut hulls = vec![
        ledge(
            &mut rng,
            ground,
            anchor(66., 62.)?,
            11.,
            3.8 + 3. * relief,
            &wet,
        )?,
        ledge(
            &mut rng,
            ground,
            anchor(196., 74.)?,
            9.,
            3.2 + 2. * cut,
            &wet,
        )?,
    ];
    for (u, v, span, rise, mat) in [
        (70., 66., 9., 2.7 + cut, &warm),
        (187., 76., 10., 2.1 + relief, &warm),
    ] {
        hulls.push(shore_bed(&mut rng, ground, anchor(u, v)?, span, rise, mat)?);
    }
    // Root it far enough west that its acute nose corner, widened by the
    // wheel sweep, clears the jump runout at u=85.5.
    hulls.push(fractured(
        &mut rng,
        ground,
        anchor(76.4, 71. + cut)?,
        6.6,
        1.65,
        &warm,
        Exposure::WestBank,
    )?);
    for (u, v, span, rise, mat) in [
        (81., 69., 2.4, 0.72, &wet),
        (182., 79., 6.8, 1.4, &warm),
        (178., 79. + 2. * cut, 3.7, 0.67, &wet),
    ] {
        hulls.push(fragment(&mut rng, ground, anchor(u, v)?, span, rise, mat)?);
    }

    // Follow the measured waterline as it shifts between seeds. Keep
    // each toe on the mainland raster, clear of the launch and shoal.
    let far = COAST_BOUNDS[3];
    let mut tide = |u: f32, offset: f32, span: f32, rise: f32, mat: &str| {
        let mut v = 72.;
        while v < far && anchor(u, v)?[2] > SEA_LEVEL {
            v += 0.5;
        }
        let at = anchor(u, (v + offset).min(far - span - 0.1))?;
        fragment(&mut rng, ground, at, span, rise, mat).map(|bed| tidal_foot(bed, &wet))
    };
    for (u, offset, span, rise, mat) in [
        (76., -1.6, 4.4, 1.48, &warm),
        (79.5, 0.4, 2.3, 0.68, &wet),
        (82.5, 1., 1.1, 0.39, &wet),
        (114. + 4. * cut, -1.4, 3.5, 1.1, &warm),
        (116. + 4. * cut, 0.5, 2.1, 0.54, &wet),
        (111. + 4. * cut, -1., 1., 0.29, &wet),
        (168. - 6. * relief, -1., 4.5, 1.4, &warm),
        (165. - 6. * relief, 0.3, 2.4, 0.55, &wet),
    ] {
        hulls.push(tide(u, offset, span, rise, mat)?);
    }
    kit.items.push(site::Instance {
        id: format!("{}.shorefront:0", kit.prefix),
        hulls,
    });
    // Two remnants at the foot of the bluffs. Between them only a low
    // scatter on the sand hook interrupts the view out from the terrace.
    let hook = 132. + 4. * cut;
    let mut hulls = vec![
        tide(66., -3.1, 6., 2.6, &warm)?,
        tide(70., -0.4, 3.7, 1.15, &wet)?,
        tide(hook - 1.7, -1.6, 1.1, 0.39, &wet)?,
        tide(hook, -1., 1.9, 0.58, &warm)?,
        tide(hook + 0.8, 0.6, 0.68, 0.23, &wet)?,
        tide(175., 0.9, 1.6, 0.46, &wet)?,
        tide(185., -0.8, 3.1, 0.93, &wet)?,
        tide(191., -2., 6.4, 1.8 + relief, &warm)?,
    ];
    // Set the scatter on the shallow runout. Keep the smallest toe
    // back from the lane too: offsetting its acute sides for a vehicle
    // sweep can extend their intersection past the visible corners.
    for (u, v, span, rise, mat) in [
        (108., 81.6, 1.24, 0.38, &warm),
        (107., 82.1, 0.73, 0.26, &wet),
        (108.4, 82.5 + 0.35 * cut, 0.48, 0.16, &wet),
    ] {
        hulls.push(fragment(&mut rng, ground, anchor(u, v)?, span, rise, mat)?);
    }
    // Break the eastern end of the launch with a low, broad bed facing
    // the crossing. Follow the tide, leaving dry sand at v=85 between
    // this lip and the return stones. The fractured end runs away from
    // the wheels so a player can step west to see past the high face.
    let mut lip = 87.5;
    while lip < 90. && anchor(107.5, lip - 1.)?[2] > SEA_LEVEL {
        lip += 0.5;
    }
    let bed = shore_bed(&mut rng, ground, anchor(107.8, lip)?, 1.1, 1., &warm)?;
    hulls.push(tidal_foot(bed, &wet));
    for (u, v, span, rise) in [
        (108.8, lip + 0.2, 0.94, 0.45),
        (109.65, lip + 0.7, 0.52, 0.2),
    ] {
        hulls.push(fragment(&mut rng, ground, anchor(u, v)?, span, rise, &wet)?);
    }
    kit.items.push(site::Instance {
        id: format!("{}.shorefront:1", kit.prefix),
        hulls,
    });

    // Break the grass bank at either end of the grove. The high bed
    // screens a parked vehicle on the flat. The smaller joint emerges
    // from the steep return behind the alder and points down the dune.
    let mut hulls = vec![
        shore_bed(
            &mut rng,
            ground,
            anchor(57.5, 21.5)?,
            3.5,
            1.65 + 0.45 * relief,
            &warm,
        )?,
        shore_bed(
            &mut rng,
            ground,
            anchor(79.5, 29.5)?,
            2.15,
            1.13 + 0.37 * cut,
            &warm,
        )?,
    ];
    for (u, v, span, rise, mat) in [
        (55.2, 20.5, 1.54, 1.15, &warm),
        (59.8, 21.1, 1.39, 0.85, &wet),
        (61.1, 20.6 - 0.6 * cut, 0.69, 0.38, &warm),
        (81., 28.6, 1.07, 0.81, &warm),
        (81.6, 27.8 + 0.4 * relief, 0.54, 0.33, &wet),
    ] {
        hulls.push(fragment(&mut rng, ground, anchor(u, v)?, span, rise, mat)?);
    }
    kit.items.push(site::Instance {
        id: format!("{}.shorefront:2", kit.prefix),
        hulls,
    });
    if island {
        // Blocks fallen from the sea stack off the west point lie round its
        // foot in the shallows, largest on the weather side.
        let [sx, sy, radius] = crate::director::live::place::ground::sea_stack(shape);
        let mut hulls = Vec::new();
        for (turn, reach, span, rise) in [
            (0.3, 1.25, 2.6, 1.3),
            (1.4, 1.35, 1.5, 0.7),
            (2.5, 1.2, 2.1, 0.95),
            (3.6, 1.45, 1.1, 0.45),
            (4.9, 1.3, 1.7, 0.8),
        ] {
            let turn: f32 = turn + 0.4 * rng.signed();
            let r = radius * reach + 1.2;
            let at = anchor(sx + r * turn.cos(), (sy + r * turn.sin()).min(COAST_BOUNDS[3] - span - 0.1))?;
            let span = span * rng.range(0.8, 1.2);
            let bed = fragment(&mut rng, ground, at, span, rise, &warm)?;
            hulls.push(tidal_foot(bed, &wet));
        }
        kit.items.push(site::Instance {
            id: format!("{}.shorefront:3", kit.prefix),
            hulls,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Design, Environment, Kind, Side};

    fn coast(index: u32, env: Environment, side: Side, byte: u8) -> (Layout, Kit) {
        let layout = Layout::destination(
            index,
            Design {
                kind: Kind::Shore,
                environment: Some(env),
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
        layout.rocks(&mut kit, &layout.ground().unwrap()).unwrap();
        kit.items
            .retain(|i| i.id.starts_with("terrain.shorefront:"));
        (layout, kit)
    }

    #[test]
    fn west_bank_breaks_across_the_full_drop_to_the_jump_runout() {
        use pathfind::incursion::intersects;
        for side in [Side::North, Side::South] {
            for byte in [0, 128, 255] {
                let (layout, kit) = coast(3, Environment::Seafront, side, byte);
                let bed = &kit.items[0].hulls[4];
                // Measure perpendicular to the tilted crown. A buried
                // toe must not stretch the bottom band into a sheer wall.
                let [a, b, c, d] = bed.planes[1];
                let depth = |[x, y, z]: [f32; 3]| d - a * x - b * y - c * z;
                let drop = depth(bed.faces[0].ring[0]);
                assert_eq!(bed.faces.len(), 20);
                for face in &bed.faces[2..] {
                    let fraction = (depth(face.ring[0]) - depth(face.ring[3])) / drop;
                    assert!((0.24..0.45).contains(&fraction), "{side:?} {byte}: {fraction}");
                }
                let at = |v| [layout.x + 85.5, layout.side() * v, agent_proto::hot::SHOAL_Z];
                assert!(!intersects(&bed.planes, at(60.), at(80.), 0., 2.5, 1.5));
            }
        }
    }

    #[test]
    fn both_strands_bury_their_rocks_and_leave_the_full_launch_open() {
        for (env, side, byte) in [
            (Environment::Island, Side::North, 0),
            (Environment::Seafront, Side::South, 255),
        ] {
            let (layout, kit) = coast(4, env, side, byte);
            let batches = &kit.items;
            // The island leg adds the blocks round its sea stack.
            assert_eq!(batches.len(), 3 + usize::from(env == Environment::Island));
            assert_eq!(batches[0].hulls.len(), 16);
            assert_eq!(batches[1].hulls.len(), 14);
            assert_eq!(batches[2].hulls.len(), 7);
            for h in &batches[1].hulls[8..11] {
                for &[x, y, z] in h.faces.iter().flat_map(|f| &f.ring) {
                    assert!(x > layout.x + 105.1 && y * layout.side() > 80.);
                    assert!(z - layout.ground_height(x - layout.x, y) < 0.75);
                }
            }
            let mut tidal = 0;
            for h in batches.iter().flat_map(|batch| &batch.hulls) {
                let west = h.faces[0].ring[0][0] < layout.x + 88.;
                for &[x, y, z] in &h.faces[0].ring {
                    assert!(z < layout.ground_height(x - layout.x, y));
                }
                if h.faces[0].ring.iter().all(|p| p[2] < SEA_LEVEL)
                    && h.faces[1].ring.iter().any(|p| p[2] > SEA_LEVEL)
                {
                    tidal += 1;
                }
                for &[x, y, z] in h.faces.iter().flat_map(|f| &f.ring) {
                    let u = x - layout.x;
                    let v = y * layout.side();
                    assert!(if west { u < 88. } else { u > 105. && v > 66. });
                    assert!(v < COAST_BOUNDS[3]);
                    assert!(
                        h.planes
                            .iter()
                            .all(|&[a, b, c, d]| a * x + b * y + c * z <= d + 0.002)
                    );
                }
            }
            assert!(tidal >= 8);
            check_outcrop(&layout, &kit);
        }
    }

    fn check_outcrop(layout: &Layout, kit: &Kit) {
        use crate::director::terrain::Z_UNITS;
        use agent_proto::hot::SHOAL_Z;
        use pathfind::incursion::{blocks_walk, intersects, obscures_posts};

        let foot = |u, v| {
            let y = layout.side() * v;
            let z = (layout.ground_height(u, y) * Z_UNITS).round() / Z_UNITS;
            [layout.x + u, y, z]
        };
        let cover = foot(107.5, 85.);
        let peek = foot(105.5, 85.);
        let target = foot(106., 95.5);
        let rocks = || kit.items.iter().flat_map(|i| &i.hulls);
        assert!(target[2] < SEA_LEVEL);
        for i in 0..=4 {
            assert!(foot(105.5 + 0.5 * i as f32, 85.)[2] > SEA_LEVEL);
        }
        assert!(rocks().any(|h| obscures_posts(&h.planes, [cover, target])));
        assert!(rocks().all(|h| !blocks_walk(&h.planes, cover, peek)));
        assert!(rocks().all(|h| !obscures_posts(&h.planes, [peek, target])));

        // Sweep to the shoal with the outside wheels against each
        // edge of the launch. Include the buried parts of the stones.
        for u in [89.5, 96., 103.5] {
            let at = |v| [layout.x + u, layout.side() * v, SHOAL_Z];
            for batch in &kit.items {
                for (i, hull) in batch.hulls.iter().enumerate() {
                    assert!(
                        !intersects(&hull.planes, at(80.), at(96.), 0., 2.5, 1.5),
                        "{} hull {i} blocks the launch at {:?}",
                        batch.id,
                        at(80.)
                    );
                }
            }
        }
    }

    #[test]
    fn mainland_outcrop_shelters_a_dry_sidestep_beside_both_launches() {
        for side in [Side::North, Side::South] {
            let (layout, kit) = coast(2, Environment::Island, side, 128);
            check_outcrop(&layout, &kit);
        }
    }

    #[test]
    fn bluff_screens_a_vehicle_clear_of_the_grove_and_dune_on_both_banks() {
        use crate::director::terrain::Z_UNITS;
        use pathfind::incursion::{blocks_walk, intersects};

        for side in [Side::North, Side::South] {
            for (env, byte) in [
                (Environment::Island, 0),
                (Environment::Seafront, 128),
                (Environment::Island, 255),
            ] {
                let (layout, kit) = coast(2, env, side, byte);
                let foot = |u, v| {
                    let y = layout.side() * v;
                    let z = (layout.ground_height(u, y) * Z_UNITS).round() / Z_UNITS;
                    [layout.x + u, y, z]
                };
                let bluff = &kit.items[2].hulls;
                let park = foot(57.5, 16.);
                let bank = foot(57.5, 23.);
                // The main bed breaks a driver-height sightline. Leave room
                // to drive out and walk across the flat towards the beach.
                assert!(intersects(&bluff[0].planes, park, bank, 1.2, 0., 0.));
                for h in bluff {
                    let drive = |a, b| !intersects(&h.planes, a, b, 0., 2.5, 1.5);
                    assert!(drive(park, foot(85.5, 16.)));
                    assert!(!blocks_walk(&h.planes, foot(54., 17.5), foot(88., 17.5)));
                    for u in [85.5, 89.5, 96.] {
                        assert!(drive(foot(u, 0.), foot(u, 38.)));
                    }
                    // Same conservative canopy cylinder as scenery::seat_on.
                    for [x, y, z] in [foot(70., 20.), foot(79., 21.)] {
                        assert!(h.planes.iter().any(|&[a, b, c, d]| {
                            a * x + b * y + c * z + c.min(0.) * 12. > d + 4. * a.hypot(b)
                        }));
                    }
                }
            }
        }
    }

    #[test]
    fn tidal_fragments_have_small_offset_crowns_above_wide_buried_toes() {
        let ground = Ground {
            at: [0., 0.],
            size: [41, 41],
            step: 0.5,
            z: vec![Some(0.); 41 * 41],
        };
        let mut rng = Stream::new(518);
        for _ in 0..32 {
            let stone = fragment(&mut rng, &ground, [10., 10., 0.], 4., 1.5, "stone").unwrap();
            let span = |i: usize| {
                let ring = &stone.faces[i].ring;
                // loft reverses the toe for its outward winding.
                let a = ring[if i == 0 { 5 } else { 0 }];
                let b = ring[if i == 0 { 2 } else { 3 }];
                (b[0] - a[0]).hypot(b[1] - a[1])
            };
            assert!(span(1) < 0.4 * span(0));
            let banded = tidal_foot(stone.clone(), "wet");
            assert_eq!(stone.planes, banded.planes);
            assert_eq!(stone.faces.len(), banded.faces.len());
            for (i, (a, b)) in stone.faces.iter().zip(&banded.faces).enumerate() {
                assert_eq!(a.ring, b.ring);
                assert_eq!(
                    b.material,
                    if (2..8).contains(&i) { "wet" } else { "stone" }
                );
            }
            for &[x, y, z] in stone.faces.iter().flat_map(|f| &f.ring) {
                for &[a, b, c, d] in &stone.planes {
                    assert!(a * x + b * y + c * z <= d + 0.002);
                }
            }
        }
    }
}
