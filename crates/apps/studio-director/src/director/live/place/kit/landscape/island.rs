//! Studio briefs bfe84520e83a (plan), 6bdfd9ea182e (materials), articles
//! valley-landmarks, forerunner-architecture and forerunner-terrain only.
//! The eastern cantilever points back over the sheltered landing. The
//! natural headland opposite it stays taller, with sky between the two.

mod abutment;
mod cache;
mod camp;
mod crag;
mod signal;

use super::shorefront::fragment;
use super::{Ground, Kit, Layout, Patch, Stream, ledge, loft, shore_bed, site, templates};
use crate::director::live::place::ground;
use agent_proto::hot::{ISLAND_HALF, ISLAND_U, ISLAND_V, SEA_LEVEL};

const SHELL: &str = "starter/forerunner_wall";
const CORE: &str = "starter/forerunner_metal";
const EDGE: &str = "starter/forerunner_panel";
const FLOOR: &str = "starter/forerunner_floor";
const LIGHT: &str = "starter/forerunner_light";

fn deck(mut hull: site::Hull) -> site::Hull {
    for (face, plane) in hull.faces.iter_mut().zip(&hull.planes) {
        if plane[2] > 0.9 {
            face.material = FLOOR.into();
        }
    }
    hull
}

// Extrude a counterclockwise elevation across the slope. The small skew
// opens the mouth towards the beach and shows the soffit on the return.
fn cut<const N: usize>(
    at: [f32; 3],
    side: f32,
    material: &str,
    ends: [f32; 2],
    profile: [[f32; 2]; N],
) -> site::Hull {
    let mut rings = ends.map(|v| profile.map(|[u, z]| [u, side * (v + 0.19 * u), z]));
    if side > 0. {
        rings.reverse();
    }
    loft(at, rings, material)
}

fn lookout(at: [f32; 3], side: f32, reach: f32, stone: &str) -> Vec<site::Hull> {
    let tip = 3. - reach;
    let [bed, pier] = abutment::gallery(at, side, stone);
    let mut parts = vec![
        bed,
        pier,
        // Carry the floor out over the saddle. The glass sits back from
        // the bevel so the sky shows through between the angled piers.
        deck(cut(
            at,
            side,
            SHELL,
            [4.1, 11.9],
            [
                [tip, 11.],
                [tip + 2., 9.5],
                [16., 9.5],
                [18., 11.],
                [18., 11.4],
                [tip, 11.4],
            ],
        )),
        signal::beacon(at, side),
        // The middle pier separates the glazed console from the open
        // firing bay. Bury the edge of the pane inside the raked pier.
        cut(
            at,
            side,
            "starter/forerunner_glass",
            [4.62, 4.7],
            [[8.1, 11.4], [12., 11.4], [10., 14.], [6.75, 14.]],
        ),
        cut(
            at,
            side,
            "starter/forerunner_glass",
            [4.7, 11.5],
            [
                [tip + 1., 11.4],
                [tip + 1.1, 11.4],
                [tip + 2.1, 14.],
                [tip + 2., 14.],
            ],
        ),
        cut(
            at,
            side,
            EDGE,
            [4.1, 11.9],
            [
                [tip + 0.4, 14.],
                [17., 14.],
                [15.5, 15.3],
                [tip + 3., 15.3],
                [tip + 0.4, 14.4],
            ],
        ),
    ];
    for ends in [[4.25, 4.94], [11., 11.75]] {
        parts.push(cut(
            at,
            side,
            SHELL,
            ends,
            [
                [tip + 0.6, 11.4],
                [tip + 1.6, 11.4],
                [tip + 2.6, 14.],
                [tip + 1.6, 14.],
            ],
        ));
        parts.push(cut(
            at,
            side,
            EDGE,
            ends,
            [[7.6, 11.4], [8.6, 11.4], [7.2, 14.], [6.3, 14.]],
        ));
    }
    // A solid sill catches a forward step before the drop. Keep its top
    // below the downward shot to the dry lip of the landing.
    parts.push(cut(
        at,
        side,
        EDGE,
        [4.49, 4.58],
        [
            [tip + 1.1, 11.36],
            [8., 11.36],
            [7.85, 11.61],
            [tip + 1.25, 11.61],
        ],
    ));
    // One recessed guide light below both bays leaves a hull for the sill.
    parts.push(cut(
        at,
        side,
        LIGHT,
        [4.04, 4.14],
        [
            [tip + 1., 11.03],
            [15.6, 11.03],
            [15.42, 11.24],
            [tip + 1.18, 11.24],
        ],
    ));
    parts.extend(signal::console(at, side));
    // Leave the rear bay open as a second, sheltered firing position.
    parts.push(cut(
        at,
        side,
        EDGE,
        [11.4, 11.74],
        [
            [tip + 1., 11.38],
            [8., 11.38],
            [7.6, 11.86],
            [tip + 1.2, 11.86],
        ],
    ));
    parts
}

// The run and walking heights also set the cut of the stone bearings.
const LOWER: ([f32; 2], [f32; 2]) = ([1.5, 26.51], [2.5, 7.75]);
const UPPER: ([f32; 2], [f32; 2]) = ([11.89, 26.51], [11.4, 8.37]);

// Two flights share a sloping turn on the seaward side of the gallery.
// The lower one starts flush with the saddle and passes under the glazed
// cantilever. The upper one lands between the rear pier and the core.
fn access(at: [f32; 3], side: f32) -> (Vec<site::Hull>, [site::Hull; 4]) {
    let flight = |material: &str, span: [f32; 2], [a, b]: [f32; 2], z: [f32; 2], depth: f32| {
        let mut rings = span.map(|u| {
            let v = |y: f32| side * (y + 0.19 * u);
            [
                [u, v(a), z[0] - depth],
                [u, v(b), z[1] - depth],
                [u, v(b), z[1]],
                [u, v(a), z[0]],
            ]
        });
        if side < 0. {
            rings.reverse();
        }
        loft(at, rings, material)
    };
    let turn = |material: &str, span: [f32; 2], [a, b, c, d]: [f32; 4], depth: f32| {
        cut(
            at,
            side,
            material,
            span,
            [[a, b - depth], [c, d - depth], [c, d], [a, b]],
        )
    };
    // Let each sloped slab run slightly under the landing. At the outer
    // slots the two independently translated end planes can round apart.
    let (lower, lower_z) = LOWER;
    let (upper, upper_z) = UPPER;
    let landing = [26.5, 28.9];
    let structure = vec![
        deck(flight(SHELL, [3., 5.5], lower, lower_z, 0.6)),
        deck(flight(SHELL, [8.5, 11.], upper, upper_z, 0.6)),
        deck(turn(SHELL, landing, [3., 7.75, 5.5, 7.75], 0.6)),
        deck(turn(SHELL, landing, [5.5, 7.75, 8.5, 8.37], 0.6)),
        deck(turn(SHELL, landing, [8.5, 8.37, 11., 8.37], 0.6)),
        // The footing extends through the sand shelf below low water.
        // The top flares into both landings without reaching the deck.
        cut(
            at,
            side,
            SHELL,
            [26.15, 28.55],
            [[5.55, -1.6], [8.5, -1.6], [10.88, 7.9], [3.15, 7.25]],
        ),
        cut(
            at,
            side,
            CORE,
            [15.1, 17.],
            [[4., -1.6], [5.35, -1.6], [5.35, 4.93], [3.1, 4.93]],
        ),
        // Project the curbs beyond the fascia to keep the faces separate.
        flight(EDGE, [2.96, 3.22], lower, [2.89, 8.14], 0.68),
        flight(EDGE, [5.28, 5.54], lower, [2.89, 8.14], 0.68),
        flight(EDGE, [8.46, 8.72], upper, [11.79, 8.76], 0.68),
        flight(EDGE, [10.78, 11.04], upper, [11.79, 8.76], 0.68),
        turn(EDGE, [28.58, 28.94], [2.96, 8.14, 11.04, 8.76], 0.72),
        // Wrap the outside of each corner at its own landing height.
        // Step the sides out slightly where the returns overlap the rails.
        turn(EDGE, [26.49, 28.6], [2.94, 8.14, 3.24, 8.14], 0.68),
        turn(EDGE, [26.49, 28.6], [10.76, 8.76, 11.06, 8.76], 0.68),
        // The marker at the foot faces the driver. Continue its light
        // along the inner return to pick out the entrance from the turn.
        cut(
            at,
            side,
            CORE,
            [1.6, 3.1],
            [
                [5.25, 1.55],
                [6.4, 1.55],
                [6.25, 4.15],
                [5.75, 4.15],
                [5.25, 3.1],
            ],
        ),
        cut(
            at,
            side,
            LIGHT,
            [1.54, 1.62],
            [[5.86, 2.85], [6.12, 2.85], [6.05, 4.], [5.86, 4.]],
        ),
    ];
    // Keep the walk and both guards in one 16-hull instance. The
    // guide lights share the cache fittings' existing instance.
    let lights = [
        // A thin line across the inside of the guard joins the two
        // flights. Follow the guard's rake, clear of the landing.
        turn(LIGHT, [28.53, 28.62], [3.75, 8.11, 10.25, 8.61], 0.075),
        flight(LIGHT, [8.52, 8.68], upper, [11.82, 8.79], 0.05),
        // The beach fascia faces away from the turn. Pick out just
        // the opening at the top of the ramp, under the rear eave.
        cut(
            at,
            side,
            LIGHT,
            [11.6, 11.96],
            [[8.6, 13.84], [10.9, 13.84], [11.1, 14.02], [8.4, 14.02]],
        ),
        // Continue the guide lights under the roof, above the rifle bay.
        // Keep the bottom face exposed so the fixture lights the floor.
        cut(
            at,
            side,
            LIGHT,
            [9.9, 10.3],
            [[5.55, 13.94], [7.45, 13.94], [7.55, 14.02], [5.45, 14.02]],
        ),
    ];
    (structure, lights)
}

pub(super) fn dress(layout: &Layout, kit: &mut Kit, patches: &[Patch]) -> Result<(), String> {
    let side = layout.side();
    let centre = [layout.x + ISLAND_U, side * ISLAND_V, 0.];
    let shape = layout.design.shape.ok_or("island needs a terrain shape")?;
    // Read the quantized island patches alone, over the island's whole
    // span. The empty sea between here and the mainland needs neither a
    // raster nor extrapolated heights.
    let ([west, east], far) = ground::island_extent(shape);
    let near = ISLAND_V - ISLAND_HALF;
    let size = [(2. * (east - west)) as usize + 1, (2. * (far - near)) as usize + 1];
    let mut ground = Ground {
        at: [centre[0] + west, if side > 0. { near } else { -far }],
        size,
        step: 0.5,
        z: vec![None; size[0] * size[1]],
    };
    for p in patches {
        let [x, y] = std::array::from_fn(|i| (p.at[i] * 32 - ground.at[i] as i32) * 2);
        if x < 0 || y < 0 || x + 64 >= size[0] as i32 || y + 64 >= size[1] as i32 {
            continue;
        }
        for j in 0..=64 {
            for i in 0..=64 {
                ground.z[(y as usize + j) * size[0] + x as usize + i] = Some(p.z(i, j));
            }
        }
    }
    let relief = f32::from(shape[4]) / 255.;
    let cut = f32::from(shape[5]) / 255.;
    let mut rng = Stream::new(u32::from_le_bytes([shape[4], shape[5], shape[6], shape[7]]));
    let roles = templates::roles_for("incursion");
    let warm = roles.resolve("role:cliff.rock")?;
    let wet = roles.resolve("role:ground.rock")?;
    let anchor = |u: f32, v: f32| {
        let x = centre[0] + u;
        let y = centre[1] + side * v;
        ground
            .sample(x, y)
            .map(|z| [x, y, z])
            .ok_or("missing island outcrop footing")
    };
    // The highest stone stands behind the western tooth. Split beds walk
    // down its near face to a broken reef. A separate low run curls round
    // the eastern sand hook, leaving both flat equipment sites untouched.
    let mut hulls = Vec::new();
    for (u, v, span, rise, dip) in [
        (-17., 13. + 2. * cut, 6., 6. + 2. * relief, 0.21),
        (-20., 9., 6.7, 5., -0.13),
    ] {
        hulls.push(crag::bed(
            &mut rng, &ground, anchor(u, v)?, span, rise, dip, &warm,
        )?);
    }
    for (u, v, span, rise, mat) in [
        (-13., 9., 5., 3.6, &warm),
        (-10., 6., 3.2, 3. + cut, &warm),
        (-21., 3., 5., 2.8, &warm),
        (-25., -1., 4.5, 2.1, &warm),
        (-22., -3., 3.4, 1.1, &wet),
        (-19., -8., 2.5, 1.2, &warm),
        (-17., -9., 1.6, 0.6, &wet),
        // Leave a footpath beside the battered lookout wall (u = 18).
        // A ledge can lean inward by another 0.87 * 0.16 of its span.
        (23.5, 11., 3.6, 3.3, &warm),
        (22.5, 7.5, 3.1, 1.6, &warm),
        (20., -8. - 4. * cut, 4.1, 2.7, &warm),
        (18., -12. - 4. * cut, 3., 1.7, &warm),
        (17., -14. - 4. * cut, 2.5, 0.8, &wet),
        (14., -19. - 4. * cut, 2., 0.9, &wet),
    ] {
        // The lower eastern hook still breaks the skyline from the sea.
        // Taper its crest like the western tooth, keeping the broad shelf
        // only at the foot of the taller western outcrop. Both cuts use
        // the same eleven draws, preserving the downstream cover.
        let bed = if rise >= 3. || (u > 0. && rise > 2.1) {
            ledge
        } else if rise > 2.1 {
            shore_bed
        } else {
            fragment
        };
        hulls.push(bed(&mut rng, &ground, anchor(u, v)?, span, rise, mat)?);
    }
    // Two staggered shoulders for a dismount. A player can step inwards
    // around either bed to challenge the patrol along the open drive.
    let cover =
        |rng: &mut Stream, u, v, rise| shore_bed(rng, &ground, anchor(u, v)?, 2.2, rise, &warm);
    hulls.push(cover(&mut rng, -7.5, -10.5, 1.)?);
    kit.items.push(site::Instance {
        id: format!("{}.island_reef:0", kit.prefix),
        hulls,
    });
    let mut wash = vec![cover(&mut rng, 6.75, -13.5, 1.15)?];
    for (u, v, span, rise) in [
        (-9.3, -11.2, 1.25, 0.67),
        (-6.1, -11.6, 0.84, 0.37),
        (8.65, -12.7, 1.52, 0.78),
        (9.5, -13.8, 0.83, 0.32),
    ] {
        wash.push(fragment(
            &mut rng,
            &ground,
            anchor(u, v)?,
            span,
            rise,
            &warm,
        )?);
    }

    let worn = |rng: &mut Stream, u, v, span, rise| {
        let at = anchor(u, v)?;
        let mat = if at[2] > SEA_LEVEL + 0.15 {
            &warm
        } else {
            &wet
        };
        fragment(rng, &ground, at, span, rise, mat)
    };
    // Find each group's waterline on the quantized island. In particular
    // the eastern sand hook can advance by ten units between designs.
    let mut tide = |u, pieces: &[[f32; 4]]| -> Result<(), String> {
        let mut v = -ISLAND_HALF;
        while v < -5. && anchor(u, v)?[2] <= SEA_LEVEL {
            v += 0.5;
        }
        for &[du, dv, span, rise] in pieces {
            let y = (v + dv).max(span + 0.1 - ISLAND_HALF);
            wash.push(worn(&mut rng, u + du, y, span, rise)?);
        }
        Ok(())
    };
    tide(
        -24.,
        &[
            [-1.4, 0.6, 2.55, 1.08],
            [0.5, -0.84, 1.53, 0.61],
            [2.4, -1.1, 0.83, 0.39],
        ],
    )?;
    tide(-15., &[[-0.8, 0.85, 2.24, 0.98], [1.1, -0.35, 1.12, 0.48]])?;
    tide(
        -9.5,
        &[
            [-0.7, 1., 2.08, 0.89],
            [0.6, -0.55, 1.16, 0.47],
            [2., 0.16, 0.62, 0.25],
        ],
    )?;
    tide(
        12.5,
        &[
            [0., 0.64, 2.35, 1.06],
            [-1.65, -0.35, 1.42, 0.62],
            [-2.4, -1.5, 0.86, 0.32],
        ],
    )?;
    kit.items.push(site::Instance {
        id: format!("{}.island_reef:1", kit.prefix),
        hulls: wash,
    });
    // Let one long bed break down into the wash. Opposite it, split
    // the lower hook into a dry root and a detached tongue. Leave the
    // oblique return to the mainland open, including the buried toes.
    let mut lip = Vec::new();
    for (u, v, span, rise) in [
        (-7.55, -22.6, 2.28, 0.71 + 0.16 * relief),
        (-5.95, -24.3, 1.25, 0.45),
        (-5.07, -23.95, 0.53, 0.20),
        (-5.63, -26.12, 0.64, 0.26),
        (-6.25, -28.85, 1.28, 0.42),
        (-5.15, -29.22, 0.63, 0.25),
        (8.95, -20.2 - cut, 2.26, 0.57),
        (7.53, -20.47 - cut, 1.32, 0.42),
        (6.3, -19.7 - cut, 0.64, 0.20),
        (7.2, -25.6, 1.89, 0.64),
        (5.86, -25.85, 1.19, 0.42),
        (5.1, -26.75, 0.81, 0.24),
        (4.7, -27.77, 0.52, 0.20),
        (4.65, -29.45, 0.46, 0.19),
    ] {
        lip.push(worn(&mut rng, u, v, span, rise)?);
    }
    kit.items.push(site::Instance {
        id: format!("{}.island_reef:2", kit.prefix),
        hulls: lip,
    });
    kit.items.push(site::Instance {
        id: format!("{}.island_lookout:0", kit.prefix),
        hulls: lookout(centre, side, 4. * cut, &warm),
    });
    let (structure, lights) = access(centre, side);
    kit.items.push(site::Instance {
        id: format!("{}.island_access:0", kit.prefix),
        hulls: structure,
    });
    let mut fittings = cache::fittings(centre, side);
    fittings.extend(lights);
    // Pack the two bearings alongside the lights to keep the six batches.
    fittings.extend(abutment::stone(&ground, centre, side, &warm)?);
    kit.items.push(site::Instance {
        id: format!("{}.island_cache:0", kit.prefix),
        hulls: fittings,
    });
    // A larger island's extra ground: its own stream, so the landing kit
    // above is the same on every size.
    let [cover, stone, scatter] = camp::dress(shape, &ground, &anchor, [&warm, &wet])?;
    for (name, hulls) in [("island_camp", cover), ("island_ridge", stone), ("island_scatter", scatter)] {
        if !hulls.is_empty() {
            kit.items.push(site::Instance { id: format!("{}.{name}:0", kit.prefix), hulls });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Design, Environment, Kind, Side};

    #[test]
    fn switchback_turn_guards_both_ends_and_walks_both_ways() {
        use pathfind::incursion::blocks_walk;
        for side in [-1., 1.] {
            let (rails, _) = access([480. + ISLAND_U, side * ISLAND_V, 0.], side);
            let path = agent_proto::hot::lookout_path(480., side);
            let blocked = |a, b| rails.iter().any(|h| blocks_walk(&h.planes, a, b));
            for pair in path[3..=8].windows(2) {
                assert!(!blocked(pair[0], pair[1]) && !blocked(pair[1], pair[0]));
            }
            // Continue straight across the turn instead of following the
            // next flight. Only the side returns can catch these steps.
            for (p, dx) in [(path[4], -1.6), (path[7], 1.6)] {
                for dv in [-0.3, 0., 0.3] {
                    let a = [p[0], p[1] + side * dv, p[2]];
                    let b = [a[0] + dx, a[1] + side * 0.19 * dx, a[2]];
                    assert!(!blocked(a, a) && blocked(a, b), "open turn {a:?} -> {b:?}");
                }
            }
        }
    }

    #[test]
    fn four_dressed_islands_fit_the_published_region() {
        use crate::director::live::{creative::Counts, place};
        let opening = place::canyon().unwrap();
        let mut counts = Counts::default().including(&opening).unwrap();
        // Keep every gate in the accounting and choose a full roof and
        // a high relief shore on both banks before the terminal slot.
        for index in 1..=place::MAX_INDEX {
            let design = Design {
                kind: Kind::Shore,
                environment: Some(Environment::Island),
                side: if index % 2 == 0 {
                    Side::South
                } else {
                    Side::North
                },
                // Four small islands (byte 3 low) fill the same 16 spare
                // patches that one large island may take.
                shape: Some([255, 255, 255, 0, 255, 255, 255, 255]),
                ..Design::default()
            };
            let destination = place::build(index, &design).unwrap();
            counts = counts.including(&destination).unwrap();
            for wall in destination.instances.iter().filter(|i| i.id.contains(".wall:")) {
                for face in wall.hulls.iter().flat_map(|h| &h.faces) {
                    assert_ne!(face.material, "starter/covenant_rock");
                }
            }
            assert!(
                destination
                    .instances
                    .iter()
                    .all(|i| i.hulls.len() <= site::MAX_HULLS)
            );
        }
    }

    #[test]
    fn both_island_landings_clear_the_reef_and_lookout() {
        for (side, byte) in [Side::North, Side::South]
            .into_iter()
            .flat_map(|side| [0, 128, 255].map(|byte| (side, byte)))
        {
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
            // Six batches on the 64 wu island; a larger one adds the camp
            // cover and the ridge and beach stone, and
            let larger = crate::director::live::place::ground::island_sides([byte; 8]) > 2;
            // Cover clusters on its plain come as one more batch when any fit.
            let extra = kit.items.len() - 6;
            assert!(if larger { (2..=3).contains(&extra) } else { extra == 0 }, "{extra}");
            assert!(kit.items.iter().all(|i| i.hulls.len() <= site::MAX_HULLS));
            let cx = layout.x + ISLAND_U;
            let point = |u: f32, v: f32| [cx + u, layout.side() * (ISLAND_V + v), 2.5];
            let bank = Environment::Island.offset() * layout.side() as i32;
            let posts = pathfind::incursion::beach_posts(layout.index as u8, bank).unwrap();
            for h in kit.items.iter().flat_map(|i| &i.hulls) {
                for &[x, y, z] in h.faces.iter().flat_map(|f| &f.ring) {
                    assert!(
                        h.planes
                            .iter()
                            .all(|&[a, b, c, d]| a * x + b * y + c * z <= d + 0.002)
                    );
                }
                // Sweep the saddle under the lookout and the turning area
                // between the two equipment pads at Warthog clearance.
                for (from, to, radius) in [
                    (point(0., -8.), point(0., 11.), 1.5),
                    (point(0., -4.), point(0., -4.), 5.),
                    (point(-12., -4.), point(-12., -4.), 2.),
                    (point(12., -4.), point(12., -4.), 2.),
                ] {
                    assert!(!pathfind::incursion::intersects(
                        &h.planes, from, to, 0., 2.5, radius
                    ));
                }
                // Both sentries and their alternate posts can watch the
                // driver round the dismount cover on either bank.
                for post in posts {
                    assert!(!pathfind::incursion::obscures_posts(
                        &h.planes,
                        [post, point(0., -11.)]
                    ));
                }
            }
            // Project the whole reef, including buried toes. A crest
            // clear of the concrete can still bury the foot of the wall.
            // The building is the lookout, its access and the cache; a larger
            // island's extras follow them, well beyond the reef.
            let (reef, rest) = kit.items.split_at(3);
            let building = &rest[..3];
            for rock in reef.iter().flat_map(|i| &i.hulls) {
                let separated = (0..2).any(|axis| {
                    let extent = |h: &site::Hull| {
                        h.faces
                            .iter()
                            .flat_map(|f| &f.ring)
                            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                                (lo.min(p[axis]), hi.max(p[axis]))
                            })
                    };
                    let (lo, hi) = extent(rock);
                    building.iter().flat_map(|i| &i.hulls).all(|part| {
                        let (a, b) = extent(part);
                        hi + 1.1 <= a || b + 1.1 <= lo
                    })
                });
                assert!(
                    separated,
                    "no walking clearance at {:?}",
                    rock.faces[0].ring
                );
            }
            check_landing(&layout, reef, posts);
            check_gallery(&layout, &kit);
        }
    }

    fn check_landing(layout: &Layout, reef: &[site::Instance], posts: [[f32; 3]; 4]) {
        use pathfind::incursion::{blocks_walk, obscures_posts};
        let cx = layout.x + ISLAND_U;
        let rocks = || reef.iter().flat_map(|i| &i.hulls);
        // The broadest stone on the eastern approach should end in a
        // narrow crown even when viewed straight along the wheel track.
        let width = |face: &site::Face| {
            let (lo, hi) = face.ring.iter().fold(
                (f32::INFINITY, f32::NEG_INFINITY),
                |(lo, hi), p| (lo.min(p[0]), hi.max(p[0])),
            );
            hi - lo
        };
        let hook = rocks()
            .filter(|rock| {
                rock.faces[0].ring.iter().all(|p| p[0] > cx && p[1].abs() < ISLAND_V)
            })
            .max_by(|a, b| width(&a.faces[0]).total_cmp(&width(&b.faces[0])))
            .expect("missing eastern hook");
        let base = width(&hook.faces[0]);
        assert!(base > 7. && width(&hook.faces[1]) < 0.4 * base);
        let mut tidal = [0; 2];
        for rock in rocks() {
            let toe = &rock.faces[0].ring;
            for &[x, y, z] in toe {
                assert!(z < layout.ground_height(x - layout.x, y));
            }
            if toe.iter().all(|p| p[2] < SEA_LEVEL)
                && rock.faces[1].ring.iter().any(|p| p[2] > SEA_LEVEL)
            {
                tidal[usize::from(toe[0][0] > cx)] += 1;
            }
            // Keep the entire drive and both native sectors clear, even
            // below grade where the collision footprint is widest.
            for &[x, y, _] in rock.faces.iter().flat_map(|f| &f.ring) {
                let v = layout.side() * y - ISLAND_V;
                assert!((x - cx).abs() > 4.);
                assert!((x - cx).abs() > 5.5 || !(-5.5..=-1.).contains(&v));
            }
        }
        assert!(tidal.iter().all(|&n| n >= 1), "dry flank {tidal:?}");

        // The small ends must actually emerge from the sea, not just
        // bury a toe below sea level under dry sand farther inland.
        let mut shallows = [false; 2];
        for rock in &reef[2].hulls {
            for &[x, y, z] in &rock.faces[1].ring {
                let floor = layout.ground_height(x - layout.x, y);
                assert!(z - floor < 1.1);
                if floor < SEA_LEVEL && z > SEA_LEVEL {
                    shallows[usize::from(x > cx)] = true;
                }
            }
        }
        assert_eq!(shallows, [true; 2]);

        // A dismount behind each shoulder can break contact, then step
        // out towards the drive and sight the corresponding sentry.
        for (guard, u, v) in [(posts[0], -8.75, -13.5), (posts[1], 7.5, -16.5)] {
            let foot = |x: f32| {
                let y = layout.side() * (ISLAND_V + v);
                [cx + x, y, layout.ground_height(ISLAND_U + x, y)]
            };
            let cover = foot(u);
            let peek = foot(u.signum() * 3.);
            assert!(rocks().any(|h| obscures_posts(&h.planes, [guard, cover])));
            assert!(rocks().all(|h| !blocks_walk(&h.planes, cover, peek)));
            assert!(rocks().all(|h| !obscures_posts(&h.planes, [guard, peek])));
        }
    }

    fn check_gallery(layout: &Layout, kit: &Kit) {
        use pathfind::incursion::{blocks_walk, intersects, obscures_posts};
        let aisle = agent_proto::hot::lookout_path(layout.x, layout.side());
        let hulls = || kit.items.iter().flat_map(|i| &i.hulls);
        // See the turn from either approach, and the lintel from the
        // upper bend. Stop each ray in the lens, before its backing.
        for (index, v, z) in [(3, 28.55, 8.11), (8, 28.55, 8.53), (8, 11.94, 13.91)] {
            let mut eye = aisle[index];
            eye[2] += pathfind::incursion::EYE_HEIGHT;
            let u = eye[0] - (layout.x + ISLAND_U);
            let lens = [eye[0], layout.side() * (ISLAND_V + v + 0.19 * u), z];
            let mut hits = hulls().filter(|h| intersects(&h.planes, eye, lens, 0., 0., 0.));
            let lamp = hits.next().expect("missing switchback guide light");
            assert!(lamp.faces.iter().all(|f| f.material == LIGHT));
            assert!(
                hits.next().is_none(),
                "obstructed light {eye:?} -> {lens:?}"
            );
        }
        // From the console the entire line back to the launch must pass
        // through a single pane, above the sight and between the piers.
        let mut eye = aisle[10];
        eye[2] += pathfind::incursion::EYE_HEIGHT;
        let beach = [
            layout.x + 96.,
            layout.side() * agent_proto::hot::COAST_BOUNDS[3],
            0.,
        ];
        let through: Vec<_> = hulls()
            .filter(|h| intersects(&h.planes, eye, beach, 0., 0., 0.))
            .collect();
        assert_eq!(through.len(), 1);
        assert!(
            through[0]
                .faces
                .iter()
                .all(|face| face.material == "starter/forerunner_glass")
        );
        // A straight walk from the cache reaches a supported firing
        // position. The sill blocks the next step before the drop.
        let bay = aisle[12];
        let cx = layout.x + ISLAND_U;
        let front = |v| [cx + 6., layout.side() * (ISLAND_V + v + 0.19 * 6.), bay[2]];
        let post = front(5.17);
        assert!(hulls().all(|h| !blocks_walk(&h.planes, bay, post)));
        assert!(hulls().any(|h| blocks_walk(&h.planes, post, front(4.1))));
        for dx in [-0.55, 0.55] {
            for dy in [-0.55, 0.55] {
                let foot = [post[0] + dx, post[1] + dy, post[2]];
                assert!(hulls().any(|h| intersects(&h.planes, foot, foot, -0.02, 0.02, 0.)));
            }
        }
        let sight = [post[0], post[1], post[2] + pathfind::incursion::EYE_HEIGHT];
        let landing = [-11.5, -15., -24., -ISLAND_HALF].map(|v| {
            let y = layout.side() * (ISLAND_V + v);
            [
                cx,
                y,
                layout.ground_height(ISLAND_U, y) + pathfind::incursion::EYE_HEIGHT,
            ]
        });
        for target in landing.into_iter().chain([beach]) {
            assert!(
                hulls().all(|h| !intersects(&h.planes, sight, target, 0., 0., 0.)),
                "obstructed firing bay {sight:?} -> {target:?}"
            );
        }
        // The rear parapet shields a standing player from the return
        // ramp. A sidestep onto the entrance aisle must clear the line
        // of fire, without walking through a pier or shooting through glass.
        let under_lamp = [bay[0], bay[1], bay[2] + 0.1];
        let ceiling = [bay[0], bay[1], 13.98];
        let above: Vec<_> = hulls()
            .filter(|h| intersects(&h.planes, under_lamp, ceiling, 0., 0., 0.))
            .collect();
        assert_eq!(above.len(), 1);
        assert!(above[0].faces.iter().all(|face| face.material == LIGHT));
        let peek = [aisle[9][0], bay[1], bay[2]];
        assert!(hulls().all(|h| !blocks_walk(&h.planes, bay, peek)));
        let midpoint = std::array::from_fn(|i| (aisle[8][i] + aisle[9][i]) * 0.5);
        for ramp in [aisle[8], midpoint] {
            assert!(hulls().any(|h| obscures_posts(&h.planes, [ramp, bay])));
            assert!(hulls().all(|h| !obscures_posts(&h.planes, [peek, ramp])));
        }
        for segment in aisle.windows(2) {
            let [a, b] = [segment[0], segment[1]];
            let len = (b[0] - a[0]).hypot(b[1] - a[1]);
            assert!((b[2] - a[2]).abs() <= len * 15f32.to_radians().tan());
            for h in hulls() {
                assert!(
                    !blocks_walk(&h.planes, a, b) && !blocks_walk(&h.planes, b, a),
                    "obstructed gallery approach {segment:?} at {:?}",
                    h.faces[0].ring
                );
            }
            let n = (len * 4.).ceil() as usize;
            for i in 0..=n {
                let p = std::array::from_fn(|j| a[j] + (b[j] - a[j]) * i as f32 / n as f32);
                let z = layout.ground_height(p[0] - layout.x, p[1]);
                assert!(z <= p[2] + 0.02, "buried flight at {p:?}");
                assert!(
                    z >= p[2] - 0.02
                        || hulls().any(|h| intersects(&h.planes, p, p, -0.02, 0.04, 0.)),
                    "unsupported walk at {p:?}"
                );
            }
        }
    }
}
