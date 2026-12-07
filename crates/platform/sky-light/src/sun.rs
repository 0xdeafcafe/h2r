//! The one conversion between a sun's angles and its direction
//! (docs/engine/native-render/lighting/day-night.md, "The convention").
//!
//! Every sun and sky light in the engine, the tools and Studio is a unit
//! vector **towards the sun** (from the lit point to the sun), never the
//! direction the light travels. A shadow falls along its negative.
//!
//! | Axis | Meaning |
//! |---|---|
//! | x, y, z | Halo's world: right-handed, x forward, y left, z up |
//! | `yaw` | radians about z, counter-clockwise seen from above, 0 at +x (so 90 degrees is +y) |
//! | `pitch` | radians up from the horizontal, so a sun above the horizon has a positive pitch |
//!
//! `[cos p cos y, cos p sin y, sin p]` is what retail builds from a sky
//! light's yaw and pitch (`sky +0x78` records, `+0x0c` and `+0x10`): the
//! flare path (`0x0003eec0`) places the lens flare at the camera plus it,
//! so it points at the sun, and the lightmaps agree (a rebaked sun facing
//! cliff matches retail's page only for this sign;
//! docs/engine/native-render/notes/2026-12-07-coagulation-sunlit-dark.md).
//! Delta Approach's sky light, yaw -50 and pitch 35 degrees, is
//! `[0.527, -0.628, 0.574]`.
//!
//! The functions here are pure. Nothing else computes `cos p cos y`; the
//! renderer's `sun_live::sun_direction`, `scenario-edit`'s
//! `scene::sun_direction` and `scene::to_sun`, the light solver's
//! `receiver_to_sky`, Studio's FX preview and the block-out kit's sun all call
//! them.

use std::f32::consts::FRAC_PI_2;

/// The unit vector towards a sun at `yaw` and `pitch` (radians): the
/// retail sky light's vector. The pitch is used as given, so a negative
/// pitch is a sun below the horizon (a vector pointing down); a caller that
/// wants the sun kept above the horizon turns it itself
/// (`scenario_edit::scene::sun_direction`).
pub fn to_sun(yaw: f32, pitch: f32) -> [f32; 3] {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    [cp * cy, cp * sy, sp]
}

/// [`to_sun`] with the pitch held between the nadir and the zenith, as a
/// unit vector: what the live sun takes from `sun.yaw` and `sun.pitch`.
/// Not finite angles give straight up.
pub fn to_sun_held(yaw: f32, pitch: f32) -> [f32; 3] {
    let d = to_sun(yaw, pitch.clamp(-FRAC_PI_2, FRAC_PI_2));
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len.is_finite() && len > 1e-6 { d.map(|c| c / len) } else { [0.0, 0.0, 1.0] }
}

/// The yaw (radians, -pi to pi) and pitch (radians, -pi/2 to pi/2) of a
/// direction towards a sun: the inverse of [`to_sun`]. A zero vector is
/// straight up.
pub fn yaw_pitch(to_sun: [f32; 3]) -> (f32, f32) {
    let len = (to_sun[0] * to_sun[0] + to_sun[1] * to_sun[1] + to_sun[2] * to_sun[2]).sqrt();
    if len < 1e-6 {
        return (0.0, FRAC_PI_2);
    }
    (to_sun[1].atan2(to_sun[0]), (to_sun[2] / len).clamp(-1.0, 1.0).asin())
}

/// The direction a shadow falls along from a sun towards `to_sun`: its
/// negative, so a vertical post's shadow lands on the ground this way from
/// its foot.
pub fn shadow_way(to_sun: [f32; 3]) -> [f32; 3] {
    to_sun.map(|c| -c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
    }

    #[test]
    fn yaw_runs_counter_clockwise_from_x_and_pitch_up() {
        assert!(near(to_sun(0.0, 0.0), [1.0, 0.0, 0.0]));
        assert!(near(to_sun(FRAC_PI_2, 0.0), [0.0, 1.0, 0.0]));
        assert!(near(to_sun(0.0, FRAC_PI_2), [0.0, 0.0, 1.0]));
        assert!(to_sun(0.0, -0.5)[2] < 0.0, "a negative pitch is a sun below the horizon");
    }

    #[test]
    fn delta_approachs_retail_sky_light_is_the_vector_the_census_prints() {
        // `h2 lighting lightmaps 05a_deltaapproach --census`: sun 0, yaw -50,
        // pitch 35 degrees, direction [0.527, -0.628, 0.574].
        let d = to_sun((-50.0f32).to_radians(), 35.0f32.to_radians());
        assert!(near(d, [0.527, -0.628, 0.574]), "{d:?}");
        let (yaw, pitch) = yaw_pitch(d);
        assert!((yaw.to_degrees() + 50.0).abs() < 1e-2 && (pitch.to_degrees() - 35.0).abs() < 1e-2);
    }

    #[test]
    fn held_keeps_a_unit_vector_between_the_poles() {
        assert!(near(to_sun_held(0.0, 3.0), [0.0, 0.0, 1.0]));
        assert!(near(to_sun_held(0.0, -3.0), [0.0, 0.0, -1.0]));
        assert!(near(to_sun_held(f32::NAN, 0.3), [0.0, 0.0, 1.0]));
    }

    #[test]
    fn a_shadow_falls_away_from_the_sun() {
        let sun = to_sun(0.0, 0.6);
        let way = shadow_way(sun);
        assert!(way[0] < 0.0 && way[2] < 0.0, "{way:?}");
    }
}
