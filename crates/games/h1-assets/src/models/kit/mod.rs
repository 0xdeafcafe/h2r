//! Original low-detail equipment for the CE sandbox. Coordinates on the
//! design sheet run right, down and toward the viewer, in pixels.
mod heavy;
mod small;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Item {
    Pistol,
    Spiker,
    Shot,
    Hammer,
}

impl Item {
    pub fn faces(self) -> Vec<Face> {
        let mut faces = match self {
            Self::Pistol => small::pistol(),
            Self::Spiker => small::spiker(),
            Self::Shot => heavy::shot(),
            Self::Hammer => return heavy::hammer(),
        };
        // Taper both sides together before projecting UVs. Shared seams
        // (including the drum inlays) must meet at exactly the same depth.
        for [x, y, depth] in faces.iter_mut().flat_map(|f| &mut f.p) {
            *depth *= self.width_scale(*x, *y);
        }
        faces
    }

    fn width_scale(self, x: f32, y: f32) -> f32 {
        let ramp = |v: f32, start: f32, end: f32| ((v - start) / (end - start)).clamp(0., 1.);
        match self {
            // Narrow the jaws, leaving the curved hand loop at full width.
            Self::Pistol => 0.80 + 0.20 * ramp(x, 530., 615.),
            // The tall rear cover is nearest the first-person camera.
            // Keep the grip below it and the spacing between the tusks.
            Self::Spiker => {
                let cover = ramp(y, 420., 368.);
                1. - cover * (0.12 + 0.14 * ramp(x, 475., 710.))
            }
            // Bring the drum faces inward while preserving the rear loop.
            Self::Shot => 0.82 + 0.18 * ramp(x, 800., 860.),
            Self::Hammer => 1.,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Paint {
    Claret,
    Iron,
    Steel,
    Obsidian,
    Grip,
    Amber,
    Gold,
    Violet,
    Edge,
}

impl Paint {
    pub const ALL: [Self; 9] = [
        Self::Claret,
        Self::Iron,
        Self::Steel,
        Self::Obsidian,
        Self::Grip,
        Self::Amber,
        Self::Gold,
        Self::Violet,
        Self::Edge,
    ];

    pub fn rgb(self) -> [u8; 3] {
        match self {
            Self::Claret => [94, 35, 50],
            Self::Iron => [86, 80, 99],
            Self::Steel => [156, 152, 157],
            Self::Obsidian => [47, 39, 52],
            Self::Grip => [68, 51, 48],
            Self::Amber => [255, 181, 47],
            Self::Gold => [202, 122, 40],
            Self::Violet => [75, 58, 85],
            Self::Edge => [210, 202, 193],
        }
    }

    /// Tileable flecks over broad changes in colour. All layers divide
    /// the 64-texel repeat evenly, including at negative UV coordinates.
    pub fn tile(self) -> Vec<u8> {
        fn noise(x: usize, y: usize, scale: usize) -> f32 {
            let at = |i: usize, j: usize| {
                let seed = ((i % (64 / scale)) + 131 * (j % (64 / scale)) + 177) as u32;
                let hash = seed.wrapping_mul(0x9e3779b9);
                let bits = (hash ^ (hash >> 16)).wrapping_mul(0x85ebca6b);
                (bits >> 24) as f32 / 255.0 - 0.5
            };
            let (i, j) = (x / scale, y / scale);
            let (a, b) = (
                (x % scale) as f32 / scale as f32,
                (y % scale) as f32 / scale as f32,
            );
            let row = |j| at(i, j) * (1.0 - a) + at(i + 1, j) * a;
            row(j) * (1.0 - b) + row(j + 1) * b
        }
        let mut pixels = Vec::with_capacity(64 * 64 * 4);
        for y in 0..64 {
            for x in 0..64 {
                let grain = noise(x, y, 1);
                let clouds = noise(x, y, 16) * 0.26 + noise(x, y, 4) * 0.18;
                let tone = match self {
                    Self::Grip => {
                        if y % 8 == 0 {
                            0.69
                        } else {
                            1.0 + grain * 0.21
                        }
                    }
                    Self::Amber => 1.0 + clouds * 0.5,
                    _ => 1.0 + clouds + grain * 0.08,
                };
                pixels.extend(self.rgb().map(|c| (c as f32 * tone).round() as u8));
                pixels.push(255);
            }
        }
        pixels
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Face {
    pub p: [[f32; 3]; 3],
    pub paint: Paint,
}

impl Face {
    /// Use one planar projection per face, keeping texture density fixed
    /// across the two sides, the top and the end caps.
    pub fn uv(&self) -> [[f32; 2]; 3] {
        let [a, b, c] = self.p;
        let u: [f32; 3] = std::array::from_fn(|i| b[i] - a[i]);
        let v: [f32; 3] = std::array::from_fn(|i| c[i] - a[i]);
        let area = |i: usize, j: usize| (u[i] * v[j] - u[j] * v[i]).abs();
        let (s, t) = [(0, 1), (0, 2), (2, 1)]
            .into_iter()
            .max_by(|&(i, j), &(k, l)| area(i, j).total_cmp(&area(k, l)))
            .unwrap();
        self.p.map(|p| [p[s] / 96.0, p[t] / 96.0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taper_keeps_the_side_profile_and_hand_contact_widths() {
        for (item, original, grip) in [
            (Item::Pistol, small::pistol(), [650., 146.]),
            (Item::Spiker, small::spiker(), [784., 440.]),
            (Item::Shot, heavy::shot(), [905., 860.]),
        ] {
            assert_eq!(item.width_scale(grip[0], grip[1]), 1.);
            let mesh = item.faces();
            assert_eq!(mesh.len(), original.len());
            let mut narrower = false;
            for (front, source) in mesh.iter().zip(original) {
                for ([x, y, z], [u, v, w]) in front.p.into_iter().zip(source.p) {
                    assert_eq!([x, y], [u, v]);
                    assert!(z.abs() <= w.abs());
                    narrower |= z.abs() < w.abs();
                }
            }
            assert!(narrower, "{item:?}");
        }
    }

    #[test]
    fn props_stay_in_budget_with_non_degenerate_texture_coordinates() {
        for item in [Item::Pistol, Item::Spiker, Item::Shot, Item::Hammer] {
            let mesh = item.faces();
            assert!((1..=1200).contains(&mesh.len()), "{item:?} {}", mesh.len());
            for face in mesh {
                let [a, b, c] = face.uv();
                let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
                assert!(area.is_finite() && area.abs() > 1e-9, "{item:?} {face:?}");
            }
        }
    }
}
