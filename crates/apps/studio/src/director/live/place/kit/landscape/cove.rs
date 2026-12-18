//! Studio briefs bfe84520e83a and 6bdfd9ea182e, article guidance only.
//! The opening faces south on either approach. Keep the two points
//! distinct and the sand between them open from the fork to the sea.

use super::{Ground, Kit, Stream, shore_bed, shorefront::fragment, site};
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
    for (i, hulls) in [west, east].into_iter().enumerate() {
        kit.items.push(site::Instance {
            id: format!("{}.cove:{i}", kit.prefix),
            hulls,
        });
    }
    Ok(())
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
