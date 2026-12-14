//! Solar layers in the imported sky mesh (docs/games/h3/objects.md).
//! Move only the painted solar stack. The terrain, installation and
//! distant bodies are already positioned by the sky model.

use super::objects::ObjectVertex;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Layer {
    Static,
    Glare,
    Disc,
}

/// Stored shader paths can have a chart suffix. Match complete material
/// names so that a sunlit structure or sunset cloud never leaves the dome.
pub fn solar_layer(path: &str) -> Layer {
    let leaf = path.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = leaf.split('@').next().unwrap_or_default().to_ascii_lowercase();
    match name.as_str() {
        "sun_halves" | "sun_ring" | "sun_lines" => Layer::Glare,
        "sundisk" | "sun_disk" | "sun_disc" => Layer::Disc,
        n if n.ends_with("_sundisk") => Layer::Disc,
        _ => Layer::Static,
    }
}

/// A rigid disc's centre, from just its own triangles. The section can
/// also hold the entire galaxy. Measure once at upload.
#[derive(Clone, Copy)]
pub(crate) struct Centre {
    position: [f32; 3],
    node: usize,
}

impl Centre {
    pub fn of(vertices: &[ObjectVertex], indices: &[u32]) -> Option<Self> {
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        let node = vertices.get(*indices.first()? as usize)?.nodes[0];
        for &index in indices {
            let v = vertices.get(index as usize)?;
            if v.nodes.iter().zip(v.weights).any(|(&n, weight)| weight > 0.0 && n != node) {
                return None;
            }
            for i in 0..3 {
                lo[i] = lo[i].min(v.position[i]);
                hi[i] = hi[i].max(v.position[i]);
            }
        }
        Some(Self { position: std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5), node: node as usize })
    }

    pub fn world(self, rows: &[[f32; 4]]) -> Option<[f32; 3]> {
        let start = self.node.checked_mul(3)?;
        let node = rows.get(start..start.checked_add(3)?)?;
        let [x, y, z] = self.position;
        Some(std::array::from_fn(|i| {
            let [a, b, c, t] = node[i];
            x * a + y * b + z * c + t
        }))
    }
}

/// The true sun, including after the moon takes over world illumination.
/// A view without a light or with the original sky keeps the authored pose.
pub(crate) fn motion(eye: [f32; 3], disc: impl FnOnce() -> Option<[f32; 3]>) -> Option<Motion> {
    if !native_render::day_cycle::sky_3d() {
        return None;
    }
    let tint = native_render::atmosphere::noted_tint()?;
    // The painted disc can be off the light's axis. Take it to the true
    // sun around this view's eye, using the same turn for every layer.
    let mut motion = Motion { from: tint.authored, to: tint.to_sun, eye: None, visible: tint.dome > 0.0 };
    if let Some(centre) = disc() {
        motion.align(centre, eye);
    }
    Some(motion)
}

#[derive(Clone, Copy)]
pub(crate) struct Motion {
    from: [f32; 3],
    to: [f32; 3],
    eye: Option<[f32; 3]>,
    pub visible: bool,
}

impl Motion {
    fn align(&mut self, centre: [f32; 3], eye: [f32; 3]) {
        let v: [f32; 3] = std::array::from_fn(|i| centre[i] - eye[i]);
        let length = v[0].hypot(v[1]).hypot(v[2]);
        if length.is_finite() && length > 1e-5 {
            self.from = v.map(|x| x / length);
            self.eye = Some(eye);
        }
    }

    /// Rotate every node about the same origin. Rotating the
    /// translations about each node separately would split the sun's layers.
    pub fn pose(self, rows: &[[f32; 4]]) -> std::borrow::Cow<'_, [[f32; 4]]> {
        if self.from == self.to || rows.len() < 3 {
            return rows.into();
        }
        let origin = self.eye.unwrap_or_else(|| std::array::from_fn(|i| rows[i][3]));
        let mut out = rows.to_vec();
        for node in out.chunks_exact_mut(3) {
            for j in 0..4 {
                let pivot = if j == 3 { origin } else { [0.0; 3] };
                let v = std::array::from_fn(|i| node[i][j] - pivot[i]);
                let turned = crate::day::turn(v, self.from, self.to);
                for i in 0..3 {
                    node[i][j] = pivot[i] + turned[i];
                }
            }
        }
        out.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_solar_stack_moves() {
        for layer in ["sun_halves", "sun_ring", "sun_lines", "sundisk", "sky_03_sundisk"] {
            assert_ne!(solar_layer(&format!(r"halo3\sky\shaders\{layer}@none")), Layer::Static);
        }
        for layer in ["sky_00_sun_structure", "galaxy_dust", "planetoid", "waste_metal_finger_sky", "ark_dome", "sunset"] {
            assert_eq!(solar_layer(layer), Layer::Static);
        }
    }

    #[test]
    fn disc_in_a_shared_section_aligns_to_the_light_even_at_noon() {
        assert_eq!(solar_layer("sundisk@none"), Layer::Disc);
        let vertices = [[1000., 500., -400.], [6., 1., -1.], [6., 3., 1.], [6., 3., -1.]]
            .map(|position| ObjectVertex { position, weights: [1., 0., 0., 0.], ..Default::default() });
        let disc = Centre::of(&vertices, &[1, 2, 3]).unwrap();
        let pose = [[1., 0., 0., 5.], [0., 1., 0., -2.], [0., 0., 1., 8.]];
        let mut sun = Motion { from: [0., 1., 0.], to: [0., 1., 0.], eye: None, visible: true };
        let eye = [3., 0., 8.];
        sun.align(disc.world(&pose).unwrap(), eye);
        assert_eq!(disc.world(&sun.pose(&pose)), Some([3., 8., 8.]));
        assert!(disc.world(&[]).is_none());
    }

    #[test]
    fn a_turn_preserves_the_centre_and_relative_offsets_and_noon_is_exact() {
        let mut pose = [[1., 0., 0., 5.], [0., 1., 0., -2.], [0., 0., 1., 8.]].repeat(2);
        pose[3][3] += 4.;
        let sun = Motion { from: [1., 0., 0.], to: [0., 1., 0.], eye: None, visible: true };
        let turned = sun.pose(&pose);
        assert_eq!(turned[0], [0., -1., 0., 5.]);
        assert_eq!(turned[1], [1., 0., 0., -2.]);
        assert_eq!(turned[2], pose[2]);
        assert_eq!(turned[3][3], 5.);
        assert_eq!(turned[4][3], 2.);
        let noon = Motion { to: sun.from, ..sun };
        assert!(matches!(noon.pose(&pose), std::borrow::Cow::Borrowed(_)));
    }
}
