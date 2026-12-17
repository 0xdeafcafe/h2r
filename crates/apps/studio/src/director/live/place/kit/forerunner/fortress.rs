//! Studio reference brief 80e7eae959ca, valley-landmarks, forerunner-terrain
//! and forerunner-buried-works (articles, no cards). A recessed guardroom
//! and power hall share a flank with the drive. The last three chords are
//! open bridge spans with a real void below the wheel tracks.
use super::{FLOOR, Kit, Layout, MASS, PANEL, SLOT, Section};

const LIGHT: &str = "starter/forerunner_light";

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
                let mut edge = Section::default();
                for side in [-1., 1.] {
                    edge.cut(
                        SLOT,
                        span,
                        side,
                        &[[2., -0.7], [4.2, -0.6], [3.3, -2.1], [2.5, -2.1]],
                    );
                    edge.bevel(PANEL, span, side, [4.35, 4.96], [-0.12, 0.44], 0.18);
                    edge.bevel(MASS, [0., 1.4], side, [4.14, 5.25], [-0.7, 1.08], 0.48);
                    if i != 6 {
                        let foot = if i == 5 { [0., 2.] } else { [6., 8.] };
                        edge.cut(
                            MASS,
                            foot,
                            side,
                            &[[1.5, -0.6], [4.2, -0.6], [3.4, -5.], [2.5, -5.]],
                        );
                    }
                }
                edge.place(kit, &format!("bridge.edge.{i}"), at, slope);
                continue;
            }
            let h = if i < 3 { 8. } else { 12. };
            hall.passage_wall(span, -s, h);
            if i == 0 {
                hall.passage_wall(span, s, h);
            } else {
                // Doorways into the flank at each end. A protected cross
                // passage behind the median links both rooms on foot.
                hall.bevel(MASS, span, s, [15., 17.], [-1., h], 1.);
                hall.bevel(PANEL, span, s, [7.8, 15.2], [h - 0.7, h + 1.], 0.48);
                let bulkhead = match i {
                    1 => [5.9, 8.],
                    4 => [0., 2.1],
                    _ => span,
                };
                hall.bevel(PANEL, bulkhead, s, [7., 8.35], [-0.5, h], 0.64);
                if i == 1 || i == 4 {
                    let end = if i == 1 { [0., 1.2] } else { [6.8, 8.] };
                    hall.bevel(MASS, end, s, [7., 15.2], [-0.5, h], 0.8);
                    hall.bevel(SLOT, span, s, [7., 8.35], [4.2, h - 0.2], 0.4);
                } else {
                    // Low cover inside the guard room. Full-height,
                    // inset power banks along the outer wall of the hall.
                    if i == 2 {
                        hall.bevel(PANEL, [1., 4.], s, [8.25, 10.], [-0.3, 0.8], 0.28);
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
                                [12.78, 14.],
                                [4., 4.18],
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
    use crate::director::live::place::{Design, Environment, Exit, Side, build, check, seam};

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
