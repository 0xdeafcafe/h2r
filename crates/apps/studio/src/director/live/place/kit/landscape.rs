//! Natural cover on the shoulders and exposed ends of the installations.
//! A large fractured rock and its smaller scree share one landing. Their
//! hulls are grounded on the same half-unit surface sent to the game.

use super::{Kind, Kit, Layout, MAX_INDEX, Patch, site};
use crate::director::{templates, terrain::Ground};
use forge_shapes::noise::Stream;
use std::f32::consts::TAU;

/// Split stone. All rings use the same irregular angles, so the sides
/// between the broad waist and each narrower end stay planar. Shear the
/// whole solid to give a sloping fracture plane and an off-centre crown.
fn shard(rng: &mut Stream, at: [f32; 3], width: f32, height: f32, mat: &str) -> site::Hull {
    let (sin, cos) = (rng.unit() * TAU).sin_cos();
    let depth = width * rng.range(0.49, 0.89);
    let lean = rng.range(-0.33, 0.33);
    let tilt = rng.range(-0.31, 0.31);
    let points: [_; 6] =
        std::array::from_fn(|i| ((i as f32 + rng.signed() * 0.21) * (TAU / 6.)).sin_cos());
    let ring = |r: f32, h: f32| {
        points.map(|(v, u)| {
            let x = width * (r * u + h * lean);
            let y = depth * r * v;
            [
                x * cos - y * sin,
                x * sin + y * cos,
                height * (h + r * (tilt * u + 0.14 * v)),
            ]
        })
    };
    let base = ring(0.75, -0.68);
    let waist = ring(1., 0.11);
    let cap = ring(rng.range(0.28, 0.68), 0.94);
    let mut faces = Vec::with_capacity(14);
    let mut planes = Vec::with_capacity(14);
    let mut face = |mut ring: Vec<[f32; 3]>| {
        // Compute the normal before translating into the distant slots.
        let p = ring[0];
        let delta = |q: [f32; 3]| [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
        let [a, b, c] = delta(ring[1]);
        let [d, e, f] = delta(ring[2]);
        let n = [b * f - c * e, c * d - a * f, a * e - b * d];
        let len = n[0].hypot(n[1]).hypot(n[2]);
        let [x, y, z] = n.map(|v| v / len);
        for q in &mut ring {
            *q = std::array::from_fn(|i| q[i] + at[i]);
        }
        let [u, v, w] = ring[0];
        planes.push([x, y, z, x * u + y * v + z * w]);
        faces.push(site::Face {
            ring,
            material: mat.into(),
        });
    };
    face(base.into_iter().rev().collect());
    face(cap.to_vec());
    for (low, high) in [(base, waist), (waist, cap)] {
        for i in 0..6 {
            let j = (i + 1) % 6;
            face(vec![low[i], low[j], high[j], high[i]]);
        }
    }
    site::Hull { faces, planes }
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
            parts.extend([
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
            ]);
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
                parts.push((u, (outside + dir * 12.) * s, size));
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
                parts.push((u, -s * v, size));
            }
            parts.push((71., s * 56., 5.4));
            parts.push((149., s * 39., 4.5));
            parts.push((169., -s * 33., 5.2));
            if self.index == MAX_INDEX {
                parts.push((190., s * 24., 3.7));
                parts.push((217., -s * 24., 5.));
            }
        }
        // Stagger the two escarpments. Each high spine has a low apron
        // of broken stone at the toe, with gaps for the views between.
        let near = parts.len();
        let mut rng = Stream::new(2103 + self.index);
        for side in [-1., 1.] {
            let offset = side * rng.range(4., 9.);
            for (u, y, size) in [
                (30., 43., 14.),
                (38., 65., 18.),
                (63., 77., 16.),
                (95., 62., 14.),
                (114., 77., 19.),
                (140., 60., 13.),
                (self.len - 79., 31., 11.),
                (self.len - 70., 42., 17.),
                (self.len - 57., 66., 19.),
                (self.len - 28., 77., 16.),
            ] {
                parts.push((u + offset, side * y, size));
            }
        }
        let roles = templates::roles_for("incursion");
        let earth = roles.resolve("role:ground.rock")?;
        let grey = roles.resolve("starter/covenant_rock")?;
        for (i, (u, y, size)) in parts.into_iter().enumerate() {
            let ridge = i >= near;
            let rise = size
                * if ridge {
                    rng.range(0.8, 1.47)
                } else {
                    rng.range(0.42, 0.76)
                };
            // Each fragment lands independently on the actual collision
            // surface, including where a cluster straddles two shelves.
            let mut hulls = Vec::new();
            let drift = rng.range(-0.12, 0.12);
            for (dx, dy, width, height, mat) in [
                (0., 0., 0.48, 1., if ridge { &grey } else { &earth }),
                (0.37, -0.2 + drift, 0.32, 0.67, &grey),
                (-0.31, -0.26, 0.28, 0.37, &earth),
                (0.07 + drift, -0.48, 0.19, 0.19, &earth),
            ] {
                let x = self.x + u + size * dx;
                let y = y + y.signum() * size * dy;
                let z = ground
                    .sample(x, y)
                    .ok_or_else(|| format!("outcrop beyond terrain at {x},{y}"))?;
                hulls.push(shard(&mut rng, [x, y, z], width * size, height * rise, mat));
            }
            kit.items.push(site::Instance {
                id: format!("{}.stone:{i}", kit.prefix),
                hulls,
            });
        }
        Ok(())
    }
}

#[test]
fn fractured_faces_match_their_collision_even_in_the_last_slot() {
    let mut rng = Stream::new(313);
    for _ in 0..64 {
        let radius = rng.range(0.35, 9.2);
        let rise = rng.range(0.15, 28.);
        let hull = shard(&mut rng, [1240., -76., 48.], radius, rise, "stone");
        assert_eq!(hull.planes.len(), hull.faces.len());
        for (face, &[a, b, c, d]) in hull.faces.iter().zip(&hull.planes) {
            let distance = |&[x, y, z]: &[f32; 3]| a * x + b * y + c * z - d;
            assert!(face.ring.iter().all(|p| distance(p).abs() < 0.002));
            assert!(
                hull.faces
                    .iter()
                    .flat_map(|f| &f.ring)
                    .all(|p| distance(p) < 0.002)
            );
        }
    }
}
