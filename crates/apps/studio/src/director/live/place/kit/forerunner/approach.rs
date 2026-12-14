//! The launch apron and the landmarks seen on leaving each passage.

use super::{BED, EDGE, FORK, Kit, Layout, MASS, PANEL, SLOT, Section};

impl Section {
    /// Tip a facade back 30° so its forward faces catch the sky. Applying
    /// the inverse transpose to each plane keeps the collision coincident.
    pub(super) fn batter(&mut self) {
        let lean = 1. / 3_f32.sqrt();
        for h in &mut self.0 {
            for p in h.faces.iter_mut().flat_map(|f| &mut f.ring) {
                p[0] += lean * p[2];
            }
            for plane in &mut h.planes {
                let [a, b, c, d] = *plane;
                let c = c - a * lean;
                let len = a.hypot(b).hypot(c);
                *plane = [a, b, c, d].map(|v| v / len);
            }
        }
    }
}

impl Layout {
    /// A transverse cut above the switchback. The long arm points
    /// towards dispatch. Keep the void at a fixed height over the road.
    pub(super) fn switchback(&self, kit: &mut Kit, y: f32, half_span: f32) {
        let mut frame = Section::default();
        frame.cut(
            MASS,
            [-4., 5.6],
            self.side(),
            &[
                [-6.6, -6.],
                [6.6, -6.],
                [6.6, 3.],
                [3.8, 7.85],
                [-2.6, 7.85],
                [-6.6, 5.54],
            ],
        );
        let rise = 1. / 3_f32.sqrt();
        for s in [-1., 1.] {
            // The upper pair sits farther back. The four sloping faces
            // meet at the shoulders, leaving the middle completely open.
            for (sign, front) in [(1., -2.8), (-1., -1.8)] {
                let strip = |a: f32, b: f32, inset: f32, width: f32| {
                    let z = |v: f32| 13. + sign * (rise * v - 7.8 + inset);
                    let w = sign * width;
                    [[a, z(a)], [b, z(b)], [b, z(b) + w], [a, z(a) + w]]
                };
                frame.cut(
                    PANEL,
                    [front, 4.6 + sign * 0.4],
                    s,
                    &strip(0., 11.4, 0., 2.9),
                );
                frame.cut(
                    SLOT,
                    [front - 0.25, front + 0.1],
                    s,
                    &strip(0.7, 9.3, 0.8, 1.5),
                );
            }
            // Swept vanes extend past the road centres, with a narrow
            // second course beneath each one that reads from below.
            let tip = half_span + if s == self.side() { 5. } else { 1. };
            let z = |v: f32| 9.5 + (v - 9.) * rise;
            frame.cut(
                MASS,
                [-1., 3.7],
                s,
                &[
                    [9., 9.5],
                    [tip, z(tip)],
                    [tip, z(tip) + 1.55],
                    [tip - 3., z(tip) + 1.55],
                    [9., 13.8],
                ],
            );
            frame.cut(
                EDGE,
                [0., 2.7],
                s,
                &[
                    [8., 7.5],
                    [tip - 2., z(tip - 2.) - 0.8],
                    [tip - 2., z(tip - 2.) + 0.1],
                    [8., 10.5],
                ],
            );
            frame.cut(
                PANEL,
                [-1.24, -0.9],
                s,
                &[
                    [11., z(11.) + 0.55],
                    [tip - 0.8, z(tip - 0.8) + 0.55],
                    [tip - 0.8, z(tip - 0.8) + 1.5],
                    [11., z(11.) + 2.9],
                ],
            );
        }
        frame.place(kit, "aperture", [FORK, y, 0.], 0.);
    }

    pub(super) fn approach(&self, kit: &mut Kit) {
        let mut ribs = Section::default();
        for s in [-1., 1.] {
            // Both sides of the road remain open to the driver. The
            // inward ends of the ribs terminate well above the vehicle.
            let top = if s > 0. { 6.9 } else { 4.3 };
            ribs.cut(
                MASS,
                [0., 5.8],
                s,
                &[
                    [6., -2.4],
                    [11.5, -2.4],
                    [11.5, 1.],
                    [7.7, 3.19],
                    [6., 3.19],
                ],
            );
            ribs.cut(
                PANEL,
                [0.4, 3.7],
                s,
                &[
                    [6.6, 1.1],
                    [9.6, 1.1],
                    [9.6, top - 1.9],
                    [8.5, top],
                    [6.6, top - 1.1],
                ],
            );
            if s > 0. {
                ribs.cut(
                    EDGE,
                    [0.12, 3.15],
                    s,
                    &[[4., 5.3], [6.8, 3.68], [8.6, 6.8], [7.7, 7.32], [4., 6.1]],
                );
                ribs.cut(
                    SLOT,
                    [0.03, 0.18],
                    s,
                    &[[4.28, 5.46], [6.65, 4.09], [7., 4.7], [4.28, 6.]],
                );
            }

            // Seat each remnant independently in the two banks.
            let mut vane = Section::default();
            let h = if s < 0. { 8. } else { 5. };
            vane.cut(
                MASS,
                [0., 5.],
                s,
                &[[19., -4.], [23., -4.], [23., h - 2.31], [19., h]],
            );
            vane.cut(
                SLOT,
                [-0.36, 0.1],
                s,
                &[[19.8, -2.], [21.7, -2.], [21.7, h - 2.1], [19.8, h - 1.]],
            );
            vane.batter();
            vane.place(
                kit,
                if s < 0. { "wash" } else { "ridge" },
                [41., 0., self.ground_height(43., s * 21.) - BED],
                0.,
            );
        }
        ribs.batter();
        ribs.place(
            kit,
            "apron",
            [14., 0., self.ground_height(16., 0.) - BED],
            0.,
        );

        // Two courses disappear at different depths into the ridge.
        // Leave the centre on the original ground all the way through.
        let mut foot = Section::default();
        foot.cut(
            SLOT,
            [-4., 6.],
            1.,
            &[[3.2, -5.], [11., -5.], [11., 1.1], [7., 3.41], [3.2, 3.41]],
        );
        foot.cut(
            MASS,
            [-1., 10.],
            -1.,
            &[[3.8, -6.], [12.2, -6.], [12.2, 2.], [9., 3.85], [3.8, 0.85]],
        );
        foot.batter();
        foot.place(
            kit,
            "plinth",
            [78.5, 0., self.ground_height(89., 0.) - BED],
            0.,
        );
        self.cleft(kit, "crown", 89., 0., 1., 0.88);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Approach, Design, Scale, Side, canyon};

    #[test]
    fn the_crown_has_a_clear_floor_and_sky_between_anchored_stones() {
        let place = canyon().unwrap();
        let stones = place
            .instances
            .iter()
            .filter(|i| i.id.starts_with("live.0.crown:") || i.id.starts_with("live.0.plinth:"))
            .flat_map(|i| &i.hulls)
            .collect::<Vec<_>>();
        assert!(stones.len() <= 12);
        assert_eq!(
            stones
                .iter()
                .filter(|h| h.faces[0].material == super::super::LIGHT)
                .count(),
            1
        );
        let count = |x: f32, y: f32, z: f32| {
            stones
                .iter()
                .filter(|h| {
                    h.planes
                        .iter()
                        .all(|&[a, b, c, d]| a * x + b * y + c * z <= d)
                })
                .count()
        };
        let patch = place.patches.iter().find(|p| p.at == [2, 0]).unwrap();
        let floor = patch.z(50, 0); // (89, 0)
        for s in [-1., 1.] {
            // At both joints the buried stone and cap each overlap
            // the same recessed support.
            assert!(count(89., s * 8.2, floor - 1.) > 0);
            for z in [10., 16.] {
                assert!(count(89., s * 8.2, floor + z * 0.88) >= 2);
            }
        }
        for step in 0..=120 {
            let x = 72. + step as f32 * 0.25;
            for y in [-0.55, 0., 0.55] {
                for z in [0.12, 1.72] {
                    assert_eq!(count(x, y, floor + z), 0);
                }
            }
            // A broad opening through the full depth from the high road.
            let t = (x - 32.) / (89. - 32.);
            for offset in [-3., 0., 3.] {
                assert_eq!(count(x, 7.83 * (1. - t) + offset, 13.2 + 4. * t), 0);
            }
        }
        // The low pass is the shallowest seat for the two overhangs.
        // Each shares solid volume with the lintel below the opening.
        let portal = place
            .instances
            .iter()
            .find(|i| i.id == "live.0.portal:0")
            .unwrap();
        let seat = place.exit[0] - 65.;
        for y in [-6.55, 6.55] {
            let contacts = portal
                .hulls
                .iter()
                .filter(|h| {
                    h.planes
                        .iter()
                        .all(|&[a, b, c, d]| a * seat + b * y + c * (BED + 12.7) <= d)
                })
                .count();
            assert!(contacts >= 2);
        }
    }

    #[test]
    fn switchback_frames_the_sky_and_spans_both_drives() {
        for side in [Side::North, Side::South] {
            for scale in [Scale::Compact, Scale::Wide] {
                let layout = Layout::destination(
                    2,
                    Design {
                        approach: Approach::Switchback,
                        side,
                        scale,
                        ..Default::default()
                    },
                );
                let mut kit = Kit {
                    prefix: "pilot".into(),
                    origin: [layout.x, 0., BED],
                    items: vec![],
                };
                layout.monuments(&mut kit).unwrap();
                assert!(!kit.items.iter().any(|i| i.id.starts_with("pilot.fork:")));
                let pieces: Vec<_> = kit
                    .items
                    .iter()
                    .filter(|i| i.id.starts_with("pilot.aperture:"))
                    .collect();
                assert!((1..=2).contains(&pieces.len()));
                let blocked = |[x, y, z]: [f32; 3], radius: f32, height: f32| {
                    pieces.iter().flat_map(|i| &i.hulls).any(|h| {
                        h.planes.iter().all(|&[a, b, c, d]| {
                            a * x + b * y + c * z + c.min(0.) * height <= d + radius * a.hypot(b)
                        })
                    })
                };
                for alternate in [false, true] {
                    for step in 64..=108 {
                        assert!(!blocked(layout.line(step as f32 * 0.5, alternate), 3., 6.));
                    }
                    // Both tips extend out over the road.
                    assert!(blocked(layout.line(43., alternate), 0., 22.));
                }
                // The bright hole must be visible through the entire
                // depth of the frame from a driver's eye at the port.
                let mid = (layout.line(43., true)[1] + layout.line(43., false)[1]) * 0.5;
                for step in 76..=100 {
                    let u = step as f32 * 0.5;
                    let t = u / 43.;
                    let centre = [layout.x + u, mid * t, BED + 1.2 + t * 11.8];
                    assert!(!blocked(centre, 1.5, 1.));
                }
                for z in [6., 19.] {
                    assert!(blocked([layout.x + 43., mid, BED + z], 0., 0.));
                }
            }
        }
    }
}
