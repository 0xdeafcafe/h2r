//! Solar layers in the imported sky mesh (docs/games/h3/objects.md).
//! Move only the painted solar stack. The terrain, installation and
//! distant bodies are already positioned by the sky model.

/// Stored shader paths can have a chart suffix. Match complete material
/// names so that a sunlit structure or sunset cloud never leaves the dome.
pub fn solar_layer(path: &str) -> bool {
    let leaf = path.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = leaf.split('@').next().unwrap_or_default().to_ascii_lowercase();
    matches!(name.as_str(), "sun_halves" | "sun_ring" | "sun_lines" | "sundisk" | "sun_disk" | "sun_disc")
        || name.ends_with("_sundisk")
}

/// The true sun, including after the moon takes over world illumination.
/// A view without a light or with the original sky keeps the authored pose.
pub(crate) fn motion() -> Option<Motion> {
    if !native_render::day_cycle::sky_3d() {
        return None;
    }
    let tint = native_render::atmosphere::noted_tint()?;
    Some(Motion { from: tint.authored, to: tint.to_sun, visible: tint.dome > 0.0 })
}

#[derive(Clone, Copy)]
pub(crate) struct Motion {
    from: [f32; 3],
    to: [f32; 3],
    pub visible: bool,
}

impl Motion {
    /// Rotate every node about the same model origin. Rotating the
    /// translations about each node separately would split the sun's layers.
    pub fn pose(self, rows: &[[f32; 4]]) -> std::borrow::Cow<'_, [[f32; 4]]> {
        if self.from == self.to || rows.len() < 3 {
            return rows.into();
        }
        let origin: [f32; 3] = std::array::from_fn(|i| rows[i][3]);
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
            assert!(solar_layer(&format!(r"halo3\sky\shaders\{layer}@none")));
        }
        for layer in ["sky_00_sun_structure", "galaxy_dust", "planetoid", "waste_metal_finger_sky", "ark_dome", "sunset"] {
            assert!(!solar_layer(layer));
        }
    }

    #[test]
    fn a_turn_preserves_the_centre_and_relative_offsets_and_noon_is_exact() {
        let mut pose = [[1., 0., 0., 5.], [0., 1., 0., -2.], [0., 0., 1., 8.]].repeat(2);
        pose[3][3] += 4.;
        let sun = Motion { from: [1., 0., 0.], to: [0., 1., 0.], visible: true };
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
