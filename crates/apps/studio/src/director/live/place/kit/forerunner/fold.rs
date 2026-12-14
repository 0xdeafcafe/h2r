//! The rim road cuts through the inclined shoulder of a buried machine.
//! The wash sees the cleft in its end, the rim sees its underside.
//! Studio brief 723de5383bf16760cbc73f9bbee1a3da9fddffa8fc14a8e5fc9a11973fe9df8f
//! (forerunner-buried-works, valley-landmarks, human-expeditions,
//! encounters-in-section, no approved cards).

use super::{BED, EDGE, Kit, Layout, MASS, PANEL, SLOT, Section};

impl Layout {
    // Ordered from the rim towards the dispatch side.
    // Either drive can be the primary one.
    fn fork_roads(&self, u: f32) -> [[f32; 3]; 2] {
        let a = self.line(u, false);
        let b = self.line(u, true);
        if a[1] * self.side() < b[1] * self.side() {
            [a, b]
        } else {
            [b, a]
        }
    }

    fn fork_cleft(&self, kit: &mut Kit, shape: [u8; 8]) {
        let [_, _, timing, _, relief, cut, link, vault] = shape.map(|n| f32::from(n) / 255.);
        let s = self.side();
        let [rim, wash] = self.fork_roads(44.);
        let span = s * (wash[1] - rim[1]);
        let median = (rim[1] + wash[1]) * 0.5;
        let crown = self.ground_height(44., median).max(rim[2]);
        let mut end = Section::default();
        // Two unequal broken jaws. A low, broad notch opens towards
        // the crossing. An uncut ridge keeps its high central spine.
        let linked = shape[6] >= 128;
        let gap = if linked { 2. + link * 2. } else { 0.7 + link };
        let reach = span * 0.5 - 5.8;
        let peak = 17. + relief * 14. + vault * 7.;
        for dir in [-1., 1.] {
            let outer = dir < 0.;
            let h = if outer {
                peak
            } else {
                peak * (0.46 + 0.32 * cut)
            };
            let front = if outer { -3.75 } else { -2.5 + 2. * timing };
            let back = if outer { 2. + timing } else { 4. };
            let toe = median + dir * s * reach;
            let root = self.ground_height(44., toe).min(wash[2]) - crown - 2.;
            let tip = if outer { gap * 0.35 } else { gap + 0.4 };
            // Scale the bevel with the remaining stone so even the
            // narrowest inside jaw has a convex crown above a wide cut.
            let heel = reach - ((reach - tip) * 0.4).min(1.5);
            end.cut(
                MASS,
                [front, back],
                dir * s,
                &[
                    [gap, root],
                    [reach, root],
                    [reach, h * 0.36],
                    [heel, h * 0.58],
                    [gap, h * 0.58],
                ],
            );
            // The dark joint disappears into the foot. The upper fold
            // projects past it and is visible in profile on the return.
            end.cut(
                SLOT,
                [front + 0.65, back - 0.3],
                dir * s,
                &[
                    [gap + 0.3, h * 0.4],
                    [heel, h * 0.4],
                    [heel, h * 0.76],
                    [gap + 0.3, h * 0.76],
                ],
            );
            end.cut(
                PANEL,
                [front + 0.25, back - 0.65],
                dir * s,
                &[
                    [tip, h * 0.81],
                    [heel, h * 0.63],
                    [reach, h * 0.63],
                    [reach, h * 0.74],
                    [heel, h * 0.89],
                    [tip, h],
                ],
            );
        }
        if !linked {
            end.bevel(
                SLOT,
                [-1., 1.],
                s,
                [-gap - 1., gap + 1.],
                [-3., peak * 0.41],
                1.,
            );
        }
        end.place(kit, "cleft", [44., median, crown - BED], 0.);
    }

    pub(super) fn buried_fork(&self, kit: &mut Kit, shape: [u8; 8]) {
        self.fork_cleft(kit, shape);
        let [_, _, timing, _, relief, cut, _, vault] = shape.map(|n| f32::from(n) / 255.);
        let s = self.side();

        // Separate cantilevers above an open cut, or a continuous gallery
        // pierced by a short shaft of sky. Ends fall inside their chords
        // so no control value creates a sliver of collision.
        let runs = match shape[7] {
            0..=84 => return,
            85..=169 => {
                let t = (shape[7] - 85) as f32 / 84.;
                [
                    [27. - 2.5 * t, 29. + 2. * cut],
                    [39. - 2.5 * t, 45. + 2. * t],
                ]
            }
            _ => [[20., 32.5 + timing], [35.5 - cut, 48.]],
        };
        let deep = shape[7] >= 170;
        let height = 8.6 - 2.5 * vault + 0.8 * relief;

        // Follow every waypoint chord in both axes. Widen on the outside
        // of a bend to keep the normal clearance, including at the joints.
        for start in (20..48).step_by(4) {
            let u = start as f32;
            let [a, inner] = self.fork_roads(u);
            let [b, next_inner] = self.fork_roads(u + 4.);
            let slope = [(b[1] - a[1]) / 4., (b[2] - a[2]) / 4.];
            // The collision sweep can extend three units past either
            // end plane, where the neighbouring chord has another yaw.
            let before = (a[1] - self.fork_roads(u - 4.)[0][1]) / 4.;
            let after = (self.fork_roads(u + 8.)[0][1] - b[1]) / 4.;
            let turn = (before - slope[0]).abs().max((after - slope[0]).abs());
            let width = (3. * (slope[0].hypot(1.) + turn) + 0.75).max(5.5);
            let mut section = Section::default();
            let root = |offset: f32| {
                let y = (a[1] + b[1]) * 0.5 + s * offset;
                (self.ground_height(u + 2., y) - (a[2] + b[2]) * 0.5).min(0.) - 3.
            };
            let outside = -width;
            let depth = 8. + 9. * relief;
            let base = root(outside - 2.);
            // Unbroken rear wall. Its buried face continues well past
            // the exposed underside of both leaves.
            section.cut(
                MASS,
                [0., 4.],
                s,
                &[
                    [outside - depth, base],
                    [outside, base],
                    [outside, height + 1.],
                    [outside - 3., height + 5.],
                    [outside - depth, height + 5.],
                ],
            );
            let separation = ((inner[1] - a[1]) * s).min((next_inner[1] - b[1]) * s);
            for [from, to] in runs {
                if to <= u || from >= u + 4. {
                    continue;
                }
                // Recess the courses at the two exposed ends of each
                // leaf. Keep the roof continuous across chord joints.
                let inset = |depth: f32| [(from + depth - u).max(0.), (to - depth - u).min(4.)];
                // Leave the upstream mouth open while the drives are
                // still parting. A second wall grows into the median
                // only once there is room on both sides of its base.
                let enclosed = deep && separation > width + 10.;
                let lip = if deep { width + 1.5 } else { 1. + 2.5 * cut };
                if enclosed {
                    let sill = root(width + 1.);
                    section.cut(
                        PANEL,
                        inset(0.15),
                        s,
                        &[
                            [width, sill],
                            [width + 3., sill],
                            [width + 3., height + 1.5],
                            [width, height + 1.5],
                        ],
                    );
                }
                section.cut(
                    PANEL,
                    inset(0.06),
                    s,
                    &[
                        [outside - 2., height],
                        [lip - 1., height],
                        [lip, height + 1.],
                        [lip, height + 2.],
                        [outside - 2., height + 4.],
                    ],
                );
                // A dark bevel leads the eye into the daylight cut.
                section.cut(
                    SLOT,
                    inset(0.22),
                    s,
                    &[
                        [outside - 0.5, height - 1.8],
                        [outside, height - 1.8],
                        [outside + 2.5, height],
                        [outside + 2.5, height + 0.25],
                        [outside - 0.5, height + 0.25],
                    ],
                );
                section.cut(
                    EDGE,
                    inset(0.22),
                    s,
                    &[
                        [lip - 2.8, height + 0.15],
                        [lip - 2.4, height - 0.42],
                        [lip - 1.9, height - 0.42],
                        [lip - 1.6, height + 0.15],
                    ],
                );
            }
            section.on_grade(kit, &format!("fold.{start}"), [u, a[1], a[2] - BED], slope);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Approach, Design, MAX_INDEX, Side};

    fn fork(shape: [u8; 8], side: Side, approach: Approach) -> (Layout, Kit) {
        let layout = Layout::destination(
            MAX_INDEX,
            Design {
                shape: Some(shape),
                side,
                approach,
                ..Design::default()
            },
        );
        let mut kit = Kit {
            prefix: "test".into(),
            origin: [layout.x, 0., BED],
            items: vec![],
        };
        layout.buried_fork(&mut kit, shape);
        (layout, kit)
    }

    fn contacts(kit: &Kit, [x, y, z]: [f32; 3], radius: f32, up: f32) -> usize {
        kit.items
            .iter()
            .flat_map(|i| &i.hulls)
            .filter(|h| {
                h.planes.iter().all(|&[a, b, c, d]| {
                    a * x + b * y + c * z + c.min(0.) * up <= d + radius * a.hypot(b)
                })
            })
            .count()
    }

    fn occupied(kit: &Kit, p: [f32; 3], radius: f32, up: f32) -> bool {
        contacts(kit, p, radius, up) > 0
    }

    #[test]
    fn both_roof_leaves_bear_on_the_buried_wall() {
        for byte in [0, 255] {
            let mut shape = [byte; 8];
            shape[7] = 255;
            let (layout, kit) = fork(shape, Side::North, Approach::Split);
            for start in (20..48).step_by(4) {
                let u = start as f32;
                let a = layout.fork_roads(u)[0];
                let b = layout.fork_roads(u + 4.)[0];
                let wall = kit
                    .items
                    .iter()
                    .find(|i| i.id == format!("test.fold.{start}:0"))
                    .unwrap();
                let edge = wall.hulls[0].faces[0]
                    .ring
                    .iter()
                    .map(|p| p[1])
                    .fold(f32::NEG_INFINITY, f32::max);
                let point = |t: f32| {
                    [
                        a[0] + 4. * t,
                        edge - 1. + t * (b[1] - a[1]),
                        a[2] + t * (b[2] - a[2]),
                    ]
                };
                let [x, y, z] = point(0.5);
                let floor = layout.ground_height(u + 2., y - 1.).min(z);
                assert!(occupied(&kit, [x, y - 1., floor - 1.], 0., 0.));
                // At the skylight only the two short returns carry roof.
                for t in [0.0625, 0.9375] {
                    let [x, y, z] = point(t);
                    let seat = z + 6.1 + 0.8 * f32::from(byte) / 255. + 0.5;
                    assert!(contacts(&kit, [x, y, seat], 0., 0.) >= 2);
                }
            }
        }
    }

    #[test]
    fn daylight_over_the_drive_changes_at_both_vault_thresholds() {
        for v in [0, 84, 85, 169, 170, 255] {
            for byte in [0, 255] {
                let mut shape = [byte; 8];
                shape[7] = v;
                let (layout, kit) = fork(shape, Side::South, Approach::Split);
                let shade = |u| occupied(&kit, layout.fork_roads(u)[0], 0., 60.);
                // Cast from the actual roadbed, through the whole depth
                // of both leaves and through the skylight between them.
                let covered = (40..96).filter(|i| shade(*i as f32 * 0.5 + 0.25)).count();
                match v {
                    0..=84 => assert_eq!(covered, 0),
                    85..=169 => assert!((16..=34).contains(&covered)),
                    _ => assert!((50..=54).contains(&covered)),
                }
                assert_eq!(shade(28.), v >= 85);
                assert_eq!(shade(42.), v >= 85);
                assert!(!shade(34.));
                assert!(!occupied(&kit, layout.fork_roads(44.)[1], 0., 60.));
                assert!(
                    kit.items
                        .iter()
                        .flat_map(|i| &i.hulls)
                        .flat_map(|h| &h.faces)
                        .all(|f| f.material != super::super::LIGHT)
                );
            }
        }
    }

    #[test]
    fn footings_clear_both_drives_and_frame_the_crossing_on_return() {
        for (side, approach) in [
            (Side::North, Approach::Split),
            (Side::South, Approach::Switchback),
        ] {
            for span in [0, 255] {
                for link in [127, 128, 255] {
                    let shape = [span, 0, 255, 255, 0, 255, link, 255];
                    let (layout, kit) = fork(shape, side, approach);
                    for i in 64..=224 {
                        let u = i as f32 * 0.25;
                        for road in layout.fork_roads(u) {
                            assert!(!occupied(&kit, road, 3., 4.), "{shape:?} at {road:?}");
                        }
                    }
                    let [a, b] = layout.fork_roads(44.);
                    let y = (a[1] + b[1]) * 0.5;
                    let eye = layout.ground_height(44., y) + 1.;
                    assert_eq!(occupied(&kit, [a[0], y, eye], 0.5, 2.), link < 128);
                    for item in &kit.items {
                        for h in &item.hulls {
                            for (f, &[a, b, c, d]) in h.faces.iter().zip(&h.planes) {
                                let signed = |&[x, y, z]: &[f32; 3]| a * x + b * y + c * z - d;
                                assert!(f.ring.iter().all(|p| signed(p).abs() < 0.002));
                                assert!(
                                    h.faces
                                        .iter()
                                        .flat_map(|f| &f.ring)
                                        .all(|p| { p[0] <= layout.x + 48. && signed(p) < 0.002 }),
                                    "non-convex or past the crossing on {}",
                                    item.id
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}
