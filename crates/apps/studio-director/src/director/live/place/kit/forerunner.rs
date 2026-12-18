//! Carve the same void at three scales, from a walkable split in the
//! median to the high cuts in the cliff. Each stone is a closed solid.

use super::super::{Approach, WEB_OFFSETS};
use super::{BED, Exit, Instance, Kind, Kit, Layout, MAX_INDEX, Opening, place_on_chord, site};
use site::{Face, Hull};

mod approach;
mod cliff;
mod environment;
mod fold;
mod fortress;
mod launch;
mod veranda;

const FORK: f32 = 43.;

const MASS: &str = "starter/forerunner_wall";
const PANEL: &str = "starter/forerunner_panel";
const SLOT: &str = "starter/forerunner_metal";
const FLOOR: &str = "starter/forerunner_floor";

#[derive(serde::Deserialize)]
struct RoofProfile {
    open: [f32; 4],
    covered: [f32; 4],
}

fn skylights(position: u8) -> [usize; 2] {
    match position {
        0..=84 => [1, 4],
        85..=169 => [2, 4],
        _ => [2, 5],
    }
}

// Shadow predictions for the report. The physical kit keeps its authored
// materials regardless of the fit.
pub(super) fn experimental_roof_finishes(section: Option<[u8; 3]>) -> Option<[&'static str; 5]> {
    let section = section?;
    let breaks = skylights(section[1]);
    Some(std::array::from_fn(|i| {
        let bay = i + 1;
        roof_finish(section, bay, breaks.contains(&bay))
    }))
}

// Draw once per bay so the interrupted slab reads as one surface. Sampling
// has no mutable state and cannot perturb any of the geometry draws.
fn roof_finish(section: [u8; 3], bay: usize, open: bool) -> &'static str {
    static ROOF: std::sync::LazyLock<RoofProfile> = std::sync::LazyLock::new(|| {
        let source = include_str!("../../../../../../../../content/incursion/halo2-surfaces.json");
        let profiles: serde_json::Value = serde_json::from_str(source).expect("surface profiles");
        assert_eq!(profiles["game"], "halo2");
        assert_eq!(profiles["available"], true);
        assert_eq!(
            profiles["roles"],
            serde_json::json!(["metal", "masonry", "panel", "light"])
        );
        serde_json::from_value(profiles["profiles"]["forerunner"].clone())
            .expect("Forerunner surface profile")
    });
    let [a, b, c] = section;
    let mut key = u32::from_le_bytes([a, b, c, bay as u8]);
    // MurmurHash3 finalizer. Mix the bay and all three independent controls.
    key = (key ^ (key >> 16)).wrapping_mul(0x85eb_ca6b);
    key = (key ^ (key >> 13)).wrapping_mul(0xc2b2_ae35);
    key ^= key >> 16;
    let draw = (key >> 8) as f32 / 16_777_216.;
    inert_finish(if open { ROOF.open } else { ROOF.covered }, draw)
}

fn inert_finish([metal, masonry, panel, _light]: [f32; 4], draw: f32) -> &'static str {
    // The roof is dormant. Condition on the non-luminous roles only.
    let total = metal + masonry + panel;
    assert!(metal >= 0. && masonry >= 0. && panel >= 0. && total.is_finite() && total > 0.);
    let sample = draw * total;
    if sample < metal {
        SLOT
    } else if sample < metal + masonry {
        MASS
    } else {
        PANEL
    }
}

#[derive(Default)]
struct Section(Vec<Hull>);

/// Incline each end of an extrusion independently. Its sides are parallel
/// to X so only the cap planes change. X ranges are measured at the foot.
fn blade(
    section: &mut Section,
    mat: &str,
    x: [f32; 2],
    rake: [f32; 2],
    side: f32,
    yz: &[[f32; 2]],
) {
    section.cut(mat, x, side, yz);
    let hull = section.0.last_mut().unwrap();
    for p in hull.faces.iter_mut().flat_map(|face| &mut face.ring) {
        let end = usize::from(p[0] == x[1]);
        p[0] += rake[end] * p[2];
    }
    for (plane, slope) in hull.planes.iter_mut().zip(rake) {
        let [nx, _, _, d] = *plane;
        let len = slope.hypot(1.);
        *plane = [nx / len, 0., -nx * slope / len, d / len];
    }
}

impl Kit {
    pub(super) fn transverse(
        &mut self,
        name: &str,
        mat: &str,
        x: [f32; 2],
        side: f32,
        yz: &[[f32; 2]],
    ) {
        let mut section = Section::default();
        section.cut(mat, x, side, yz);
        section.place(self, name, [0.; 3], 0.);
    }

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
                MASS | PANEL if nz < -0.05 => SLOT,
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
        self.on_grade(kit, name, at, [slope, 0.]);
    }

    fn on_grade(self, kit: &mut Kit, name: &str, at: [f32; 3], slope: [f32; 2]) {
        let start = kit.items.len();
        let mut hulls = self.0.into_iter();
        while hulls.len() != 0 {
            kit.items.push(Instance {
                id: format!("{}.{name}:{}", kit.prefix, kit.items.len() - start),
                hulls: hulls.by_ref().take(site::MAX_HULLS).collect(),
            });
        }
        let origin = std::array::from_fn(|i| kit.origin[i] + at[i]);
        place_on_chord(&mut kit.items[start..], origin, slope);
    }
}

impl Layout {
    pub(super) fn monuments(&self, kit: &mut Kit) -> Result<Vec<String>, String> {
        if self.index == 0 {
            match self.opening() {
                None => self.approach(kit),
                Some(Opening::Facility | Opening::Terrace) => {
                    self.launch(kit);
                    self.spire(kit);
                }
                Some(Opening::Beach | Opening::Alpine) => {}
            }
        } else if let Some(shape) = self.design.shape {
            self.buried_fork(kit, shape);
            if self.design.scale == super::super::Scale::Compact {
                self.veranda(kit, shape, &self.bank_rock()?);
            }
        } else {
            let (a, b) = (self.line(FORK, false), self.line(FORK, true));
            let y = (a[1] + b[1]) * 0.5;
            match self.design.approach {
                Approach::Split => {
                    let height = match self.design.kind {
                        Kind::Freight => 0.7,
                        Kind::Shore => 0.57,
                        Kind::Landing => 0.8,
                    };
                    self.cleft(kit, "fork", FORK, y, 0.37, height);
                }
                Approach::Switchback => self.switchback(kit, y, (a[1] - b[1]).abs() * 0.5),
            }
        }
        // A generated departure always gets the same two choices, even
        // from the opening valley. The shutter only protects unbuilt land.
        if self.design.environment.is_some() || self.opening().is_some() {
            if self.index == MAX_INDEX {
                return Ok(Vec::new());
            }
            if self.design.exit == Exit::Tunnel {
                if self.index == 0 {
                    self.porch(kit);
                }
                self.fortress(kit);
            }
            self.webs(kit);
            return Ok(self.seal(kit));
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
        self.webs(kit);
        Ok(self.seal(kit))
    }

    // Cut a tall, pinched opening right down to the sediment. The
    // projecting stones appear separated head-on. From either road the
    // recessed spine carrying the upper stone comes into view.
    fn cleft(&self, kit: &mut Kit, name: &str, u: f32, y: f32, w: f32, height: f32) {
        let mut frame = Section::default();
        let z = self.ground_height(u, y) - BED;
        for s in [-1., 1.] {
            let intact = s == self.side();
            let front = if intact { -9. } else { -5.5 };
            let mut cut = |mat, [a, b]: [f32; 2], profile: &[[f32; 2]]| {
                let points: Vec<_> = profile.iter().map(|&[v, h]| [w * v, height * h]).collect();
                frame.cut(mat, [a * w, b * w], s, &points);
            };
            // No continuous footing across the slit. The inner bevel
            // starts just above a walk-through at the narrowest point.
            cut(
                MASS,
                [front, 7.],
                &[
                    [2.25, -9.],
                    [11.7, -9.],
                    [11.7, 12.6],
                    [7.5, 12.6],
                    [2.25, 3.5],
                ],
            );
            cut(
                SLOT,
                [-1., 6.2],
                &[[7., 8.], [12.8, 8.], [12.8, 17.], [10., 21.85], [7., 21.85]],
            );
            let (tip, cap) = if intact { (0.8, 30.) } else { (3.8, 23.5) };
            cut(
                PANEL,
                [front + 1.5, 8.],
                &[
                    [tip, 14.4 + (7.5 - tip) * 1.73],
                    [7.5, 14.4],
                    [11.5, 14.4],
                    [11.5, cap - 5.],
                    [8.6, cap],
                    [tip, cap + 0.8],
                ],
            );
            // A snapped outer course on the short side, a long haunch
            // buried past the soil line on the other.
            let shoulder = if intact { 18. } else { 9. };
            cut(
                MASS,
                [front - 0.9, 3.],
                &[
                    [9.4, -8.],
                    [13.6, -8.],
                    [13.6, shoulder - 5.2],
                    [10.6, shoulder],
                    [9.4, shoulder],
                ],
            );
        }
        frame.place(kit, name, [u, y, z], 0.);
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
            porch.bevel(SLOT, [4.2, 5.8], s, [6., 7.4], [-0.5, 1.45], 0.4);
            // Duck under the bearing between the two high entrances.
            // Its inner face opens out above the firing step.
            porch.cut(
                SLOT,
                [2.45, 7.55],
                s,
                &[[7.6, 3.2], [9.15, 2.3], [13., 2.3], [13., 4.9], [7.6, 4.9]],
            );
            for x in [0., 8.8] {
                porch.cut(
                    PANEL,
                    [x, x + 1.2],
                    s,
                    &[[6., -0.4], [7.8, -0.4], [7.8, 3.], [6.8, 4.6], [6., 4.6]],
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

    /// A deep shadow below the broken lintel frames the opening.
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
                [if s == self.side() { -5.2 } else { -4.1 }, -2.95],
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
                [-4., -0.3],
                s,
                &[[4.7, 9.4], [8., 3.68], [8., 11.6], [4.7, 11.6]],
            );
        }
        // Seat the dark soffit behind the leading edge, under a deep hood.
        mouth.bevel(PANEL, [-5.1, 0.], 1., [-7.9, 7.9], [10.8, 14.6], 2.8);
        mouth.bevel(SLOT, [-3.6, 0.], 1., [-7.8, 7.8], [9.6, 11.4], 0.8);
        // Above the compressed drive the lintel parts around a cut of
        // daylight. Both corbels penetrate the lintel at their roots.
        for s in [-1., 1.] {
            let tip = if s == self.side() { 0.65 } else { 3.25 };
            let z = 12.4 + (6.5 - tip) * 1.73;
            mouth.cut(
                MASS,
                [if s == self.side() { -2.8 } else { -1.8 }, 1.5],
                s,
                &[[tip, z], [6.5, 12.4], [9., 12.4], [9., 16.], [tip, z + 3.6]],
            );
        }
        mouth.place(kit, "portal", [self.len - 64., 0., 0.], 0.);
    }

    // Studio fieldbr, no cards or drops. Architecture and scale
    // 401960e4a47290f06ab65e4cb7e35a3df834a0670df2ebfeaa778d2949e83ff2
    // Buried works, human expeditions and encounters in section
    // 77eaa87cbacb6ebe697eca700f9f4f8c4dc135e1db40acd3af6fac8b5c202ea0
    // Forerunner materials and lighting
    // 5645164a3f817031725f0764f4a51e21b1d1572db1511f3341907f94dbcade8c
    // Two breaks straddle the dark turn. The long
    // shoulder changes banks there, exposing its other face on the return.
    fn tunnel_bay(&self, bay: usize, h: f32, shape: [u8; 8]) -> Section {
        let mut cap = Section::default();
        // Legacy shaped plans reused relief, cut and vault from the fork.
        // Preserve their exact rib dimensions when replaying a recording.
        let [projection, position, width] =
            self.design
                .section
                .unwrap_or([shape[4], shape[5], 255 - shape[7]]);
        let relief = f32::from(projection) / 255.;
        let vault = f32::from(255 - width) / 255.;
        let bank = if bay < 3 { self.side() } else { -self.side() };
        for s in [-1., 1.] {
            let lip = if s == bank { 3.8 - relief } else { 4.7 };
            cap.cut(
                MASS,
                [0., 8.],
                s,
                &[
                    [lip, h - 0.3],
                    [8.4, h - 3.],
                    [9.4, h - 3.],
                    [9.4, h + 2.],
                    [lip, h + 2.],
                ],
            );
        }
        // Close only the risers at the changes of ceiling height.
        if bay == 2 || bay == 4 {
            let span = if bay == 2 { [0., 0.9] } else { [7.1, 8.] };
            cap.bevel(MASS, span, 1., [-8.5, 8.5], [10., 14.], 0.8);
        }
        let roof = [[-5., h], [5., h], [5., h + 1.65], [-5., h + 1.65]];
        if skylights(position).contains(&bay) {
            // Both fragments still bear on the full-length shoulders.
            // Wider openings retain at least 1.4 wu of metal at either end.
            let rim = 1.4 + vault;
            cap.cut(PANEL, [0., rim], 1., &roof);
            cap.cut(PANEL, [8. - rim, 8.], 1., &roof);
            return cap;
        }
        cap.cut(PANEL, [0., 8.], 1., &roof);

        // Carry the cut from the feet through a pair of raking knees
        // into the soffit. Recess the crosspiece behind the stone faces.
        // Studio brief 21f40048b8cbc0c8aa221eb64c9571bcad14d2d19fa5b48d2f31d49601b6b3c2
        // (architecture, buried works, Delta Halo, no cards). Bay three
        // always sits between daylight slots. Compress the existing ribs
        // toward that turn, then let the driver see out beneath the next lip.
        let squeeze = self.design.section.map_or(0., |_| {
            let peak = f32::from(projection.saturating_sub(128)) / 127.;
            peak * match bay {
                3 => 1.,
                2 | 4 => 0.55,
                _ => 0.25,
            }
        });
        let depth = 1.1 + 0.65 * vault + 0.9 * squeeze;
        let span = [4. - depth, 4. + depth];
        let clearance = h - 2.6 - 1.4 * relief;
        let underside = clearance + (3.8 - clearance) * squeeze;
        cap.cut(
            SLOT,
            span,
            1.,
            &[
                [-3.4, underside],
                [3.4, underside],
                [5.2, h + 0.2],
                [-5.2, h + 0.2],
            ],
        );
        for s in [-1., 1.] {
            let toe = (if s == bank { 6.35 } else { 6.95 }) - 2.45 * squeeze;
            let spring = underside - (toe - 3.) * 1.2;
            cap.cut(
                MASS,
                span,
                s,
                &[[toe, -0.5], [8.6, -0.5], [8.6, h - 1.], [toe, spring + 3.]],
            );
            cap.cut(
                PANEL,
                [span[0] - 0.55, span[1] + 0.55],
                s,
                &[
                    [3., underside],
                    [toe, spring],
                    [8.45, spring],
                    [8.45, h - 0.8],
                    [3., h - 0.8],
                ],
            );
        }
        cap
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
            // Keep the mouth and both sealed bays common to every route.
            let tunnel = self
                .design
                .shape
                .filter(|_| self.design.exit == Exit::Tunnel && (1..=5).contains(&i));
            for s in [-1., 1.] {
                bank.passage_wall([0., 8.], s, h);
                if tunnel.is_none() && (i % 2 == 0 || i == 7) {
                    bank.bevel(MASS, [0., 1.15], s, [7.1, 8.55], [-0.5, h], 0.36);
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
            if let Some(shape) = tunnel {
                self.tunnel_bay(i, h, shape)
                    .place(kit, &format!("vault.{i}"), at, slope);
            } else if self.design.exit == Exit::Tunnel || matches!(i, 0 | 6 | 7) {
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
                        SLOT,
                        [0., 8.],
                        s,
                        &[[2.35, h - 0.4], [2.95, h - 0.4], [3.18, h], [2.12, h]],
                    );
                }
                cap.place(kit, &format!("vault.{i}"), at, slope);
            }
        }
    }

    // Each successive pair of cheeks falls farther out towards the jambs.
    // The thin backing closes the entire bore independently of the relief.
    // Follow the same straight wall chords as passage(), including the shear.
    fn webs(&self, kit: &mut Kit) {
        for (i, offset) in WEB_OFFSETS.into_iter().enumerate() {
            let u = self.len - offset;
            let bay = self.len - (offset / 8.).ceil() * 8.;
            let slope = (self.bend(bay + 8.) - self.bend(bay)) / 8.;
            let y = self.bend(bay) + slope * (u - bay);
            let mut web = Section::default();
            web.cut(
                SLOT,
                [-0.22, 0.22],
                1.,
                &[[-8.7, -0.5], [8.7, -0.5], [8.7, 10.2], [-8.7, 10.2]],
            );
            let key = 0.45 + i as f32 * 2.;
            for s in [-1., 1.] {
                web.cut(
                    PANEL,
                    [-0.46, -0.2],
                    s,
                    &[
                        [key, -0.3],
                        [8., -0.3],
                        [8., 9.],
                        [key + 2.4, 9.],
                        [key, 4.8],
                    ],
                );
            }
            web.place(kit, &format!("web.{i}"), [u, y, 0.], slope);
        }
    }

    fn seal(&self, kit: &mut Kit) -> Vec<String> {
        let u = self.len - 12.;
        let y = (self.bend(u - 4.) + self.bend(u + 4.)) * 0.5;
        let before = kit.items.len();
        for s in [-1., 1.] {
            let mut leaf = Section::default();
            // The dark backing seals the bore. The cheeks stop short of
            // the joint so the recess opens to daylight with the gate.
            leaf.cut(
                SLOT,
                [-0.4, 0.5],
                s,
                &[[0., -1.], [8.7, -1.], [8.7, 10.2], [0., 10.2]],
            );
            leaf.cut(
                PANEL,
                [-1.22, -0.36],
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
                MASS,
                [-0.94, -0.35],
                s,
                &[[0.68, 5.4], [4.95, 7.87], [4.95, 9.6], [0.68, 9.6]],
            );
            if self.design.exit == Exit::Tunnel
                && (self.design.environment.is_some() || self.opening().is_some())
            {
                fortress::latch(&mut leaf, s);
            }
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
        // The two ends of the crown stop short of one another. Keep
        // the turning court open below the full depth of the cut.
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
            let tip = if s == self.side() { 0.9 } else { 4. };
            let peak = 11. + (9. - tip) * 1.73;
            frame.cut(
                SLOT,
                [-1., 3.],
                s,
                &[[tip, peak], [9., 11.], [12., 11.], [tip, peak + 4.]],
            );
        }
        frame.place(kit, "crown", [207., 0., 0.], 0.);
    }
}

#[cfg(test)]
fn assert_inert<'a>(hulls: impl IntoIterator<Item = &'a Hull>) {
    for face in hulls.into_iter().flat_map(|h| &h.faces) {
        assert!(
            matches!(face.material.as_str(), MASS | PANEL | SLOT | FLOOR),
            "unexpected finish on powered-down stone: {}",
            face.material
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Design, Side, seam};

    #[test]
    fn opening_shells_clear_the_pad_and_frame_different_views() {
        use crate::director::live::place::Scale;

        for (exit, scale, mode) in [
            (Exit::Tunnel, Scale::Compact, Opening::Facility),
            (Exit::Tunnel, Scale::Wide, Opening::Terrace),
            (Exit::Pass, Scale::Compact, Opening::Alpine),
            (Exit::Pass, Scale::Wide, Opening::Beach),
        ] {
            for (side, value) in [(Side::North, 0), (Side::South, 255)] {
                let layout = Layout::start(Design {
                    exit,
                    scale,
                    side,
                    shape: Some([value; 8]),
                    ..Default::default()
                });
                assert_eq!(layout.opening(), Some(mode));
                // solve also checks the two roads, the walk and the shutter.
                let place = layout.solve().unwrap();
                let blocked = |from, to| {
                    place
                        .instances
                        .iter()
                        .flat_map(|i| &i.hulls)
                        .any(|h| hits(h, from, to))
                };
                for x in [-6.5, 0., 6.5] {
                    for y in [-6.5, 0., 6.5] {
                        assert!(!blocked([x, y, 0.04], [x, y, 3.2]), "{mode:?} at {x},{y}");
                    }
                }
                let roof = |y| blocked([0., y, 0.75], [0., y, 18.]);
                assert_eq!(
                    roof(0.),
                    matches!(mode, Opening::Facility | Opening::Terrace)
                );
                assert_eq!(roof(-5.8), mode == Opening::Facility);
                assert_eq!(
                    blocked([0., 0., 0.75], [0., -10., 0.75]),
                    mode == Opening::Facility
                );
            }
        }
    }

    // Clip a full sightline against the published planes. Checking only
    // the roof centre would miss a cornice cutting across the view.
    fn hits(h: &Hull, from: [f32; 3], to: [f32; 3]) -> bool {
        let (mut lo, mut hi) = (0f32, 1f32);
        for &[a, b, c, d] in &h.planes {
            let distance = |[x, y, z]: [f32; 3]| a * x + b * y + c * z - d;
            let (start, end) = (distance(from), distance(to));
            if start > 0. && end > 0. {
                return false;
            }
            if start > 0. {
                lo = lo.max(start / (start - end));
            } else if end > 0. {
                hi = hi.min(start / (start - end));
            }
        }
        lo <= hi
    }

    #[test]
    fn movement_evidence_moves_daylight_in_actual_tunnel_bays() {
        use crate::director::live::creative::policy::propose;

        let mut moved = false;
        for seed in 0..64 {
            let openings = |signals| {
                let design = propose(seed, 1, signals, &[], 0).0.design;
                let section = design.section?;
                let layout = Layout::destination(1, design);
                let mut kit = Kit {
                    prefix: "test".into(),
                    origin: [layout.x, 0., BED],
                    items: vec![],
                };
                layout.passage(&mut kit);
                let mut gaps = Vec::new();
                for bay in 1..=5 {
                    let u = layout.len - 64. + 8. * bay as f32;
                    let x = layout.x + u + 4.;
                    let y = (layout.bend(u) + layout.bend(u + 8.)) * 0.5;
                    let blocked = kit
                        .items
                        .iter()
                        .flat_map(|i| &i.hulls)
                        .any(|h| hits(h, [x, y, BED + 1.4], [x, y, BED + 18.]));
                    if !blocked {
                        gaps.push(bay);
                    }
                }
                assert_eq!(gaps, skylights(section[1]));
                Some(gaps)
            };
            if let (Some(a), Some(b)) = (
                openings([0.5, 1., 0., 0., 0., 0.]),
                openings([1., 0., 1., 0., 1., 1.]),
            ) {
                moved |= a != b;
            }
        }
        assert!(moved);
    }

    #[test]
    fn neural_roofs_report_unlit_predictions_without_changing_the_kit() {
        for (i, material) in [SLOT, MASS, PANEL].into_iter().enumerate() {
            let mut profile = [0., 0., 0., 0.99];
            profile[i] = 0.01;
            for draw in [0., 0.5, 0.99999] {
                assert_eq!(inert_finish(profile, draw), material);
            }
        }
        let shape = [128; 8];
        let section = [128, 128, 127];
        let layout = |section| {
            Layout::destination(
                1,
                Design {
                    exit: Exit::Tunnel,
                    shape: Some(shape),
                    section,
                    ..Design::default()
                },
            )
        };
        assert!(experimental_roof_finishes(None).is_none());
        let predictions = experimental_roof_finishes(Some(section)).unwrap();
        assert_eq!(Some(predictions), experimental_roof_finishes(Some(section)));
        for (i, predicted) in predictions.into_iter().enumerate() {
            let bay = i + 1;
            let h = if matches!(bay, 2..=4) { 13. } else { 10. };
            let roof = layout(Some(section)).tunnel_bay(bay, h, shape);
            let old = layout(None).tunnel_bay(bay, h, shape);
            assert!(matches!(predicted, SLOT | MASS | PANEL));
            assert_eq!(predicted, roof_finish(section, bay, matches!(bay, 2 | 4)));
            assert_eq!(roof.0, old.0);
            assert_inert(&roof.0);
        }
    }

    #[test]
    fn tunnel_section_controls_solve_independently_of_the_fork() {
        // Probe the actual swept hulls. At bay 2 the centre probes see
        // daylight, but the off-axis probes depend on shoulder and width.
        for side in [Side::North, Side::South] {
            for road in [0, 255] {
                for (section, expected) in [
                    ([0, 128, 0], [false, true, false, true]),
                    ([255, 128, 0], [false, true, false, false]),
                    ([0, 128, 255], [false, true, true, true]),
                    ([0, 0, 0], [true, false, false, false]),
                ] {
                    let layout = Layout::destination(
                        1,
                        Design {
                            side,
                            exit: Exit::Tunnel,
                            shape: Some([road; 8]),
                            section: Some(section),
                            ..Design::default()
                        },
                    );
                    let mut kit = Kit {
                        prefix: "test".into(),
                        origin: [layout.x, 0., BED],
                        items: vec![],
                    };
                    layout.passage(&mut kit);
                    let sky = |bay: usize, dx: f32, lateral: f32| {
                        let u = layout.len - 64. + 8. * bay as f32;
                        let y = layout.bend(u) + dx / 8. * (layout.bend(u + 8.) - layout.bend(u));
                        let start = [layout.x + u + dx, y + layout.side() * lateral, BED + 1.4];
                        let end = [start[0], start[1], BED + 18.];
                        !kit.items
                            .iter()
                            .flat_map(|i| &i.hulls)
                            .any(|h| hits(h, start, end))
                    };
                    assert_eq!(
                        [
                            sky(1, 4., 0.),
                            sky(2, 4., 0.),
                            sky(2, 6., 0.),
                            sky(2, 4., 3.3)
                        ],
                        expected,
                        "{side:?} {road} {section:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn tunnel_breaks_show_sky_from_both_approaches_and_pass_stays_open() {
        for (exit, byte, open) in [
            (Exit::Tunnel, Some(0), [true, false, false, true, false]),
            (Exit::Tunnel, Some(128), [false, true, false, true, false]),
            (Exit::Tunnel, Some(255), [false, true, false, false, true]),
            (Exit::Tunnel, None, [false; 5]),
            (Exit::Pass, Some(255), [true; 5]),
        ] {
            let layout = Layout::destination(
                1,
                Design {
                    exit,
                    shape: byte.map(|v| [v; 8]),
                    ..Design::default()
                },
            );
            let mut kit = Kit {
                prefix: "test".into(),
                origin: [layout.x, 0., BED],
                items: vec![],
            };
            layout.monuments(&mut kit).unwrap();
            let blocked = |a, b| {
                kit.items
                    .iter()
                    .flat_map(|i| &i.hulls)
                    .any(|h| hits(h, a, b))
            };
            for (i, daylight) in open.into_iter().enumerate() {
                let u = layout.len - 52. + 8. * i as f32;
                let roof = if matches!(i, 1..=3) { 13. } else { 10. };
                let gap = [layout.x + u, layout.bend(u), BED + roof + 0.8];
                for dx in [-5.5, 5.5] {
                    let eye = [layout.x + u + dx, layout.bend(u + dx), BED + 1.4];
                    let sky = std::array::from_fn(|j| gap[j] + 0.5 * (gap[j] - eye[j]));
                    assert_eq!(
                        !blocked(eye, sky),
                        daylight,
                        "{exit:?} {byte:?} bay {} from {dx}",
                        i + 1
                    );
                }
                if byte.is_some() && exit == Exit::Tunnel && !daylight {
                    // A deep rib crosses the road well below the roof.
                    assert!(blocked(
                        [gap[0], gap[1], BED + 4.],
                        [gap[0], gap[1], BED + roof - 2.5]
                    ));
                }
            }
        }
    }

    #[test]
    fn shaped_drive_keeps_each_seal_and_both_open_sightlines() {
        let next = Layout::destination(MAX_INDEX, Design::default())
            .solve()
            .unwrap();
        assert!(next.report.get("experimental_roof_finishes").is_none());
        for (side, byte) in [(Side::North, 255), (Side::South, 0)] {
            let layout = Layout::destination(
                3,
                Design {
                    side,
                    exit: Exit::Tunnel,
                    shape: Some([byte; 8]),
                    section: Some([255 - byte, byte, byte]),
                    ..Design::default()
                },
            );
            // Exercise the real road, wheel, convexity and portal checks.
            let place = layout.solve().unwrap();
            assert_eq!(
                place.report["experimental_roof_finishes"],
                serde_json::json!(experimental_roof_finishes(layout.design.section).unwrap())
            );
            seam(&place, &next).unwrap();
            let eye = |back: f32| {
                let u = layout.len - back;
                [layout.x + u, layout.bend(u), BED + 1.4]
            };
            let bend = eye(24.);
            let mut landing = next.entry;
            landing[2] += 1.4;
            assert_eq!(place.webs.len(), 3);
            for id in &place.webs {
                let web = place.instances.iter().find(|i| &i.id == id).unwrap();
                assert!(web.hulls.iter().any(|h| hits(h, bend, landing)));
            }
            for item in place.instances.iter().chain(&next.instances) {
                if place.gate.contains(&item.id) || place.webs.contains(&item.id) {
                    continue;
                }
                for (a, b) in [(bend, landing), (eye(68.), eye(44.))] {
                    assert!(
                        item.hulls.iter().all(|h| !hits(h, a, b) && !hits(h, b, a)),
                        "{}",
                        item.id
                    );
                }
            }
        }
    }

    #[test]
    fn unlit_gate_has_a_deep_joint_backed_by_both_leaves() {
        for side in [Side::North, Side::South] {
            let layout = Layout::destination(
                1,
                Design {
                    side,
                    ..Design::default()
                },
            );
            let mut kit = Kit {
                prefix: "test".into(),
                origin: [layout.x, 0., BED],
                items: vec![],
            };
            let gate = layout.monuments(&mut kit).unwrap();
            assert_inert(kit.items.iter().flat_map(|i| &i.hulls));
            assert_eq!(gate, ["test.door.left:0", "test.door.right:0"]);
            let x = layout.x + layout.len - 12.;
            let y = (layout.bend(layout.len - 16.) + layout.bend(layout.len - 8.)) * 0.5;
            let solid = |dx: f32, dy: f32| {
                kit.items
                    .iter()
                    .filter(|i| gate.contains(&i.id))
                    .flat_map(|i| &i.hulls)
                    .any(|h| {
                        h.planes
                            .iter()
                            .all(|&[a, b, c, d]| a * (x + dx) + b * (y + dy) + c * (BED + 3.) <= d)
                    })
            };
            for s in [-1., 1.] {
                assert!(solid(-1., s));
                assert!(!solid(-1., s * 0.3));
                assert!(solid(0., s * 0.3));
            }
        }
    }
}

// Ick 9cb601589447, valley-landmarks and Forerunner architecture.
// The camp is equipment left on an older structure. Keep those objects
// distinct from the walls, even when their material slots coincide.
impl Layout {
    pub(super) fn sanctuary(&self, kit: &mut Kit, first: usize, shape: [u8; 8]) {
        for instance in &mut kit.items[first..] {
            let Some((_, suffix)) = instance.id.rsplit_once('.') else {
                continue;
            };
            let name = suffix.split(':').next().unwrap();
            if !matches!(
                name,
                "walk"
                    | "staging"
                    | "stores"
                    | "stores_floor"
                    | "rails"
                    | "return"
                    | "return_rails"
                    | "lookout"
                    | "cache"
                    | "apron"
                    | "shutter"
                    | "pier"
                    | "piles"
            ) {
                continue;
            }
            for hull in &mut instance.hulls {
                for face in &mut hull.faces {
                    let material = match face.material.as_str() {
                        "starter/human_floor" => FLOOR,
                        "starter/human_concrete" => MASS,
                        "starter/human_wall" => PANEL,
                        "starter/human_trim" | "starter/human_metal" => SLOT,
                        _ => continue,
                    };
                    face.material = material.into();
                }
            }
        }
        // Keep the seaward deck open to the sky. In the cleft a single
        // narrow rib shelters the radio. On the plateau two folded wings
        // turn the upper walk into a gallery with a slit of daylight.
        if self.design.environment.is_some() || self.index == 0 || self.design.kind == Kind::Shore {
            return;
        }
        let s = self.side();
        let d = self.depth();
        let mut section = Section::default();
        let slip = f32::from(shape[0]) / 255.;
        let reach = f32::from(shape[6]) / 255.;
        let mut wing = |a: f32, b: f32, tip: f32, h: f32| {
            // The outer edge of the rear walk is at d + 9.6. Root the
            // bearing beyond it and leave both approaches unobstructed.
            section.cut(
                MASS,
                [a, b],
                s,
                &[
                    [d + 10., -3.],
                    [d + 17., -3.],
                    [d + 17., 1.],
                    [d + 13., h],
                    [d + 10., h],
                ],
            );
            section.cut(
                PANEL,
                [a, b],
                s,
                &[
                    [d + tip, h + 0.65],
                    [d + tip + 1.1, h],
                    [d + 13., h],
                    [d + 12., h + 1.6],
                    [d + tip + 2.2, h + 1.6],
                ],
            );
            section.cut(
                SLOT,
                [a + 0.35, b - 0.35],
                s,
                &[[d + 4., h], [d + 10., h - 2.2], [d + 10., h]],
            );
        };
        match self.design.kind {
            Kind::Landing => {
                let split = 111. + 8. * slip;
                wing(104., split, -3. - 4. * reach, 7.2);
                wing(split + 1.65, 128., -1. - 3. * (1. - reach), 8.6);
            }
            Kind::Freight => wing(111. + 2. * slip, 120., -0.3 - reach, 7.8),
            Kind::Shore => unreachable!(),
        }
        section.place(kit, "gallery_roof", [0.; 3], 0.);
    }
}
