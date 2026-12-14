//! Extrude original cross-sections along the drive. Paired vanes mark a
//! split and an open diamond marks a switchback. The same cuts recur in the
//! galleries, then in the two leaves that retract as the next place opens.

use super::super::Approach;
use super::{BED, Exit, Instance, Kind, Kit, Layout, MAX_INDEX, place_on_chord, site};
use site::{Face, Hull};

mod approach;
mod cliff;

const FORK: f32 = 43.;

const MASS: &str = "starter/forerunner_wall";
const PANEL: &str = "starter/forerunner_panel";
const EDGE: &str = "starter/forerunner_trim";
const SLOT: &str = "starter/forerunner_metal";
const FLOOR: &str = "starter/forerunner_floor";
const TECH: &str = "starter/forerunner_tech";
const LIGHT: &str = "starter/forerunner_light";
// A continuous opaque stripe stays readable from the yard, where
// the individual fixtures on the industrial light map break up.
const INSET: &str = "starter/covenant_light";

#[derive(Default)]
struct Section(Vec<Hull>);

impl Kit {
    // Reuse the same extrusion for a longitudinal section. Rotate both
    // faces and normals a quarter turn before translating into the slot.
    pub(super) fn longitudinal(&mut self, name: &str, mat: &str, y: [f32; 2], xz: &[[f32; 2]]) {
        let mut section = Section::default();
        section.cut(mat, y, -1., xz);
        for hull in &mut section.0 {
            for p in hull.faces.iter_mut().flat_map(|f| &mut f.ring) {
                *p = [-p[1], p[0], p[2]];
            }
            for plane in &mut hull.planes {
                let [a, b, c, d] = *plane;
                *plane = [-b, a, c, d];
            }
        }
        section.place(self, name, [0.; 3], 0.);
    }
}

impl Section {
    /// Convex profile in lateral and vertical coordinates. A reflected
    /// section reverses the ring as well, keeping all normals outward.
    fn cut(&mut self, mat: &str, x: [f32; 2], side: f32, points: &[[f32; 2]]) {
        let mut p: Vec<_> = points.iter().map(|&[y, z]| [side * y, z]).collect();
        let area: f32 = p
            .iter()
            .zip(p.iter().cycle().skip(1))
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
            .sum();
        if area < 0. {
            p.reverse()
        }
        let [a, b] = x;
        let mut faces = vec![
            Face {
                material: mat.into(),
                ring: p.iter().rev().map(|&[y, z]| [a, y, z]).collect(),
            },
            Face {
                material: mat.into(),
                ring: p.iter().map(|&[y, z]| [b, y, z]).collect(),
            },
        ];
        let mut planes = vec![[-1., 0., 0., -a], [1., 0., 0., b]];
        for (&[y, z], &[v, w]) in p.iter().zip(p.iter().cycle().skip(1)) {
            let len = (v - y).hypot(w - z);
            let (ny, nz) = ((w - z) / len, (y - v) / len);
            let finish = match mat {
                MASS | PANEL if nz > 0.8 => FLOOR,
                MASS | PANEL if nz.abs() > 0.05 => EDGE,
                PANEL => MASS,
                _ => mat,
            };
            faces.push(Face {
                material: finish.into(),
                ring: vec![[a, y, z], [a, v, w], [b, v, w], [b, y, z]],
            });
            planes.push([0., ny, nz, ny * y + nz * z]);
        }
        self.0.push(Hull { faces, planes });
    }

    /// A panel with the two top corners clipped, used for footings and ribs.
    fn bevel(&mut self, mat: &str, x: [f32; 2], s: f32, y: [f32; 2], z: [f32; 2], cut: f32) {
        let [l, r] = y;
        let [a, b] = z;
        self.cut(
            mat,
            x,
            s,
            &[
                [l, a],
                [r, a],
                [r, b - cut],
                [r - cut * 0.58, b],
                [l + cut * 0.58, b],
                [l, b - cut],
            ],
        );
    }

    fn place(self, kit: &mut Kit, name: &str, at: [f32; 3], slope: f32) {
        let start = kit.items.len();
        let mut hulls = self.0.into_iter();
        while hulls.len() != 0 {
            kit.items.push(Instance {
                id: format!("{}.{name}:{}", kit.prefix, kit.items.len() - start),
                hulls: hulls.by_ref().take(site::MAX_HULLS).collect(),
            });
        }
        let origin = std::array::from_fn(|i| kit.origin[i] + at[i]);
        place_on_chord(&mut kit.items[start..], origin, [slope, 0.]);
    }
}

impl Layout {
    pub(super) fn monuments(&self, kit: &mut Kit) -> Result<Vec<String>, String> {
        if self.index == 0 {
            self.approach(kit);
        } else {
            let (a, b) = (self.line(FORK, false), self.line(FORK, true));
            let y = (a[1] + b[1]) * 0.5;
            let height = match self.design.kind {
                Kind::Freight => 20.,
                Kind::Shore => 16.,
                Kind::Landing => 24.,
            };
            match self.design.approach {
                Approach::Split => self.spire(kit, "fork", FORK, y, 0.47, height),
                Approach::Switchback => self.switchback(kit, y, (a[1] - b[1]).abs() * 0.5),
            }
        }
        // At extraction the skyline continues beyond the turning court,
        // leaving the open crown as the last reachable landmark.
        self.cliff(
            kit,
            if self.index == MAX_INDEX {
                235.
            } else {
                self.len - 64.
            },
        );
        if self.index == MAX_INDEX {
            self.terminal(kit);
            return Ok(vec![]);
        }
        self.porch(kit);
        self.mouth(kit);
        self.passage(kit);
        Ok(self.seal(kit))
    }

    fn spire(&self, kit: &mut Kit, name: &str, u: f32, y: f32, scale: f32, height: f32) {
        let z = self.ground_height(u, y) - BED;
        let mut section = Section::default();
        // A heavy plinth penetrates the ridge. Offset the halves in depth
        // so the central slit stays readable from both branches.
        let w = scale;
        section.bevel(
            MASS,
            [-6. * w, 8. * w],
            1.,
            [-6. * w, 6. * w],
            [-12., 2.6],
            1.7 * w,
        );
        for s in [-1., 1.] {
            let h = if s == self.side() {
                height
            } else {
                height * 0.76
            };
            let a = if s < 0. { -4. * w } else { -2. * w };
            let b = a + 8. * w;
            // Pair of tapering, asymmetric blades with a deep central slot.
            section.cut(
                PANEL,
                [a, b],
                s,
                &[
                    [0.65 * w, 1.8],
                    [5.7 * w, 1.8],
                    [4.7 * w, h - 4.6 * w],
                    [2.05 * w, h],
                    [0.65 * w, h - 0.8 * w],
                ],
            );
            section.cut(
                SLOT,
                [a - 0.28, a + 0.08],
                s,
                &[
                    [1.1 * w, 3.],
                    [3.8 * w, 3.],
                    [3.8 * w, h - 6. * w],
                    [1.1 * w, h - 1.4 * w],
                ],
            );
            section.cut(
                LIGHT,
                [a - 0.36, a - 0.25],
                s,
                &[
                    [1.46 * w, 5.],
                    [1.98 * w, 5.],
                    [1.98 * w, h - 5. * w],
                    [1.46 * w, h - 4.1 * w],
                ],
            );
            // An outboard kickstand, with a long cantilever above it.
            section.cut(
                MASS,
                [-5. * w, 9. * w],
                s,
                &[
                    [4.7 * w, -3.],
                    [8.3 * w, -3.],
                    [8.3 * w, 3. * w],
                    [5. * w, 8.7 * w],
                    [4.7 * w, 8.7 * w],
                ],
            );
            let top = h * 0.62;
            section.cut(
                EDGE,
                [a + 1.2 * w, b - 1.2 * w],
                s,
                &[
                    [4. * w, top - 4. * w],
                    [9. * w, top - 1.1 * w],
                    [9. * w, top],
                    [4. * w, top],
                ],
            );
        }
        section.place(kit, name, [u, y, z], 0.);
    }

    /// Side galleries have a low half-wall, two entrances (upstream and
    /// downstream), a shoulder-high firing position and a roofed recess.
    fn porch(&self, kit: &mut Kit) {
        for s in [-1., 1.] {
            let mut porch = Section::default();
            porch.cut(
                MASS,
                [-0.15, 10.15],
                s,
                &[
                    [12.7, -1.],
                    [15., -1.],
                    [15., 6.4],
                    [13.7, 6.4],
                    [12.7, 4.7],
                ],
            );
            porch.cut(
                PANEL,
                [0., 10.],
                s,
                &[[5.9, 4.6], [13.7, 4.6], [14.5, 6.], [7.4, 6.], [5.9, 5.2]],
            );
            porch.bevel(MASS, [2.6, 7.4], s, [6.1, 7.1], [-0.5, 0.46], 0.12);
            porch.bevel(TECH, [4.2, 5.8], s, [6., 7.4], [-0.5, 1.45], 0.4);
            // Duck under the bearing between the two high entrances.
            // Its inner face opens out above the firing step.
            porch.cut(
                SLOT,
                [2.45, 7.55],
                s,
                &[[7.6, 3.2], [9.15, 2.3], [13., 2.3], [13., 4.9], [7.6, 4.9]],
            );
            porch.cut(
                LIGHT,
                [2.75, 7.25],
                s,
                &[[10., 2.22], [10.45, 2.22], [10.45, 2.34], [10., 2.34]],
            );
            for x in [0., 8.8] {
                porch.cut(
                    PANEL,
                    [x, x + 1.2],
                    s,
                    &[[6., -0.4], [7.8, -0.4], [7.8, 3.], [6.8, 4.6], [6., 4.6]],
                );
                porch.cut(
                    LIGHT,
                    [x + 0.24, x + 0.96],
                    s,
                    &[[5.92, 1.], [6.01, 1.], [6.01, 3.7], [5.92, 3.7]],
                );
            }
            let name = if s < 0. {
                "gallery.south"
            } else {
                "gallery.north"
            };
            porch.place(kit, name, [self.len - 80., 0., 0.], 0.);
        }
    }

    /// Faceted cheeks lean in over the carriageway. A light slit cleaves
    /// each wing, then continues in the key suspended under the lintel.
    fn mouth(&self, kit: &mut Kit) {
        let mut mouth = Section::default();
        for s in [-1., 1.] {
            let top = if self.design.exit == Exit::Pass {
                14.
            } else {
                17.
            };
            mouth.cut(
                MASS,
                [-3., 0.],
                s,
                &[
                    [7.9, -1.],
                    [14.5, -1.],
                    [14.5, top - 3.5],
                    [12.5, top],
                    [7.9, top - 2.66],
                ],
            );
            mouth.cut(
                PANEL,
                [-3.6, -2.95],
                s,
                &[
                    [8.3, 1.],
                    [13.8, 4.18],
                    [13.8, top - 4.],
                    [12.6, top - 1.92],
                    [8.3, top - 4.4],
                ],
            );
            mouth.cut(
                SLOT,
                [-3.85, -3.54],
                s,
                &[[9., 2.3], [12., 4.03], [12., top - 3.], [9., top - 4.73]],
            );
            mouth.cut(
                INSET,
                [-4., -3.8],
                s,
                &[[10., 4.], [11., 4.58], [11., top - 4.6], [10., top - 5.18]],
            );
            mouth.cut(
                EDGE,
                [-3.1, -0.3],
                s,
                &[[4.7, 9.4], [8., 3.68], [8., 11.6], [4.7, 11.6]],
            );
        }
        mouth.bevel(PANEL, [-3.4, 0.], 1., [-7.9, 7.9], [9.6, 14.6], 3.8);
        mouth.bevel(SLOT, [-3.8, -3.3], 1., [-6.8, 6.8], [9.85, 13.7], 3.);
        mouth.cut(
            INSET,
            [-3.95, -3.7],
            1.,
            &[[-5.9, 10.1], [5.9, 10.1], [5.65, 10.53], [-5.65, 10.53]],
        );
        mouth.cut(
            TECH,
            [-4.3, -2.9],
            1.,
            &[[0., 7.9], [1.68, 10.8], [0., 13.7], [-1.68, 10.8]],
        );
        mouth.cut(
            INSET,
            [-4.48, -4.2],
            1.,
            &[[0., 9.35], [0.84, 10.8], [0., 12.25], [-0.84, 10.8]],
        );
        mouth.place(kit, "portal", [self.len - 64., 0., 0.], 0.);
    }

    /// The lateral sweep bends the ring and the collision planes together.
    /// The service gate is visible through a succession of different vaults.
    fn passage(&self, kit: &mut Kit) {
        for i in 0..8 {
            let u = self.len - 64. + i as f32 * 8.;
            let y = self.bend(u);
            let slope = (self.bend(u + 8.) - y) / 8.;
            let at = [u, y, 0.];
            let mut bank = Section::default();
            let tall = matches!(i, 2..=4);
            let h = if tall { 13. } else { 10. };
            for s in [-1., 1.] {
                // Lower bevel, shadow course, broad wall, cornice.
                bank.cut(
                    MASS,
                    [0., 8.],
                    s,
                    &[[7.4, -1.], [9.8, -1.], [9.8, 2.3], [8.3, 2.3], [7.4, 0.74]],
                );
                bank.cut(
                    PANEL,
                    [0., 8.],
                    s,
                    &[[8.3, 2.3], [10., 2.3], [10., h], [8.3, h]],
                );
                bank.cut(
                    SLOT,
                    [0.45, 7.55],
                    s,
                    &[[8.13, 2.5], [8.32, 2.5], [8.32, 3.3], [8.13, 3.3]],
                );
                bank.cut(
                    LIGHT,
                    [1.15, 6.85],
                    s,
                    &[[8.09, 2.82], [8.15, 2.82], [8.15, 2.98], [8.09, 2.98]],
                );
                if i % 2 == 0 || i == 7 {
                    bank.bevel(EDGE, [0., 1.15], s, [7.1, 8.55], [-0.5, h], 0.36);
                    bank.cut(
                        MASS,
                        [0.04, 1.11],
                        s,
                        &[
                            [5.5, h - 0.55],
                            [7.25, h - 3.58],
                            [8.4, h - 3.58],
                            [8.4, h],
                            [5.5, h],
                        ],
                    );
                }
            }
            bank.place(kit, &format!("cut.{i}"), at, slope);
            if self.design.exit == Exit::Tunnel || matches!(i, 0 | 6 | 7) {
                let mut cap = Section::default();
                if tall && (i == 2 || i == 4) {
                    let span = if i == 2 { [0., 0.9] } else { [7.1, 8.] };
                    cap.bevel(MASS, span, 1., [-8.5, 8.5], [10., 14.], 0.8);
                }
                for s in [-1., 1.] {
                    cap.cut(
                        MASS,
                        [0., 8.],
                        s,
                        &[
                            [4.6, h],
                            [8.4, h - 2.2],
                            [9.4, h - 2.2],
                            [9.4, h + 1.],
                            [4.6, h + 1.],
                        ],
                    );
                    cap.cut(
                        PANEL,
                        [0., 8.],
                        s,
                        &[[0., h], [4.7, h], [4.7, h + 1.2], [0., h + 1.2]],
                    );
                    cap.cut(
                        EDGE,
                        [0., 8.],
                        s,
                        &[[2.35, h - 0.4], [2.95, h - 0.4], [3.18, h], [2.12, h]],
                    );
                    cap.cut(
                        LIGHT,
                        [0.75, 7.25],
                        s,
                        &[
                            [2.52, h - 0.48],
                            [2.78, h - 0.48],
                            [2.78, h - 0.38],
                            [2.52, h - 0.38],
                        ],
                    );
                }
                cap.place(kit, &format!("vault.{i}"), at, slope);
            }
        }
    }

    fn seal(&self, kit: &mut Kit) -> Vec<String> {
        let u = self.len - 12.;
        let y = (self.bend(u - 4.) + self.bend(u + 4.)) * 0.5;
        let before = kit.items.len();
        for s in [-1., 1.] {
            let mut leaf = Section::default();
            // A recessed centre key and two opposing diagonal relief fields.
            // The backing leaf reaches the roof even at the jambs.
            leaf.cut(
                MASS,
                [-0.4, 0.5],
                s,
                &[[0., -1.], [8.7, -1.], [8.7, 10.2], [0., 10.2]],
            );
            leaf.cut(
                PANEL,
                [-0.78, -0.38],
                s,
                &[
                    [0.68, -0.6],
                    [8., -0.6],
                    [8., 1.8],
                    [4.8, 7.34],
                    [0.68, 4.96],
                ],
            );
            leaf.cut(
                EDGE,
                [-0.9, -0.74],
                s,
                &[[0.8, 3.9], [5.3, 1.3], [5.42, 1.68], [0.8, 4.35]],
            );
            leaf.cut(
                EDGE,
                [-0.9, -0.74],
                s,
                &[[5.3, 1.3], [7.4, 1.3], [7.4, 1.68], [5.42, 1.68]],
            );
            leaf.cut(
                SLOT,
                [-0.77, -0.39],
                s,
                &[[0.68, 5.4], [4.95, 7.87], [4.95, 9.6], [0.68, 9.6]],
            );
            leaf.cut(
                TECH,
                [-0.9, -0.77],
                s,
                &[[1.15, 6.4], [4.36, 8.25], [4.36, 9.18], [1.15, 9.18]],
            );
            leaf.bevel(EDGE, [-1., -0.38], s, [0.08, 0.64], [-0.8, 9.8], 0.38);
            leaf.cut(
                LIGHT,
                [-1.07, -0.96],
                s,
                &[[0.22, 1.2], [0.48, 1.2], [0.48, 7.8], [0.22, 8.25]],
            );
            leaf.cut(
                PANEL,
                [-1.18, -0.76],
                s,
                &[[0., 3.2], [1.8, 4.24], [1.8, 5.76], [0., 6.8]],
            );
            leaf.cut(
                LIGHT,
                [-1.25, -1.16],
                s,
                &[[0., 4.], [1.1, 4.64], [1.1, 5.36], [0., 6.]],
            );
            leaf.place(
                kit,
                if s < 0. { "door.left" } else { "door.right" },
                [u, y, 0.],
                0.,
            );
        }
        kit.items[before..].iter().map(|i| i.id.clone()).collect()
    }

    fn terminal(&self, kit: &mut Kit) {
        // An open crown rather than another closed door. The arms meet
        // above the vehicle court, leaving the return line unobstructed.
        let mut frame = Section::default();
        for s in [-1., 1.] {
            frame.bevel(MASS, [-3., 4.], s, [10., 15.], [-1., 7.], 2.);
            frame.cut(
                PANEL,
                [-1.5, 2.],
                s,
                &[
                    [10., 4.],
                    [14., 4.],
                    [14., 9.],
                    [10., 15.9],
                    [8., 15.9],
                    [8., 7.45],
                ],
            );
            frame.cut(
                EDGE,
                [-1., 1.],
                s,
                &[[0., 11.], [9., 5.8], [9., 9.], [0., 14.2]],
            );
            frame.cut(
                LIGHT,
                [-1.1, -0.96],
                s,
                &[[0., 11.6], [7., 7.55], [7., 8.], [0., 12.05]],
            );
        }
        frame.place(kit, "crown", [207., 0., 0.], 0.);
    }
}
