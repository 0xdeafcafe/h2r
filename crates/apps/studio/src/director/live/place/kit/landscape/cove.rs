//! Studio briefs bfe84520e83a and 6bdfd9ea182e, article guidance only.
//! The opening faces south on either approach. Keep the two points
//! distinct and the sand between them open from the fork to the sea.

use super::shorefront::{fragment, tidal_foot};
use super::{Ground, Kit, Stream, shore_bed, site};
use agent_proto::hot::SEA_LEVEL;

pub(super) fn dress(
    kit: &mut Kit,
    ground: &Ground,
    shape: [u8; 8],
    cliff: &str,
    rock: &str,
) -> Result<(), String> {
    let mut rng = Stream::new(u32::from_le_bytes([shape[0], shape[2], shape[4], shape[5]]));
    let at = |x, y| {
        ground
            .sample(x, y)
            .map(|z| [x, y, z])
            .ok_or("missing cove footing")
    };

    // At the west point the last broken stone runs into the wash. Track
    // the tide on the published grid as the beach advances or recedes.
    let mut tide = -36.;
    while tide > -46. && at(27., tide)?[2] > SEA_LEVEL {
        tide -= ground.step;
    }
    let west = vec![
        fragment(&mut rng, ground, at(24.5, tide + 1.8)?, 2.65, 1.24, cliff)?,
        fragment(&mut rng, ground, at(26.6, tide + 0.6)?, 1.38, 0.63, rock)?,
        fragment(&mut rng, ground, at(27.8, tide - 1.)?, 0.72, 0.34, rock)?,
    ];
    // The longer joint on the east stays high on the dry sand. Its
    // seaward face breaks down into a step and two scattered pieces.
    let y = -42. - 2. * f32::from(shape[4]) / 255.;
    let east = vec![
        shore_bed(&mut rng, ground, at(56.5, y)?, 4.1, 1.42, cliff)?,
        fragment(&mut rng, ground, at(54.5, y - 1.3)?, 2.1, 0.84, cliff)?,
        fragment(&mut rng, ground, at(52.6, y - 2.7)?, 0.92, 0.38, rock)?,
        fragment(&mut rng, ground, at(57.9, y - 2.3)?, 0.65, 0.28, rock)?,
    ];

    // At the outer headland follow the flooded face back to the first
    // dry sample. Carry one joint out of the slope, breaking down to
    // smaller, darker caps in the surf. The exposed heights start at the
    // waterline; each buried toe still follows the actual seabed.
    let shoreline = |y| {
        let mut x = 76.;
        while x < 108. && at(x, y)?[2] < SEA_LEVEL {
            x += ground.step;
        }
        at(x, y)
    };
    let head_at = shoreline(-86.)?;
    let point = head_at[0];
    let step = [point - 2.6, -87.5, SEA_LEVEL];
    let tip = [point - 4.5, -89., SEA_LEVEL];
    let head = shore_bed(
        &mut rng,
        ground,
        head_at,
        5.4,
        3.1 + 0.8 * f32::from(shape[3]) / 255.,
        cliff,
    )?;
    let mut spur = vec![
        tidal_foot(head, rock),
        fragment(&mut rng, ground, step, 3.2, 1.8, rock)?,
        fragment(&mut rng, ground, tip, 1.6, 0.72, rock)?,
    ];
    // Two falls of talus interrupt the long smooth face inside the spur.
    // Follow the measured contour separately at each fall. Let the darker
    // chips splay in opposite directions, leaving a gap of open water.
    let near = shoreline(-66. - 1.5 * f32::from(shape[4]) / 255.)?;
    let far = shoreline(-76. - 2. * f32::from(shape[2]) / 255.)?;
    for (root, dx, dy, span, rise, mat) in [
        (near, 0., 0., 2.45, 1.4, cliff),
        (near, -1.85, -1.1, 1.25, 0.67, rock),
        (near, -1.2, 1.6, 0.83, 0.45, rock),
        (far, 0., 0., 3.15, 2.25, cliff),
        (far, -2., 1.35, 1.72, 1.12, rock),
        (far, -3.2, 0.15, 1.05, 0.62, rock),
        (far, -1.6, -2.35, 1.15, 0.54, rock),
    ] {
        let mut base = at(root[0] + dx, root[1] + dy)?;
        base[2] = base[2].max(SEA_LEVEL);
        let h = fragment(&mut rng, ground, base, span, rise, mat)?;
        spur.push(tidal_foot(h, rock));
    }
    for (i, hulls) in [west, east, spur].into_iter().enumerate() {
        kit.items.push(site::Instance {
            id: format!("{}.cove:{i}", kit.prefix),
            hulls,
        });
    }
    Ok(())
}

#[test]
fn cove_spur_repeats_on_the_wet_edge_clear_of_the_drive_and_horizon() {
    use crate::director::live::place::{Approach, Design, Exit, Kind, Layout, Scale, Side};
    use pathfind::incursion::intersects;

    fn spur(items: &[site::Instance]) -> &site::Instance {
        items.iter().find(|i| i.id == "live.0.cove:2").unwrap()
    }

    for side in [Side::North, Side::South] {
        for shape in [[0; 8], [255; 8], [161, 132, 44, 111, 65, 153, 25, 211]] {
            let layout = Layout::start(Design {
                approach: Approach::Switchback,
                exit: Exit::Pass,
                kind: Kind::Shore,
                scale: Scale::Wide,
                shape: Some(shape),
                side,
                ..Default::default()
            });
            let place = layout.solve().unwrap();
            let point = spur(&place.instances);
            assert_eq!(point, spur(&layout.structures(&place.patches).unwrap().0));
            assert_eq!(point.hulls.len(), 10);
            assert!(point.hulls.len() <= site::MAX_HULLS);
            let head = &point.hulls[0];
            let stone = &point.hulls[1].faces[1].material;
            assert_ne!(head.faces[1].material, *stone);
            assert!(head.faces[2..8].iter().all(|f| f.material == *stone));
            let mut wet = [false; 3];
            let mut dry = [false; 3];
            for (i, h) in point.hulls.iter().enumerate() {
                let (group, bank) = match i {
                    0..=2 => (0, -94. ..-81.),
                    3..=5 => (1, -70. ..-63.),
                    _ => (2, -82. ..-72.),
                };
                for &[x, y, z] in &h.faces[0].ring {
                    let bed = layout.ground_height(x, y);
                    assert!(z < bed);
                    wet[group] |= bed < SEA_LEVEL;
                    dry[group] |= bed > SEA_LEVEL;
                }
                assert!(h.faces[1].ring.iter().all(|p| p[2] > SEA_LEVEL));
                assert!(
                    h.faces[1]
                        .ring
                        .iter()
                        .any(|&[x, y, z]| z > layout.ground_height(x, y))
                );
                for &[x, y, _] in h.faces.iter().flat_map(|f| &f.ring) {
                    assert!(x > 69. && bank.contains(&y), "hull {i} at {x},{y}");
                    // The view down the sand from the fork, yaw -1.07.
                    assert!((x - 26.) * 1.07_f32.sin() + (y + 24.) * 1.07_f32.cos() > 4.);
                }
                let fork = [26., -24., 0.];
                let surf = [48., -53., 0.];
                assert!(!intersects(&h.planes, fork, surf, 0., 2.5, 1.5));
            }
            assert_eq!(wet, [true; 3]);
            assert_eq!(dry, [true; 3]);
        }
    }
}

#[test]
fn cove_rocks_follow_the_wash_and_frame_the_open_drive() {
    use crate::director::live::place::{Approach, Design, Exit, Kind, Layout, Scale, Side};

    for (side, shape) in [
        (Side::North, [0; 8]),
        (Side::South, [255; 8]),
        (Side::North, [161, 132, 44, 111, 65, 153, 25, 211]),
    ] {
        let place = Layout::start(Design {
            approach: Approach::Switchback,
            exit: Exit::Pass,
            kind: Kind::Shore,
            scale: Scale::Wide,
            shape: Some(shape),
            side,
            ..Default::default()
        })
        .solve()
        .unwrap();
        let height = |x: f32, y: f32| {
            let col = (x * 2.).round() as i32;
            let row = (y * 2.).round() as i32;
            let at = [col.div_euclid(64), row.div_euclid(64)];
            let p = place.patches.iter().find(|p| p.at == at).unwrap();
            p.z(col.rem_euclid(64) as usize, row.rem_euclid(64) as usize)
        };
        for i in 0..2 {
            let id = format!("live.0.cove:{i}");
            let group = place.instances.iter().find(|b| b.id == id).unwrap();
            assert_eq!(group.hulls.len(), 3 + i);
            let reaches_water = group.hulls.iter().any(|h| {
                h.faces[0]
                    .ring
                    .iter()
                    .any(|&[x, y, _]| height(x, y) < SEA_LEVEL)
            });
            assert_eq!(reaches_water, i == 0);
            for h in &group.hulls {
                for &[x, y, z] in &h.faces[0].ring {
                    assert!(z <= height(x, y) - 0.49);
                }
                assert!(
                    h.faces[1]
                        .ring
                        .iter()
                        .any(|&[x, y, z]| z > height(x, y).max(SEA_LEVEL))
                );
                for &[x, y, _] in h.faces.iter().flat_map(|f| &f.ring) {
                    // Clear both the approach sightline (yaw -1.07) and
                    // the vehicle path down the sand to (48, -53).
                    let across = (x - 26.) * 1.07_f32.sin() + (y + 24.) * 1.07_f32.cos();
                    let drive = ((x - 26.) * 29. + (y + 24.) * 22.) / 29_f32.hypot(22.);
                    if i == 0 {
                        assert!(x < 29. && across < -4. && drive < -4.);
                    } else {
                        assert!(x > 51. && across > 4. && drive > 4.);
                    }
                }
            }
        }
    }
}
