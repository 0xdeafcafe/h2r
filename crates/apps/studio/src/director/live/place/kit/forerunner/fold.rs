//! The rim road cuts through the inclined shoulder of a buried machine.
//! The wash sees the cleft in its end, the rim sees its underside.
//! Studio brief 723de5383bf16760cbc73f9bbee1a3da9fddffa8fc14a8e5fc9a11973fe9df8f
//! (forerunner-buried-works, valley-landmarks, human-expeditions,
//! encounters-in-section, no approved cards).

use super::{Kit, Layout};

mod gallery;
mod monument;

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

    pub(super) fn buried_fork(&self, kit: &mut Kit, shape: [u8; 8]) {
        self.fork_cleft(kit, shape);
        self.fork_gallery(kit, shape);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{BED, LIGHT};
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

    // A tall cylinder expanded against each plane independently can touch
    // the front and back of a raked blade at two incompatible heights.
    // Daylight requires a common interval along the actual vertical ray.
    fn shaded(kit: &Kit, [x, y, z]: [f32; 3]) -> bool {
        kit.items.iter().flat_map(|i| &i.hulls).any(|h| {
            let (mut low, mut high) = (z, z + 60.);
            h.planes.iter().all(|&[a, b, c, d]| {
                let remaining = d - a * x - b * y;
                if c > 0. {
                    high = high.min(remaining / c);
                } else if c < 0. {
                    low = low.max(remaining / c);
                } else {
                    return remaining >= 0.;
                }
                low <= high
            })
        })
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
                let shade = |u| shaded(&kit, layout.fork_roads(u)[0]);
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
                assert!(!shaded(&kit, layout.fork_roads(44.)[1]));
                let seams = kit
                    .items
                    .iter()
                    .filter(|i| i.id.starts_with("test.fold."))
                    .flat_map(|i| &i.hulls)
                    .filter(|h| h.faces.iter().any(|f| f.material == LIGHT));
                assert!(seams.count() <= usize::from(v >= 85));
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
                    // Even the sealed ridge has an uninterrupted sky cut above its throat.
                    for u in 28..=48 {
                        assert!(!shaded(&kit, [layout.x + u as f32, y, eye + 10.]));
                    }
                    let contacts = kit
                        .items
                        .iter()
                        .filter(|i| i.id.starts_with("test.cleft:"))
                        .flat_map(|i| &i.hulls)
                        .filter(|h| h.faces.iter().any(|f| f.material == LIGHT));
                    assert_eq!(contacts.count(), 6);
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
