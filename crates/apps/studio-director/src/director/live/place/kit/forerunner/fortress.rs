//! Studio reference brief 80e7eae959ca, valley-landmarks, forerunner-terrain
//! and forerunner-buried-works (articles, no cards). A recessed guardroom
//! and power hall share a flank with the drive. The last three chords are
//! open bridge spans with a real void below the wheel tracks.
use super::{FLOOR, Kit, Layout, MASS, PANEL, SLOT, Section, blade};

const LIGHT: &str = "starter/forerunner_light";
const TRIM: &str = "starter/forerunner_trim";

mod bridge;
mod watch;

// Keep the latch and its two working lights on the removable leaves.
// The lights face the driver, never the unbuilt side of the join.
pub(super) fn latch(leaf: &mut Section, s: f32) {
    leaf.cut(
        TRIM,
        [-1.47, -1.12],
        s,
        &[[0.71, 0.12], [1.32, 0.12], [1.32, 3.9], [0.71, 4.65]],
    );
    leaf.cut(
        SLOT,
        [-1.51, -1.1],
        s,
        &[[1.15, 2.45], [3.8, 3.85], [4.38, 5.], [1.15, 3.32]],
    );
    leaf.cut(
        LIGHT,
        [-1.56, -1.45],
        s,
        &[[1.44, 2.86], [3.48, 3.96], [3.48, 4.19], [1.44, 3.09]],
    );
    leaf.cut(
        TRIM,
        [-1.16, -0.85],
        s,
        &[[0.83, 5.64], [4.78, 7.94], [4.78, 8.44], [0.83, 6.14]],
    );
}

// The mouth projects over this smaller reveal. Keep the low edge far
// enough outboard to see both the carriageway and the door on its flank.
fn entrance(hall: &mut Section, toe: f32) {
    for s in [-1., 1.] {
        hall.cut(
            TRIM,
            [-0.46, 0.21],
            s,
            &[
                [toe - 0.16, -0.22],
                [toe + 0.75, -0.22],
                [toe + 0.93, 2.26],
                [toe + 0.16, 2.91],
                [toe - 0.16, 2.29],
            ],
        );
        hall.cut(
            PANEL,
            [-0.83, 0.38],
            s,
            &[
                [3.12, 6.62],
                [toe + 0.14, 2.44],
                [toe + 1.28, 2.44],
                [7.6, 5.34],
                [7.6, 8.44],
                [4.08, 8.44],
            ],
        );
        hall.cut(
            SLOT,
            [-1.03, -0.69],
            s,
            &[
                [3.46, 6.65],
                [toe + 0.32, 2.83],
                [toe + 0.88, 2.83],
                [4.56, 6.92],
            ],
        );
        hall.cut(
            LIGHT,
            [-1.11, -0.92],
            s,
            &[
                [toe + 0.03, 3.86],
                [toe + 0.38, 3.09],
                [toe + 0.56, 3.09],
                [toe + 0.22, 3.86],
            ],
        );
    }
    hall.cut(
        TRIM,
        [-1.36, 0.48],
        1.,
        &[[-4.6, 8.34], [-3.02, 6.38], [3.02, 6.38], [4.6, 8.34]],
    );
    hall.bevel(SLOT, [-1.58, -1.28], 1., [-2.86, 2.86], [6.61, 7.34], 0.21);
    hall.bevel(LIGHT, [-1.64, -1.49], 1., [-1.62, 1.62], [6.79, 6.99], 0.07);
}

// Keep the posts and door lamps on either side of the foot line at x=4.
// The offset of each threshold echoes the solid screen behind it.
fn threshold(hall: &mut Section, s: f32, incoming: bool) {
    let [a, b] = if incoming { [1.01, 5.68] } else { [1.86, 6.53] };
    for start in [a, b] {
        hall.cut(
            TRIM,
            [start, start + 0.35],
            s,
            &[
                [6.61, -0.13],
                [8.68, -0.13],
                [8.68, 3.12],
                [8.21, 4.65],
                [7.04, 4.65],
                [6.61, 3.12],
            ],
        );
    }
    hall.cut(
        PANEL,
        [a - 0.1, b + 0.46],
        s,
        &[
            [6.14, 4.14],
            [6.94, 3.72],
            [8.51, 3.72],
            [9., 4.14],
            [8.23, 4.87],
            [6.98, 4.87],
        ],
    );
    hall.bevel(
        LIGHT,
        [a + 1.03, b - 0.68],
        s,
        [6.94, 7.25],
        [3.63, 3.77],
        0.06,
    );
    // Bank a horizontal recess into the outer wall opposite the door.
    // Its unpowered shadow is distinct from the working guard station.
    hall.cut(
        SLOT,
        [1.16, 6.84],
        s,
        &[[14.46, 0.14], [15.16, 0.14], [15.16, 5.42], [14.46, 4.44]],
    );
    hall.cut(
        PANEL,
        [1.08, 6.92],
        s,
        &[[13.32, -0.32], [14.95, -0.32], [14.95, 1.62], [14.17, 1.62]],
    );
    hall.bevel(TRIM, [1.26, 6.74], s, [14.24, 14.66], [3.97, 4.46], 0.17);
}

fn guard_station(hall: &mut Section, s: f32) {
    // The operator stands between the low screen and the sloped desk.
    // The main aisle runs past the desk and under the cross-passage arch.
    hall.cut(
        SLOT,
        [0.46, 5.98],
        s,
        &[[14.29, -0.34], [15.21, -0.34], [15.21, 5.68], [14.29, 4.21]],
    );
    for start in [0.19, 5.78] {
        hall.cut(
            PANEL,
            [start, start + 0.69],
            s,
            &[
                [13.37, -0.3],
                [15.37, -0.3],
                [15.37, 7.71],
                [14.66, 7.71],
                [13.37, 2.75],
            ],
        );
    }
    hall.cut(
        PANEL,
        [0.74, 5.91],
        s,
        &[
            [13.07, -0.12],
            [14.92, -0.12],
            [14.92, 1.48],
            [13.94, 1.48],
            [13.07, 0.97],
        ],
    );
    // Give the lip a vertical nose. Without that end plane the swept
    // cylinder projects the pitched face down to toe height, well into
    // the aisle on bends, even though the desk itself is set back.
    hall.cut(
        TRIM,
        [0.94, 5.69],
        s,
        &[
            [13., 0.91],
            [13.21, 0.91],
            [14.15, 1.56],
            [13.94, 1.56],
            [13., 1.01],
        ],
    );
    hall.cut(
        PANEL,
        [0.57, 6.11],
        s,
        &[[12.73, 3.59], [14.73, 3.59], [14.73, 4.64], [13.25, 4.08]],
    );
    hall.bevel(LIGHT, [1.03, 5.48], s, [13.16, 13.45], [3.47, 3.63], 0.06);
    watch::instrument(hall, s);
    // Set off the two margins of the roof opening without bridging it.
    for x in [[1.03, 1.42], [4.56, 4.95]] {
        hall.cut(
            TRIM,
            x,
            s,
            &[[8.06, 6.48], [14.94, 6.48], [14.94, 7.69], [8.06, 7.69]],
        );
    }
}

impl Layout {
    pub(super) fn fortress(&self, kit: &mut Kit) {
        self.mouth(kit);
        let s = -self.side();
        let [projection, position, width] = self.design.section.unwrap_or([128; 3]);
        let toe = 5.4 - f32::from(projection) / 255.;
        for i in 0..8 {
            let u = self.len - 64. + 8. * i as f32;
            let y = self.bend(u);
            let slope = (self.bend(u + 8.) - y) / 8.;
            let at = [u, y, 0.];
            let mut hall = Section::default();
            let span = [0., 8.];
            if i >= 5 {
                // A level surface carried by twin folded longitudinal
                // beams. Abutments bear in the uncut rock at both ends.
                hall.cut(
                    FLOOR,
                    span,
                    1.,
                    &[[-5., 0.], [5., 0.], [4.1, -0.75], [-4.1, -0.75]],
                );
                hall.place(kit, &format!("bridge.deck.{i}"), at, slope);
                let edge = bridge::edge(i, s, toe);
                edge.place(kit, &format!("bridge.edge.{i}"), at, slope);
                continue;
            }
            let h = if i < 3 { 8. } else { 12. };
            hall.passage_wall(span, -s, h);
            if i == 0 {
                hall.passage_wall(span, s, h);
                entrance(&mut hall, toe);
            } else {
                // Doorways into the flank at each end. A protected cross
                // passage behind the median links both rooms on foot.
                hall.bevel(MASS, span, s, [15., 17.], [-1., h], 1.);
                let mut ceiling = |x| hall.bevel(PANEL, x, s, [7.8, 15.2], [h - 0.7, h + 1.], 0.48);
                if i == 2 {
                    // A roof break above the guard station, before the
                    // lower cross-passage into the enclosed power hall.
                    ceiling([0., 1.3]);
                    ceiling([4.7, 8.]);
                } else if i == 4 {
                    // Set back the last section above the observation
                    // window. The upper return catches the light.
                    ceiling([0., 4.86]);
                    ceiling([6.73, 8.]);
                } else {
                    ceiling(span);
                }
                if i == 2 {
                    watch::drive_window(&mut hall, s, h);
                } else {
                    let bulkhead = match i {
                        1 => [5.9, 8.],
                        4 => [0., 2.1],
                        _ => span,
                    };
                    hall.bevel(PANEL, bulkhead, s, [7., 8.35], [-0.5, h], 0.64);
                }
                if i == 1 || i == 4 {
                    if i == 1 {
                        hall.bevel(MASS, [0., 1.2], s, [7., 15.2], [-0.5, h], 0.8);
                    } else {
                        watch::crossing_window(&mut hall, s, h);
                    }
                    hall.bevel(SLOT, span, s, [7., 8.35], [4.2, h - 0.2], 0.4);
                    threshold(&mut hall, s, i == 1);
                } else {
                    // Low cover inside the guard room. Full-height,
                    // inset power banks along the outer wall of the hall.
                    if i == 2 {
                        guard_station(&mut hall, s);
                        for range in [[8., 9.2], [13.2, 15.2]] {
                            hall.bevel(MASS, [6.7, 8.], s, range, [-0.4, h], 0.5);
                        }
                        hall.bevel(SLOT, [6.7, 8.], s, [9., 13.4], [3.4, h], 0.6);
                    } else {
                        for start in [0.2, 3.2, 6.2] {
                            hall.cut(
                                PANEL,
                                [start, start + 1.4],
                                s,
                                &[[12.9, -0.3], [15.2, -0.3], [15.2, 9.], [14., 7.]],
                            );
                            hall.bevel(
                                LIGHT,
                                [start + 0.38, start + 1.02],
                                s,
                                [13.35, 13.82],
                                [4., 4.28],
                                0.06,
                            );
                        }
                    }
                    hall.bevel(SLOT, [1., 6.], s, [8., 9.8], [3.65, 4.4], 0.4);
                    hall.bevel(LIGHT, [1.4, 5.6], s, [9.1, 9.6], [3.55, 3.68], 0.04);
                }
            }
            // The higher chamber admits a blade of daylight. Narrow the
            // silhouette again under the bridge lintel on the way out.
            for side in [-1., 1.] {
                hall.cut(
                    MASS,
                    span,
                    side,
                    &[
                        [3.1, h],
                        [7.3, h - 3.1],
                        [8.6, h - 3.1],
                        [8.6, h + 1.],
                        [3.1, h + 1.],
                    ],
                );
                if matches!(i, 0 | 2 | 4) {
                    let x = if i == 0 { [0., 2.] } else { [6., 8.] };
                    hall.cut(
                        PANEL,
                        x,
                        side,
                        &[
                            [toe, -0.4],
                            [7.8, -0.4],
                            [7.8, h],
                            [5.9, h - 1.6],
                            [toe, 2.4],
                        ],
                    );
                }
            }
            if i == 3 || (position > 160 && i == 1) {
                let cap = 3.2 - 1.6 * f32::from(width) / 255.;
                for x in [[0., cap], [8. - cap, 8.]] {
                    hall.bevel(PANEL, x, 1., [-4., 4.], [h, h + 1.5], 0.5);
                }
            } else {
                hall.bevel(PANEL, span, 1., [-4., 4.], [h, h + 1.5], 0.5);
            }
            if i == 2 || i == 4 {
                hall.bevel(SLOT, [6., 8.], 1., [-7., 7.], [5.2, h + 1.], 1.);
                hall.bevel(LIGHT, [6.5, 6.9], 1., [-3.4, 3.4], [5.1, 5.22], 0.05);
                if i == 4 {
                    bridge::arch(&mut hall, toe);
                }
            }
            let name = match i {
                0 => "bastion",
                1 | 2 => "guardroom",
                _ => "power_hall",
            };
            hall.place(kit, &format!("{name}.{i}"), at, slope);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::watch::GLASS;
    use super::{Kit, LIGHT, Layout, Section, guard_station};
    use crate::director::live::place::{BED, Design, Environment, Exit, Side, build, check, seam};
    use crate::director::live::creative::{self, compose};
    use pathfind::incursion::{blocks_walk, intersects};
    use serde_json::json;

    #[test]
    fn desk_clears_the_aisle_for_every_bend_on_both_banks() {
        for side in [Side::North, Side::South] {
            for position in 0..=255 {
                let layout = Layout::destination(
                    1,
                    Design {
                        side,
                        section: Some([128, position, 128]),
                        ..Default::default()
                    },
                );
                let mut kit = Kit {
                    origin: [layout.x, 0., BED],
                    prefix: "desk".into(),
                    items: vec![],
                };
                let mut room = Section::default();
                guard_station(&mut room, -layout.side());
                let x = layout.len - 48.;
                let slope = (layout.bend(x + 8.) - layout.bend(x)) / 8.;
                room.place(&mut kit, "guardroom", [x, layout.bend(x), 0.], slope);
                let walk = |u| [layout.x + u, layout.bend(u) - layout.side() * 11.25, BED];
                for h in kit.items.iter().flat_map(|i| &i.hulls) {
                    assert!(
                        !blocks_walk(&h.planes, walk(x), walk(x + 8.)),
                        "{side:?} {position}"
                    );
                }
            }
        }
    }

    #[test]
    fn guard_station_preserves_the_opening_reserve_and_first_proposals() {
        // The live Director prepares this fixed reserve even when the
        // opening uses a pass and no room has been visited yet.
        let (start, _) = creative::opening(3_258_463_312).unwrap();
        let spare = build(
            1,
            &Design {
                environment: Some(Environment::Gorge),
                shape: Some([128; 8]),
                ..Default::default()
            },
        )
        .unwrap();
        seam(&start, &spare).unwrap();
        for seed in [42, 99] {
            let report = compose(&json!({"seed":seed,"signals":[
                [1,1,0,0,0,0], [0.5,0.3,0.7,0,1,0]
            ]}))
            .unwrap();
            assert_eq!(report["opening"]["rejections"], json!([]), "seed {seed}");
            for leg in report["journey"].as_array().unwrap() {
                assert_eq!(
                    leg["rejections"],
                    json!([]),
                    "seed {seed}, slot {}",
                    leg["index"]
                );
            }
        }
    }

    #[test]
    fn guard_station_has_daylight_and_the_bridge_keeps_its_open_span() {
        for side in [Side::North, Side::South] {
            for byte in [0, 128, 255] {
                let layout = Layout::destination(
                    3,
                    Design {
                        side,
                        exit: Exit::Tunnel,
                        environment: Some(Environment::Gorge),
                        shape: Some([byte; 8]),
                        section: Some([byte; 3]),
                        ..Default::default()
                    },
                );
                let mut kit = Kit {
                    origin: [layout.x, 0., BED],
                    prefix: "fort".into(),
                    items: vec![],
                };
                layout.fortress(&mut kit);
                let point = |bay: usize, u: f32, v: f32, h: f32| {
                    let x = layout.len - 64. + 8. * bay as f32;
                    let y = layout.bend(x);
                    let dy = (layout.bend(x + 8.) - y) / 8.;
                    [layout.x + x + u, y + u * dy - layout.side() * v, BED + h]
                };
                let solids: Vec<_> = kit.items.iter().flat_map(|i| &i.hulls).collect();
                let hit = |a, b| {
                    solids
                        .iter()
                        .any(|h| intersects(&h.planes, a, b, 0., 0., 0.))
                };
                let roof = |u| hit(point(2, u, 11.25, 1.8), point(2, u, 11.25, 16.));
                assert!(roof(0.7) && !roof(3.) && roof(5.5));
                assert!(!hit(point(4, 5.81, 11.25, 1.8), point(4, 5.81, 11.25, 16.)));
                // At each eye height a ray reaches the drive or bridge
                // through exactly one pane. An opaque backing or a second
                // glazing surface would hide the view. A body cannot pass.
                for height in [0.6, 1.4] {
                    for (eye, target) in [
                        (point(2, 3.2, 11.25, height), point(2, 3.2, 0., height)),
                        (point(4, 4., 11.25, height), point(5, 7.44, 3.82, height)),
                    ] {
                        let through: Vec<_> = solids
                            .iter()
                            .filter(|h| intersects(&h.planes, eye, target, 0., 0., 0.))
                            .collect();
                        assert_eq!(through.len(), 1, "{side:?} {byte}: {eye:?}");
                        let glass = through[0];
                        assert_eq!(glass.faces.len(), 6);
                        assert!(glass.faces.iter().all(|face| face.material == GLASS));
                        let foot = |[x, y, _]: [f32; 3]| [x, y, BED];
                        assert!(blocks_walk(&glass.planes, foot(eye), foot(target)));
                    }
                }
                // Light and walk use the same opening, including on the
                // tightest bend. The desk stands outside the walking line.
                let desk = point(2, 3., 13.62, 0.64);
                assert!(hit(desk, desk));
                assert!(!hit(point(6, 4., 0., -8.), point(6, 4., 0., -0.8)));
                assert!(!hit(point(6, 4., 0., 0.1), point(6, 4., 0., 12.)));
                for bank in [-1., 1.] {
                    let support = point(5, 1.1, bank * 3.2, -4.);
                    let tip = point(7, 6.6, bank * 5.2, 4.1);
                    assert!(hit(support, support) && hit(tip, tip));
                }
                assert_eq!(
                    kit.items
                        .iter()
                        .filter(|i| i.id.contains(".bridge.edge."))
                        .count(),
                    3
                );
                assert!(
                    kit.items
                        .iter()
                        .all(|i| i.hulls.len() <= crate::director::site::MAX_HULLS)
                );
            }
        }
    }

    #[test]
    fn both_banks_have_a_flank_and_a_bridge_that_really_carries_the_drive() {
        for (side, byte) in [(Side::North, 0), (Side::South, 255)] {
            let design = Design {
                side,
                exit: Exit::Tunnel,
                environment: Some(Environment::Island),
                shape: Some([byte; 8]),
                section: Some([byte; 3]),
                ..Design::default()
            };
            let mut place = build(1, &design).unwrap();
            let next = build(
                2,
                &Design {
                    exit: Exit::Pass,
                    section: None,
                    environment: Some(Environment::Gorge),
                    ..design
                },
            )
            .unwrap();
            seam(&place, &next).unwrap();
            let checks = &place.report["checks"];
            assert_eq!(checks["bridge_spans"], 3);
            assert_eq!(checks["fortress_walk"].as_array().unwrap().len(), 7);
            assert_eq!(next.report["checks"]["bridge_spans"], 0);
            assert_eq!(place.gate.len(), 2);
            for id in &place.gate {
                let leaf = place.instances.iter().find(|i| i.id == *id).unwrap();
                assert!(leaf.hulls.iter().any(|h| h.faces[0].material == LIGHT));
            }
            // Duplicate the last span in place of the middle one. The
            // names and counts still match, but the road has a real gap.
            let end = place
                .instances
                .iter()
                .find(|i| i.id.contains(".bridge.deck.7:"))
                .unwrap()
                .hulls
                .clone();
            let deck = place
                .instances
                .iter_mut()
                .find(|i| i.id.contains(".bridge.deck.6:"))
                .unwrap();
            deck.hulls = end;
            assert!(check::verify(&place, &place.alternative).is_err());
        }
    }
}
