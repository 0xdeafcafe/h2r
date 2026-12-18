//! Ick plan brief 9cb6015894474f0dd1626d55ba12549ba500487e5fa7d88f97f4d1b1ccbf5a80.
//! forerunner-terrain, valley-landmarks, forerunner-architecture. No approved cards.
//! Each silhouette starts on the outside of the actual wheel tracks. The same
//! samples feed collision, surface weights, outcrop anchors and the drive.

use super::{Opening, ease, mix, window};
use agent_proto::hot::SEA_LEVEL;

pub(super) fn surface(
    opening: Opening,
    shape: [u8; 8],
    [u, y]: [f32; 2],
    [high, low, low_z]: [f32; 3],
    [stone, crag, peak, grit]: [f32; 4],
    [mut z, mut road, mut rock, mut gravel, mut ochre]: [f32; 5],
) -> [f32; 5] {
    // Restore both portico rooms before the common throat. Behind the
    // player the original backstop still closes the western boundary.
    let reach = window(u, -28., -9., 108., 136.);
    if reach == 0. {
        return [z, road, rock, gravel, ochre];
    }
    let [span, bend, timing, elevation, relief, cut, ..] = shape.map(|n| f32::from(n) / 255.);
    let north = y > 0.;
    let outside = if north { y - high } else { low - y };
    // Match the sill along both sides of the launch, then widen to leave
    // the lookout ledge and wash turnout intact beyond the fork.
    let edge = 10. + 6. * ease((u - 30.) / 30.);
    let bank = reach * ease((outside - edge) / 6.);
    // Offset the far crests across the valley, so the two approaches see
    // different faces and a low saddle between peaks.
    let along = u + (bend - 0.5) * y + 9. * crag - 28. * timing;
    let crest = if north { along } else { 86. - along };
    let flank = outside + 6. * crag + 3. * stone;
    let ridge = ease((flank - 38. - 12. * span) / 25.);
    let summit = window(crest, -36., 10., 19., 63.) + window(crest, 51., 88., 92., 136.);
    let relief = 14. + 14. * relief + 5. * peak + 4. * stone;
    let blend = |base: f32, target: f32| base + (target - base) * bank;
    let mut sand = 0.;

    match opening {
        Opening::Terrace if !north => {
            // A steep scarp to a lower valley, with the far ridge visible
            // through the gap under the overhang.
            let valley = -8. - 2. * elevation + 1.6 * crag;
            z = blend(z, valley + ridge * (9. + 21. * summit + 3. * stone));
            rock = blend(rock, ridge);
            gravel = blend(gravel, -0.42 + 0.28 * stone);
            ochre = blend(ochre, 0.1);
        }
        Opening::Facility | Opening::Terrace => {
            // The rock wrapping the chamber breaks away on the approach
            // to the fork. The terrace retains only the uphill wall.
            let notch = ease((u - 13. - 13. * cut) / 20.);
            let cliff = (1. - notch) * (18. + elevation * 11.)
                + ease((flank - 18.) / 12.) * relief
                + ridge * (8. + summit * 27.);
            z = blend(z, cliff + 4. * crag + 2. * stone);
            rock = blend(rock, 1.);
            ochre = blend(ochre, 0.12 + 0.2 * notch);
        }
        Opening::Beach if north => {
            let cove = window(along, -35., 7., 35., 90.);
            let spit = ease((flank - 27. - 16. * cove) / 16.);
            let shore = 0.6 + 0.55 * stone + 0.8 * crag;
            let headland = spit * (5. + relief * summit) + ridge * (7. + 11. * elevation);
            z = blend(z, shore + headland);
            rock = blend(rock, spit);
            gravel = gravel.max(reach * (0.75 + 0.18 * stone) - 0.37);
            ochre = blend(ochre, 1. - ridge * 0.72);
        }
        Opening::Beach => {
            // Studio briefs bfe84520e83a / 6bdfd9ea182e, terrain and
            // landmark articles. Two staggered points shelter the strand.
            // Leave a continuous channel to the south edge between them.
            let v = -y;
            let west = window(v, 32., 52. + 9. * timing, 62., 89.);
            let east = window(v, 43., 68., 72. + 9. * bend, 103.);
            let tooth = 3. * stone + 2. * crag;
            let margin = (u - 3. - (10. + 6. * span) * west - tooth)
                .min(106. - u - (13. + 8. * cut) * east + tooth);
            let inlet = ease((margin + 5.) / 17.);
            let point = (1. - inlet) * ease((v - 24.) / 24.);
            let ledge = 0.45
                + 0.14 * stone
                + 0.09 * crag
                + ease((v - 24.) / 24.)
                    * (2.
                        + 0.22 * relief * west
                        + (4. + 4. * elevation) * east
                        + 1.2 * peak
                        + 0.6 * stone);

            // Follow the lower fork out into the wash. Keep the lip near
            // the pad low enough to see the sea from standing height.
            let tide = 41. - 0.7 * low + 4. * crag + 1.8 * stone + 3. * (cut - 0.5);
            let run = tide - v;
            let lip = 0.29 + 1.05 * ease((u - 15.) / 31.) + 0.08 * stone;
            let strand = lip * run.max(0.) / run.hypot(13.)
                + run.min(0.) * (0.055 + 0.044 * ease(-run / 19.));
            let shore = SEA_LEVEL + mix(ledge, strand, inlet);
            z = blend(z, shore);
            // The old wash has a high bank between the fork and the tide.
            // Roll it down from the outer wheel shoulder. Widen the setback
            // again below the crown to keep the stone turnout at (73,-38).
            let cutback = 4.75 + 8. * ease((u - 63.) / 8.);
            let fan = window(u, 30., 44., 68., 96.) * ease((outside - cutback) / 2.75);
            let grade = mix(low_z, shore, ease((outside - 5.) / (edge + 1.)));
            z = mix(z, z.min(grade), fan);
            rock = blend(rock, point);
            gravel = gravel.max(reach * (0.75 + 0.18 * stone) - 0.37);
            ochre = blend(ochre, 1. - point * 0.89);

            // Sweep dry sand inland between the two low outcrops and the
            // fork. The shingle fringe follows the bank across tile edges.
            let drift = window(u, 0., 12., 98., 117.)
                * ease((outside - edge + 1. + 2.1 * stone + 1.3 * crag + 0.8 * grit) / 6.);
            let wash = window(z - SEA_LEVEL + 0.09 * stone, -0.32, 0., 0.14, 0.56);
            sand = drift
                * bank
                * (1. - point)
                * (1. - ease((z - SEA_LEVEL - 1.08 + 0.19 * peak) / 0.82))
                * (0.91 - 0.05 * stone + 0.04 * grit - wash * (0.21 + 0.13 * crag));

            // The same broken sandstone beds as the outer spur emerge
            // above the spray. Let the dark rock run up the clefts and
            // out across the sand at the foot of each headland.
            let face = bank * ease((v - 39.) / 16.);
            let wall = face * ease(point / 0.32);
            let cleft = 0.68 * grit + 0.55 * stone - 0.38 * crag;
            let dry = ease((z - SEA_LEVEL - 0.9 - cleft) / 1.8);
            rock = mix(rock, rock.max(0.9), wall);
            ochre = mix(ochre, 1. - dry * (0.76 - 0.16 * grit), wall);
            let scree = face
                * ease((17. - margin + 3. * cleft) / 6.)
                * window(z - SEA_LEVEL, -0.5, -0.05, 0.7, 1.55);
            sand *= 1. - scree * (0.42 + 0.24 * grit);
        }
        Opening::Alpine => {
            // Keep the near meadow low. A long scree fan ends in a broken
            // ridge with two unequal, pale horns above the saddle.
            let fan = ease((flank - 12. - 9. * cut) / 29.);
            let horn = summit * (32. + 17. * elevation);
            z = blend(
                z,
                2. + crag * 3. + fan * relief + ridge * (14. + horn + 7. * stone),
            );
            rock = blend(rock, fan);
            gravel = blend(gravel, fan - 0.5 + 0.22 * stone);
            ochre = blend(ochre, 1. - fan);
        }
    }
    if matches!(opening, Opening::Beach | Opening::Alpine) && u.abs().max(y.abs()) > 6.5 {
        road *= 1. - reach;
    }
    // Both beach banks carry loose scree right across the level ground.
    // Let grass reappear on the verges and wear the darker earth through
    // it along the two actual drive lines, including where they merge.
    if opening == Opening::Beach && u > 6.5 {
        let across = y + 0.24 * stone + 0.12 * grit;
        let d = (across - high).abs().min((across - low).abs());
        let verge =
            window(u, 6.5, 8., 131., 136.) * ease((7.6 + 1.2 * stone + 0.85 * grit - d) / 3.2);
        let bed = ease((3.65 + 0.42 * grit + 0.53 * crag - d) / 2.2);
        let rut = 1. - ease((d - 0.75).abs() / 0.85);
        let turf = -0.19 + 0.12 * crag + 0.16 * grit;
        gravel = mix(gravel, turf + bed * (0.27 + 0.32 * rut), verge);

        // A little pale stone shows on the wheel lines after the apron.
        // The apron spends that slot on sand. Leave the last layer alone
        // throughout, as it switches between sand and the built floor.
        let exposed = verge * bed * ease((u - 32.) / 8.);
        let scuff = (0.25 + 0.56 * rut) * (0.84 + 0.32 * grit);
        rock = mix(rock, scuff, exposed);
        ochre = mix(ochre, 0.08, exposed);
    }
    [z, road.max(sand), rock, gravel, ochre]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Approach, Design, Exit, Kind, Layout, Scale, Side};
    use crate::director::terrain::{CELLS, SAMPLES, Z_UNITS};
    use agent_proto::hot::BEACH_SAND;

    #[test]
    fn beach_opening_has_a_sandy_cove_open_only_to_the_south() {
        for (side, shape) in [
            (Side::North, [0; 8]),
            (Side::South, [255; 8]),
            (Side::North, [184, 95, 45, 161, 110, 105, 40, 71]),
        ] {
            let layout = Layout::start(Design {
                exit: Exit::Pass,
                scale: Scale::Wide,
                shape: Some(shape),
                side,
                ..Default::default()
            });
            // Solve also sweeps the low drive, crest walk and both exits.
            let patches = layout.solve().unwrap().patches;
            assert_eq!(patches.len(), 48);
            let tile = |x, y| patches.iter().find(|p| p.at == [x, y]);
            assert_eq!(tile(0, -1).unwrap().z(0, CELLS), 4. / Z_UNITS);
            for p in &patches {
                let [x, y] = p.at;
                let sand = p.materials.iter().position(|m| m == BEACH_SAND);
                assert_eq!(
                    sand,
                    match [x, y] {
                        [0, -1] => Some(2),
                        [1, -1] | [-1..=3, -3..=-2] => Some(3),
                        _ => None,
                    }
                );
                assert!(p.holes.iter().all(|&b| b == 0));
                if let Some(east) = tile(x + 1, y) {
                    for r in 0..SAMPLES {
                        assert_eq!(p.z(CELLS, r), east.z(0, r));
                    }
                }
                if let Some(north) = tile(x, y + 1) {
                    for c in 0..SAMPLES {
                        assert_eq!(p.z(c, CELLS), north.z(c, 0));
                    }
                }
                // The launch sill lies below zero, outside the water sheet.
                for r in 0..SAMPLES {
                    let v = y as f32 * 32. + r as f32 * 0.5;
                    if v > -20. {
                        continue;
                    }
                    for c in 0..SAMPLES {
                        let u = x as f32 * 32. + c as f32 * 0.5;
                        if p.z(c, r) <= SEA_LEVEL {
                            assert!((-20. ..=120.).contains(&u) && v <= -23., "{u},{v}");
                        }
                    }
                }
            }
            let beach = tile(1, -2).unwrap();
            let sea = tile(1, -3).unwrap();
            // Mid-cove at x=48, from the dry strand to the open water.
            assert!(beach.z(32, CELLS) > SEA_LEVEL);
            assert!(beach.z(32, 22) < SEA_LEVEL); // (48,-53), first wading sample
            assert!(beach.z(32, 0) < SEA_LEVEL - 0.3);
            for r in 0..SAMPLES {
                assert!(sea.z(32, r) < SEA_LEVEL);
            }
            assert!(sea.weights[32 * 4 + 3] > 170);
            let mut wet = false;
            let mut dry = false;
            for r in 0..CELLS {
                let z = beach.z(32, r);
                let paint = beach.weights[(r * CELLS + 32) * 4 + 3];
                if paint > 100 {
                    wet |= z < SEA_LEVEL - 0.1;
                    dry |= z > SEA_LEVEL + 0.1;
                }
                if (z - SEA_LEVEL).abs() < 0.5 {
                    assert!((z - beach.z(32, r + 1)).abs() <= 0.11);
                }
            }
            assert!(wet && dry);
            assert!(tile(0, -2).unwrap().z(10, 8) > 2.); // west point
            assert!(tile(3, -3).unwrap().z(8, 48) > 2.); // east point
        }
    }

    #[test]
    fn beach_wheel_wear_follows_both_forks_from_the_pad_through_the_bend() {
        let layout = Layout::start(Design {
            approach: Approach::Switchback,
            exit: Exit::Pass,
            kind: Kind::Shore,
            scale: Scale::Wide,
            shape: Some([159, 183, 137, 141, 79, 140, 164, 199]),
            side: Side::North,
            ..Default::default()
        });
        let patches = layout.ground().unwrap();
        let paint = |u: i32, y: f32| {
            let row = (y * 2.).round() as i32;
            let tile = [u / 32, row.div_euclid(64)];
            let p = patches.iter().find(|p| p.at == tile).unwrap();
            let k = row.rem_euclid(64) as usize * CELLS + (u * 2 % 64) as usize;
            &p.weights[k * 4..][..4]
        };
        for u in [8, 20, 34, 48, 76, 92, 102, 108, 117, 127, 132] {
            for alternative in [false, true] {
                let [_, y, _] = layout.line(u as f32, alternative);
                for side in [-1., 1.] {
                    let wheel = paint(u, y + side);
                    let verge = paint(u, y + 3.5 * side);
                    assert!(
                        wheel[0] < 60 && verge[0] > wheel[0] + 30,
                        "at {u},{y} side {side}: {wheel:?} vs {verge:?}"
                    );
                    assert_eq!(wheel[3], 0);
                    if u >= 48 {
                        assert!(
                            wheel[2] > 45 && verge[2] < 25,
                            "{u},{y}: {wheel:?} vs {verge:?}"
                        );
                    }
                }
            }
        }
        // The level lookout continues straight past the actual turn.
        // Don't lead a driver out onto its downhill shoulder.
        assert_eq!(paint(117, 27.)[2], 0);
    }

    #[test]
    fn cove_headland_exposes_warm_cliff_above_the_dark_tidal_foot() {
        // The eastern face seen from the beach, sampled at the elevations
        // of the actual half-unit lattice. Layers one and two use the same
        // rock pair as the independent spur in the wash.
        let layout = Layout::start(Design {
            approach: Approach::Switchback,
            exit: Exit::Pass,
            kind: Kind::Shore,
            scale: Scale::Wide,
            shape: Some([161, 132, 44, 111, 65, 153, 25, 211]),
            side: Side::North,
            ..Default::default()
        });
        let patches = layout.ground().unwrap();
        let head = patches.iter().find(|p| p.at == [2, -3]).unwrap();
        for (x, y) in [(81, -70), (82, -78), (84, -82)] {
            let r = ((y + 96) * 2) as usize;
            let c = (x - 64) * 2;
            let paint = |col| &head.weights[(r * CELLS + col) * 4..][..4];
            let wet = paint(c);
            let dry = paint(c + 6);
            assert!((0. ..0.5).contains(&head.z(c, r)));
            assert!(head.z(c + 6, r) > 2.5);
            assert!(wet[1] > 200 && wet[2] < 30, "wet toe at {x},{y}: {wet:?}");
            assert!(dry[2] > 115 && dry[1] > 15, "cliff at {x},{y}: {dry:?}");
        }
    }

    #[test]
    fn dry_sand_reaches_the_player_across_the_tile_edges_but_not_the_launch_plate() {
        let layout = Layout::start(Design {
            approach: Approach::Switchback,
            exit: Exit::Pass,
            kind: Kind::Shore,
            scale: Scale::Wide,
            shape: Some([161, 132, 44, 111, 65, 153, 25, 211]),
            side: Side::North,
            ..Default::default()
        });
        let patches = layout.ground().unwrap();
        let tile = |x, y| patches.iter().find(|p| p.at == [x, y]).unwrap();
        let apron = tile(0, -1);
        assert_eq!(apron.materials[3], "starter/forerunner_floor");
        for r in CELLS - 13..CELLS {
            for c in 0..=13 {
                assert_eq!(apron.weights[(r * CELLS + c) * 4 + 3], 255);
            }
        }
        // Walk from the approach camera across y=-32, then across x=32.
        // Both sides must carry sand even when the palette changes order.
        let dry = |x: i32, y: i32| {
            let p = tile(x.div_euclid(64), y.div_euclid(64));
            let c = x.rem_euclid(64) as usize;
            let r = y.rem_euclid(64) as usize;
            let layer = p.materials.iter().position(|m| m == BEACH_SAND).unwrap();
            assert!(p.z(c, r) > SEA_LEVEL);
            p.weights[(r * CELLS + c) * 4 + layer]
        };
        for v in 44..=76 {
            assert!(dry(52, -v) > 160);
        }
        assert!(dry(52, -63).abs_diff(dry(52, -64)) < 18);
        assert!(dry(63, -48).abs_diff(dry(64, -48)) < 18);
        // The fork side used to rise from 1 to 9 in four units.
        for v in 52..=76 {
            let z = layout.ground_height(48., -0.5 * v as f32);
            assert!((0.5..2.).contains(&z), "{v}: {z}");
        }
    }
}
