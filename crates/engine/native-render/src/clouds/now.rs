//! What the hour makes of the painted sky the clouds sit in
//! (docs/engine/native-render/post/clouds.md, "The sky cube").
//!
//! The sky cube holds the sky as painted. A frame whose sun moved draws that
//! sky times [`SkyTint`]; the clouds take the same change for what they read
//! of it: the haze's colour, the cap on their brightness and the hue of the
//! sky's light.
use crate::atmosphere::SkyTint;

/// How high over the horizon the low sky is read, and how far aside of the
/// sun, clear of the glow round it. Degrees.
const LOW: f32 = 8.0;
const ASIDE: f32 = 60.0;

/// The last three vectors of the clouds' block (`clouds.wgsl`, `now_up` on).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Now {
    /// The change overhead; the way to the true sun across the ground, x.
    pub up: [f32; 4],
    /// Low towards the sun; the same way, y.
    pub toward: [f32; 4],
    /// Low away from it; what is left of the sky's brightest place.
    pub away: [f32; 4],
}

impl Default for Now {
    /// The sky as painted.
    fn default() -> Self {
        Self::of(None)
    }
}

impl Now {
    pub fn of(tint: Option<&SkyTint>) -> Self {
        let Some(tint) = tint else {
            return Self { up: [1.0, 1.0, 1.0, 1.0], toward: [1.0, 1.0, 1.0, 0.0], away: [1.0; 4] };
        };
        let [x, y, _] = tint.to_sun;
        let across = x.hypot(y);
        let [x, y] = if across > 1e-4 { [x / across, y / across] } else { [1.0, 0.0] };
        let low = |aside: f32| {
            let ((sin, cos), (up, along)) = (aside.to_radians().sin_cos(), LOW.to_radians().sin_cos());
            tint.at([along * (x * cos - y * sin), along * (x * sin + y * cos), up])
        };
        let (up, toward, away) = (tint.at([0.0, 0.0, 1.0]), low(ASIDE), low(180.0));
        let bright = [up, toward, away].map(|[r, g, b]| 0.2126 * r + 0.7152 * g + 0.0722 * b).into_iter().fold(0.0, f32::max);
        let four = |[r, g, b]: [f32; 3], w: f32| [r, g, b, w];
        Self { up: four(up, x), toward: four(toward, y), away: four(away, bright.min(1.0)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sun_that_stands_leaves_the_sky_as_painted() {
        assert_eq!(Now::of(Some(&SkyTint::NONE)), Now::default());
    }

    /// At dusk the sky away from the sun is dimmer than towards it, and the
    /// clouds' cap comes down with the brighter of the two.
    #[test]
    fn a_low_sun_dims_the_far_side_and_the_cap() {
        let dusk = SkyTint {
            zenith: [0.1, 0.12, 0.2],
            toward: [[0.6, 0.35, 0.2]; 3],
            away: [[0.12, 0.12, 0.2]; 3],
            glow: [1.0, 0.6, 0.3],
            to_sun: [0.0, 0.995, 0.1],
            ..SkyTint::NONE
        };
        let now = Now::of(Some(&dusk));
        assert!((now.up[3], now.toward[3]) == (0.0, 1.0), "the way to the sun: {now:?}");
        assert!(now.toward[0] > 2.0 * now.away[0] && now.toward[0] > now.toward[2], "{now:?}");
        assert!(now.away[3] > 0.2 && now.away[3] < 0.6, "the cap follows the sky: {now:?}");
    }
}
