//! Natural cover on the shoulders and exposed ends of the installations.
//! A large fractured rock and its smaller scree share one landing. Their
//! hulls are grounded on the same half-unit surface sent to the game.

use super::{Kind, Kit, Layout, MAX_INDEX, Part, Patch, site};
use crate::director::{templates, terrain::Ground};

/// Place a fractured outcrop with a lower skirt of rubble. Keep a clear
/// vehicle line even at the outside of the scatter radius.
fn outcrop(parts: &mut Vec<Part>, u: f32, y: f32, size: f32) {
    let at = [u, y];
    parts.push(Part::Rocks {
        at,
        radius: 1.3,
        count: 2,
        size: [size * 0.72, size],
    });
    parts.push(Part::Rocks {
        at,
        radius: size * 0.85,
        count: 4,
        size: [size * 0.12, size * 0.5],
    });
}

impl Layout {
    pub(super) fn rocks(&self, kit: &mut Kit, patches: &[Patch]) -> Result<(), String> {
        let left = if self.index == 0 { -32. } else { self.x };
        let width = ((self.x + self.len - left) * 2.) as usize + 1;
        let mut ground = Ground {
            at: [left, -96.],
            size: [width, 385],
            step: 0.5,
            z: vec![None; width * 385],
        };
        for p in patches {
            let x = (p.at[0] * 32 - left as i32) as usize * 2;
            let y = (p.at[1] * 32 + 96) as usize * 2;
            for j in 0..=64 {
                for i in 0..=64 {
                    ground.z[(y + j) * width + x + i] = Some(p.z(i, j));
                }
            }
        }

        let mut parts = Vec::new();
        if self.index == 0 {
            // Leave the crest open on the lookout side. The lower wash
            // runs between successive tongues of rock and the centre fin.
            for (u, y, size) in [
                (-8., -15., 4.3),
                (6., 13.6, 5.1),
                (8., -11., 3.3),
                (30., -12., 3.5),
                (32., 14., 4.),
                (46., 37., 5.9),
                (57., -4., 5.6),
                (61., 31., 4.3),
                (73., -38., 4.5),
                (80., 15., 2.9),
                (92., -17., 4.8),
                (108., -37., 4.2),
                (116., 31., 5.2),
                (127., -28.5, 5.4),
                (135., 17., 3.8),
                (144., -35., 5.7),
            ] {
                outcrop(&mut parts, u, y, size);
            }
        } else {
            // Bind the shoulders to the chosen switchback rather than a
            // fixed axis. Mirroring the base also mirrors its approach.
            let s = self.side();
            for (u, dir, size) in [
                (23., -1., 3.5),
                (29., 1., 3.9),
                (46., -1., 5.1),
                (47., 1., 4.5),
            ] {
                let a = self.line(u, false)[1] * s;
                let b = self.line(u, true)[1] * s;
                let outside = if dir > 0. { a.max(b) } else { a.min(b) };
                outcrop(&mut parts, u, (outside + dir * 12.) * s, size);
            }
            // Keep the yard, ramp, pier and arrival volumes untouched.
            // The loose line at the water's edge follows the strand.
            let far = match self.design.kind {
                Kind::Freight => &[(63., 58., 4.3), (100., 54., 5.5), (131., 58., 4.)][..],
                Kind::Shore => &[
                    (61., 54., 3.3),
                    (85., 57., 2.),
                    (98., 54., 3.7),
                    (131., 56., 2.6),
                    (146., 55., 5.),
                ][..],
                Kind::Landing => &[(72., 55., 5.2), (118., 55., 5.7)][..],
            };
            for &(u, v, size) in far {
                outcrop(&mut parts, u, -s * v, size);
            }
            outcrop(&mut parts, 71., s * 56., 5.4);
            outcrop(&mut parts, 149., s * 39., 4.5);
            outcrop(&mut parts, 169., -s * 33., 5.2);
            if self.index == MAX_INDEX {
                outcrop(&mut parts, 190., s * 24., 3.7);
                outcrop(&mut parts, 217., -s * 24., 5.);
            }
        }
        let spec = site::Spec {
            seed: 2103 + u64::from(self.index),
            at: [self.x, 0.],
            parts,
            materials: site::Materials {
                rock: templates::roles_for("incursion").resolve("role:ground.rock")?,
                ..Default::default()
            },
            ..Default::default()
        };
        kit.items
            .extend(site::build(&spec, &format!("{}.stone", kit.prefix), Some(&ground))?.instances);
        Ok(())
    }
}
