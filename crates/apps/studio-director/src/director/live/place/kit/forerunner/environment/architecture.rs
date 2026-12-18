//! Ick brief 80e7eae959ca (valley-landmarks, forerunner-terrain,
//! forerunner-buried-works, articles only). The gallery bears down into
//! the river. The island narrows towards the sky. Both leave the flight
//! open through the entrance and the centre of the structure.
use super::super::blade;
use super::{Kit, MASS, PANEL, SLOT, Section};

pub(super) mod temple;

pub(super) const TRIM: &str = "starter/forerunner_trim";
pub(super) const LIGHT: &str = "starter/forerunner_light";
pub(super) const GLASS: &str = "starter/forerunner_glass";

// Model 7046b6de02e5, material f71a6b8f5188. The lower room sits just
// above the river. Angle the reveal down to the water between the piers.
pub(super) fn river_window(room: &mut Section, s: f32, top: f32) {
    let span = [-6.65, 3.24];
    for range in [[-9.5, span[0]], [span[1], 9.5]] {
        room.bevel(PANEL, range, s, [4.85, 5.5], [-0.45, top - 0.3], 0.25);
    }
    room.cut(
        MASS,
        span,
        s,
        &[[4.68, -0.45], [5.5, -0.45], [5.5, 0.27], [4.68, 0.48]],
    );
    room.cut(
        SLOT,
        span,
        s,
        &[[4.53, 0.41], [5.19, 0.24], [5.19, 0.36], [4.53, 0.54]],
    );
    room.cut(
        PANEL,
        span,
        s,
        &[
            [4.6, 2.52],
            [5.08, 2.06],
            [5.5, 2.06],
            [5.5, top - 0.3],
            [4.6, top - 0.3],
        ],
    );
    room.cut(
        GLASS,
        span,
        s,
        &[[5.25, 0.31], [5.35, 0.31], [5.21, 2.08], [5.11, 2.08]],
    );
    for (a, rake) in [(-5.4, 0.41), (1.72, -0.41)] {
        blade(
            room,
            TRIM,
            [a, a + 0.29],
            [rake; 2],
            s,
            &[[4.77, 0.26], [5.42, 0.26], [5.19, 2.41], [4.77, 2.41]],
        );
    }
}

/// A deep reveal around the incoming ramp. The bright edge is recessed
/// between a dark inner frame and the ledge projecting past the cheeks.
fn gateway(frame: &mut Section, s: f32, top: f32, recess: f32) {
    for edge in [-s, s] {
        // Cut back the two inner cheeks together, keeping the outer
        // silhouette and the bearing beneath the lintel in place.
        frame.cut(
            PANEL,
            [-12.55, -11.12],
            edge,
            &[
                [2.85 + recess, top - 0.38],
                [4.6, top - 0.38],
                [5.4, top + 4.65],
                [2.8 + recess, top + 4.65],
                [1.65 + recess, top + 3.2],
            ],
        );
        frame.cut(
            TRIM,
            [-12.8, -12.48],
            edge,
            &[
                [2.93 + recess, top + 0.09],
                [3.42 + recess, top + 0.09],
                [2.27 + recess, top + 3.45],
                [1.93 + recess, top + 3.23],
            ],
        );
    }
    frame.bevel(
        SLOT,
        [-12.62, -10.6],
        s,
        [-3.35, 3.35],
        [top + 3.15, top + 4.55],
        0.45,
    );
    frame.cut(
        TRIM,
        [-13.12, -11.45],
        s,
        &[
            [-2.7, top + 3.53],
            [2.7, top + 3.53],
            [3.85, top + 4.69],
            [2.85, top + 4.99],
            [-2.85, top + 4.99],
            [-3.85, top + 4.69],
        ],
    );
    frame.bevel(
        LIGHT,
        [-12.71, -12.53],
        s,
        [-1.56, 1.56],
        [top + 3.26, top + 3.42],
        0.05,
    );
}

pub(super) fn vault(kit: &mut Kit, [x, y, top]: [f32; 3], h: f32, span: f32) {
    let s = y.signum();
    let mut roof = Section::default();
    gateway(&mut roof, s, top, 0.);
    // Opposed spans cast different shadows. Leave an open cut over the
    // controls, including at the narrowest draw.
    let slot = 1.25 + 0.85 * span;
    for (range, high) in [([-12.25, -slot], h + 3.1), ([slot, 8.4], h + 4.65)] {
        roof.cut(
            MASS,
            range,
            s,
            &[
                [-8.35, h + 1.9],
                [-4.5, h],
                [4.65, h],
                [7.6, h + 1.65],
                [7.6, high],
                [2.65, high + 1.2],
                [-6.4, high],
            ],
        );
        roof.cut(
            TRIM,
            range,
            s,
            &[
                [-8.54, h + 1.78],
                [-5.4, h + 0.2],
                [-5.4, h + 0.64],
                [-8.16, h + 2.24],
            ],
        );
        for edge in [-s, s] {
            roof.cut(
                PANEL,
                range,
                edge,
                &[
                    [2.8, h - 0.47],
                    [3.7, h - 0.47],
                    [4.25, h + 0.19],
                    [2.45, h + 0.19],
                ],
            );
        }
    }
    // Ground the water edge in two massive, unequally tall ribs. The
    // exposed upper plane continues down below the cut bank.
    for (a, high) in [(-11.8, h + 5.3), (4.8, h + 8.6 + span * 3.)] {
        blade(
            &mut roof,
            PANEL,
            [a, a + 3.4],
            [0.09, -0.02],
            s,
            &[
                [4.85, -3.4],
                [8.6, -3.4],
                [7.6, high - 3.],
                [5.45, high],
                [3.85, high],
            ],
        );
        blade(
            &mut roof,
            SLOT,
            [a - 0.23, a + 0.16],
            [0.09, 0.09],
            s,
            &[[5.13, -2.], [6.8, -2.], [5.3, high - 1.], [4.66, high - 1.]],
        );
    }
    // Three inclined shoulders break the long road elevation without
    // taking any width out of the service walk below the overhang.
    for a in [-11.6, -3.6, 5.45] {
        roof.cut(
            PANEL,
            [a, a + 1.42],
            s,
            &[
                [-5.15, top - 0.65],
                [-4.67, top - 0.65],
                [-5.95, h + 2.85],
                [-8.25, h + 2.85],
                [-8.25, h + 1.2],
            ],
        );
        roof.cut(
            TRIM,
            [a + 0.35, a + 1.07],
            s,
            &[
                [-5.57, top - 0.14],
                [-5.12, top - 0.14],
                [-8.03, h + 1.82],
                [-8.49, h + 1.34],
            ],
        );
    }
    roof.place(kit, "vault", [x, y, 0.], 0.);
}

pub(super) fn relay(kit: &mut Kit, [x, y, top]: [f32; 3], relief: f32, span: f32) {
    let s = y.signum();
    let mut crown = Section::default();
    gateway(&mut crown, s, top, temple::RECESS);
    for (edge, h) in [(-s, 18. + 6. * relief), (s, 28. + 9. * span)] {
        // The tall fork is wider at the buried foot in both axes. The
        // narrow return face is set inside the dark rebate on its nose.
        blade(
            &mut crown,
            MASS,
            [-11.7, -4.1],
            [0.125, -0.042],
            edge,
            &[
                [3.55, -2.],
                [6.62, -2.],
                [6.62, h - 7.],
                [3.85, h],
                [2.62, h],
                [2.62, 10.],
            ],
        );
        blade(
            &mut crown,
            SLOT,
            [-12.05, -11.55],
            [0.125; 2],
            edge,
            &[
                [3.43, top + 3.8],
                [5.52, top + 3.8],
                [3.74, h - 0.7],
                [3.02, h - 0.7],
            ],
        );
        blade(
            &mut crown,
            TRIM,
            [-12.29, -11.97],
            [0.125; 2],
            edge,
            &[
                [3.82, top + 4.2],
                [4.6, top + 4.2],
                [3.61, h - 1.4],
                [3.38, h - 1.4],
            ],
        );
        // Outboard shoulder tapers across the exposed long wall. Its
        // buried shoe stops short of both the service path and bridge.
        blade(
            &mut crown,
            PANEL,
            [-11.95, -4.35],
            [0.148, -0.052],
            edge,
            &[
                [5.87, -2.25],
                [7.16, -2.25],
                [7.16, top + 0.2],
                [5.89, h - 6.],
            ],
        );
        blade(
            &mut crown,
            TRIM,
            [-10.45, -9.65],
            [0.148; 2],
            edge,
            &[
                [6.99, -1.],
                [7.29, -1.],
                [7.29, top + 0.3],
                [6.6, top + 1.8],
                [6.26, top + 1.8],
            ],
        );
    }
    // A shorter, inset collar carries the entrance while preserving the
    // fork of sky behind it. The paired ribs lead the eye into the nave.
    temple::throat(&mut crown, s, top);
    crown.bevel(
        PANEL,
        [-11.5, -8.45],
        s,
        [-4.2, 4.2],
        [top + 4.25, top + 6.25],
        0.84,
    );
    for edge in [-s, s] {
        crown.cut(
            TRIM,
            [-11.68, -4.9],
            edge,
            &[
                [2.02, top + 3.65],
                [3.08, top + 3.65],
                [3.08, top + 4.72],
                [1.55, top + 4.72],
            ],
        );
    }
    crown.place(kit, "relay", [x, y, 0.], 0.);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Design, Environment, Layout, Side};
    use pathfind::incursion::{blocks_walk, intersects, obscures_posts, profile};

    #[test]
    fn coastal_gateway_clears_the_native_turret_and_its_view_down_the_ramp() {
        use pathfind::incursion::{RAMP_START, defenders, posts, quads};

        for side in [Side::North, Side::South] {
            for (env, index, shape) in [
                (Environment::Island, 1, [74, 75, 43, 130, 149, 142, 32, 36]),
                (Environment::Seafront, 3, [0; 8]),
                (Environment::Island, 4, [255; 8]),
            ] {
                let layout = Layout::destination(
                    index,
                    Design {
                        side,
                        environment: Some(env),
                        shape: Some(shape),
                        ..Default::default()
                    },
                );
                let mut kit = Kit {
                    origin: [0.; 3],
                    prefix: "battery".into(),
                    items: vec![],
                };
                layout.station(&mut kit, env).unwrap();
                let offset = layout.side() as i32 * env.offset();
                let [watch, landing] = posts(&quads(index as u8, offset).unwrap());
                // Native slot zero is the crew. Slot ten is the fourth
                // landing guard in every formation, one unit past the crest.
                let guard = defenders(landing)[RAMP_START + 2];
                for bank in [layout.side(), -layout.side()] {
                    let [x, y, z] = guard;
                    let bay = [x, y + bank * 1.46, z];
                    for item in &kit.items {
                        for hull in &item.hulls {
                            // Match native/bastion.rs::battery exactly.
                            // Its plane expansion includes the sloped trim.
                            assert!(
                                hull.planes.iter().any(|&[a, b, c, d]| {
                                    a * x + b * bay[1] + c * (z + 0.12) + c.min(0.) * 1.65
                                        > d + 0.82 * a.hypot(b)
                                }),
                                "{} obstructs the turret at {bay:?}",
                                item.id
                            );
                            assert!(!blocks_walk(&hull.planes, guard, bay));
                            assert!(!obscures_posts(&hull.planes, [bay, watch]));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn both_gateways_leave_the_axis_and_a_cut_of_sky_open() {
        for env in [Environment::Gorge, Environment::Island] {
            for side in [Side::North, Side::South] {
                for (span, relief) in [(0, 0), (0, 255), (255, 0), (255, 255)] {
                    let mut shape = [span; 8];
                    shape[4] = relief;
                    let layout = Layout::destination(
                        1,
                        Design {
                            side,
                            environment: Some(env),
                            shape: Some(shape),
                            ..Default::default()
                        },
                    );
                    let mut kit = Kit {
                        origin: [0.; 3],
                        prefix: "landing".into(),
                        items: vec![],
                    };
                    layout.station(&mut kit, env).unwrap();
                    let (turn, floor, rise) = profile(env.offset()).unwrap();
                    let p = |u: f32, z: f32| {
                        [
                            layout.x + turn + 54. + u,
                            layout.side() * env.offset() as f32,
                            floor + rise + z,
                        ]
                    };
                    let solids: Vec<_> = kit.items.iter().flat_map(|i| &i.hulls).collect();
                    let aisle = [p(-12., 0.), p(11., 0.)];
                    for h in &solids {
                        assert!(!blocks_walk(&h.planes, aisle[0], aisle[1]));
                        assert!(!obscures_posts(&h.planes, aisle));
                    }
                    let opening = if env == Environment::Gorge { 0. } else { 2. };
                    let covered = |u: f32| {
                        solids
                            .iter()
                            .any(|h| intersects(&h.planes, p(u, 1.8), p(u, 36.), 0., 0., 0.))
                    };
                    assert!(!covered(opening), "{env:?} lost its roof opening");
                    assert!(covered(opening - 3.) && covered(opening + 3.));
                    let at = |u, z, mat: &str| {
                        solids.iter().any(|h| {
                            h.faces[0].material == mat
                                && intersects(&h.planes, p(u, z), p(u, z), 0., 0., 0.)
                        })
                    };
                    assert!(at(-12.67, 3.34, LIGHT));
                    if env == Environment::Island {
                        assert!(at(8.47, 3.8, LIGHT));
                        assert!(!kit.items.iter().any(|i| i.id.contains(".console:")));
                    } else {
                        let shore = |v| {
                            let mut eye = p(-3.2, 1.1 - rise);
                            eye[1] += layout.side() * v;
                            eye
                        };
                        let through: Vec<_> = solids
                            .iter()
                            .filter(|h| intersects(&h.planes, shore(3.1), shore(7.), 0., 0., 0.))
                            .collect();
                        assert_eq!(through.len(), 1);
                        assert!(through[0].faces.iter().all(|face| face.material == GLASS));
                        assert!(blocks_walk(&through[0].planes, shore(3.1), shore(7.)));
                    }
                }
            }
        }
    }

    #[test]
    fn tapered_supports_keep_their_drawn_caps_on_the_collision_planes() {
        for side in [-1., 1.] {
            let mut kit = Kit {
                origin: [0.; 3],
                prefix: "cap".into(),
                items: vec![],
            };
            relay(&mut kit, [1172., side * 56., 7.], 0., 1.);
            vault(&mut kit, [1140., side * 48., 3.5], 9.5, 1.);
            assert!(kit.items.len() <= 4);
            for h in kit.items.iter().flat_map(|i| &i.hulls) {
                for (face, &[a, b, c, d]) in h.faces.iter().zip(&h.planes) {
                    assert!((a.hypot(b).hypot(c) - 1.).abs() < 0.001);
                    for &[x, y, z] in &face.ring {
                        assert!((a * x + b * y + c * z - d).abs() < 0.002);
                        assert!(
                            h.planes
                                .iter()
                                .all(|&[i, j, k, w]| i * x + j * y + k * z <= w + 0.002)
                        );
                    }
                }
            }
        }
    }
}
