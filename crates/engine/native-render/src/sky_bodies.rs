//! The 3D sky's bodies in the renderer (docs/engine/native-render/notes/
//! 2026-12-07-3d-sky.md, "The bodies from the level's own sky"): the
//! level's ring, planet and moon (`sky_light::sky3d::Body`, saved with the
//! map's environment) placed about the eye in megametres, tested against a
//! view ray in closed form, and the share of the sun's disc they leave.
//!
//! | Part | Where |
//! |---|---|
//! | Bodies in force (the map load's, Studio's edits) | [`set_bodies`], [`placed`] |
//! | A ray against a body: sphere, or the ring's band (a cylinder's inside) | [`Placed::hit`], [`first_hit`] |
//! | The sun's disc behind them (the eclipse: light, shadows, shafts dim) | [`sun_share`], [`eclipse`] |
//! | The shader's rows (`volumes.wgsl`, `fs_sky_bodies`, `fs_sun_disc`) | [`rows`] |
//!
//! Drawn and counted only while the map's sky is the 3D sky
//! ([`crate::day_cycle::sky_3d`]); the original sky is never touched.
//! The eye stands at the origin: no parallax (the note's "true" scale).

use std::sync::Mutex;

use sky_light::sky3d::{Body, BodyKind, MAX_BODIES};

/// One body about the eye, megametres (1,000 km).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// A ring's band (true) or a sphere.
    pub ring: bool,
    /// The sphere's centre, or the ring's axis's point nearest the eye.
    pub centre: [f32; 3],
    /// The sphere's radius, or the ring's.
    pub radius: f32,
    /// The ring's spin axis, or the sphere's bands' pole (unit).
    pub axis: [f32; 3],
    /// The ring's half-width along its axis (0 for a sphere).
    pub half_width: f32,
    /// Linear albedo.
    pub colour: [f32; 3],
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: [f32; 3], k: f32) -> [f32; 3] {
    a.map(|c| c * k)
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = dot(v, v).sqrt();
    if l > 1e-9 { scale(v, 1.0 / l) } else { [0.0, 0.0, 1.0] }
}

impl Placed {
    /// A saved body about the eye. A ring stands on the level: its centre
    /// is its radius up the axis-perpendicular nearest the zenith, so the
    /// eye is on its floor and the arch rises from the horizon.
    pub fn of(b: &Body) -> Self {
        let mm = b.distance_km / 1000.0;
        match b.kind {
            BodyKind::Ring => {
                let a = b.axis();
                let up = [0.0, 0.0, 1.0];
                let perp = sub(up, scale(a, dot(up, a)));
                let u = if dot(perp, perp) > 1e-6 { unit(perp) } else { unit(sub([1.0, 0.0, 0.0], scale(a, a[0]))) };
                Self { ring: true, centre: scale(u, mm), radius: mm, axis: a, half_width: 0.5 * b.ring_width() * mm, colour: b.colour }
            }
            BodyKind::Planet | BodyKind::Moon => {
                let t = b.tilt.to_radians();
                Self {
                    ring: false,
                    centre: scale(b.direction(), mm),
                    radius: mm * b.size.to_radians().sin(),
                    axis: [t.sin(), 0.0, t.cos()],
                    half_width: 0.0,
                    colour: b.colour,
                }
            }
        }
    }

    /// The nearest distance along unit `d` from `o` at which the ray meets
    /// the body (past `o` by a hair), if it does.
    pub fn hit(&self, o: [f32; 3], d: [f32; 3]) -> Option<f32> {
        let q = sub(o, self.centre);
        if !self.ring {
            let b = dot(q, d);
            let c = dot(q, q) - self.radius * self.radius;
            let disc = b * b - c;
            if disc < 0.0 {
                return None;
            }
            let t = -b - disc.sqrt();
            return (t > 0.0).then_some(t);
        }
        // The band: |(q + t d)⊥| = R with |(q + t d) . A| < half-width.
        let a = self.axis;
        let dp = sub(d, scale(a, dot(d, a)));
        let qp = sub(q, scale(a, dot(q, a)));
        let qa = dot(qp, qp);
        let aa = dot(dp, dp);
        if aa < 1e-9 {
            return None;
        }
        let b = dot(dp, qp);
        let c = qa - self.radius * self.radius;
        let disc = b * b - aa * c;
        if disc < 0.0 {
            return None;
        }
        let s = disc.sqrt();
        let eps = 1e-4 * self.radius;
        [(-b - s) / aa, (-b + s) / aa]
            .into_iter()
            .find(|&t| t > eps && (dot(q, a) + t * dot(d, a)).abs() < self.half_width)
    }
}

/// The first body along `d` from `o` (by index) and its distance.
pub fn first_hit(bodies: &[Placed], o: [f32; 3], d: [f32; 3]) -> Option<(usize, f32)> {
    bodies
        .iter()
        .enumerate()
        .filter_map(|(i, b)| b.hit(o, d).map(|t| (i, t)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// The share of the sun's disc (towards unit `to_sun`, `radius` radians)
/// no body covers, seen from the eye: 1 clear, 0 behind a body. 49 rays
/// over the disc, the ones in its circle counted.
pub fn sun_share(bodies: &[Placed], to_sun: [f32; 3], radius: f32) -> f32 {
    if bodies.is_empty() {
        return 1.0;
    }
    let s = unit(to_sun);
    let side = unit(if s[2].abs() < 0.9 { [-s[1], s[0], 0.0] } else { [1.0, 0.0, 0.0] });
    let up = [s[1] * side[2] - s[2] * side[1], s[2] * side[0] - s[0] * side[2], s[0] * side[1] - s[1] * side[0]];
    let (mut n, mut clear) = (0u32, 0u32);
    for i in -3..=3 {
        for j in -3..=3 {
            let (x, y) = (i as f32 / 3.0, j as f32 / 3.0);
            if x * x + y * y > 1.0 {
                continue;
            }
            n += 1;
            let d = unit([0, 1, 2].map(|k| s[k] + radius * (x * side[k] + y * up[k])));
            if first_hit(bodies, [0.0; 3], d).is_none() {
                clear += 1;
            }
        }
    }
    clear as f32 / n.max(1) as f32
}

/// `visible` (the world's own share of the sun's disc) with the 3D sky's
/// bodies in front of it: the less of the two, so the ring's arch and the
/// wrld tag's analytic `ring_shadow` never count twice. Unchanged under
/// the original sky.
pub fn eclipse(to_sun: [f32; 3], visible: f32) -> f32 {
    if !crate::day_cycle::sky_3d() {
        return visible;
    }
    let bodies = placed();
    if bodies.is_empty() {
        return visible;
    }
    visible.min(sun_share(&bodies, to_sun, crate::day_cycle::drawn_disc_radius()))
}

/// The bodies block's rows: a header (the sun's light through the air,
/// rgb, and the count, w), then three a body: its centre (xyz) and radius
/// (w), its axis (xyz) and half-width (w; 0 a sphere), its colour (rgb).
pub const ROWS: usize = 1 + 3 * MAX_BODIES;

/// The rows for `bodies` lit by `light` (the sun's colour through the air
/// at the eye, `SkyTint::light`); count 0 while the sky is the original.
pub fn rows(bodies: &[Placed], light: [f32; 3]) -> [[f32; 4]; ROWS] {
    let mut out = [[0.0f32; 4]; ROWS];
    let n = bodies.len().min(MAX_BODIES);
    out[0] = [light[0], light[1], light[2], n as f32];
    for (i, b) in bodies.iter().take(n).enumerate() {
        out[1 + 3 * i] = [b.centre[0], b.centre[1], b.centre[2], b.radius];
        out[2 + 3 * i] = [b.axis[0], b.axis[1], b.axis[2], b.half_width];
        out[3 + 3 * i] = [b.colour[0], b.colour[1], b.colour[2], if b.ring { 1.0 } else { 0.0 }];
    }
    out
}

static BODIES: Mutex<Vec<Placed>> = Mutex::new(Vec::new());

/// Puts the map's bodies in force (the map load's saved environment,
/// `level_light::sky_light_package`; Studio's edits).
pub fn set_bodies(bodies: &[Body]) {
    let placed: Vec<Placed> = bodies.iter().take(MAX_BODIES).map(Placed::of).collect();
    *BODIES.lock().unwrap_or_else(|e| e.into_inner()) = placed;
    crate::day_cycle::touch();
}

/// The bodies in force, placed.
pub fn placed() -> Vec<Placed> {
    BODIES.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The bodies the frame draws: those in force under the 3D sky, none under
/// the original.
pub fn drawn() -> Vec<Placed> {
    if crate::day_cycle::sky_3d() { placed() } else { Vec::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(yaw: f32, pitch: f32) -> [f32; 3] {
        let (y, p) = (yaw.to_radians(), pitch.to_radians());
        [p.cos() * y.cos(), p.cos() * y.sin(), p.sin()]
    }

    fn ring() -> Placed {
        Placed::of(&Body::of(BodyKind::Ring))
    }

    #[test]
    fn the_rings_arch_rises_from_the_horizon_and_is_its_width_overhead() {
        let r = ring();
        // Axis along +x (yaw 0): the arch stands in the y-z plane.
        assert!(r.hit([0.0; 3], dir(90.0, 90.0)).is_some(), "overhead");
        let far = r.hit([0.0; 3], [0.0, 0.0, 1.0]).unwrap();
        assert!((far - 10.0).abs() < 0.01, "the far arch at twice the radius: {far}");
        assert!(r.hit([0.0; 3], dir(90.0, 20.0)).is_some() && r.hit([0.0; 3], dir(270.0, 20.0)).is_some(), "both legs");
        // Overhead it is 2 atan(w / 4) wide.
        let half = (sky_light::sky3d::RING_WIDTH / 4.0).atan().to_degrees();
        assert!(r.hit([0.0; 3], dir(0.0, 90.0 - 0.8 * half)).is_some());
        assert!(r.hit([0.0; 3], dir(0.0, 90.0 - 1.3 * half)).is_none());
        // Low down the near floor is wide: a sun 4 degrees off the plane at
        // 2 degrees up is behind it, at 40 degrees up clear of it.
        assert!(r.hit([0.0; 3], unit([0.07, 1.0, 0.035])).is_some());
        assert!(r.hit([0.0; 3], dir(0.0, 40.0)).is_none(), "off the arch along its axis");
    }

    #[test]
    fn the_sun_goes_behind_a_planet_and_its_light_follows_the_share() {
        let planet = Body { yaw: 270.0, pitch: 5.0, size: 6.0, ..Body::of(BodyKind::Planet) };
        let bodies = vec![Placed::of(&planet)];
        let r = crate::day_cycle::drawn_disc_radius();
        assert_eq!(sun_share(&bodies, dir(270.0, 5.0), r), 0.0, "behind its centre");
        assert_eq!(sun_share(&bodies, dir(270.0, 30.0), r), 1.0, "well clear");
        let edge = sun_share(&bodies, dir(270.0, 11.0), r);
        assert!(edge > 0.0 && edge < 1.0, "half behind its limb: {edge}");
        // The share falls smoothly as the sun sinks behind the limb.
        let mut last = 1.0;
        for i in 0..40 {
            let s = sun_share(&bodies, dir(270.0, 12.0 - i as f32 * 0.05), r);
            assert!(s <= last + 1e-6);
            last = s;
        }
        assert_eq!(last, 0.0);
    }

    #[test]
    fn a_moon_in_front_hides_the_planet_and_rows_carry_each_body() {
        let planet = Placed::of(&Body { yaw: 0.0, pitch: 20.0, size: 10.0, ..Body::of(BodyKind::Planet) });
        let moon = Placed::of(&Body { yaw: 0.0, pitch: 20.0, size: 1.0, ..Body::of(BodyKind::Moon) });
        assert_eq!(first_hit(&[planet, moon], [0.0; 3], dir(0.0, 20.0)).map(|h| h.0), Some(1), "the nearer moon");
        let rows = rows(&[ring(), planet], [1.0, 0.5, 0.25]);
        assert_eq!(rows[0], [1.0, 0.5, 0.25, 2.0]);
        assert_eq!(rows[3][3], 1.0, "a ring");
        assert_eq!(rows[6][3], 0.0, "a sphere");
        assert_eq!(rows[7], [0.0; 4]);
    }

    #[test]
    fn the_original_sky_draws_and_counts_no_body() {
        // The global choice is off by default: the bodies are kept but not drawn.
        if !crate::day_cycle::sky_3d() {
            assert!(drawn().is_empty());
            assert_eq!(eclipse(dir(0.0, 10.0), 0.7), 0.7);
        }
    }
}
