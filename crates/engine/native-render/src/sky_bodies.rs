//! The 3D sky's bodies in the renderer (docs/engine/native-render/notes/
//! 2026-12-07-3d-sky.md, "3a. Scale and the day"): the level's ring, planet
//! and moon (`sky_light::sky3d::Body`, saved with the map's environment)
//! placed to scale about the eye in megametres, turned with the ring's day,
//! tested against a ray in closed form, and the share of the sun's disc
//! they leave.
//!
//! | Part | Where |
//! |---|---|
//! | Bodies in force (the map load's, Studio's edits) | [`set_bodies`], [`placed`] |
//! | The day: the level turns with the ring about its axis; the sun, planet and moon turn the other way in its frame | [`Spin`], [`at_hour`], [`sun_on_spin`], [`sun_at`], [`moon_at`] |
//! | A ray against a body: sphere, or the ring's band (a cylinder's inside) | [`Placed::hit`], [`first_hit`] |
//! | A body's sunlight past the others' shadows (the shader's twin) | [`seen`] |
//! | The sun's disc behind them (the eclipse: light, shadows, shafts dim) | [`sun_share`], [`eclipse`] |
//! | The shader's rows (`volumes.wgsl`, `fs_sky_bodies`, `fs_sun_disc`) | [`rows`] |
//!
//! Drawn and counted only while the map's sky is the 3D sky
//! ([`crate::day_cycle::sky_3d`]); the original sky is never touched.
//! The eye stands at the origin on the ring's floor: the camera's moves
//! across the level (a few km) shift nothing (the nearest body is 10,000 km
//! off); the day's turn about the ring's centre does.

use std::sync::Mutex;

use sky_light::sky3d::{Body, BodyKind, MAX_BODIES};

/// One body about the eye, megametres (1,000 km).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// A ring's band (true) or a sphere.
    pub ring: bool,
    /// The sphere's centre, or the ring's centre (on its axis).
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

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [f32; 3], k: f32) -> [f32; 3] {
    a.map(|c| c * k)
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = dot(v, v).sqrt();
    if l > 1e-9 { scale(v, 1.0 / l) } else { [0.0, 0.0, 1.0] }
}

/// `v` turned by `angle` radians about unit `k` (right-handed).
pub fn rotate(v: [f32; 3], k: [f32; 3], angle: f32) -> [f32; 3] {
    let (s, c) = angle.sin_cos();
    let kv = dot(k, v);
    [0, 1, 2].map(|i| v[i] * c + cross(k, v)[i] * s + k[i] * kv * (1.0 - c))
}

impl Placed {
    /// A saved body about the eye at the authored hour, to scale. A ring
    /// stands on the level: its centre is its radius up the
    /// axis-perpendicular nearest the zenith, so the eye is on its floor
    /// and the arch rises from the horizon. A sphere stands at its
    /// distance (its true radius over the sine of its size) where the
    /// retail sky paints it, so it looks exactly as large.
    pub fn of(b: &Body) -> Self {
        let mm = b.distance_km() / 1000.0;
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
                    radius: b.radius_km / 1000.0,
                    axis: [t.sin(), 0.0, t.cos()],
                    half_width: 0.0,
                    colour: b.colour,
                }
            }
        }
    }

    /// The nearest distance along unit `d` from `o` at which the ray meets
    /// the body (past `o` by a hair), if it does. Solved about the ray's
    /// closest approach, so a ray from half a million km off keeps its
    /// precision in f32 (the `fs_sky_bodies` shadow rays).
    pub fn hit(&self, o: [f32; 3], d: [f32; 3]) -> Option<f32> {
        let q = sub(o, self.centre);
        if !self.ring {
            let tc = -dot(q, d);
            let near = add(q, scale(d, tc));
            let h2 = self.radius * self.radius - dot(near, near);
            if h2 < 0.0 {
                return None;
            }
            let t = tc - h2.sqrt();
            return (t > 0.0).then_some(t);
        }
        // The band: |(q + t d)⊥| = R with |(q + t d) . A| < half-width.
        let a = self.axis;
        let dp = sub(d, scale(a, dot(d, a)));
        let qp = sub(q, scale(a, dot(q, a)));
        let aa = dot(dp, dp);
        if aa < 1e-9 {
            return None;
        }
        let s = aa.sqrt();
        let u = scale(dp, 1.0 / s);
        let tc = -dot(qp, u);
        let near = add(qp, scale(u, tc));
        let h2 = self.radius * self.radius - dot(near, near);
        if h2 < 0.0 {
            return None;
        }
        let h = h2.sqrt();
        let eps = 1e-4 * self.radius;
        [(tc - h) / s, (tc + h) / s]
            .into_iter()
            .find(|&t| t > eps && (dot(q, a) + t * dot(d, a)).abs() < self.half_width)
    }

    /// The body turned by `angle` radians about the spin's axis through its
    /// centre: the ring maps onto itself; a sphere's centre and bands turn.
    pub fn turned(&self, spin: &Spin, angle: f32) -> Self {
        if self.ring || angle == 0.0 {
            return *self;
        }
        let rel = sub(self.centre, spin.centre);
        Self { centre: add(spin.centre, rotate(rel, spin.axis, angle)), axis: rotate(self.axis, spin.axis, angle), ..*self }
    }
}

/// The ring's spin: its axis and centre about the eye (megametres). The
/// level turns with the ring once a day; in the level's frame the sun, the
/// planet and the moon turn the other way about this axis through this
/// centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spin {
    pub axis: [f32; 3],
    pub centre: [f32; 3],
}

/// The spin of the ring among `bodies`, if one is there.
pub fn spin_of(bodies: &[Placed]) -> Option<Spin> {
    bodies.iter().find(|b| b.ring).map(|r| Spin { axis: r.axis, centre: r.centre })
}

/// The authored hour: the retail sky paints its bodies and the tag's sun
/// where they stand at noon (`day_cycle::World::sun_at` puts the tag's sun
/// at 12:00).
pub const AUTHORED_HOUR: f32 = 12.0;

/// How far the sky has turned about the spin axis at clock `hours` since
/// the authored hour, radians: minus the hour angle, as
/// `day_cycle::World::ring` carries the sun (`U` towards `-E`).
pub fn spin_angle(hours: Option<f32>) -> f32 {
    hours.map_or(0.0, |h| -(crate::day_cycle::hour_angle(h) - crate::day_cycle::hour_angle(AUTHORED_HOUR)))
}

/// `bodies` (placed at the authored hour) at clock `hours`: turned with the
/// ring's day when a ring is among them; as authored with no ring, or with
/// no time set.
pub fn at_hour(bodies: &[Placed], hours: Option<f32>) -> Vec<Placed> {
    let angle = spin_angle(hours);
    match spin_of(bodies) {
        Some(spin) if angle != 0.0 => bodies.iter().map(|b| b.turned(&spin, angle)).collect(),
        _ => bodies.to_vec(),
    }
}

/// The sun at clock `hours` when a ring is among `bodies`: the tag's sun
/// (`tag`, towards it, the sun at the authored hour) turned with the day
/// about the ring's axis. `None` with no ring.
pub fn sun_on_spin(bodies: &[Placed], tag: [f32; 3], hours: f32) -> Option<[f32; 3]> {
    spin_of(bodies).map(|s| unit(rotate(tag, s.axis, spin_angle(Some(hours)))))
}

/// The first body along `d` from `o` (by index) and its distance.
pub fn first_hit(bodies: &[Placed], o: [f32; 3], d: [f32; 3]) -> Option<(usize, f32)> {
    first_hit_but(bodies, o, d, usize::MAX)
}

fn first_hit_but(bodies: &[Placed], o: [f32; 3], d: [f32; 3], skip: usize) -> Option<(usize, f32)> {
    bodies
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != skip)
        .filter_map(|(i, b)| b.hit(o, d).map(|t| (i, t)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// What the eye sees along unit `d` with the sun towards `to_sun`: the
/// body (by index), how far it is, and the share of the sun it takes
/// there, its cosine to the sun or 0 in another body's shadow (the ring's
/// band on the planet, the planet's round shadow on the arch, the ring's
/// near side on its own far arch). The CPU twin of `fs_sky_bodies`.
pub fn seen(bodies: &[Placed], d: [f32; 3], to_sun: [f32; 3]) -> Option<(usize, f32, f32)> {
    let (i, t) = first_hit(bodies, [0.0; 3], d)?;
    let b = &bodies[i];
    let x = scale(d, t);
    let q = sub(x, b.centre);
    let n = if b.ring {
        let out = scale(sub(q, scale(b.axis, dot(q, b.axis))), 1.0 / b.radius.max(1e-6));
        if dot(out, d) < 0.0 { out } else { scale(out, -1.0) }
    } else {
        unit(q)
    };
    let mut lambert = dot(n, to_sun).max(0.0);
    // A sphere never shades itself past its terminator; the ring's band can.
    let skip = if b.ring { usize::MAX } else { i };
    if lambert > 0.0 && first_hit_but(bodies, add(x, scale(n, 1e-3 * b.radius)), to_sun, skip).is_some() {
        lambert = 0.0;
    }
    Some((i, t, lambert))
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
    let up = cross(s, side);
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
/// bodies at clock `hours` in front of it: the less of the two, so the
/// ring's arch and the wrld tag's analytic `ring_shadow` never count twice.
/// Unchanged under the original sky.
pub fn eclipse(to_sun: [f32; 3], visible: f32, hours: Option<f32>) -> f32 {
    if !crate::day_cycle::sky_3d() {
        return visible;
    }
    let bodies = placed();
    if bodies.is_empty() {
        return visible;
    }
    visible.min(sun_share(&at_hour(&bodies, hours), to_sun, crate::day_cycle::drawn_disc_radius()))
}

/// The sun at clock `hours` on `world` for the tag's sun `tag`, and how
/// much of its disc the world leaves: under the 3D sky with a ring, the
/// ring's own day ([`sun_on_spin`]; the arch's cover is the bodies',
/// [`eclipse`]); else the world's (`day_cycle::World::sun_at`).
pub fn sun_at(world: &crate::day_cycle::World, tag: [f32; 3], hours: f32) -> ([f32; 3], f32) {
    if crate::day_cycle::sky_3d()
        && let Some(sun) = sun_on_spin(&placed(), tag, hours)
    {
        return (sun, 1.0);
    }
    world.sun_at(tag, hours)
}

/// The night's light at clock `hours`: under the 3D sky with a ring and a
/// planet, the planet's shine from where the planet stands then; else the
/// world's moon (`day_cycle::World::moon_at`).
pub fn moon_at(world: &crate::day_cycle::World, tag: [f32; 3], hours: f32, offset: f32) -> Option<[f32; 3]> {
    if crate::day_cycle::sky_3d() {
        let bodies = placed();
        if spin_of(&bodies).is_some()
            && let Some(p) = at_hour(&bodies, Some(hours)).iter().filter(|b| !b.ring).max_by(|a, b| a.radius.total_cmp(&b.radius))
        {
            return Some(unit(p.centre));
        }
    }
    world.moon_at(tag, hours, offset)
}

/// Whether the 3D sky's ring sets the day (its spin carries the sun) on
/// this map, whatever its world: the sky is the 3D sky and holds a ring.
pub fn spins() -> bool {
    crate::day_cycle::sky_3d() && spin_of(&placed()).is_some()
}

/// The sun's light on the bodies, over the authored sun's at the eye: they
/// stand above the air, so it is the same by day and by night and the
/// bodies look at the authored hour as they always have.
pub const SPACE_LIGHT: [f32; 3] = [1.0; 3];

/// The bodies block's rows: a header (the sun's light on the bodies, rgb,
/// and the count, w), the sun's light through the air at the eye (rgb:
/// the sky's brightness and the dark sides' fill), then three a body: its
/// centre (xyz) and radius (w), its axis (xyz) and half-width (w; 0 a
/// sphere), its colour (rgb) and ring flag (w).
pub const ROWS: usize = 2 + 3 * MAX_BODIES;

/// The rows for `bodies` lit by `space` (the sun's light on them,
/// [`SPACE_LIGHT`]) under a sky lit by `eye` (the sun's colour through the
/// air at the eye, `SkyTint::light`); count 0 while the sky is the
/// original.
pub fn rows(bodies: &[Placed], space: [f32; 3], eye: [f32; 3]) -> [[f32; 4]; ROWS] {
    let mut out = [[0.0f32; 4]; ROWS];
    let n = bodies.len().min(MAX_BODIES);
    out[0] = [space[0], space[1], space[2], n as f32];
    out[1] = [eye[0], eye[1], eye[2], 0.0];
    for (i, b) in bodies.iter().take(n).enumerate() {
        out[2 + 3 * i] = [b.centre[0], b.centre[1], b.centre[2], b.radius];
        out[3 + 3 * i] = [b.axis[0], b.axis[1], b.axis[2], b.half_width];
        out[4 + 3 * i] = [b.colour[0], b.colour[1], b.colour[2], if b.ring { 1.0 } else { 0.0 }];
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

/// The bodies in force, placed at the authored hour.
pub fn placed() -> Vec<Placed> {
    BODIES.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The bodies the frame draws: those in force under the 3D sky at the live
/// sun's clock hour (`sun_live::day_hours`), none under the original.
pub fn drawn() -> Vec<Placed> {
    if crate::day_cycle::sky_3d() { at_hour(&placed(), crate::sun_live::day_hours()) } else { Vec::new() }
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

    fn angle(a: [f32; 3], b: [f32; 3]) -> f32 {
        dot(unit(a), unit(b)).clamp(-1.0, 1.0).acos().to_degrees()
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

    /// The model's numbers in megametres: the ring 5 Mm in radius and 0.32
    /// wide, the planet and moon at their true radii and as far as their
    /// painted sizes put them.
    #[test]
    fn the_bodies_are_placed_to_scale() {
        let r = ring();
        assert_eq!((r.radius, r.centre), (5.0, [0.0, 0.0, 5.0]));
        assert!((2.0 * r.half_width - 0.32).abs() < 1e-4, "{}", r.half_width);
        let planet = Placed::of(&Body::of(BodyKind::Planet));
        assert!((planet.radius - 69.911).abs() < 1e-3);
        let d = dot(planet.centre, planet.centre).sqrt();
        assert!((d - 502.3).abs() < 1.0, "{d}");
        // Seen from the eye it is exactly its painted size.
        assert!(((planet.radius / d).asin().to_degrees() - 8.0).abs() < 1e-3);
        let moon = Placed::of(&Body::of(BodyKind::Moon));
        assert!(dot(moon.centre, moon.centre).sqrt() < d, "the moon nearer: it can pass in front");
    }

    /// The owner's look at the authored hour: each body's place and size on
    /// a 1920-pixel, 60-degree view are the ones the 3D sky drew before it
    /// went to scale (spheres 400,000 and 300,000 km off, the ring as now)
    /// within a pixel, through the same ray tests the shader runs.
    #[test]
    fn at_the_authored_hour_every_body_draws_where_and_as_large_as_before() {
        let before = |b: &Body| -> Placed {
            let mut p = Placed::of(b);
            if !p.ring {
                let mm = if b.kind == BodyKind::Planet { 400.0 } else { 300.0 };
                p.centre = scale(b.direction(), mm);
                p.radius = mm * b.size.to_radians().sin();
            }
            p
        };
        let bodies = [
            Body { yaw: 30.0, tilt: 5.0, ..Body::of(BodyKind::Ring) },
            Body { yaw: 200.0, pitch: 15.0, size: 9.6, ..Body::of(BodyKind::Planet) },
            Body { yaw: 150.0, pitch: 40.0, size: 1.9, ..Body::of(BodyKind::Moon) },
        ];
        let now: Vec<Placed> = at_hour(&bodies.iter().map(Placed::of).collect::<Vec<_>>(), Some(AUTHORED_HOUR));
        assert_eq!(now, at_hour(&now, None), "the authored hour is no turn");
        let pixel = 60f32.to_radians() / 1920.0;
        for (i, b) in bodies.iter().enumerate() {
            let old = before(b);
            // A window about where the body is, a ray a pixel: a sphere's
            // centre and its whole disc; a stretch of the arch 126 degrees
            // round the ring from the eye.
            let (aim, half) = if b.kind == BodyKind::Ring {
                let (c, a) = (now[i].centre, now[i].axis);
                (unit(add(c, rotate(scale(c, -1.0), a, 2.2))), 80)
            } else {
                (b.direction(), (b.size.to_radians() / pixel) as i32 + 8)
            };
            let side = unit(cross(aim, [0.0, 0.0, 1.0]));
            let up = cross(side, aim);
            let mask = |p: &Placed| -> Vec<(i32, i32)> {
                let mut px = Vec::new();
                for y in -half..half {
                    for x in -half..half {
                        let (a, e) = (x as f32 * pixel, y as f32 * pixel);
                        let d = unit([0, 1, 2].map(|k| aim[k] + a.tan() * side[k] + e.tan() * up[k]));
                        if p.hit([0.0; 3], d).is_some() {
                            px.push((x, y));
                        }
                    }
                }
                px
            };
            let (was, is) = (mask(&old), mask(&now[i]));
            assert!(!was.is_empty(), "{:?} drawn", b.kind);
            let bbox = |m: &[(i32, i32)]| {
                let f = |g: fn(&(i32, i32)) -> i32| (m.iter().map(g).min().unwrap(), m.iter().map(g).max().unwrap());
                (f(|p| p.0), f(|p| p.1))
            };
            let ((ax, ay), (bx, by)) = (bbox(&was), bbox(&is));
            for (u, v) in [(ax.0, bx.0), (ax.1, bx.1), (ay.0, by.0), (ay.1, by.1)] {
                assert!((u - v).abs() <= 1, "{:?} moved: {:?} now {:?}", b.kind, (ax, ay), (bx, by));
            }
            let differ = was.len().abs_diff(is.len());
            assert!(differ * 50 <= was.len().max(50), "{:?}: {} pixels, now {}", b.kind, was.len(), is.len());
        }
    }

    /// The day turns the sun, the planet and the moon together about the
    /// ring's axis: the sun's way is the ring's (`day_cycle::World::ring`'s
    /// sense), the planet keeps its angle to the sun but for the eye's
    /// swing round the ring's centre (5,000 km over half a million: under
    /// a degree), and the ring stays put.
    #[test]
    fn the_day_turns_the_sky_about_the_rings_axis() {
        let bodies = vec![ring(), Placed::of(&Body::of(BodyKind::Planet))];
        let tag = unit([0.2, 0.0, 1.0]);
        let world = crate::day_cycle::World { axis: Some(0.0), tilt: Some(90.0 - angle(tag, [1.0, 0.0, 0.0])), ..crate::day_cycle::World::of_kind(crate::day_cycle::Kind::Ring) };
        for h in [6.0, 9.0, 15.5, 21.0] {
            let sun = sun_on_spin(&bodies, tag, h).unwrap();
            let (want, _) = world.sun_at(tag, h);
            assert!(angle(sun, want) < 0.05, "{h}: {sun:?} the world's {want:?}");
            let turned = at_hour(&bodies, Some(h));
            assert_eq!(turned[0], bodies[0], "the ring stays put");
            let swing = angle(turned[1].centre, sun) - angle(bodies[1].centre, tag);
            // The eye is at most the ring's diameter from where it stood.
            assert!(swing.abs() < 10.0 / 502.0 * 57.3 * 1.05, "{h}: swing {swing}");
        }
        assert!(angle(sun_on_spin(&bodies, tag, 12.0).unwrap(), tag) < 1e-3, "the tag's sun at noon");
        // Midnight: the sun under the floor, straight through the ring's centre.
        assert!(sun_on_spin(&bodies, tag, 0.0).unwrap()[2] < -0.9);
    }

    /// The sun behind a body at a known hour. A sun 1.5 degrees off the
    /// ring's plane clears the far arch at noon (0.92 degrees either side
    /// overhead) and goes behind it low in the afternoon, where the arch
    /// is wider; a moon 2.5 degrees off the noon sun slides over it in the
    /// morning as the eye swings round the ring's centre (7:00 to 9:45).
    #[test]
    fn the_sun_passes_behind_the_arch_and_the_moon_at_known_hours() {
        let r = crate::day_cycle::drawn_disc_radius();
        let b = 1.5f32.to_radians();
        let tag = [b.sin(), 0.0, b.cos()];
        let ring_only = vec![ring()];
        let share = |bodies: &[Placed], h: f32| sun_share(&at_hour(bodies, Some(h)), sun_on_spin(bodies, tag, h).unwrap(), r);
        assert_eq!(share(&ring_only, 12.0), 1.0, "noon: over the arch");
        assert_eq!(share(&ring_only, 16.67), 0.0, "16:40, 20 degrees up: behind the arch");
        assert_eq!(share(&ring_only, 7.33), 0.0, "and in the morning");
        // The moon: 100,600 km off, 1.5 degrees, 2.5 degrees along the
        // spin from the noon sun.
        let side = unit(cross([1.0, 0.0, 0.0], tag));
        let mdir = unit(add(tag, scale(side, 2.5f32.to_radians().tan())));
        let moon = Body { yaw: crate::day_cycle::angles(mdir).0.to_degrees(), pitch: crate::day_cycle::angles(mdir).1.to_degrees(), ..Body::of(BodyKind::Moon) };
        let bodies = vec![Placed::of(&Body { size: 0.05, ..Body::of(BodyKind::Ring) }), Placed::of(&moon)];
        assert_eq!(share(&bodies, 12.0), 1.0, "noon: the moon beside the sun");
        let hidden: Vec<f32> = (0..=120)
            .map(|i| 6.0 + i as f32 * 0.1)
            .filter(|&h| sun_on_spin(&bodies, tag, h).unwrap()[2] > 0.2 && share(&bodies, h) == 0.0)
            .collect();
        assert!(!hidden.is_empty(), "the moon covers the sun at some daylight hour");
        assert!(hidden.iter().all(|h| (6.5..10.0).contains(h)), "the morning only: {hidden:?}");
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

    /// The ring's band shades the planet: a planet half a million km down
    /// the sun's rays from a point of the band is dark where that ray meets
    /// it, and lit where the rays miss the band. Each sample agrees with an
    /// f64 test of its sun ray against the band.
    #[test]
    fn the_rings_shadow_falls_on_the_planet_as_a_band() {
        let r = ring();
        // A point on the band's middle: the arch's leg 45 degrees up, +y.
        let q = [0.0f32, 5.0, 5.0];
        let to_sun = unit(scale(dir(200.0, 30.0), -1.0));
        let planet = Placed { ring: false, centre: sub(q, scale(to_sun, 500.0)), radius: 69.911, axis: [0.0, 0.0, 1.0], half_width: 0.0, colour: [0.6; 3] };
        let bodies = vec![r, planet];
        let x = sub(q, scale(to_sun, 500.0 - 69.911 - 1e-3));
        let (i, _, lit) = seen(&bodies, unit(x), to_sun).expect("the planet");
        assert_eq!((i, lit), (1, 0.0), "dark under the band");
        // Across the planet near that point: a band of shade, lit both sides.
        let to_band = |d: [f32; 3]| -> Option<bool> {
            let (i, t, lit) = seen(&bodies, d, to_sun)?;
            (i == 1).then_some(lit == 0.0).map(|dark| {
                // f64: the sun ray from the seen point against the band.
                let p: [f64; 3] = scale(d, t).map(f64::from);
                let s: [f64; 3] = to_sun.map(f64::from);
                let (py, pz, sy, sz) = (p[1], p[2] - 5.0, s[1], s[2]);
                let (a, bq, c) = (sy * sy + sz * sz, py * sy + pz * sz, py * py + pz * pz - 25.0);
                let disc = bq * bq - a * c;
                let through = disc >= 0.0
                    && [(-bq - disc.sqrt()) / a, (-bq + disc.sqrt()) / a].iter().any(|&t| t > 0.01 && (p[0] + t * s[0]).abs() < 0.16);
                assert_eq!(dark, through, "sample {d:?}: shader twin {dark}, f64 {through}");
                dark
            })
        };
        let aim = unit(x);
        // Across the band: along the ring's axis, seen from the eye.
        let across = unit(sub([1.0, 0.0, 0.0], scale(aim, aim[0])));
        let marks: Vec<bool> = (-40..=40).filter_map(|k| to_band(unit(add(aim, scale(across, k as f32 * 0.002f32.to_radians()))))).collect();
        assert!(marks.iter().any(|d| *d) && marks.iter().any(|d| !*d), "shade and light: {marks:?}");
        assert!(marks.first() == Some(&false) && marks.last() == Some(&false), "lit both sides of the band");
    }

    /// At night the far arch overhead faces the sun under the floor and is
    /// lit; by day it is dark (its face turned away). A planet whose shadow
    /// edge crosses the top of the arch darkens one side of it and not the
    /// other.
    #[test]
    fn at_night_the_arch_is_lit_but_where_the_planet_shades_it() {
        let b = 20f32.to_radians();
        let tag = [b.sin(), 0.0, b.cos()];
        let r = ring();
        let up = [0.0, 0.0, 1.0];
        let night = sun_on_spin(&[r], tag, 0.0).unwrap();
        let noon = sun_on_spin(&[r], tag, 12.0).unwrap();
        assert!(night[2] < 0.0 && noon[2] > 0.0);
        let at = |bodies: &[Placed], d: [f32; 3], s: [f32; 3]| seen(bodies, d, s).map(|(i, _, lit)| (i, lit));
        let (i, lit) = at(&[r], up, night).unwrap();
        assert!(i == 0 && lit > 0.9, "midnight: the arch overhead in full sun ({lit})");
        assert_eq!(at(&[r], up, noon).unwrap().1, 0.0, "noon: its face turned from the sun");
        // The planet half a million km up-sun of the top of the arch, its
        // shadow's edge through it, the shade towards +y.
        let top = [0.0, 0.0, 10.0];
        let edge = 69.911;
        let planet = Placed { ring: false, centre: add(add(top, scale(night, 500.0)), [0.0, edge, 0.0]), radius: edge, axis: up, half_width: 0.0, colour: [0.6; 3] };
        let bodies = [r, planet];
        let towards = |phi: f32| unit([0.0, 5.0 * phi.to_radians().sin(), 5.0 - 5.0 * phi.to_radians().cos()]);
        let (i, lit) = at(&bodies, towards(135.0), night).unwrap();
        assert!(i == 0 && lit == 0.0, "the +y side in the planet's shadow");
        let (i, lit) = at(&bodies, towards(225.0), night).unwrap();
        assert!(i == 0 && lit > 0.5, "the -y side lit: {lit}");
    }

    /// The bodies are traced, not rasterised: a ray meets each at its true
    /// distance, half a million km past any camera's far plane, in order
    /// (the moon in front of the planet), and a shadow ray cast from the
    /// planet's distance meets the ring's band where an f64 solve does.
    #[test]
    fn depth_holds_from_the_eye_to_the_planet_with_nothing_clipped() {
        let planet = Placed::of(&Body { yaw: 0.0, pitch: 20.0, size: 10.0, ..Body::of(BodyKind::Planet) });
        let moon = Placed::of(&Body { yaw: 0.0, pitch: 20.0, size: 1.0, ..Body::of(BodyKind::Moon) });
        let (i, t) = first_hit(&[planet, moon], [0.0; 3], dir(0.0, 20.0)).unwrap();
        assert_eq!(i, 1, "the nearer moon");
        let d_moon = 2.634 / 1f32.to_radians().sin();
        assert!((t - (d_moon - 2.634)).abs() < 1e-3 * d_moon, "{t}");
        let t_planet = planet.hit([0.0; 3], dir(0.0, 20.0)).unwrap();
        let d_planet = 69.911 / 10f32.to_radians().sin();
        assert!((t_planet - (d_planet - 69.911)).abs() < 1e-4 * d_planet, "{t_planet}");
        // A grazing shadow ray from 400 Mm off against the 5 Mm ring.
        let r = ring();
        let o = [0.1f32, 3.0, 405.0];
        let d = unit([-0.0002, 0.0, -1.0]);
        let t = r.hit(o, d).expect("down onto the band");
        let (o64, d64) = (o.map(f64::from), d.map(f64::from));
        let (py, pz, sy, sz) = (o64[1], o64[2] - 5.0, d64[1], d64[2]);
        let (a, bq, c) = (sy * sy + sz * sz, py * sy + pz * sz, py * py + pz * pz - 25.0);
        let want = (-bq - (bq * bq - a * c).sqrt()) / a;
        assert!((f64::from(t) - want).abs() < 1e-3, "{t} against {want}");
    }

    #[test]
    fn a_moon_in_front_hides_the_planet_and_rows_carry_each_body() {
        let planet = Placed::of(&Body { yaw: 0.0, pitch: 20.0, size: 10.0, ..Body::of(BodyKind::Planet) });
        let moon = Placed::of(&Body { yaw: 0.0, pitch: 20.0, size: 1.0, ..Body::of(BodyKind::Moon) });
        assert_eq!(first_hit(&[planet, moon], [0.0; 3], dir(0.0, 20.0)).map(|h| h.0), Some(1), "the nearer moon");
        let rows = rows(&[ring(), planet], SPACE_LIGHT, [1.0, 0.5, 0.25]);
        assert_eq!(rows[0], [1.0, 1.0, 1.0, 2.0]);
        assert_eq!(rows[1], [1.0, 0.5, 0.25, 0.0]);
        assert_eq!(rows[4][3], 1.0, "a ring");
        assert_eq!(rows[7][3], 0.0, "a sphere");
        assert_eq!(rows[8], [0.0; 4]);
    }

    #[test]
    fn the_original_sky_draws_and_counts_no_body() {
        // The global choice is off by default: the bodies are kept but not drawn.
        if !crate::day_cycle::sky_3d() {
            assert!(drawn().is_empty());
            assert_eq!(eclipse(dir(0.0, 10.0), 0.7, Some(15.0)), 0.7);
        }
    }
}
