//! Open ribs at the lip of the launch apron, two shorter guide vanes
//! beside the turning roads and a split landmark above their median.

use super::{BED, EDGE, Kit, LIGHT, Layout, MASS, PANEL, SLOT, Section, TECH};

impl Section {
    /// Tip a facade back 30° so its forward faces catch the sky. Applying
    /// the inverse transpose to each plane keeps the collision coincident.
    fn batter(&mut self) {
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
