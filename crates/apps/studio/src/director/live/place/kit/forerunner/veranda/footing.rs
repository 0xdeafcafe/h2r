//! Studio briefs bfe84520e83a and 6bdfd9ea182e, article guidance only.
//! The drive returns between the bearing and the outer headland. Widen
//! each base downstream, away from both the bend and the blind doorway.
use super::super::{MASS, Section, blade};

pub(super) fn seat(cut: &mut Section, side: f32, rock: &str) {
    // A short splayed shoe on the outside of the broken wall. Its
    // upper arris disappears into the wall before reaching the door.
    blade(
        cut,
        MASS,
        [77.75, 78.8],
        [0., -0.45],
        side,
        &[
            [5.5, -1.],
            [7.5, -1.],
            [7.5, 0.66],
            [7.1, 1.3],
            [6., 1.3],
            [5.5, 0.35],
        ],
    );
    // The upper edge sinks into the parent bed. Let one shallow facet
    // run out across the grass, short of the old inlet at setback 16.
    blade(
        cut,
        rock,
        [89.5, 94.25],
        [0.4, -1.],
        side,
        &[
            [11.5, -1.25],
            [16., -1.25],
            [15.85, 1.4],
            [14.7, 2.55],
            [13.45, 2.15],
            [11.9, 0.6],
        ],
    );
}

#[cfg(test)]
mod tests {
    use super::super::super::{BED, Kit, Layout};
    use super::*;
    use crate::director::live::place::{Approach, Design, Environment, Kind, Scale, Side};
    use pathfind::incursion::{blocks_walk, intersects, obscures_posts};

    #[test]
    fn veranda_footings_bury_both_ends_and_clear_the_bend_and_door() {
        for side in [Side::North, Side::South] {
            for byte in [0, 128, 255] {
                for (environment, approach) in [
                    (None, Approach::Split),
                    (Some(Environment::Island), Approach::Switchback),
                ] {
                    let shape = [byte; 8];
                    let layout = Layout::destination(
                        4,
                        Design {
                            kind: Kind::Shore,
                            side,
                            scale: Scale::Compact,
                            approach,
                            environment,
                            shape: Some(shape),
                            ..Design::default()
                        },
                    );
                    let mut kit = Kit {
                        prefix: "terrain".into(),
                        origin: [layout.x, 0., BED],
                        items: Vec::new(),
                    };
                    let rock = layout.bank_rock().unwrap();
                    layout.veranda(&mut kit, shape, &rock);
                    assert_eq!(kit.items.len(), 1);
                    let hulls = &kit.items[0].hulls;
                    assert_eq!(hulls.len(), 15);
                    let at = |u, v| [layout.x + u, -layout.side() * v, BED];
                    let mouth = at(76., 3.5);
                    let door = [at(64., 9.), at(76., 9.), mouth, at(76., -9.2)];
                    for (toe, parent, material) in [
                        (&hulls[13], &hulls[11], MASS),
                        (&hulls[14], &hulls[12], rock.as_str()),
                    ] {
                        assert_eq!(toe.faces[0].material, material);
                        let high = toe.faces[0].ring.iter().map(|p| p[2]).fold(BED, f32::max);
                        for &[x, y, z] in toe.faces.iter().flat_map(|f| &f.ring) {
                            assert!(
                                toe.planes
                                    .iter()
                                    .all(|&[a, b, c, d]| a * x + b * y + c * z <= d + 0.002)
                            );
                            if z < BED {
                                assert!(z < layout.ground_height(x - layout.x, y) - 0.25);
                            } else if z == high {
                                assert!(
                                    parent
                                        .planes
                                        .iter()
                                        .all(|&[a, b, c, d]| a * x + b * y + c * z < d - 0.02)
                                );
                            }
                        }
                        // Use the driver's chords, including the corner of
                        // the outside wheel before the two lines rejoin.
                        for alt in [false, true] {
                            for u in (68..96).step_by(4) {
                                let from = layout.line(u as f32, alt);
                                let to = layout.line(u as f32 + 4., alt);
                                assert!(!intersects(&toe.planes, from, to, 0.12, 2.5, 1.5));
                            }
                        }
                        assert!(
                            door.windows(2)
                                .all(|p| !blocks_walk(&toe.planes, p[0], p[1]))
                        );
                        assert!(!obscures_posts(&toe.planes, [mouth, at(96., 0.)]));
                    }
                }
            }
        }
    }
}
