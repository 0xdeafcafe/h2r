//! The light a Halo 3 plant is kept with in Halo 2's decorator cache
//! (docs/games/h3/plants.md): made by the importer, moved to the view's
//! own exposure by the renderer.

/// The albedo a plant's kept light is right for.
pub const ALBEDO: f32 = 0.2;

/// The stops a level's plants are made at: what its camera holds, or the
/// middle of what it moves between when it follows the picture (`auto`).
pub fn stops(auto: bool, exposure: f32, [low, high]: [f32; 2]) -> f32 {
    match auto {
        true => (low + high) / 2.0,
        false => exposure.clamp(low.min(high), high.max(low)),
    }
}

/// The light kept, 0 to 1, for an exposed one. Halo 2 draws
/// `texel * 2 * light`, both ends in the frame's gamma; Halo 3 draws the
/// root of its tone curve, `1.5 x - 0.5 x^3` of the lit colour. The two are
/// one at [`ALBEDO`].
pub fn kept(exposed: f32) -> f32 {
    let x = (exposed.max(0.0) * ALBEDO).min(1.0);
    (x * (1.5 - 0.5 * x * x)).sqrt() / ALBEDO.sqrt() * 0.5
}

/// The exposed light [`kept`] is made of: it only rises, so halving finds it.
pub fn exposed(light: f32) -> f32 {
    let (mut low, mut high) = (0.0f32, 1.0 / ALBEDO);
    for _ in 0..24 {
        let mid = (low + high) / 2.0;
        match kept(mid) < light {
            true => low = mid,
            false => high = mid,
        }
    }
    low
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_light_gives_back_the_exposed_one() {
        for light in [0.01, 0.2, 1.0, 3.0] {
            assert!((exposed(kept(light)) / light - 1.0).abs() < 0.01, "{light}: {}", exposed(kept(light)));
        }
    }

    #[test]
    fn a_camera_that_follows_the_picture_is_taken_half_way() {
        assert_eq!(stops(true, 9.0, [0.5, 3.5]), 2.0);
        assert_eq!(stops(false, 9.0, [0.5, 3.5]), 3.5);
    }
}
