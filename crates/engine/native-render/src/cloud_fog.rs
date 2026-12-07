//! Low cloud as ground fog (docs/engine/native-render/lighting/clouds-sun-fog.md,
//! "Low cloud is fog"): a cloud layer whose base comes down to the level's
//! ground turns into fog in the air the volumetrics already lay
//! ([`crate::volumes`]: the haze's density and its height over the floor),
//! blending in as the layer lowers, so a layer set low does not draw as a
//! wall of cloud on the terrain.
//!
//! | Layer base `altitude` | The layer draws as |
//! |---|---|
//! | at or above `ground + thickness` | cloud alone ([`low_share`] 0) |
//! | between | cloud and fog, by a smoothstep |
//! | at or below `ground` | the share's worth of ground fog ([`low_share`] 1) |
//!
//! The fog's density is [`GAIN`] times the haze's, scaled by the share and
//! the layer's cover; its height scale is a quarter of the layer's
//! thickness ([`HEIGHT`]).

use sky_clouds::SkyClouds;

/// The haze's density boost at a full share under full cover.
pub const GAIN: f32 = 12.0;
/// The fog's height scale, a quarter of the layer's thickness, clamped to
/// these world units.
pub const HEIGHT: (f32, f32) = (8.0, 150.0);

/// The low-cloud fog of one frame: what [`crate::volumes::Inputs`] takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundFog {
    /// The level's ground, world z: the floor the fog thins away from.
    pub ground: f32,
    /// The haze's density multiplier less 1.
    pub boost: f32,
    /// The height scale the fog thins over, world units.
    pub height: f32,
    /// How much of the layer is fog, 0 to 1.
    pub share: f32,
}

/// The share of a layer with base `altitude` and depth `thickness` that is
/// fog over `ground`: 0 once the base is `thickness` over the ground, 1 at
/// the ground, a smoothstep between.
pub fn low_share(altitude: f32, thickness: f32, ground: f32) -> f32 {
    if !(altitude.is_finite() && thickness.is_finite() && ground.is_finite()) {
        return 0.0;
    }
    let t = ((ground + thickness.max(1.0) - altitude) / thickness.max(1.0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The ground fog `layer` makes over `ground`, none while it stands clear.
pub fn ground_fog(layer: &SkyClouds, ground: f32) -> Option<GroundFog> {
    let share = low_share(layer.altitude, layer.thickness, ground);
    let cover = layer.coverage.clamp(0.0, 1.0);
    (share > 0.0 && cover > 0.0).then(|| GroundFog {
        ground,
        boost: GAIN * share * cover,
        height: (layer.thickness * 0.25).clamp(HEIGHT.0, HEIGHT.1),
        share,
    })
}

/// The layer the last frame drew (the Clouds row on and a layer in force),
/// with the session's overrides over it: the layer the fog is made from.
pub fn drawn_layer() -> Option<SkyClouds> {
    if sky_clouds::drawn() { sky_clouds::get() } else { None }
}

/// How much of the layer still draws as cloud: what the cloud pass keeps
/// (`1 - share`), so the layer fades as the fog takes it.
pub fn cloud_share(layer: &SkyClouds, ground: f32) -> f32 {
    1.0 - low_share(layer.altitude, layer.thickness, ground)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(altitude: f32) -> SkyClouds {
        SkyClouds { altitude, thickness: 100.0, coverage: 0.8, ..SkyClouds::default() }
    }

    /// A layer well over the ground is cloud alone, one at the ground is
    /// fog, and it blends smoothly (monotone, no jump) between.
    #[test]
    fn a_layer_that_comes_down_to_the_ground_turns_to_fog_smoothly() {
        let ground = 10.0;
        assert_eq!(ground_fog(&layer(500.0), ground), None, "high cloud is cloud");
        assert_eq!(ground_fog(&layer(ground + 100.0), ground), None, "its base a thickness up: still cloud");
        let at_ground = ground_fog(&layer(ground), ground).expect("fog");
        assert_eq!(at_ground.share, 1.0);
        assert!(ground_fog(&layer(ground - 50.0), ground).is_some_and(|f| f.share == 1.0), "into the terrain: all fog");
        let mut last = 0.0;
        for step in 0..=110 {
            let altitude = ground + 110.0 - step as f32;
            let share = low_share(altitude, 100.0, ground);
            assert!(share >= last - 1e-6, "monotone as the layer lowers: {share} after {last}");
            assert!(share - last < 0.06, "no jump: {last} to {share} at {altitude}");
            last = share;
        }
        let mid = low_share(ground + 50.0, 100.0, ground);
        assert!((mid - 0.5).abs() < 1e-6, "half way down, half fog: {mid}");
        assert!((cloud_share(&layer(ground + 50.0), ground) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn the_fog_follows_the_cover_and_hugs_the_layers_depth() {
        let thin = SkyClouds { coverage: 0.2, ..layer(0.0) };
        let heavy = SkyClouds { coverage: 1.0, ..layer(0.0) };
        let (a, b) = (ground_fog(&thin, 0.0).unwrap(), ground_fog(&heavy, 0.0).unwrap());
        assert!(a.boost < b.boost && (b.boost - GAIN).abs() < 1e-6);
        assert_eq!(b.height, 25.0, "a quarter of the thickness");
        assert_eq!(ground_fog(&SkyClouds { coverage: 0.0, ..layer(0.0) }, 0.0), None, "no cover, no fog");
        assert_eq!(low_share(f32::NAN, 100.0, 0.0), 0.0);
    }
}
