//! The light a picture of a thing alone is seen in.

use scenario_core::geometry::{Camera, cross, dot, normalize};

/// Fill, and two lamps. Halo's object pass doubles these colours, and each
/// direction is the way the light travels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub ambient: [f32; 3],
    pub key: [f32; 3],
    pub key_travels: [f32; 3],
    pub rim: [f32; 3],
    pub rim_travels: [f32; 3],
}

impl Light {
    /// What a surface facing `normal` gets of it, in full units.
    pub fn diffuse(&self, normal: [f32; 3]) -> [f32; 3] {
        let key = (-dot(normal, self.key_travels)).max(0.0);
        let rim = (-dot(normal, self.rim_travels)).max(0.0);
        std::array::from_fn(|c| 2.0 * (self.ambient[c] + key * self.key[c] + rim * self.rim[c]))
    }
}

/// Neutral fill, a broad key from above camera left and a rim from the far
/// side. Even a surface receiving both lamps in full stays below 1.0 at the
/// standard brightness.
pub fn studio(camera: &Camera) -> Light {
    let [forward, mut right, mut up] = camera.basis();
    if right == [0.0; 3] {
        let (sine, cosine) = camera.yaw.sin_cos();
        right = [-sine, cosine, 0.0];
        up = cross(right, forward);
    }
    let travels = |along: f32, across: f32, height: f32| {
        normalize(std::array::from_fn(|i| along * forward[i] + across * right[i] - height * up[i]))
    };
    Light {
        ambient: [0.30; 3],
        key: [0.125; 3],
        key_travels: travels(0.82, 0.43, 0.48),
        rim: [0.055; 3],
        rim_travels: travels(-0.88, -0.41, 0.26),
    }
}

/// The brightness a picture has unless it is made brighter, in percent.
pub const DEFAULT_BRIGHTNESS: f32 = 100.0;

/// Display value around 0.30 is already readable under the Studio rig.
/// A very dark base map gets at most three times the shadow exposure.
pub fn auto_brightness(value: Option<f32>) -> f32 {
    let Some(value) = value.filter(|v| v.is_finite()) else { return DEFAULT_BRIGHTNESS };
    let dark = ((0.31 - value) / 0.18).clamp(0.0, 1.0);
    (100.0 + 200.0 * dark * dark * (3.0 - 2.0 * dark)).round()
}

/// The same display-space shoulder as the backdrop pass. All channels
/// share one factor so that brightening a saturated base keeps its hue.
pub fn brighten(colour: [f32; 3], gain: f32) -> [f32; 3] {
    let headroom = 1.0 - colour.into_iter().fold(0.0, f32::max).clamp(0.0, 1.0);
    let factor = 1.0 + (gain - 1.0) * headroom * headroom;
    colour.map(|c| c * factor)
}
