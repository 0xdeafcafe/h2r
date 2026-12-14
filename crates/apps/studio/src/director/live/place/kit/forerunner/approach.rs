//! The launch apron and the landmarks seen on leaving each passage.

use super::{BED, EDGE, FORK, Kit, LIGHT, Layout, MASS, PANEL, SLOT, Section, TECH};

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
    /// A window of sky above the median echoes the solid key on the gate.
    /// Its arms span both roads. Keep the opening at a fixed height above
    /// the road even when the ridge underneath changes between sites.
    pub(super) fn switchback(&self, kit: &mut Kit, y: f32, half_span: f32) {
        let mut frame = Section::default();
        frame.bevel(MASS, [-4., 5.6], 1., [-6.6, 6.6], [-4., 6.2], 2.5);
        frame.bevel(SLOT, [-3.2, 4.8], 1., [-4.8, 4.8], [6.2, 7.8], 0.8);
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
                frame.cut(
                    LIGHT,
                    [front - 0.32, front - 0.2],
                    s,
                    &strip(1.4, 7.8, 1.55, 0.42),
                );
            }
            // Swept vanes extend past the road centres, with a narrow
            // second course beneath each one that reads from below.
            let tip = half_span + 3.;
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
            frame.cut(
                TECH,
                [-3.3, -0.8],
                s,
                &[[8.3, 13.], [10., 10.06], [11.7, 13.], [10., 15.94]],
            );
            frame.cut(
                LIGHT,
                [-3.4, -3.2],
                s,
                &[[9.35, 13.], [10., 11.87], [10.65, 13.], [10., 14.13]],
            );
        }
        frame.place(kit, "aperture", [FORK, y, 0.], 0.);
    }

    pub(super) fn approach(&self, kit: &mut Kit) {
        let mut ribs = Section::default();
        for s in [-1., 1.] {
            // Both sides of the road remain open to the driver. The
            // inward ends of the ribs terminate well above the vehicle.
            ribs.bevel(MASS, [0., 6.], s, [6., 10.], [-1., 1.34], 0.52);
            ribs.cut(
                PANEL,
                [0.4, 3.7],
                s,
                &[[6.6, 1.1], [9.6, 1.1], [9.6, 5.], [8.5, 6.9], [6.6, 5.8]],
            );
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
            ribs.cut(
                LIGHT,
                [-0.04, 0.06],
                s,
                &[[4.4, 5.55], [6.58, 4.29], [6.68, 4.47], [4.4, 5.79]],
            );
            ribs.bevel(TECH, [0.18, 0.47], s, [7.2, 8.52], [1.28, 4.36], 0.48);
            ribs.bevel(LIGHT, [0.1, 0.22], s, [7.7, 7.92], [1.7, 3.75], 0.1);

            // The wash dips away sooner than the ridge. Seat each vane
            // independently and give the lower road a taller signal.
            let mut vane = Section::default();
            let h = if s < 0. { 8. } else { 5. };
            vane.bevel(MASS, [0., 6.], s, [19., 23.], [-3., 1.3], 0.7);
            vane.cut(
                PANEL,
                [0.45, 3.15],
                s,
                &[[19.5, 1.], [22.5, 1.], [22.5, h - 1.73], [19.5, h]],
            );
            vane.cut(
                EDGE,
                [0.1, 0.52],
                s,
                &[[19.8, 1.25], [21.7, 1.25], [21.7, h - 1.7], [19.8, h - 0.6]],
            );
            vane.cut(
                LIGHT,
                [0., 0.13],
                s,
                &[
                    [20.1, 1.55],
                    [20.54, 1.55],
                    [20.54, h - 1.53],
                    [20.1, h - 1.28],
                ],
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

        // A broad inclined foot makes the vertical split legible against
        // the earth. Its outer shoulders fall away towards the two roads.
        let mut foot = Section::default();
        foot.bevel(MASS, [0., 11.], 1., [-11., 11.], [-4., 2.1], 1.7);
        foot.bevel(SLOT, [1., 10.5], 1., [-9.5, 9.5], [2.1, 2.9], 0.42);
        foot.bevel(PANEL, [1.45, 9.5], 1., [-8.7, 8.7], [2.9, 5.9], 2.7);
        for s in [-1., 1.] {
            foot.cut(
                EDGE,
                [0.9, 1.55],
                s,
                &[[1.6, 3.], [7.8, 3.], [7.8, 3.6], [4., 5.8], [1.6, 5.8]],
            );
            foot.cut(
                LIGHT,
                [0.75, 0.98],
                s,
                &[[2.2, 4.92], [4.87, 3.38], [5.64, 3.38], [2.2, 5.37]],
            );
        }
        foot.cut(
            TECH,
            [0.45, 1.57],
            1.,
            &[[0., 0.6], [2.2, 4.4], [0., 8.2], [-2.2, 4.4]],
        );
        foot.cut(
            LIGHT,
            [0.27, 0.52],
            1.,
            &[[0., 2.3], [1.2, 4.4], [0., 6.5], [-1.2, 4.4]],
        );
        foot.batter();
        foot.place(
            kit,
            "plinth",
            [78.5, 0., self.ground_height(89., 0.) - BED],
            0.,
        );
        self.spire(kit, "crown", 89., 0., 1., 22.6);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Approach, Design, Scale, Side};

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
