//! The cameras of a picture of the clouds (docs/apps/studio/clouds-editor.md,
//! "The pictures"): pure geometry over a `clds` layer.
//!
//! [`look_up`] stands on the ground and looks at the clouds, for the pane's
//! small pictures. [`camera`] goes round the middle of the slab ([`Orbit`]),
//! for `clouds.render`. Both are the game's own render camera
//! (`frame_types::RenderCamera`), so the march draws them as it does a level.
use frame_types::RenderCamera;
use sky_clouds::SkyClouds;

/// The camera's vertical field of view, degrees.
pub const FOV_DEG: f32 = 50.0;

/// Where the camera stands round the layer: yaw from +x towards +y and
/// pitch above the slab's middle, radians, and the distance as a share of
/// the layer's framing ([`framing`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
}

impl Default for Orbit {
    /// From the south-west, a little above the slab.
    fn default() -> Self {
        Self { yaw: -2.4, pitch: 0.3, zoom: 1.0 }
    }
}

/// The distance at zoom 1: the slab and a few cloud tiles in view, inside
/// the march's reach.
pub fn framing(layer: &SkyClouds) -> f32 {
    let size = layer.thickness.max(layer.shape_size) * 2.8;
    size.clamp(800.0, (layer.max_distance * 0.6).max(800.0))
}

/// The middle of the slab above the map's origin, which the camera orbits.
pub fn target(layer: &SkyClouds) -> [f32; 3] {
    [0.0, 0.0, layer.altitude + layer.thickness * 0.5]
}

/// The camera for a picture `size` pixels wide and high.
pub fn camera(layer: &SkyClouds, orbit: &Orbit, size: [u32; 2]) -> RenderCamera {
    let t = target(layer);
    let d = framing(layer) * orbit.zoom;
    let (cp, sp) = (orbit.pitch.cos(), orbit.pitch.sin());
    let dir = [cp * orbit.yaw.cos(), cp * orbit.yaw.sin(), sp];
    let position = [t[0] + dir[0] * d, t[1] + dir[1] * d, t[2] + dir[2] * d];
    let clamp = |v: u32| i16::try_from(v.max(1)).unwrap_or(i16::MAX);
    RenderCamera {
        position,
        forward: [-dir[0], -dir[1], -dir[2]],
        up: [0.0, 0.0, 1.0],
        fov: FOV_DEG.to_radians(),
        projection_xy: None,
        viewport: [0, 0, clamp(size[1]), clamp(size[0])],
        near: 0.5,
        far: (d + layer.max_distance) * 2.0,
    }
}

/// How far over the horizon [`look_up`] looks, in degrees: the horizon is at
/// the picture's foot.
const LOOK_UP: f32 = 24.0;

/// A picture from the ground in the middle of the level, towards `azimuth`
/// (degrees, 0 is +x): up at the clouds, or down at those under it.
pub fn look_up(layer: &SkyClouds, azimuth: f32, size: [u32; 2]) -> RenderCamera {
    let under = layer.altitude + layer.thickness <= 0.0;
    let (up, round) = ((if under { -LOOK_UP } else { LOOK_UP }).to_radians(), azimuth.to_radians());
    RenderCamera {
        position: [0.0; 3],
        forward: [up.cos() * round.cos(), up.cos() * round.sin(), up.sin()],
        far: layer.max_distance * 2.0,
        ..camera(layer, &Orbit::default(), size)
    }
}

#[cfg(test)]
mod tests {
    use frame_types::transform;

    use super::*;

    const SIZE: [u32; 2] = [800, 500];

    /// Where world point `p` falls on the picture, 0..1 (x right, y down);
    /// `None` behind the camera.
    fn project(cam: &RenderCamera, p: [f32; 3]) -> Option<[f32; 2]> {
        let c = transform(&cam.view_projection(), [p[0], p[1], p[2], 1.0]);
        (c[3] > cam.near).then(|| [(c[0] / c[3] + 1.0) * 0.5, (1.0 - c[1] / c[3]) * 0.5])
    }

    #[test]
    fn the_camera_frames_the_slab() {
        let layer = SkyClouds::default();
        let mid = project(&camera(&layer, &Orbit::default(), SIZE), target(&layer)).unwrap();
        assert!((mid[0] - 0.5).abs() < 1e-3 && (mid[1] - 0.5).abs() < 1e-3, "{mid:?}");
        let near = camera(&layer, &Orbit { zoom: 0.5, ..Orbit::default() }, SIZE);
        let far = camera(&layer, &Orbit::default(), SIZE);
        let off = |c: &RenderCamera| (0..3).map(|n| (c.position[n] - target(&layer)[n]).powi(2)).sum::<f32>().sqrt();
        assert!((off(&near) * 2.0 - off(&far)).abs() < 1.0);
    }

    #[test]
    fn a_picture_from_the_ground_looks_at_the_clouds_and_keeps_the_horizon() {
        let over = SkyClouds { altitude: 1_500.0, thickness: 500.0, ..SkyClouds::default() };
        let under = SkyClouds { altitude: -1_500.0, ..over };
        for (layer, up) in [(over, 1.0), (under, -1.0)] {
            let c = look_up(&layer, 90.0, SIZE);
            assert_eq!(c.position, [0.0; 3]);
            assert!(c.forward[2] * up > 0.0 && c.forward[1] > 0.8, "{:?}", c.forward);
            let horizon = project(&c, [0.0, 10_000.0, 0.0]).unwrap();
            assert!((0.0..=1.0).contains(&horizon[1]), "{horizon:?}");
        }
    }
}
