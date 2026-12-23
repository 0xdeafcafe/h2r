//! The 3D sky's bodies in the renderer (docs/engine/native-render/notes/
//! 2026-12-07-3d-sky.md, "3a. Scale and the day"): the level's ring, planet
//! and moon (`sky_light::sky3d::Body`, saved with the map's environment)
//! placed to scale about the eye in megametres, the moon carried round the
//! planet with the days,
//! tested against a ray in closed form, and the share of the sun's disc
//! they leave.
//!
//! | Part | Where |
//! |---|---|
//! | Bodies in force (the map load's, Studio's edits) | [`set_bodies`], [`placed`] |
//! | The day: the level turns with the ring about its axis; in its frame the sun goes round, the ring and the planet stand still | [`Spin`], [`at_hour`], [`sun_on_spin`], [`sun_at`], [`moon_at`] |
//! | The sun's orbit: 3 degrees off the ring's plane, behind the arch's legs each morning and evening, drawn to the tag's own sun at the authored hour; the drawn disc Coelest's at 2.4 AU | [`noon_sun`], [`disc_radius`] |
//! | The moon's orbit round the planet, in the ring's plane, by Kepler, tidally locked | [`at_time`], [`moon_orbit_days`], [`moon_angle`] |
//! | The painted parts (ring, planet, moon) left out of the sky draw; each body draws its part's own triangles as the sky drew them, with their own coordinates, pictures, combiner terms and blend ([`crate::sky_paint`]), lit live (section 3d) | [`hidden_parts`], [`names_part`], [`noon_now`], [`sphere_frame`], [`Placed::view_frame`] |
//! | A ray against a body: sphere, or the ring's band (a cylinder's inside, its width the one profile the visible band is cut by) | [`Placed::hit`], [`Placed::hit_with`], [`first_hit`], [`ring_ratio`], [`set_ring_profile`] |
//! | A body's sunlight past the others' shadows (the shader's CPU mirror) | [`seen`] |
//! | Light in space: the soft terminator, the sun's exoatmospheric light, the planet's shine on the dark side, the model against the paint at the authored hour (the noon residual) | [`soft_lit`], [`sun_through`], [`light_at`], [`gain`], [`noon_residual`] |
//! | The sun's disc behind them (the eclipse: light, shadows, shafts dim), only while a clock turns them | [`sun_share`], [`eclipse`], [`bodies_cut_sun`] |
//! | The shader's rows (`sky_draw.wgsl`, `fs_sky_bodies`, `fs_sun_disc`) | [`rows`] |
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
    /// Linear albedo: the painted part's mean colour, what the ringshine
    /// ([`ringshine_of`]) takes the ring's light in. Nothing is drawn in it:
    /// a body with no paint ([`crate::sky_paint::worn`]) draws nothing.
    pub colour: [f32; 3],
    /// A sphere's paint frame at the authored hour ([`sphere_frame`] of its
    /// centre's direction): right and up across the gnomonic plane its
    /// card is laid on. Zero for a ring.
    pub frame: [[f32; 3]; 2],
    /// A sphere's distance at the authored hour (its centre's), megametres:
    /// with the radius, the authored view the paint is laid out for.
    pub reach: f32,
    /// How far the body has turned since the authored hour: an axis (xyz)
    /// and an angle (w, radians; 0 as authored). The moon's orbit turns it
    /// ([`Placed::turned`]); its paint and the sun it was painted under
    /// turn with it.
    pub turn: [f32; 4],
    /// A sphere that is the sky's moon by its role (`BodyKind::Moon`), not by
    /// its size: never the planet, whatever its radius, and a sky with a moon
    /// and no planet has no planet. False for the ring and the planet.
    pub moon: bool,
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
                Self {
                    ring: true,
                    centre: scale(u, mm),
                    radius: mm,
                    axis: a,
                    half_width: 0.5 * b.ring_width() * mm,
                    colour: b.colour,
                    frame: [[0.0; 3]; 2],
                    reach: mm,
                    turn: [0.0, 0.0, 1.0, 0.0],
                    moon: false,
                }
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
                    frame: sphere_frame(b.direction()),
                    reach: mm,
                    turn: [0.0, 0.0, 1.0, 0.0],
                    moon: b.kind == BodyKind::Moon,
                }
            }
        }
    }

    /// The nearest distance along unit `d` from `o` at which the ray meets
    /// the body (past `o` by a hair), if it does. Solved about the ray's
    /// closest approach, so a ray from half a million km off keeps its
    /// precision in f32 (the `fs_sky_bodies` shadow rays).
    pub fn hit(&self, o: [f32; 3], d: [f32; 3]) -> Option<f32> {
        if self.ring {
            let profile = ring_profile();
            return self.hit_with(o, d, profile.as_deref().map(Vec::as_slice));
        }
        self.hit_with(o, d, None)
    }

    /// [`Self::hit`] with the ring's width profile ([`ring_profile`]) given:
    /// the band is `half_width` times the profile's ratio at the hit's `phi`
    /// ([`ring_ratio`]), the same profile the visible band is cut by
    /// (`sky_draw.wgsl`'s `ring_half`), so the shadow and the eclipse have the
    /// outline the eye sees. `None`: the constant band.
    pub fn hit_with(&self, o: [f32; 3], d: [f32; 3], profile: Option<&[f32]>) -> Option<f32> {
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
        [(tc - h) / s, (tc + h) / s].into_iter().find(|&t| {
            if t <= eps {
                return false;
            }
            let half = match profile {
                Some(p) => self.half_width * ring_ratio(p, crate::sky_ring::coords(self, add(o, scale(d, t))).0),
                None => self.half_width,
            };
            (dot(q, a) + t * dot(d, a)).abs() < half
        })
    }

    /// The body turned by `angle` radians about the spin's axis through its
    /// centre: the ring maps onto itself; a sphere's centre and bands turn.
    pub fn turned(&self, spin: &Spin, angle: f32) -> Self {
        if self.ring || angle == 0.0 {
            return *self;
        }
        let rel = sub(self.centre, spin.centre);
        Self {
            centre: add(spin.centre, rotate(rel, spin.axis, angle)),
            axis: rotate(self.axis, spin.axis, angle),
            turn: [spin.axis[0], spin.axis[1], spin.axis[2], self.turn[3] + angle],
            ..*self
        }
    }

    /// `v` (as at the authored hour) turned as the body has turned since.
    pub fn turn_now(&self, v: [f32; 3]) -> [f32; 3] {
        if self.turn[3] == 0.0 { v } else { rotate(v, [self.turn[0], self.turn[1], self.turn[2]], self.turn[3]) }
    }

    /// The paint frame ([`Placed::frame`]) as the body stands now.
    pub fn frame_now(&self) -> [[f32; 3]; 2] {
        self.frame.map(|v| self.turn_now(v))
    }

    /// The paint frame the card is drawn on, facing the eye: the frame as
    /// the body stands now ([`Placed::frame_now`]) taken square to the
    /// direction of its centre (right, up), `right x up` that direction. As
    /// authored it is [`Placed::frame`]; the moon's orbit rolls the card
    /// with it.
    pub fn view_frame(&self) -> [[f32; 3]; 2] {
        let c = unit(self.centre);
        let [u, _] = self.frame_now();
        let flat = sub(u, scale(c, dot(u, c)));
        let u = if dot(flat, flat) > 1e-8 { unit(flat) } else { sphere_frame(c)[0] };
        [u, cross(c, u)]
    }
}

/// The gnomonic frame a sphere's paint is laid on about unit `c` (its
/// centre's direction): right (level, across `c`) and up, with
/// `right x up = c`.
pub fn sphere_frame(c: [f32; 3]) -> [[f32; 3]; 2] {
    let c = unit(c);
    let flat = cross([0.0, 0.0, 1.0], c);
    let u = if dot(flat, flat) > 1e-8 { unit(flat) } else { unit(cross([0.0, 1.0, 0.0], c)) };
    [u, cross(c, u)]
}

/// The ring's spin: its axis and centre about the eye (megametres). The
/// level turns with the ring once a day; in the level's frame the sun goes
/// round this axis. The same shape names the moon's orbit (the axis
/// through the planet's centre).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spin {
    pub axis: [f32; 3],
    pub centre: [f32; 3],
}

/// The spin of the ring among `bodies`, if one is there.
pub fn spin_of(bodies: &[Placed]) -> Option<Spin> {
    bodies.iter().find(|b| b.ring).map(|r| Spin { axis: r.axis, centre: r.centre })
}

/// The planet among `bodies`: the largest sphere that is not the moon by
/// role (by index). A ring with only a moon has no planet.
pub fn planet_of(bodies: &[Placed]) -> Option<usize> {
    bodies.iter().enumerate().filter(|(_, b)| !b.ring && !b.moon).max_by(|a, b| a.1.radius.total_cmp(&b.1.radius)).map(|(i, _)| i)
}

/// The authored hour: the retail sky paints its bodies where they stand
/// at noon of the authored day (`day_cycle::World::sun_at` puts the tag's
/// sun at 12:00).
pub const AUTHORED_HOUR: f32 = 12.0;

/// How far the sky has turned about the spin axis at clock `hours` since
/// the authored hour, radians: minus the hour angle, as
/// `day_cycle::World::ring` carries the sun (`U` towards `-E`).
pub fn spin_angle(hours: Option<f32>) -> f32 {
    hours.map_or(0.0, |h| -(crate::day_cycle::hour_angle(h) - crate::day_cycle::hour_angle(AUTHORED_HOUR)))
}

/// `bodies` (placed at the authored hour) at clock `hours` of the authored
/// day: [`at_time`] with no days passed.
pub fn at_hour(bodies: &[Placed], hours: Option<f32>) -> Vec<Placed> {
    at_time(bodies, hours, 0.0)
}

/// `bodies` (placed at the authored hour) at clock `hours`, `days` ring
/// days after the authored day. The ring and the planet stand still in
/// the level's sky (owner, 2026-12-07: "have the big planet basically
/// still ... it's basically us rotating that would cause night"); the
/// moon goes round the planet ([`moon_angle`]), tidally locked (its bands
/// turn with it, one face to the planet). As authored at the authored
/// hour of the authored day, or with no ring.
pub fn at_time(bodies: &[Placed], hours: Option<f32>, days: f32) -> Vec<Placed> {
    let angle = moon_angle(bodies, hours, days);
    match (spin_of(bodies), planet_of(bodies)) {
        (Some(spin), Some(p)) if angle != 0.0 => {
            let orbit = Spin { axis: spin.axis, centre: bodies[p].centre };
            bodies.iter().enumerate().map(|(i, b)| if b.ring || i == p { *b } else { b.turned(&orbit, angle) }).collect()
        }
        _ => bodies.to_vec(),
    }
}

/// Ring days in one turn of the moon round the planet: the Kepler period
/// at the planet's true radius (its mass, `sky3d::orbit_period_hours`)
/// and the moon's distance from the planet's centre, over the ring's day
/// ([`crate::day_cycle::RING_DAY_HOURS`] real hours). `None` with no ring,
/// no planet or no moon.
pub fn moon_orbit_days(bodies: &[Placed]) -> Option<f32> {
    spin_of(bodies)?;
    let p = planet_of(bodies)?;
    let planet = bodies[p];
    let moon = bodies.iter().enumerate().find(|(i, b)| !b.ring && *i != p && (b.moon || !bodies.iter().any(|o| o.moon)))?.1;
    let d = sub(moon.centre, planet.centre);
    let km = |mm: f32| f64::from(mm) * 1000.0;
    let hours = sky_light::sky3d::orbit_period_hours(km(planet.radius), km(dot(d, d).sqrt()));
    Some((hours / f64::from(crate::day_cycle::RING_DAY_HOURS)) as f32)
}

/// How far the moon has gone round the planet since the authored hour of
/// the authored day, radians, prograde about the ring's axis (the moon's
/// orbit lies in the ring's plane, **Choice**: no source gives
/// Opusculus's orbit).
pub fn moon_angle(bodies: &[Placed], hours: Option<f32>, days: f32) -> f32 {
    let Some(per) = moon_orbit_days(bodies).filter(|p| p.is_finite() && *p > 0.0) else { return 0.0 };
    let elapsed = days + hours.map_or(0.0, |h| (h - AUTHORED_HOUR) / 24.0);
    std::f32::consts::TAU * elapsed / per
}

/// The sun at the authored hour on a ring with spin `spin`, for the tag's
/// sun `tag`: the tag's bearing round the ring's axis kept, its angle off
/// the ring's plane set to [`sky_light::sky3d::SUN_OFF_PLANE_DEGREES`] on
/// the tag's side, so it passes behind the arch's legs every morning and
/// evening.
pub fn noon_sun(spin: &Spin, tag: [f32; 3]) -> [f32; 3] {
    let a = spin.axis;
    let along = dot(tag, a);
    let flat = sub(tag, scale(a, along));
    let flat = if dot(flat, flat) > 1e-6 { unit(flat) } else { unit(spin.centre) };
    let b = sky_light::sky3d::SUN_OFF_PLANE_DEGREES.to_radians();
    let side = if along < 0.0 { -1.0 } else { 1.0 };
    unit(add(scale(flat, b.cos()), scale(a, side * b.sin())))
}

/// How far either side of the authored hour the sun is drawn towards the
/// tag's own, radians: two clock hours.
pub const TAG_PULL: f32 = std::f32::consts::FRAC_PI_6;

/// The sun at clock `hours` when a ring is among `bodies`: the noon sun
/// ([`noon_sun`]) turned with the day about the ring's axis, and, within
/// [`TAG_PULL`] of the authored hour, turned on by the part of the way that
/// takes the noon sun to the tag's (a smoothstep of the hours' distance, 1 at
/// the authored hour), so at 12:00 the sun stands where the Original sky and
/// the level's light put it (a tag sun near the ring's axis is no sun in the
/// ring's plane) and the path joins the ring's own by two hours either side.
/// `None` with no ring.
pub fn sun_on_spin(bodies: &[Placed], tag: [f32; 3], hours: f32) -> Option<[f32; 3]> {
    spin_of(bodies).map(|s| {
        let angle = spin_angle(Some(hours));
        let noon = noon_sun(&s, tag);
        // The day turns about the axis taken on the tag sun's side, as
        // `day_cycle::World::ring` turns about its axis at the tag's yaw: a
        // band's axis has no sign of its own, and one read pointing away from
        // the tag turned this sun backwards, against the world's, the two
        // passing each other at noon.
        let axis = if dot(tag, s.axis) < 0.0 { scale(s.axis, -1.0) } else { s.axis };
        let turned = unit(rotate(noon, axis, angle));
        let tag = unit(tag);
        let k = cross(noon, tag);
        let sin = dot(k, k).sqrt();
        let away = angle.abs() % std::f32::consts::TAU;
        let x = (1.0 - away.min(std::f32::consts::TAU - away) / TAG_PULL).clamp(0.0, 1.0);
        if sin < 1e-6 || x <= 0.0 {
            return turned;
        }
        let pull = x * x * (3.0 - 2.0 * x);
        let delta = sin.atan2(dot(noon, tag));
        unit(rotate(turned, scale(k, 1.0 / sin), delta * pull))
    })
}

/// The drawn sun's angular radius under the 3D sky with a ring, radians:
/// the star's true disc from the ring (`sky3d::sun_disc_degrees`, Coelest
/// at 2.4 AU) times [`crate::day_cycle::DISC_SCALE`].
pub fn disc_radius() -> f32 {
    sky_light::sky3d::sun_disc_degrees().to_radians() * crate::day_cycle::DISC_SCALE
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
/// near side on its own far arch). The CPU mirror of `fs_sky_bodies`.
pub fn seen(bodies: &[Placed], d: [f32; 3], to_sun: [f32; 3]) -> Option<(usize, f32, f32)> {
    let (i, t) = first_hit(bodies, [0.0; 3], d)?;
    let b = &bodies[i];
    let x = scale(d, t);
    let n = normal(b, x, d);
    let mut lambert = dot(n, to_sun).max(0.0);
    // A sphere never shades itself past its terminator; the ring's band can.
    let skip = if b.ring { usize::MAX } else { i };
    if lambert > 0.0 && first_hit_but(bodies, add(x, scale(n, 1e-3 * b.radius)), to_sun, skip).is_some() {
        lambert = 0.0;
    }
    Some((i, t, lambert))
}

/// The soft terminator: a body's share of the sun at cosine `ndl` to it,
/// 0 at [`SOFT_LOW`] and below, 1 from `SOFT_LOW + SOFT_SPAN`, smooth
/// between (an atmosphere's and a rough surface's dusk, about 20 degrees of
/// arc). The shader's `soft_lit`.
pub fn soft_lit(ndl: f32) -> f32 {
    let t = ((ndl - SOFT_LOW) / SOFT_SPAN).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The terminator's cosine floor, and its width in cosine.
pub const SOFT_LOW: f32 = -0.2;
pub const SOFT_SPAN: f32 = 0.65;
/// The light a body keeps in its own dark: starlight and the sky's own
/// scatter. **Choice**; the planet's shine adds to it.
pub const SHINE_FLOOR: f32 = 0.03;
/// The planet's shine on the ring and the moon: the planet's albedo (0.3)
/// times a gain of 6, so a body's dark side reads (its true share, the
/// planet's disc over its distance squared, is a hundredth). **Choice**.
pub const SHINE_PLANET: f32 = 1.8;
/// The least light a body's paint is divided by to get its albedo, so the
/// dark of a painted body is never blown up.
pub const L_MIN: f32 = 0.15;
/// The sun's colour on a body: the star's light through space, white at
/// the body's authored brightness (the noon-parity level), never reddened or
/// scaled by our air's transmittance or the dome's share: it reaches the
/// planet, the ring and the moon through space, and only the eye's path
/// through the air (`T_view`) takes any of it. The shader's `sun_through`.
pub fn sun_through(ndl: f32) -> [f32; 3] {
    let t = soft_lit(ndl);
    let rim = 4.0 * t * (1.0 - t) * terminator_band(ndl);
    [1.0, 1.0 - 0.35 * rim, 1.0 - 0.6 * rim]
}

/// The reddened glow's band: 0 on the night side of the terminator (cosine
/// 0 and below), 1 from [`BAND_FULL`], smooth between, so the glow lies in a
/// thin band on the lit side and never along the night side's limb. The
/// shader's `terminator_band`.
pub fn terminator_band(ndl: f32) -> f32 {
    let t = (ndl / BAND_FULL).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The cosine at which the glow's band is whole.
pub const BAND_FULL: f32 = 0.08;

/// The light on the point seen along `d` (the nearest body, by index) with
/// the sun towards `to_sun`: the sun's colour times its soft share (0 in
/// another body's shadow: the planet's on the ring, the ring's band on the
/// planet, the near floor's on the far arch), plus the shine of the
/// planet and the floor. The CPU mirror of the shader's `body_light`.
pub fn light_at(bodies: &[Placed], d: [f32; 3], to_sun: [f32; 3]) -> Option<(usize, [f32; 3])> {
    let (i, t) = first_hit(bodies, [0.0; 3], d)?;
    let b = &bodies[i];
    let x = scale(d, t);
    let n = normal(b, x, d);
    let s = unit(to_sun);
    let ndl = dot(n, s);
    let mut sun = [0.0f32; 3];
    if ndl > SOFT_LOW {
        let skip = if b.ring { usize::MAX } else { i };
        if first_hit_but(bodies, add(x, scale(n, 1e-3 * b.radius)), s, skip).is_none() {
            sun = sun_through(ndl).map(|c| c * soft_lit(ndl));
        }
    }
    let mut shine = SHINE_FLOOR;
    let planet = bodies.iter().enumerate().filter(|(_, p)| !p.ring).max_by(|a, b| a.1.radius.total_cmp(&b.1.radius));
    if let Some((p, planet)) = planet
        && p != i
    {
        let v = sub(planet.centre, x);
        let dist = dot(v, v).sqrt().max(1e-3);
        let phase = 0.5 * (1.0 + dot(s, unit(sub(x, planet.centre))));
        let facing = dot(n, scale(v, 1.0 / dist)).max(0.0);
        shine += SHINE_PLANET * (planet.radius / dist).powi(2) * phase * facing;
    }
    Some((i, sun.map(|c| c + shine)))
}

/// The most the light now may brighten a painted texel over its paint: the
/// art divided by the light it was painted under is an albedo only where that
/// light was real; where it was a dark side's floor the division blows the
/// texel up (a dark-side texel at noon, lit by night's sun, went to several
/// times a lit crescent and clipped). Never brighter than the art's own lit
/// side, so no channel passes the paint.
pub const GAIN_MAX: f32 = 1.0;

/// A painted-phase body's colour: its albedo (the lit side mirrored over the
/// dark, [`crate::sky_phase`]) lit by the light now, and `w` of what the paint
/// holds over the albedo lit by the painter's sun: the shader's phased branch
/// in `paint_layer`. At night (`w` 0) it is the albedo times the light.
///
/// `facing` is the surface's cosine to the eye (`n . v`): the earthshine
/// falls off with it ([`earthshine`]), so the dark side shades as a sphere,
/// darkest at the limb.
pub fn phased(albedo: [f32; 3], art: [f32; 3], now: [f32; 3], then: [f32; 3], w: f32, facing: f32) -> [f32; 3] {
    let e = earthshine(facing);
    [0, 1, 2].map(|k| albedo[k] * now[k].max(e) + w * (art[k] - albedo[k] * then[k].max(e)))
}

/// The dark side's light at a surface facing the eye by cosine `facing`:
/// [`EARTHSHINE`] at the disc's centre (1), falling to nothing at the limb
/// (0) as `facing` to the power [`EARTHSHINE_FALLOFF`]. The shader's
/// `earthshine`.
pub fn earthshine(facing: f32) -> f32 {
    EARTHSHINE * facing.clamp(0.0, 1.0).powf(EARTHSHINE_FALLOFF)
}

/// The earthshine's falloff exponent over the facing. **Choice**.
pub const EARTHSHINE_FALLOFF: f32 = 0.75;

/// The least light a phased body's albedo takes (the moon's dark side facing
/// away from us): about 0.06 of the lit side, neutral. The disc always reads
/// as a dim whole with the lit crescent brighter, instead of vanishing. A
/// stand-in for the planet's earthshine, which is not tinted by its colour
/// yet. The shader's `EARTHSHINE`.
pub const EARTHSHINE: f32 = 0.06;

/// The model against the paint: a painted body's colour is its art times
/// this (`out = model(now) + w (paint - model(authored))`, the paint taken
/// as the albedo lit by the sun it was painted under), with `now` the light
/// now, `then` the light under the painter's sun, and `w` the noon residual
/// ([`noon_residual`]). 1 where the two lights are alike and `w` is 1: the
/// body is exactly as painted. The shader's gain in `paint_layer`.
pub fn gain(now: [f32; 3], then: [f32; 3], w: f32) -> [f32; 3] {
    [0, 1, 2].map(|k| {
        let ratio = then[k] / then[k].max(L_MIN);
        // The sum is held to the art's own lit side too: where the painter's
        // light was a dark side's floor (`ratio` under 1) the residual's
        // `w (1 - ratio)` on top of a gain already at 1 was 1.8 for a then
        // of 0.03 and a now of 0.5.
        ((now[k] / then[k].max(L_MIN)).min(GAIN_MAX) + w * (1.0 - ratio)).min(GAIN_MAX)
    })
}

/// How much of the paint the model leaves at clock `hours`: 1 at the
/// authored hour (12:00), 0 two hours away or more, smooth between; 1
/// with no clock (the bodies stand as painted). Until the atmosphere
/// replaces the painted day (slice 4) this is what keeps 12:00 equal to the
/// original sky.
pub fn noon_residual(hours: Option<f32>) -> f32 {
    let Some(h) = hours else { return 1.0 };
    let away = (h - AUTHORED_HOUR).rem_euclid(24.0);
    let away = away.min(24.0 - away);
    let x = (1.0 - away / 2.0).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// The noon residual for a frame: [`noon_residual`] by the clock, and with
/// none (the sun set by hand, `sun_live::day_hours` `None`) by how far the
/// sun is from the one the paint was painted under (`then`): whole at it, none
/// from [`TAG_PULL`] (two clock hours of the sun's turn) away. A sun dragged
/// to a night direction no longer keeps the whole painted day.
pub fn residual_of(hours: Option<f32>, to_sun: [f32; 3], then: [f32; 3]) -> f32 {
    if hours.is_some() {
        return noon_residual(hours);
    }
    let chord = sub(unit(to_sun), unit(then));
    let off = 2.0 * (0.5 * dot(chord, chord).sqrt()).clamp(0.0, 1.0).asin();
    let x = (1.0 - off / TAG_PULL).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn normal(b: &Placed, x: [f32; 3], d: [f32; 3]) -> [f32; 3] {
    let q = sub(x, b.centre);
    if b.ring {
        let out = scale(sub(q, scale(b.axis, dot(q, b.axis))), 1.0 / b.radius.max(1e-6));
        if dot(out, d) < 0.0 { out } else { scale(out, -1.0) }
    } else {
        unit(q)
    }
}

/// The share of the sun's disc (towards unit `to_sun`, `radius` radians)
/// no body covers, seen from the eye: 1 clear, 0 behind a body. 49 rays
/// over the disc, the ones in its circle counted.
pub fn sun_share(bodies: &[Placed], to_sun: [f32; 3], radius: f32) -> f32 {
    sun_share_from(bodies, [0.0; 3], to_sun, radius)
}

/// [`sun_share`] seen from `from` (megametres about the eye on the ring's
/// floor): where the ring's shadow falls on its floor. The band's shadow is
/// a strip as wide as the band running along the ring, so a point moved
/// along the ring stays in or out of it and one moved across it (along the
/// spin axis) leaves it: at the ring's 318 km a level of a few km lies
/// wholly in it or out of it, and its edge passes over the level in time,
/// as the sun moves (the frame's light weight, [`eclipse`]).
pub fn sun_share_from(bodies: &[Placed], from: [f32; 3], to_sun: [f32; 3], radius: f32) -> f32 {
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
            if first_hit(bodies, from, d).is_none() {
                clear += 1;
            }
        }
    }
    clear as f32 / n.max(1) as f32
}

/// Whether the bodies hide the sun's disc at all: only while a clock turns
/// them. With no clock (`hours` `None`: nothing set, or the sun placed by
/// hand) the sun is the tag's or the one set and the bodies stand as
/// painted, so the sun shows as the original sky shows it. A painted body is
/// no solid disc there (Coagulation's planet is see-through over its sun),
/// and the sky's own draw never hid the sun behind one. The light
/// ([`eclipse`]), the glare and the drawn disc (`fs_sun_disc`, through
/// [`rows`]) all take this one answer.
pub fn bodies_cut_sun(hours: Option<f32>) -> bool {
    hours.is_some()
}

/// `visible` (the world's own share of the sun's disc) with the 3D sky's
/// bodies at clock `hours`, `days` ring days after the authored day (the
/// live sun's, `sun_live::Live::orbit_days_at`), in front of it: the less
/// of the two, so the ring's arch and the wrld tag's analytic
/// `ring_shadow` never count twice. Unchanged under the original sky.
///
/// The days are given, not read here: `sun_live::light` calls this while it
/// holds the live sun's lock, and reading `sun_live::orbit_days` under it
/// hung every frame of the 3D sky.
pub fn eclipse(to_sun: [f32; 3], visible: f32, hours: Option<f32>, days: f32) -> f32 {
    if !crate::day_cycle::sky_3d() {
        return visible;
    }
    if !bodies_cut_sun(hours) {
        return visible;
    }
    let bodies = placed();
    if bodies.is_empty() {
        return visible;
    }
    let now = at_time(&bodies, hours, days);
    visible.min(sun_share(&now, to_sun, crate::day_cycle::drawn_disc_radius()))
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

/// The night's light at clock `hours`, `days` ring days after the authored
/// day: under the 3D sky with a ring and a planet, the planet's shine from
/// where the planet stands then; else the world's moon
/// (`day_cycle::World::moon_at`). The days are given for the reason
/// [`eclipse`] gives.
pub fn moon_at(world: &crate::day_cycle::World, tag: [f32; 3], hours: f32, offset: f32, days: f32) -> Option<[f32; 3]> {
    if crate::day_cycle::sky_3d() {
        let bodies = placed();
        if spin_of(&bodies).is_some()
            && let Some(p) = at_time(&bodies, Some(hours), days)
                .iter()
                .filter(|b| !b.ring)
                .max_by(|a, b| a.radius.total_cmp(&b.radius))
        {
            return Some(unit(p.centre));
        }
    }
    world.moon_at(tag, hours, offset)
}

/// The ringshine's samples round the ring and across its width.
pub const RINGSHINE_COLUMNS: usize = 48;
pub const RINGSHINE_ROWS: usize = 3;
/// The authored sky's open-sky irradiance over the sun's: what the ring's
/// light is measured against, since the night floor is a share of the
/// authored sky (`day_cycle::Night::floor_colour`).
pub const RINGSHINE_SKY: f32 = 0.15;
/// The ringshine's most, a channel, in the floor's units: the ring never
/// lights the level past half the authored sky.
pub const RINGSHINE_MAX: f32 = 0.5;

/// The light the sunlit inside of the ring's band sends the eye's level
/// (earthshine), for the sun towards `to_sun`, as a colour in the night
/// floor's units (the horizontal irradiance over [`RINGSHINE_SKY`]).
///
/// The band's inner face is sampled ([`RINGSHINE_COLUMNS`] round,
/// [`RINGSHINE_ROWS`] across). A point is lit by its cosine to the sun
/// unless a body, the ring's own far side included, stands between it and
/// the sun (the shadow rays [`seen`] uses); a lit point is a Lambert
/// surface of the band's painted albedo, and sends the eye
/// `albedo * cos(sun) / pi` over its solid angle, by the cosine to the
/// level's up (the point's direction against the ring's centre's), nothing
/// from under the horizon. A broad, soft term: no direction, a colour.
/// Zero with the ring's inside unlit (the sun along its axis, or hidden
/// from every point), and its colour is the ring's.
pub fn ringshine_of(bodies: &[Placed], to_sun: [f32; 3]) -> [f32; 3] {
    let s = unit(to_sun);
    let mut out = [0.0f32; 3];
    for ring in bodies.iter().filter(|b| b.ring) {
        let a = ring.axis;
        let e1 = unit(if a[2].abs() < 0.9 { cross(a, [0.0, 0.0, 1.0]) } else { cross(a, [1.0, 0.0, 0.0]) });
        let e2 = cross(a, e1);
        let up = unit(ring.centre);
        let d_area = ring.radius * (std::f32::consts::TAU / RINGSHINE_COLUMNS as f32) * (2.0 * ring.half_width / RINGSHINE_ROWS as f32);
        let mut sum = 0.0f32;
        for i in 0..RINGSHINE_COLUMNS {
            let phi = (i as f32 + 0.5) / RINGSHINE_COLUMNS as f32 * std::f32::consts::TAU;
            let radial = add(scale(e1, phi.cos()), scale(e2, phi.sin()));
            let n = scale(radial, -1.0);
            let lambert = dot(n, s);
            if lambert <= 1e-4 {
                continue;
            }
            for j in 0..RINGSHINE_ROWS {
                let h = ((j as f32 + 0.5) / RINGSHINE_ROWS as f32 * 2.0 - 1.0) * ring.half_width;
                let x = add(add(ring.centre, scale(radial, ring.radius)), scale(a, h));
                let r2 = dot(x, x).max(0.05 * 0.05);
                let d = scale(x, 1.0 / r2.sqrt());
                let (above, facing) = (dot(d, up), dot(n, scale(d, -1.0)));
                if above <= 0.0 || facing <= 0.0 {
                    continue;
                }
                if first_hit(bodies, add(x, scale(n, 1e-3 * ring.radius)), s).is_some() {
                    continue;
                }
                sum += lambert * above * facing / r2 * d_area / std::f32::consts::PI;
            }
        }
        for c in 0..3 {
            out[c] += ring.colour[c] * sum;
        }
    }
    out.map(|c| (c / RINGSHINE_SKY).clamp(0.0, RINGSHINE_MAX))
}

/// [`ringshine_of`] for the 3D sky's bodies at clock `hours`, `days` ring
/// days after the authored day, the sun towards `to_sun`: zero under the
/// original sky or with no ring. The days are given, not read here, for the
/// reason [`eclipse`] gives. The frame's light carries it
/// (`day_cycle::Light::ringshine`), the sky's floor takes it
/// (`atmosphere::floor_with`), so it follows the clock and `render.sun`.
pub fn ringshine(to_sun: [f32; 3], hours: Option<f32>, days: f32) -> [f32; 3] {
    if !crate::day_cycle::sky_3d() {
        return [0.0; 3];
    }
    let bodies = placed();
    if spin_of(&bodies).is_none() {
        return [0.0; 3];
    }
    ringshine_of(&at_time(&bodies, hours, days), to_sun)
}

/// Whether the 3D sky's ring sets the day (its spin carries the sun) on
/// this map, whatever its world: the sky is the 3D sky and holds a ring.
pub fn spins() -> bool {
    crate::day_cycle::sky_3d() && spin_of(&placed()).is_some()
}

/// The bodies block's rows: a header of [`HEADER_ROWS`] (the noon
/// residual, x ([`noon_residual`]), and the count, w; the sun's light
/// through the air at the eye, rgb, and whether the bodies cut the sun's
/// disc, w), then
/// [`BODY_ROWS`] a body:
///
/// | Row | xyz | w |
/// |---|---|---|
/// | 0 | centre | radius |
/// | 1 | axis | half-width (0 a sphere) |
/// | 2 | 0 | flags: 1 a ring, 2 painted, 4 the sky's tint comes after, 8 a ring with a band, 16 a moon with a painted phase (its albedo at binding 28), 128 a sphere that is the moon by role (never the planet, whatever its radius), 32 a ring whose band has a width profile and 64 a ring worn with none ([`mark_profiles`]: set from what is worn, not what the stage draws) |
/// | 3 | a sphere's view frame right now ([`Placed::view_frame`]) | a sphere's scale against its part's ([`crate::sky_paint::view_scale`]) |
/// | 3 | a ring's band ([`crate::sky_ring::BandRows`]): the strip's phi at its left edge, the arc it spans, the arc of one tile period | the `phi` of the tile's column 0 |
/// | 4 | a sphere's view frame up now; a ring's: [`crate::sky_ring::ACROSS`] (the strip's rows, in half-widths, with a band), the painted triangles' across scale ([`crate::sky_ring::painted_across`], 1 as measured), 0 | 0 |
/// | 5 | the sun its paint was painted under, turned with it | the part's first triangle among the bodies' (`sky_paint::Wear::first`) |
/// | 6 | its part's combiner tint, rgb (`sky_paint::Look::tint`) | its alpha |
/// | 7 | the part's own right ([`Placed::frame`]); a ring's: its centre's direction | the part's triangle count (`sky_paint::Wear::count`) |
/// | 8 | the part's own up; a ring's: its axis | a sphere's reach, the gnomonic half-extent of its card (`sky_paint::sphere_extent`); a ring's: the half-width times its reach over its radius (`sky_paint::Part::margin`) |
///
/// A painted body draws its part's triangles (`sky_paint::Wear`), found by
/// taking each ray back to the view the part was painted from
/// (`sky_paint::authored_ray`, the shader's `paint_ray`); the closed form
/// (rows 0 and 1) gives its distance, normal and light (the shader's
/// `body_light`, [`light_at`]).
pub const ROWS: usize = HEADER_ROWS + BODY_ROWS * MAX_BODIES;
/// The header's rows in [`ROWS`].
pub const HEADER_ROWS: usize = 2;
/// The rows of one body in [`ROWS`].
pub const BODY_ROWS: usize = 9;

/// The rows for `bodies` with the noon residual `residual`
/// ([`noon_residual`]) under a sky lit by `eye` (the sun's colour through the
/// air at the eye, `SkyTint::light`), the sun the paint was painted under
/// `noon` ([`noon_now`]), and each body's painted part `wear` (`None`:
/// drawn not at all), and whether the bodies hide the sun's disc (`cut_sun`,
/// [`bodies_cut_sun`]: header row 1's w), and whether the sky's tint is laid
/// after the bodies (`untinted`: flag 4, the shader divides them by it); count
/// 0 while the sky is the original.
pub fn rows(
    bodies: &[Placed], residual: f32, eye: [f32; 3], noon: [f32; 3], wear: &[Option<crate::sky_paint::Wear>], cut_sun: bool,
    untinted: bool,
) -> [[f32; 4]; ROWS] {
    let mut out = [[0.0f32; 4]; ROWS];
    let n = bodies.len().min(MAX_BODIES);
    out[0] = [residual, 0.0, 0.0, n as f32];
    out[1] = [eye[0], eye[1], eye[2], if cut_sun { 1.0 } else { 0.0 }];
    for (i, b) in bodies.iter().take(n).enumerate() {
        // A body wears a part of its own kind only.
        let worn = wear.get(i).copied().flatten().filter(|w| w.part.ring == b.ring);
        let flags = if b.ring { 1.0 } else { 0.0 } + if worn.is_some() { 2.0 } else { 0.0 } + if untinted { 4.0 } else { 0.0 } + if worn.is_some_and(|w| w.band.is_some()) { 8.0 } else { 0.0 }
            + if worn.is_some_and(|w| w.phase) { 16.0 } else { 0.0 }
            + if b.moon { 128.0 } else { 0.0 };
        let then = b.turn_now(noon);
        let at = HEADER_ROWS + BODY_ROWS * i;
        out[at] = [b.centre[0], b.centre[1], b.centre[2], b.radius];
        out[at + 1] = [b.axis[0], b.axis[1], b.axis[2], b.half_width];
        out[at + 2] = [0.0, 0.0, 0.0, flags];
        out[at + 5] = [then[0], then[1], then[2], worn.map_or(0.0, |w| w.first as f32)];
        let Some(w) = worn else { continue };
        out[at + 6] = w.look.tint;
        let p = w.part;
        if b.ring {
            if let Some(band) = w.band {
                out[at + 3] = [band.strip_phi0, band.strip_arc, band.tile_arc, band.tile_phi0];
                out[at + 4] = [crate::sky_ring::ACROSS, 0.0, 0.0, 0.0];
            }
            // Row 4's y: how far the live band's across axis is carried to
            // the painted triangles' (`sky_ring::painted_across`), so an
            // edited width moves the art's edges with the band's.
            out[at + 4][1] = crate::sky_ring::painted_across(p.half_width, b.half_width);
            let e = unit(p.centre);
            out[at + 7] = [e[0], e[1], e[2], w.count as f32];
            out[at + 8] = [p.axis[0], p.axis[1], p.axis[2], w.margin * p.half_width / p.radius.max(1e-9)];
        } else {
            let [u, v] = b.view_frame();
            out[at + 3] = [u[0], u[1], u[2], crate::sky_paint::view_scale(b, &p)];
            out[at + 4] = [v[0], v[1], v[2], 0.0];
            let [pu, pv] = p.frame;
            out[at + 7] = [pu[0], pu[1], pu[2], w.count as f32];
            out[at + 8] = [pv[0], pv[1], pv[2], crate::sky_paint::sphere_extent(&p, w.margin)];
        }
    }
    out
}

/// The sun the painted parts were painted under, which the frame's light
/// takes as its "then" ([`gain`]): the sky tag's own sun, as
/// the frame noted it (`sun_live::noted_tag`). With the level's own sun (no
/// time of day set) the live sun is that one, so the light is 1 and the
/// ring, planet and moon draw exactly as the retail sky paints them. The
/// ring's noon sun (`noon_sun`, 3 degrees off its plane) is where the day's
/// orbit starts, not the painter's light: lighting against it greyed the
/// painted ring at the authored hour.
pub fn noon_now() -> Option<[f32; 3]> {
    crate::sun_live::noted_tag()
}

/// The painted parts the sky draw leaves out under the 3D sky: every
/// body's source (their shaders' tag names, `sky3d::Body::source`), the
/// ring, the planet and the moon, which the bodies draw in their place
/// wearing the same picture ([`crate::sky_paint`]). Empty under the
/// original sky.
pub fn hidden_parts() -> Vec<String> {
    if !crate::day_cycle::sky_3d() {
        return Vec::new();
    }
    sources().into_iter().filter_map(|(_, s)| s).collect()
}

/// Whether a sky part's shader named `shader` (a tag path) is the painted
/// sun's glow or volume (a leaf with `glow` or `sun` in it): the painted
/// light round the tag's sun, drawn at its heading whatever the hour.
pub fn names_painted_sun(shader: &str) -> bool {
    let leaf = shader.rsplit(['\\', '/']).next().unwrap_or(shader).to_ascii_lowercase();
    leaf.contains("glow") || leaf.contains("sun") || leaf.contains("fogband")
}

/// The sky's own stars part (its leaf names `stars`): the one painted part
/// that stays at night.
pub fn names_stars(shader: &str) -> bool {
    shader.rsplit(['\\', '/']).next().unwrap_or(shader).to_ascii_lowercase().contains("star")
}

/// The painted sun's parts are left out of the sky draw under the 3D sky
/// once the dome has given way to the air (`SkyTint::dome` 0, the sun well
/// under the horizon): the air's own in-scatter is the glow round the sun,
/// and the painted one would stay a faint halo at the tag sun's heading
/// all night. Read by the sky's planning, so by its tint
/// ([`crate::sky_compose::plan_tint`]), not the walk's notes alone.
#[cfg(feature = "gpu")]
pub fn painted_sun_off() -> bool {
    crate::day_cycle::sky_3d() && crate::sky_compose::plan_tint().is_some_and(|t| t.dome <= 0.0)
}

/// Each body in force's kind and source part (its shader's tag name), in
/// body order.
pub fn sources() -> Vec<(BodyKind, Option<String>)> {
    SOURCES.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Whether a sky part's shader named `shader` (a tag path) is one of
/// `hidden` (by the whole path, case and the slash's direction aside: the
/// leaf alone is the name of several skies' different art, `moon` and
/// `ring_afternoon` among them; `hidden` are the whole names
/// [`resolved`] makes of the sources).
pub fn names_part(hidden: &[String], shader: &str) -> bool {
    let whole = crate::sky_paint::normal(shader);
    hidden.iter().any(|h| crate::sky_paint::normal(h) == whole)
}

static STARS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Notes whether the sky drawn has a stars part ([`names_stars`]), from
/// the sky draw (`native_objects_glue::sky`).
pub fn note_stars(stars: bool) {
    STARS.store(stars, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the sky drawn has a stars part: only then does the 3D sky's
/// night keep the dome at the stars' gain and twinkle
/// (`sky_compose::night_gain`).
pub fn stars() -> bool {
    STARS.load(std::sync::atomic::Ordering::Relaxed)
}

/// The ring's band profile: its half-width at each of [`crate::sky_ring::BINS`]
/// bins of `phi`, in half-widths of the ring body (`sky_ring::RingBand::table`,
/// the ratio column), as the paint publishes it when the ring's part is worn
/// ([`set_ring_profile`]). One profile cuts the visible band, its painted
/// triangles, the sun's disc, the shadows on the other bodies and the
/// eclipse: all of them take `half_width * ratio(phi)`. `None`: no ring part
/// is worn and the band is the constant `half_width`; a profile of zeros: the
/// ring's part is worn but holds no solid run to make a band of, so it is its
/// painted triangles alone and casts no cylinder's shadow.
static RING_PROFILE: Mutex<Option<std::sync::Arc<Vec<f32>>>> = Mutex::new(None);

/// Puts the ring's profile in force (`None` clears it).
pub fn set_ring_profile(profile: Option<Vec<f32>>) {
    *RING_PROFILE.lock().unwrap_or_else(|e| e.into_inner()) = profile.map(std::sync::Arc::new);
}

/// The ring's profile in force ([`set_ring_profile`]).
pub fn ring_profile() -> Option<std::sync::Arc<Vec<f32>>> {
    RING_PROFILE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The worn parts' key the ring's profile was last published for.
static PROFILE_FOR: Mutex<Option<u64>> = Mutex::new(None);

/// Publishes the ring's measured width profile for the parts the bodies wear
/// now ([`crate::sky_paint::worn`]): the placement's own generation, not the
/// GPU paint sync's, so the sun's eclipse of the first frame after a swap
/// (`sun_live::light`, which calls this before it takes the live sun's lock)
/// cuts by the new map's ring and not the last one's. Idempotent: it reads the
/// parts again only when what is worn changed. Under the original sky it
/// clears what a 3D sky left, and builds nothing.
pub fn publish_ring_profile() {
    let mut at = PROFILE_FOR.lock().unwrap_or_else(|e| e.into_inner());
    if !crate::day_cycle::sky_3d() {
        if at.take().is_some() {
            set_ring_profile(None);
        }
        return;
    }
    let worn = crate::sky_paint::worn();
    if *at == Some(worn.key) {
        return;
    }
    *at = Some(worn.key);
    let ring = worn.parts.iter().flatten().find(|p| p.frame.ring);
    set_ring_profile(ring.map(|p| profile_of(p.band.as_ref().map(|band| band.table.as_slice()))));
}

/// The profile a ring part's width table makes (its ratio column), or, for
/// a part with no band, zeros: it is worn as its triangles alone and casts
/// no cylinder's shadow.
pub fn profile_of(table: Option<&[[f32; 2]]>) -> Vec<f32> {
    match table {
        Some(table) => table.iter().map(|t| t[0]).collect(),
        None => vec![0.0; crate::sky_ring::BINS],
    }
}

/// Takes the published profile back (a device or a map retired its paint):
/// the next [`publish_ring_profile`] reads the parts again.
pub fn forget_ring_profile() {
    *PROFILE_FOR.lock().unwrap_or_else(|e| e.into_inner()) = None;
    set_ring_profile(None);
}

/// The profile's half-width ratio at `phi` (radians, `0..2 pi`), between
/// bins as `sky_draw.wgsl`'s `ring_row` takes it. 1 for no bins.
pub fn ring_ratio(profile: &[f32], phi: f32) -> f32 {
    let n = profile.len() as i32;
    if n == 0 {
        return 1.0;
    }
    let f = phi / std::f32::consts::TAU * n as f32 - 0.5;
    let b = f.floor();
    let (i0, i1) = ((b as i32).rem_euclid(n) as usize, (b as i32 + 1).rem_euclid(n) as usize);
    profile[i0] + (profile[i1] - profile[i0]) * (f - b)
}

/// Marks each ring's width profile in the rows' flags, by what the ring's
/// part is *worn* (`wear` is the whole set, not the stage's own mask: the
/// rows of a stage hide the bodies it does not draw, and the shadows it
/// casts must not): 32 a ring with a band, 64 a ring worn with none
/// (`sky_draw.wgsl`'s `ring_half`).
pub fn mark_profiles(out: &mut [[f32; 4]; ROWS], bodies: &[Placed], wear: &[Option<crate::sky_paint::Wear>]) {
    for (i, b) in bodies.iter().take(MAX_BODIES).enumerate() {
        let Some(w) = wear.get(i).copied().flatten().filter(|w| b.ring && w.part.ring) else { continue };
        let flag = &mut out[HEADER_ROWS + BODY_ROWS * i + 2][3];
        *flag += if w.band.is_some() { 32.0 } else { 64.0 };
    }
}

/// Takes out of `out` every body read from a painted part (`sources`, in
/// body order: `Some` is a source part) that wears none (`wear`, the whole
/// set's, not a stage's mask): the part's paint is not on the GPU yet or did
/// not read. Its painted part is left out of the sky draw and the body draws
/// nothing, so it must not also eclipse the sun's disc, shade another body or
/// cast on the floor: its rows stand nowhere (no radius, no width), which
/// no ray meets. A body with no source (placed by hand) is no part's and
/// keeps its rows: it is an occluder of the light as it always was.
pub fn inert_unworn(out: &mut [[f32; 4]; ROWS], sources: &[(BodyKind, Option<String>)], wear: &[Option<crate::sky_paint::Wear>]) {
    for (i, (_, source)) in sources.iter().take(MAX_BODIES).enumerate() {
        if source.is_none() || wear.get(i).copied().flatten().is_some() {
            continue;
        }
        let at = HEADER_ROWS + BODY_ROWS * i;
        if at + 1 >= ROWS {
            break;
        }
        out[at] = [0.0; 4];
        out[at + 1] = [0.0; 4];
    }
}

static BODIES: Mutex<Vec<Placed>> = Mutex::new(Vec::new());
static SOURCES: Mutex<Vec<(BodyKind, Option<String>)>> = Mutex::new(Vec::new());

/// The bodies asked for (before [`resolved`] leaves out those with no part
/// to replace), as [`set_bodies`] was given them.
static WANTED: Mutex<Vec<Body>> = Mutex::new(Vec::new());

/// Puts the map's bodies in force (the map load's saved environment,
/// `level_light::sky_light_package`; Studio's edits). A body read from a
/// part of the sky (its `source`) is in force only while the camera's sky
/// offers that part with paint that reads as its body
/// ([`crate::sky_paint::replacement`]): no body is drawn, shades, eclipses or
/// lights from a part that was not found or whose picture did not read, and
/// the sky keeps that original part. The set is read again when the sky's
/// parts or the camera's sky change ([`reapply`]).
///
/// This is an explicit set (a map's saved bodies, Studio's edit,
/// `render.environment`'s list): it supersedes the preset a map load left
/// waiting for the sky's parts ([`crate::sky_paint::override_with`]), so a
/// later part, a cached sky's return or a map's offer never writes over it.
/// A preset's own resolution publishes through [`set_bodies_resolved`].
pub fn set_bodies(bodies: &[Body]) {
    crate::sky_paint::override_with(|| set_bodies_resolved(bodies));
}

/// [`set_bodies`] for a preset's resolution (`sky_paint`, under its
/// publication): the preset in force stays installed.
pub(crate) fn set_bodies_resolved(bodies: &[Body]) {
    *WANTED.lock().unwrap_or_else(|e| e.into_inner()) = bodies.iter().take(MAX_BODIES).cloned().collect();
    apply(true);
}

/// The bodies as [`set_bodies`] was given them, placed, before the ones with
/// no part to replace are left out: what an editor compares its own against.
pub fn wanted_placed() -> Vec<Placed> {
    WANTED.lock().unwrap_or_else(|e| e.into_inner()).iter().map(Placed::of).collect()
}

/// The bodies as [`set_bodies`] was given them, whole (art and source part
/// included).
pub fn wanted() -> Vec<Body> {
    WANTED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The bodies asked for read again against the camera's sky's parts (a part
/// offered, a map begun, a sky selected): puts in force the ones that have
/// their part, with their sources as the sky's whole part names. Changes
/// nothing, and touches nothing, when the set is as it was.
pub fn reapply() {
    apply(false);
}

/// The bodies of `wanted` that [`crate::sky_paint::replacement`] finds a
/// part for (a body with no source is its own), sources made whole.
pub fn resolved(wanted: &[Body]) -> Vec<Body> {
    wanted
        .iter()
        .filter_map(|b| match &b.source {
            None => Some(b.clone()),
            Some(source) => {
                let whole = crate::sky_paint::replacement(source, b.kind)?;
                Some(Body { source: Some(whole), ..b.clone() })
            }
        })
        .collect()
}

fn apply(force: bool) {
    let wanted = WANTED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let bodies = resolved(&wanted);
    let placed: Vec<Placed> = bodies.iter().map(Placed::of).collect();
    let sources: Vec<(BodyKind, Option<String>)> = bodies.iter().map(|b| (b.kind, b.source.clone())).collect();
    let changed = {
        let mut now = BODIES.lock().unwrap_or_else(|e| e.into_inner());
        let mut was = SOURCES.lock().unwrap_or_else(|e| e.into_inner());
        let changed = *now != placed || *was != sources;
        *now = placed;
        *was = sources;
        changed
    };
    if force || changed {
        crate::day_cycle::touch();
    }
}

/// The bodies in force, placed at the authored hour.
pub fn placed() -> Vec<Placed> {
    BODIES.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The bodies the frame draws: those in force under the 3D sky at the live
/// sun's clock hour and orbit day (`sun_live::day_hours`, `orbit_days`),
/// none under the original.
pub fn drawn() -> Vec<Placed> {
    if crate::day_cycle::sky_3d() {
        at_time(&placed(), crate::sun_live::day_hours(), crate::sun_live::orbit_days())
    } else {
        Vec::new()
    }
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

    /// How far apart two directions are, radians for small angles: unlike
    /// [`angle`], exact near zero (acos of a dot a rounding under 1 is
    /// already 0.02 degrees in f32).
    fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
        let d = sub(unit(a), unit(b));
        dot(d, d).sqrt()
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
    // The expected width (0.318), kept as written, not 1/pi.
    #[allow(clippy::approx_constant)]
    fn the_bodies_are_placed_to_scale() {
        let r = ring();
        assert_eq!((r.radius, r.centre), (5.0, [0.0, 0.0, 5.0]));
        assert!((2.0 * r.half_width - 0.318).abs() < 1e-4, "{}", r.half_width);
        let planet = Placed::of(&Body::of(BodyKind::Planet));
        assert!((planet.radius - 41.3745).abs() < 1e-3);
        let d = dot(planet.centre, planet.centre).sqrt();
        assert!((d - 297.3).abs() < 0.5, "{d}");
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

    /// The day turns the sun about the ring's axis the ring's way
    /// (`day_cycle::World::ring`'s sense) and leaves the ring and the planet
    /// where they stand.
    #[test]
    fn the_day_turns_the_sky_about_the_rings_axis() {
        let bodies = vec![ring(), Placed::of(&Body::of(BodyKind::Planet))];
        let tag = unit([0.2, 0.0, 1.0]);
        let off = sky_light::sky3d::SUN_OFF_PLANE_DEGREES;
        let world = crate::day_cycle::World { axis: Some(0.0), tilt: Some(off), ..crate::day_cycle::World::of_kind(crate::day_cycle::Kind::Ring) };
        let noon = sun_on_spin(&bodies, tag, 12.0).unwrap();
        for h in [6.0, 9.0, 15.5, 21.0] {
            let sun = sun_on_spin(&bodies, tag, h).unwrap();
            let (want, _) = world.sun_at(tag, h);
            assert!(angle(sun, want) < 0.05, "{h}: {sun:?} the world's {want:?}");
            assert_eq!(at_time(&bodies, Some(h), 3.0), bodies, "{h}: the ring and the planet stay put");
        }
        // Noon: the tag's own sun, as the Original sky puts it; the ring's
        // noon sun (the tag's bearing round the axis, 3 degrees off the
        // plane) is where the path would start without the pull.
        assert!(angle(noon, tag) < 0.01, "{noon:?} against {tag:?}");
        let flat = noon_sun(&spin_of(&bodies).unwrap(), tag);
        assert!((flat[0].asin().to_degrees() - off).abs() < 1e-3 && flat[1].abs() < 1e-6 && flat[2] > 0.99, "{flat:?}");
        // Two hours off the authored hour the path is the ring's own again.
        let (eight, ten) = (sun_on_spin(&bodies, tag, 10.0).unwrap(), sun_on_spin(&bodies, tag, 10.5).unwrap());
        assert!(angle(eight, rotate(flat, bodies[0].axis, spin_angle(Some(10.0)))) < 1e-3);
        assert!(angle(ten, rotate(flat, bodies[0].axis, spin_angle(Some(10.5)))) > 0.05, "pulled between");
        // Midnight: the sun under the floor, straight through the ring's centre.
        assert!(sun_on_spin(&bodies, tag, 0.0).unwrap()[2] < -0.9);
    }

    /// The day turns the sun the world's way whichever way the ring's axis was
    /// read: a band's axis pointing away from the tag's sun turned the 3D sky's
    /// sun backwards against `day_cycle::World::sun_at`, the two passing each
    /// other at noon.
    #[test]
    fn the_spin_turns_the_worlds_way_whichever_way_the_rings_axis_points() {
        let off = sky_light::sky3d::SUN_OFF_PLANE_DEGREES;
        let tag = unit([0.2, 0.0, 1.0]);
        let world = crate::day_cycle::World { axis: Some(0.0), tilt: Some(off), ..crate::day_cycle::World::of_kind(crate::day_cycle::Kind::Ring) };
        let read = ring();
        let flipped = Placed { axis: scale(read.axis, -1.0), ..read };
        assert!(dot(tag, flipped.axis) < 0.0, "the flipped band's axis points away from the tag's sun");
        for h in [6.5f32, 9.0, 15.0, 17.5] {
            let (want, _) = world.sun_at(tag, h);
            for bodies in [vec![read], vec![flipped]] {
                let sun = sun_on_spin(&bodies, tag, h).unwrap();
                assert!(angle(sun, want) < 0.05, "{h}: {sun:?} the world's {want:?} (axis {:?})", bodies[0].axis);
            }
        }
    }

    /// The sun's orbit: whatever the tag's sun and however the ring lies,
    /// the sun clears the arch at its highest and passes behind the arch's
    /// legs every morning and every evening with the sun still up, and
    /// while it is behind the level's light goes to nothing.
    #[test]
    fn the_sun_goes_behind_the_arch_every_day_and_the_light_drops() {
        let r = disc_radius();
        let night = crate::day_cycle::Night::default();
        for (yaw, tilt) in [(0.0, 0.0), (30.0, 5.0), (200.0, -8.0)] {
            let bodies = vec![Placed::of(&Body { yaw, tilt, ..Body::of(BodyKind::Ring) })];
            for tag in [dir(40.0, 55.0), dir(120.0, 20.0), dir(300.0, 70.0)] {
                let at = |h: f32| {
                    let sun = sun_on_spin(&bodies, tag, h).unwrap();
                    let share = sun_share(&at_hour(&bodies, Some(h)), sun, r);
                    (sun, share, crate::day_cycle::light_of(sun, share, None, &night, 0.0).weight)
                };
                let hours: Vec<f32> = (0..2400).map(|i| i as f32 * 0.01).collect();
                let high = hours.iter().copied().max_by(|a, b| at(*a).0[2].total_cmp(&at(*b).0[2])).unwrap();
                let (_, share, weight) = at(high);
                assert!(share == 1.0 && weight == 1.0, "{yaw} {tilt} {tag:?}: clear at its highest ({high})");
                // Behind the arch with the sun a degree or more up.
                let dark: Vec<f32> = hours.iter().copied().filter(|&h| { let (s, share, _) = at(h); s[2] > 0.02 && share == 0.0 }).collect();
                let before = dark.iter().any(|&h| (h - high).rem_euclid(24.0) > 12.0);
                let after = dark.iter().any(|&h| (h - high).rem_euclid(24.0) < 12.0);
                assert!(before && after, "{yaw} {tilt} {tag:?}: behind the arch morning and evening: {dark:?}");
                assert!(dark.iter().all(|&h| at(h).2 == 0.0), "the light goes while it is behind");
            }
        }
    }

    /// The planet stands still in the level's sky, so it passes in front of
    /// the sun at the same hours every day if it lies on the sun's path,
    /// and never if it lies off it by more than its own size: Substance 8
    /// degrees across, 40 degrees round from the noon sun on its path,
    /// hides it each afternoon; 17 degrees off the path it never does.
    #[test]
    fn the_planet_eclipses_the_sun_at_the_same_hour_each_day_when_on_its_path() {
        let r = disc_radius();
        let tag = unit([0.2, 0.0, 1.0]);
        let ring = ring();
        let spin = spin_of(&[ring]).unwrap();
        let noon = noon_sun(&spin, tag);
        let place = |off_plane: f32| {
            let along = rotate(noon, spin.axis, (-40f32).to_radians());
            let d = rotate(along, unit(cross(spin.axis, along)), (off_plane - sky_light::sky3d::SUN_OFF_PLANE_DEGREES).to_radians());
            let (y, p) = crate::day_cycle::angles(d);
            vec![ring, Placed::of(&Body { yaw: y.to_degrees(), pitch: p.to_degrees(), size: 8.0, ..Body::of(BodyKind::Planet) })]
        };
        let eclipsed = |bodies: &[Placed], day: f32| -> Vec<f32> {
            (0..96)
                .map(|q| q as f32 * 0.25)
                .filter(|&h| {
                    // Above 23 degrees: clear of the arch's legs (wholly
                    // behind below 16.4, partly below 19.1), so only the
                    // planet can cover it.
                    let sun = sun_on_spin(bodies, tag, h).unwrap();
                    sun[2] > 0.4 && sun_share(&at_time(bodies, Some(h), day), sun, r) == 0.0
                })
                .collect()
        };
        let on = place(3.0);
        let first = eclipsed(&on, 0.0);
        assert!(!first.is_empty(), "eclipsed on the authored day");
        assert!(first.iter().all(|h| (13.0..18.0).contains(h)), "in the afternoon: {first:?}");
        assert_eq!(eclipsed(&on, 7.0), first, "the same hours a week on");
        assert!(eclipsed(&place(20.0), 0.0).is_empty(), "off the sun's path: never");
    }

    /// The moon goes round the planet slowly (Substance's mass by Kepler:
    /// tens of ring days), in the ring's plane, one face always to the
    /// planet, and is back where it was painted after one orbit. The ring
    /// and the planet do not move; the authored hour is the painted sky.
    #[test]
    fn the_moon_orbits_the_planet_slowly_and_tidally_locked() {
        // Both across the ring's axis (+x), so the moon's orbit about it
        // through the planet is a circle in the ring's plane.
        let planet = Body { yaw: 90.0, ..Body::of(BodyKind::Planet) };
        let moon = Body { yaw: 90.0, ..Body::of(BodyKind::Moon) };
        let bodies = vec![ring(), Placed::of(&planet), Placed::of(&moon)];
        assert_eq!(at_time(&bodies, Some(AUTHORED_HOUR), 0.0), bodies, "the authored hour");
        let per = moon_orbit_days(&bodies).unwrap();
        assert!((5.0..100.0).contains(&per), "{per} ring days");
        let face = |b: &[Placed]| dot(unit(sub(b[1].centre, b[2].centre)), b[2].axis);
        let a_day = 360.0 / per;
        for (h, days) in [(0.0, 0.0), (18.0, 1.0), (6.0, 4.5)] {
            let now = at_time(&bodies, Some(h), days);
            assert_eq!((now[0], now[1]), (bodies[0], bodies[1]), "the ring and the planet stay put");
            assert!((face(&now) - face(&bodies)).abs() < 1e-4, "tidally locked");
            let swept = angle(sub(now[2].centre, now[1].centre), sub(bodies[2].centre, bodies[1].centre));
            let want = (days + (h - AUTHORED_HOUR) / 24.0).abs() * a_day;
            assert!((swept - want).abs() < 0.05 + 0.01 * want, "{h} {days}: {swept} of {want}");
        }
        // Under a degree round the planet each clock hour.
        assert!(a_day / 24.0 < 1.0, "{a_day} degrees a ring day");
        let back = at_time(&bodies, Some(AUTHORED_HOUR), per);
        assert!(angle(back[2].centre, bodies[2].centre) < 0.05, "back after an orbit");
    }

    /// The model is the paint at the authored hour (the gain is 1 wherever a
    /// body is seen, whatever the light there) and changes with the day: the
    /// arch overhead, its face turned from the noon sun, is brighter at
    /// midnight with the sun under the floor.
    #[test]
    fn the_model_is_the_paint_at_the_authored_hour_and_is_lit_with_the_day() {
        let b = 20f32.to_radians();
        let tag = [b.sin(), 0.0, b.cos()];
        let planet = Placed::of(&Body { yaw: 90.0, pitch: 30.0, ..Body::of(BodyKind::Planet) });
        let bodies = [ring(), planet];
        let noon = sun_on_spin(&bodies, tag, AUTHORED_HOUR).unwrap();
        let mut seen_paint = 0;
        for yaw in (0..360).step_by(15) {
            for pitch in (5..90).step_by(5) {
                if let Some((_, l)) = light_at(&bodies, dir(yaw as f32, pitch as f32), noon) {
                    for c in gain(l, l, noon_residual(Some(AUTHORED_HOUR))) {
                        assert!((c - 1.0).abs() < 1e-5, "{yaw} {pitch}: {c}");
                    }
                    seen_paint += 1;
                }
            }
        }
        assert!(seen_paint > 10, "{seen_paint}");
        let midnight = sun_on_spin(&bodies, tag, 0.0).unwrap();
        let up = [0.0, 0.0, 1.0];
        let (_, at_night) = light_at(&bodies, up, midnight).unwrap();
        let (_, at_noon) = light_at(&bodies, up, noon).unwrap();
        assert!(at_night[1] > at_noon[1] + 0.3, "the arch overhead lit at night: {at_night:?} against {at_noon:?}");
    }

    /// With the level's own sun the paint's "then" is the tag's: the model
    /// is exactly the paint at 12:00 and with no clock, on a ring whose noon
    /// sun stands elsewhere.
    #[test]
    fn with_the_levels_own_sun_the_model_is_exactly_the_paint() {
        let tag = unit([0.4, 0.1, 0.9]);
        crate::sun_live::note_tag(tag);
        assert_eq!(noon_now(), Some(tag), "the painter's sun, not the ring's noon sun");
        let r = ring();
        assert!(angle(noon_sun(&spin_of(&[r]).unwrap(), tag), tag) > 5.0, "the ring's noon sun is elsewhere");
        let planet = Placed::of(&Body { yaw: 90.0, pitch: 30.0, ..Body::of(BodyKind::Planet) });
        let bodies = [r, planet];
        let mut seen = 0;
        for yaw in (0..360).step_by(10) {
            for pitch in (2..90).step_by(4) {
                if let Some((_, l)) = light_at(&bodies, dir(yaw as f32, pitch as f32), tag) {
                    for w in [noon_residual(None), noon_residual(Some(AUTHORED_HOUR))] {
                        assert!(gain(l, l, w).iter().all(|c| (c - 1.0).abs() < 1e-5));
                    }
                    seen += 1;
                }
            }
        }
        assert!(seen > 20, "{seen}");
    }

    /// The noon residual: 1 at 12:00 and with no clock, 0 two hours away or
    /// more either side, smooth between, so the model alone stands off noon
    /// and the paint stands at it (`model(now) + w (paint - model(authored))`).
    #[test]
    fn the_noon_residual_holds_the_paint_at_noon_and_lets_go_by_two_hours() {
        assert_eq!(noon_residual(None), 1.0);
        assert_eq!(noon_residual(Some(12.0)), 1.0);
        for h in [14.0, 10.0, 18.75, 0.25, 9.0] {
            assert_eq!(noon_residual(Some(h)), 0.0, "{h}");
        }
        let (a, b) = (noon_residual(Some(12.5)), noon_residual(Some(13.5)));
        assert!(a < 1.0 && a > b && b > 0.0, "{a} {b}");
        assert!((noon_residual(Some(13.0)) - 0.5).abs() < 1e-6, "even about its middle");
        assert_eq!(noon_residual(Some(11.0)), noon_residual(Some(13.0)), "symmetric");
        // The law: the paint where the light is the paint's own; the model
        // (light over the painted light) where w is 0; the paint's share
        // where the painted light was under the floor.
        let l = [0.8, 0.6, 0.4];
        assert!(gain(l, l, 1.0).iter().all(|c| (c - 1.0).abs() < 1e-6));
        let night = [0.4, 0.3, 0.2];
        for k in 0..3 {
            assert!((gain(night, l, 0.0)[k] - night[k] / l[k]).abs() < 1e-6);
        }
        let dark = [0.05; 3];
        let residual = 1.0 - dark[0] / L_MIN;
        assert!((gain([0.0; 3], dark, 1.0)[0] - residual).abs() < 1e-5, "the dark side keeps its residual");
        assert_eq!(gain([0.5; 3], dark, 1.0), [GAIN_MAX; 3], "the residual and light together are capped at the art's own brightness");
        let w = 0.5;
        let expect = ((0.02 / L_MIN) + w * (1.0 - 0.05 / L_MIN)).min(GAIN_MAX);
        assert!((gain([0.02; 3], dark, w)[0] - expect).abs() < 1e-5, "under the cap the residual adds the paint's share");
        // Night: a texel the noon sun lit (art 0.9) and the night sun lights
        // comes out at the noon crescent's value; one that was dark at noon
        // (art 0.1) is never brighter than the art; no channel passes 1.
        let (lit_then, lit_now, dark_then) = ([1.03; 3], [1.03; 3], [0.03; 3]);
        let crescent = 0.9 * gain(lit_then, lit_then, 1.0)[0];
        let night_lit = 0.9 * gain(lit_now, lit_then, 0.0)[0];
        assert!(night_lit <= 1.05 * crescent && night_lit >= 0.8 * crescent, "{night_lit} against {crescent}");
        let was_dark = 0.9 * gain(lit_now, dark_then, 0.0)[0];
        assert!(was_dark <= 0.9 + 1e-6 && was_dark <= 1.05 * crescent, "no blow-up: {was_dark}");
        for c in [0.9f32, 1.0] {
            assert!(c * gain(lit_now, dark_then, 0.0).iter().cloned().fold(0.0, f32::max) <= 1.0 + 1e-6);
        }
    }

    /// A texel the noon sun left dark and the night's or the evening's sun
    /// lights comes out from the mirrored albedo at the noon crescent's value
    /// for the matching mirrored texel, with no channel over 1: the planet's
    /// lit side is not its painted dark side.
    #[test]
    fn a_texel_dark_at_noon_and_lit_now_takes_the_mirrored_albedo() {
        let albedo = [0.9, 0.8, 0.6];
        let art_dark = [0.05, 0.05, 0.06];
        let lit = [1.0 + SHINE_FLOOR; 3];
        let dark = [SHINE_FLOOR; 3];
        // The matching texel on the lit side at noon, painted lit.
        let crescent = phased(albedo, [albedo[0] * lit[0], albedo[1] * lit[1], albedo[2] * lit[2]], lit, lit, 1.0, 1.0);
        for (hour, now) in [("00:15", lit), ("18:45", lit)] {
            let out = phased(albedo, art_dark, now, dark, 0.0, 1.0);
            for k in 0..3 {
                assert!(out[k] >= 0.8 * crescent[k] && out[k] <= 1.05 * crescent[k], "{hour}: {out:?} against {crescent:?}");
                assert!(out[k] <= 1.0, "{hour}: no channel over 1");
            }
        }
        // At noon the paint stands.
        let noon = phased(albedo, art_dark, dark, dark, 1.0, 1.0);
        for k in 0..3 {
            assert!((noon[k] - art_dark[k]).abs() < 1e-6);
        }
    }

    /// A phased body's dark side keeps earthshine, 0.04 to 0.1 of the lit
    /// value for the same mirrored texel; the lit side is unchanged.
    #[test]
    fn a_phased_bodys_dark_side_keeps_earthshine() {
        let albedo = [0.9, 0.8, 0.6];
        let lit = [1.0 + SHINE_FLOOR; 3];
        let dark = [SHINE_FLOOR; 3];
        let art = [0.0; 3];
        let on = phased(albedo, art, lit, lit, 0.0, 1.0);
        let off = phased(albedo, art, dark, dark, 0.0, 1.0);
        for k in 0..3 {
            assert!(off[k] >= 0.04 * on[k] && off[k] <= 0.1 * on[k], "{off:?} against {on:?}");
            assert!((on[k] - albedo[k] * lit[k]).abs() < 1e-6, "the lit side is as before");
        }
    }

    /// The dark side shades as a sphere: its earthshine is the old floor at
    /// the disc's centre and falls to nothing at the limb; the lit side and
    /// the glow's band (lit side only) are as they were.
    #[test]
    fn the_dark_side_is_darkest_at_the_limb() {
        let albedo = [0.9, 0.8, 0.6];
        let dark = [SHINE_FLOOR; 3];
        let lit = [1.0 + SHINE_FLOOR; 3];
        let art = [0.0; 3];
        let centre = phased(albedo, art, dark, dark, 0.0, 1.0);
        let mid = phased(albedo, art, dark, dark, 0.0, 0.5);
        let limb = phased(albedo, art, dark, dark, 0.0, 0.05);
        for k in 0..3 {
            assert!((centre[k] - albedo[k] * EARTHSHINE).abs() < 1e-6, "the centre keeps the old floor");
            assert!(limb[k] < mid[k] && mid[k] < centre[k], "darker toward the limb: {limb:?} {mid:?} {centre:?}");
            assert_eq!(phased(albedo, art, dark, dark, 0.0, 0.0)[k], albedo[k] * dark[k].max(0.0), "none left at the limb (the shine floor is under it)");
            // The lit side does not depend on the facing.
            assert_eq!(phased(albedo, art, lit, lit, 0.0, 1.0)[k], phased(albedo, art, lit, lit, 0.0, 0.05)[k]);
        }
        assert_eq!(earthshine(1.0), EARTHSHINE);
        assert_eq!(earthshine(0.0), 0.0);
        // The reddened glow is gone on the night side and whole on the lit.
        assert_eq!(sun_through(-0.1), [1.0; 3], "no glow on the night side of the terminator");
        assert_eq!(terminator_band(0.0), 0.0);
        assert_eq!(terminator_band(BAND_FULL), 1.0);
        let lit_rim = sun_through(BAND_FULL + 0.05);
        assert!(lit_rim[0] > lit_rim[1] && lit_rim[1] > lit_rim[2], "the glow stays on the lit side: {lit_rim:?}");
        assert_eq!(sun_through(0.9), [1.0; 3]);
    }

    /// The terminator is soft and the sun reddens as it comes: no light at
    /// and below its floor, full by a quarter of a cosine, monotone between,
    /// and the sun's blue falls faster than its red towards the terminator.
    /// The painted sun's parts are the glow and the volume by their shaders'
    /// leaf, whatever the path's slashes and case.
    #[test]
    fn the_painted_suns_parts_are_named_by_their_leaf() {
        assert!(names_painted_sun(r"scenarios\skies\coagulation\shaders\glow"));
        assert!(names_painted_sun("scenarios/skies/coagulation/shaders/Sun_Volume"));
        assert!(names_painted_sun(r"scenarios\skies\coagulation\shaders\fogband"), "the painted horizon band goes with the day");
        assert!(names_stars("scenarios/skies/coagulation/shaders/stars") && !names_painted_sun("stars"), "the stars stay at night");
        for other in ["ring", "stars", "cloudcover", "moon", "moon2"] {
            assert!(!names_painted_sun(&format!(r"scenarios\skies\coagulation\shaders\{other}")), "{other}");
        }
    }

    /// The light on a body follows the sun's angle to its normal only: a
    /// sun 40 degrees under the horizon lights a point as one 40 degrees
    /// over it does when both make the same angle with the normal (no air,
    /// no share, no reddening), and the colour is white.
    #[test]
    fn a_sun_below_the_horizon_lights_a_body_as_by_day() {
        let planet = Placed::of(&Body { yaw: 90.0, pitch: 30.0, ..Body::of(BodyKind::Planet) });
        let d = unit(planet.centre);
        // The disc's centre point: its normal faces the eye.
        let n = [-d[0], -d[1], -d[2]];
        let up = unit(sub([0.0, 0.0, 1.0], scale(n, n[2])));
        let (cos, sin) = (40f32.to_radians().cos(), 40f32.to_radians().sin());
        let over = unit(add(scale(n, cos), scale(up, sin)));
        let under = unit(add(scale(n, cos), scale(up, -sin)));
        let lit = |sun: [f32; 3]| light_at(&[planet], d, sun).map(|(_, l)| l).unwrap();
        let (a, b) = (lit(over), lit(under));
        for k in 0..3 {
            assert!((a[k] - b[k]).abs() < 1e-3, "{a:?} {b:?}");
        }
        assert!((a[0] - a[1]).abs() < 1e-5 && (a[1] - a[2]).abs() < 1e-5, "white: {a:?}");
        let noon = lit(n);
        assert!((noon[1] - (1.0 + SHINE_FLOOR)).abs() < 1e-3, "straight on is the noon light: {noon:?}");
        assert!((a[1] - noon[1]).abs() < 1e-3, "40 degrees off is as lit as straight on: {a:?} {noon:?}");
    }

    #[test]
    fn the_terminator_is_soft_and_the_suns_light_is_the_space_suns() {
        assert_eq!(soft_lit(-0.5), 0.0);
        assert_eq!(soft_lit(SOFT_LOW), 0.0);
        assert_eq!(soft_lit(SOFT_LOW + SOFT_SPAN), 1.0);
        assert_eq!(soft_lit(1.0), 1.0);
        let mut last = 0.0;
        for i in 0..=100 {
            let v = soft_lit(-0.1 + 0.35 * i as f32 / 100.0);
            assert!(v >= last, "monotone");
            last = v;
        }
        assert!(soft_lit(0.0) > 0.05 && soft_lit(0.0) < 0.95, "the terminator itself is half-lit: {}", soft_lit(0.0));
        assert_eq!(sun_through(1.0), [1.0; 3]);
        let rim = sun_through(0.02);
        assert!(rim[0] > rim[1] && rim[1] > rim[2], "a reddened rim on the terminator, as the sun's own light grazes: {rim:?}");
        assert_eq!(sun_through(0.9), [1.0; 3], "white off the terminator");
        // Soft over about 40 degrees of arc, not a cut.
        assert!(soft_lit(-0.1) > 0.0 && soft_lit(0.3) < 1.0, "the penumbra's width");
        // On a sphere lit from the side the light falls across its face.
        let planet = Placed::of(&Body { yaw: 90.0, pitch: 30.0, ..Body::of(BodyKind::Planet) });
        let side = unit(cross(planet.centre, [0.0, 0.0, 1.0]));
        let c = unit(planet.centre);
        let scale_ = planet.radius / dot(planet.centre, planet.centre).sqrt();
        let lit_at = |along: f32| {
            let d = unit(add(c, scale(side, along * scale_)));
            light_at(&[planet], d, side).map(|(_, l)| l[1])
        };
        let (towards, middle, away) = (lit_at(0.9).unwrap(), lit_at(0.0).unwrap(), lit_at(-0.9).unwrap());
        assert!(towards > middle && middle > away, "{towards} {middle} {away}");
        assert!(away < 0.2 && towards > 0.5, "dark side near its shine, lit side lit: {away} {towards}");
    }

    /// The shadows: a point of the ring with the planet between it and the
    /// sun has no sun, only shine, whatever its cosine. The near floor
    /// shades the far arch when the sun is straight down through it.
    #[test]
    fn a_shadowed_point_keeps_only_its_shine() {
        let planet = Placed::of(&Body { yaw: 90.0, pitch: 30.0, ..Body::of(BodyKind::Planet) });
        let r = ring();
        let bodies = [r, planet];
        let d = dir(90.0, 60.0);
        let (i, t) = first_hit(&bodies, [0.0; 3], d).expect("the arch at that height");
        assert_eq!(i, 0);
        let x = scale(d, t);
        let into_planet = unit(sub(planet.centre, x));
        let (_, shaded) = light_at(&bodies, d, into_planet).unwrap();
        assert!(shaded[0] < 0.2 && (shaded[0] - shaded[2]).abs() < 0.05, "no sun, no red: {shaded:?}");
        let up = [0.0, 0.0, 1.0];
        let (_, down) = light_at(&[r], up, [0.0, 0.0, -1.0]).unwrap();
        assert!(down[1] < 0.2, "the near floor's shadow on the far arch: {down:?}");
    }

    /// The moon carries its paint and the sun it was painted under round
    /// its orbit: turned, its paint frame and "then" sun turn by the same
    /// angle, so a point of its surface keeps its paint coordinate and the
    /// face painted lit stays lit by the painter's sun.
    #[test]
    fn the_moon_carries_its_paint_and_its_painters_sun_round_its_orbit() {
        let planet = Body { yaw: 90.0, ..Body::of(BodyKind::Planet) };
        let moon = Body { yaw: 95.0, pitch: 4.0, ..Body::of(BodyKind::Moon) };
        let bodies = vec![ring(), Placed::of(&planet), Placed::of(&moon)];
        let now = at_time(&bodies, Some(AUTHORED_HOUR), 3.0);
        let (was, is) = (bodies[2], now[2]);
        let swept = is.turn[3];
        assert!(swept.abs() > 0.1, "it has gone round: {swept}");
        let axis = [is.turn[0], is.turn[1], is.turn[2]];
        let n0 = unit([0.3, -0.8, 0.2]);
        let n1 = rotate(n0, axis, swept);
        assert!(apart(is.turn_now(n0), n1) < 1e-5, "the paint frame turns with the moon");
        // Its card faces the eye and rolls with the orbit: the ray to its
        // middle reads the card's middle, and one off the middle along the
        // card's turned right reads where the authored card's right is.
        let (vf0, vf1) = (was.view_frame(), is.view_frame());
        assert!(apart(cross(vf0[0], vf0[1]), was.centre) < 1e-4 && apart(cross(vf1[0], vf1[1]), is.centre) < 1e-4, "the view frame is square to its centre");
        assert!(apart(vf0[0], was.frame[0]) < 1e-4, "as authored, the paint frame");
        let k = crate::sky_paint::view_scale(&is, &was);
        let aim = unit(add(unit(is.centre), scale(vf1[0], 0.01)));
        let ray = crate::sky_paint::authored_ray(&is, &was, aim).expect("ahead of the plane");
        let want = unit(add(unit(was.centre), scale(vf0[0], 0.01 / k)));
        assert!(apart(ray, want) < 1e-4, "the card carried round the orbit: {ray:?} {want:?}");
        let tag = unit([0.2, 0.3, 0.9]);
        let rows = rows(&now, 1.0, [1.0; 3], tag, &[], true, false);
        let then: [f32; 3] = rows[HEADER_ROWS + BODY_ROWS * 2 + 5][..3].try_into().unwrap();
        assert!(apart(then, rotate(tag, axis, swept)) < 1e-5, "its painter's sun turned with it");
        assert_eq!(rows[HEADER_ROWS + BODY_ROWS + 5][..3], tag[..], "the planet's, as painted");
    }

    /// Ringshine: nothing from a ring whose inside the sun does not touch
    /// (the sun along its axis), nothing without a ring.
    #[test]
    fn ringshine_is_zero_with_the_rings_inside_unlit() {
        let bodies = vec![ring()];
        let along = bodies[0].axis;
        for v in ringshine_of(&bodies, along) {
            assert!(v < 1e-6, "edge on: {v}");
        }
        assert_eq!(ringshine_of(&[], dir(0.0, 30.0)), [0.0; 3]);
    }

    /// At 17:30 the eye stands in the ring's shadow (the sun behind the
    /// arch's leg) while the far arc stands in sun: the level still gets
    /// the ring's light.
    #[test]
    fn ringshine_is_there_in_the_rings_shadow_with_the_far_arc_in_sun() {
        let bodies = vec![ring()];
        let sun = sun_on_spin(&bodies, [0.0, 0.0, 1.0], 17.5).unwrap();
        assert_eq!(sun_share(&bodies, sun, disc_radius()), 0.0, "in the ring's shadow");
        let shine = ringshine_of(&bodies, sun);
        assert!(shine.iter().all(|c| *c > 0.0), "{shine:?}");
        assert!(shine.iter().all(|c| *c <= RINGSHINE_MAX));
    }

    /// The ringshine's colour is the ring's paint.
    #[test]
    fn ringshine_takes_the_rings_painted_colour() {
        let sun = sun_on_spin(&[ring()], [0.0, 0.0, 1.0], 17.5).unwrap();
        let painted = |colour| ringshine_of(&[Placed { colour, ..ring() }], sun);
        let red = painted([0.8, 0.2, 0.1]);
        assert!(red[0] > red[1] && red[1] > red[2], "{red:?}");
        assert!((red[0] / red[1] - 4.0).abs() < 1e-3 && (red[1] / red[2] - 2.0).abs() < 1e-3, "{red:?}");
        assert_eq!(painted([0.0; 3]), [0.0; 3], "a black ring sends nothing");
    }

    /// A sun half behind the band gives about half the light and a cut
    /// disc; one clear of it gives all (the penumbra as the band's edge
    /// crosses, the share that light, shadows, glare and the drawn disc take).
    #[test]
    fn a_sun_half_behind_the_band_gives_half_the_light() {
        let bodies = vec![ring()];
        let r = disc_radius();
        // Looking along the floor at the far arch (2 R off, the band's
        // half-width 0.159 Mm): its edge is at atan(0.159 / 10) overhead.
        let edge = (bodies[0].half_width / 10.0).atan();
        // Up the arch's centre line (overhead): behind the band. Sun at x
        // offsets across the band (along the axis, +x).
        let across = |x: f32| unit([x.sin(), 0.0, x.cos()]);
        assert_eq!(sun_share(&bodies, across(0.0), r), 0.0, "behind the band");
        let half = sun_share(&bodies, across(edge), r);
        assert!(half > 0.3 && half < 0.7, "half behind the edge: {half}");
        assert_eq!(sun_share(&bodies, across(edge + 4.0 * r), r), 1.0, "clear of the band");
    }

    /// The ring's shadow on its floor is a strip along the ring: at an hour
    /// the sun is behind the arch's leg from the eye, a point moved 50 km
    /// along the ring is still in it, and moving a band's width across it
    /// (along the spin axis, to the sun's side) leaves it.
    #[test]
    fn the_rings_shadow_on_the_floor_runs_along_the_ring() {
        let r = disc_radius();
        let tag = [0.0, 0.0, 1.0];
        let bodies = vec![ring()];
        let spin = spin_of(&bodies).unwrap();
        let h = 17.5;
        let sun = sun_on_spin(&bodies, tag, h).unwrap();
        assert_eq!(sun_share(&bodies, sun, r), 0.0, "behind the arch at {h}");
        // Along the ring on the floor: across the axis and level.
        let along = unit(cross(spin.axis, [0.0, 0.0, 1.0]));
        for k in [-0.05, 0.05] {
            assert_eq!(sun_share_from(&bodies, scale(along, k), sun, r), 0.0, "{k} Mm along the ring: still in its shadow");
        }
        // Across it, to the side the sun stands off the plane.
        let side = if dot(sun, spin.axis) > 0.0 { 1.0 } else { -1.0 };
        let across = scale(spin.axis, side * 2.0 * bodies[0].half_width * 3.0);
        assert_eq!(sun_share_from(&bodies, across, sun, r), 1.0, "a few band-widths across the ring: out of its shadow");
    }

    /// The sun behind the arch at known hours. The sun 3 degrees off the
    /// ring's plane (its disc 0.22 degrees) clears the far arch at noon
    /// (0.91 degrees either side overhead) and goes wholly behind its legs
    /// below 16 degrees up: before 7:05 and after 16:55 for a sun overhead
    /// at noon.
    #[test]
    fn the_sun_passes_behind_the_arch_at_known_hours() {
        let r = disc_radius();
        let ring_only = vec![ring()];
        // The tag's sun as the ring's day stands it at noon, 3 degrees off
        // the plane: at the authored hour the sun is the tag's own
        // ([`TAG_PULL`]), so an overhead tag sun would stand in the plane.
        let tag = noon_sun(&spin_of(&ring_only).unwrap(), [0.0, 0.0, 1.0]);
        let share = |bodies: &[Placed], h: f32| sun_share(&at_hour(bodies, Some(h)), sun_on_spin(bodies, tag, h).unwrap(), r);
        assert_eq!(share(&ring_only, 12.0), 1.0, "noon: over the arch");
        assert_eq!(share(&ring_only, 15.0), 1.0, "45 degrees up: clear");
        assert_eq!(share(&ring_only, 17.5), 0.0, "7.5 degrees up: behind the arch");
        assert_eq!(share(&ring_only, 6.5), 0.0, "and in the morning");
        let edge = share(&ring_only, 7.2);
        assert!(edge > 0.0 && edge < 1.0, "half behind at 7:12: {edge}");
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
        let planet = Placed { ring: false, centre: sub(q, scale(to_sun, 500.0)), radius: 69.911, axis: [0.0, 0.0, 1.0], half_width: 0.0, colour: [0.6; 3], frame: [[0.0; 3]; 2], reach: 500.0, turn: [0.0, 0.0, 1.0, 0.0], moon: false };
        let bodies = vec![r, planet];
        let x = sub(q, scale(to_sun, 500.0 - 69.911 - 1e-3));
        let (i, _, lit) = seen(&bodies, unit(x), to_sun).expect("the planet");
        assert_eq!((i, lit), (1, 0.0), "dark under the band");
        // Across the planet near that point: a band of shade, lit both sides.
        let to_band = |d: [f32; 3]| -> Option<bool> {
            let (i, t, lit) = seen(&bodies, d, to_sun)?;
            (i == 1).then_some(lit == 0.0).inspect(|&dark| {
                // f64: the sun ray from the seen point against the band.
                let p: [f64; 3] = scale(d, t).map(f64::from);
                let s: [f64; 3] = to_sun.map(f64::from);
                let (py, pz, sy, sz) = (p[1], p[2] - 5.0, s[1], s[2]);
                let (a, bq, c) = (sy * sy + sz * sz, py * sy + pz * sz, py * py + pz * pz - 25.0);
                let disc = bq * bq - a * c;
                let through = disc >= 0.0
                    && [(-bq - disc.sqrt()) / a, (-bq + disc.sqrt()) / a].iter().any(|&t| t > 0.01 && (p[0] + t * s[0]).abs() < 0.159);
                assert_eq!(dark, through, "sample {d:?}: shader mirror {dark}, f64 {through}");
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
        let planet = Placed { ring: false, centre: add(add(top, scale(night, 500.0)), [0.0, edge, 0.0]), radius: edge, axis: up, half_width: 0.0, colour: [0.6; 3], frame: [[0.0; 3]; 2], reach: 500.0, turn: [0.0, 0.0, 1.0, 0.0], moon: false };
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
        let rm = sky_light::sky3d::MOON_RADIUS_KM / 1000.0;
        let d_moon = rm / 1f32.to_radians().sin();
        assert!((t - (d_moon - rm)).abs() < 1e-3 * d_moon, "{t}");
        let t_planet = planet.hit([0.0; 3], dir(0.0, 20.0)).unwrap();
        let rp = sky_light::sky3d::PLANET_RADIUS_KM / 1000.0;
        let d_planet = rp / 10f32.to_radians().sin();
        assert!((t_planet - (d_planet - rp)).abs() < 1e-4 * d_planet, "{t_planet}");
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
        use crate::sky_paint::{Look, Wear};
        let tint = Look { tint: [0.5, 0.25, 1.0, 0.75] };
        let rows = rows(&[ring(), planet], 1.0, [1.0, 0.5, 0.25], [0.0, 0.6, 0.8], &[None, Some(Wear { part: planet, look: tint, first: 70, count: 6, margin: 1.8, band: None, phase: false })], true, false);
        assert_eq!(rows[0], [1.0, 0.0, 0.0, 2.0]);
        assert_eq!(rows[1], [1.0, 0.5, 0.25, 1.0], "the eye, and a clock set: the bodies cut the sun");
        assert_eq!(rows[HEADER_ROWS + 2][3], 1.0, "a ring, unpainted");
        let sphere = HEADER_ROWS + BODY_ROWS;
        assert_eq!(rows[sphere + 2][3], 2.0, "a sphere, painted");
        assert_eq!(rows[sphere + 5][3], 70.0, "where its triangles start");
        assert_eq!(rows[sphere + 7][3], 6.0, "and how many");
        assert_eq!(rows[sphere + 6], tint.tint, "its combiner's tint");
        let [pu, pv] = planet.frame;
        let [vu, vv] = planet.view_frame();
        assert_eq!(rows[sphere + 3][..3], vu[..], "its card's right now");
        assert!((rows[sphere + 3][3] - 1.0).abs() < 1e-4, "at the scale it was painted at: {}", rows[sphere + 3][3]);
        assert_eq!(rows[sphere + 4], [vv[0], vv[1], vv[2], 0.0], "and up");
        assert_eq!(rows[sphere + 7][..3], pu[..], "its part's frame");
        assert_eq!(rows[sphere + 8], [pv[0], pv[1], pv[2], crate::sky_paint::sphere_extent(&planet, 1.8)], "and its card's reach");
        // The ring's part: its centre's direction and axis, its reach in
        // the shader's units.
        let part = Placed::of(&Body { yaw: 10.0, ..Body::of(BodyKind::Ring) });
        let worn = Some(Wear { part, look: Look::default(), first: 3, count: 40, margin: 1.5, band: None, phase: false });
        let painted = super::rows(&[ring(), planet], 1.0, [1.0; 3], [0.0, 0.6, 0.8], &[worn, worn], true, false);
        let ring_at = HEADER_ROWS;
        let e = unit(part.centre);
        assert_eq!(painted[ring_at + 2][3], 3.0, "a ring, painted");
        assert_eq!(painted[ring_at + 3], [0.0; 4], "a ring has no card frame");
        assert_eq!(painted[ring_at + 5][3], 3.0);
        assert_eq!(painted[ring_at + 7], [e[0], e[1], e[2], 40.0]);
        assert_eq!(painted[ring_at + 8], [part.axis[0], part.axis[1], part.axis[2], 1.5 * part.half_width / part.radius]);
        assert_eq!(painted[sphere + 2][3], 0.0, "a ring's paint is no sphere's");
        assert_eq!(painted[sphere + 7], [0.0; 4]);
        assert_eq!(rows[sphere + 5][..3], [0.0, 0.6, 0.8], "the sun it was painted under");
        assert_eq!(rows[HEADER_ROWS + 2 * BODY_ROWS], [0.0; 4]);
    }

    /// The profile is the table's ratio column, and a band-less part's is
    /// zeros all round.
    #[test]
    fn a_rings_profile_is_its_tables_ratios_or_zeros() {
        let table = [[1.0, 0.5], [1.5, 0.0], [0.25, 1.0]];
        assert_eq!(profile_of(Some(&table)), [1.0, 1.5, 0.25]);
        let none = profile_of(None);
        assert_eq!(none.len(), crate::sky_ring::BINS);
        assert!(none.iter().all(|&r| r == 0.0));
    }

    /// A ring whose width was edited tells the shader how far to carry the
    /// painted triangles' across axis (row 4's y), 1 as measured.
    #[test]
    fn an_edited_ring_width_is_carried_to_the_painted_triangles() {
        use crate::sky_paint::{Look, Wear};
        let part = ring();
        let worn = Some(Wear { part, look: Look::default(), first: 0, count: 8, margin: 1.5, band: None, phase: false });
        let as_measured = rows(&[part], 1.0, [1.0; 3], [0.0, 0.6, 0.8], &[worn], true, false);
        assert_eq!(as_measured[HEADER_ROWS + 4][1], 1.0);
        let wider = Placed { half_width: part.half_width * 2.0, ..part };
        let edited = rows(&[wider], 1.0, [1.0; 3], [0.0, 0.6, 0.8], &[worn], true, false);
        assert!((edited[HEADER_ROWS + 4][1] - 0.5).abs() < 1e-6, "{}", edited[HEADER_ROWS + 4][1]);
        let narrower = Placed { half_width: part.half_width * 0.5, ..part };
        let narrow = rows(&[narrower], 1.0, [1.0; 3], [0.0, 0.6, 0.8], &[worn], true, false);
        assert!((narrow[HEADER_ROWS + 4][1] - 2.0).abs() < 1e-6);
    }

    /// With no clock (nothing set, or the sun placed by hand: the unset
    /// state `render.sun` reports as `time` null) the bodies hide none of
    /// the sun: the light's eclipse leaves it whole and the drawn disc's
    /// rows say not to cut it, so the sun draws wherever the painted sky
    /// would draw it, even behind a see-through painted planet.
    #[test]
    fn with_no_clock_the_bodies_hide_no_sun() {
        assert!(!bodies_cut_sun(None));
        assert!(bodies_cut_sun(Some(12.0)));
        let planet = Placed::of(&Body { yaw: 90.0, pitch: 30.0, ..Body::of(BodyKind::Planet) });
        let on_planet = dir(90.0, 30.0);
        assert_eq!(sun_share(&[planet], on_planet, disc_radius()), 0.0, "a solid planet would hide it");
        let unset = rows(&[planet], 1.0, [1.0; 3], [0.0, 0.6, 0.8], &[], bodies_cut_sun(None), false);
        assert_eq!(unset[1][3], 0.0, "the disc is not cut with no clock");
        let set = rows(&[planet], 1.0, [1.0; 3], [0.0, 0.6, 0.8], &[], bodies_cut_sun(Some(12.0)), false);
        assert_eq!(set[1][3], 1.0, "the disc is cut once a clock turns the bodies");
    }

    #[test]
    fn the_original_sky_draws_and_counts_no_body() {
        // The global choice is off by default: the bodies are kept but not drawn.
        if !crate::day_cycle::sky_3d() {
            assert!(drawn().is_empty());
            assert!(hidden_parts().is_empty(), "the sky draw keeps every painted part");
            assert_eq!(eclipse(dir(0.0, 10.0), 0.7, Some(15.0), 0.0), 0.7);
        }
        // With no bodies in force the block asks the shader to draw none.
        let none = rows(&[], 1.0, [1.0; 3], [0.0, 0.6, 0.8], &[], false, false);
        assert_eq!(none[0][3], 0.0);
        assert!(none[HEADER_ROWS..].iter().all(|r| *r == [0.0; 4]));
    }

    /// One profile cuts the band for the eye and for the eclipse: a ray just
    /// inside the profile's edge hits the ring, one just outside it (still
    /// inside the constant band) misses, after the width was edited down
    /// (the profile is in half-widths of the body now).
    #[test]
    fn the_rings_eclipse_has_the_outline_the_eye_sees() {
        let r = ring();
        let hw = r.half_width;
        // A far-arch ray overhead, `k` half-widths along the axis.
        let at = |k: f32| unit([k * hw, 0.0, 10.0]);
        let flat = vec![1.0f32; crate::sky_ring::BINS];
        let narrow = vec![0.7f32; crate::sky_ring::BINS];
        for k in [0.5f32, 0.69, 0.71, 0.85, 0.99] {
            assert!(r.hit_with([0.0; 3], at(k), None).is_some(), "the constant band takes {k}");
            assert!(r.hit_with([0.0; 3], at(k), Some(&flat)).is_some(), "a flat profile is the constant band: {k}");
            let cut = r.hit_with([0.0; 3], at(k), Some(&narrow)).is_some();
            assert_eq!(cut, k < 0.7, "the narrow profile at {k} half-widths");
        }
        // The profile is the width of the body now: edited down, both go in.
        let edited = Placed { half_width: 0.5 * hw, ..r };
        assert!(edited.hit_with([0.0; 3], at(0.6), Some(&flat)).is_none());
        assert!(edited.hit_with([0.0; 3], at(0.4), Some(&flat)).is_some());
        // A ring worn with no band (zeros) casts no cylinder.
        let none = vec![0.0f32; crate::sky_ring::BINS];
        assert!(r.hit_with([0.0; 3], at(0.1), Some(&none)).is_none());
        // The sun's disc behind the narrow band's empty edge is not cut.
        let near_edge = at(0.85);
        assert!(r.hit_with([0.0; 3], near_edge, Some(&narrow)).is_none());
    }

    /// The profile is read between its bins as the shader reads it, round
    /// the wrap.
    #[test]
    fn the_profile_is_read_between_bins_round_the_arch() {
        let n = crate::sky_ring::BINS;
        let profile: Vec<f32> = (0..n).map(|i| i as f32).collect();
        let bin = std::f32::consts::TAU / n as f32;
        assert!((ring_ratio(&profile, 10.5 * bin) - 10.0).abs() < 1e-3, "a bin's middle is its value");
        assert!((ring_ratio(&profile, 11.0 * bin) - 10.5).abs() < 1e-3, "between two bins");
        let wrap = ring_ratio(&profile, 0.0);
        assert!((wrap - 0.5 * (n as f32 - 1.0)).abs() < 1e-2, "across the wrap: {wrap}");
        assert_eq!(ring_ratio(&[], 1.0), 1.0, "no bins: whole");
    }

    /// The rows mark a ring's profile from what it is worn, not from what
    /// the stage draws.
    #[test]
    fn the_rows_mark_the_profile_of_a_worn_ring() {
        use crate::sky_paint::{Look, Wear};
        let r = ring();
        let planet = Placed::of(&Body::of(BodyKind::Planet));
        let bodies = [r, planet];
        let band = crate::sky_ring::BandRows { strip_phi0: 0.0, strip_arc: 1.0, tile_arc: 0.1, tile_phi0: 0.0 };
        let wear = |ring: bool, band: Option<crate::sky_ring::BandRows>| Wear { part: if ring { r } else { planet }, look: Look::default(), first: 0, count: 1, margin: 0.0, band, phase: false };
        let flags = |out: &[[f32; 4]; ROWS], i: usize| out[HEADER_ROWS + BODY_ROWS * i + 2][3];
        let mut out = rows(&bodies, 1.0, [1.0; 3], [0.0, 0.0, 1.0], &[None, None], false, false);
        mark_profiles(&mut out, &bodies, &[Some(wear(true, Some(band))), Some(wear(false, None))]);
        assert_eq!(flags(&out, 0), 1.0 + 32.0, "a ring with a band, though this stage wears nothing");
        assert_eq!(flags(&out, 1), 0.0, "a sphere has none");
        let mut out = rows(&bodies, 1.0, [1.0; 3], [0.0, 0.0, 1.0], &[None, None], false, false);
        mark_profiles(&mut out, &bodies, &[Some(wear(true, None)), None]);
        assert_eq!(flags(&out, 0), 1.0 + 64.0, "worn with no band");
        let mut out = rows(&bodies, 1.0, [1.0; 3], [0.0, 0.0, 1.0], &[None, None], false, false);
        mark_profiles(&mut out, &bodies, &[None, None]);
        assert_eq!(flags(&out, 0), 1.0, "unworn: the constant band");
    }

    /// The light's gain never passes the art's own lit side, whatever the
    /// painter's light was; at the authored hour it is exactly 1.
    #[test]
    fn the_gain_is_held_to_the_arts_lit_side() {
        // The finding's case: then 0.03, now 0.5, w 1 gave 1.8.
        let g = gain([0.5; 3], [0.03; 3], 1.0);
        assert!(g.iter().all(|&v| v <= GAIN_MAX + 1e-6), "{g:?}");
        for then in [0.03f32, 0.1, 0.15, 0.4, 1.0] {
            for now in [0.0f32, 0.03, 0.5, 1.0, 2.0] {
                for w in [0.0f32, 0.5, 1.0] {
                    let g = gain([now; 3], [then; 3], w)[0];
                    assert!((0.0..=GAIN_MAX + 1e-6).contains(&g), "then {then} now {now} w {w}: {g}");
                }
            }
            let exact = gain([then; 3], [then; 3], 1.0)[0];
            assert!((exact - 1.0).abs() < 1e-6, "the authored hour is the paint: then {then} {exact}");
        }
    }

    /// A body's role, not its radius, says which sphere is the planet: a
    /// ring with only a moon has no planet, and a moon whose radius rounds
    /// level with the planet's in f32 stays the moon.
    #[test]
    fn the_planet_is_the_planet_by_role_not_by_radius() {
        let planet = Body::of(BodyKind::Planet);
        let moon = Body::of(BodyKind::Moon);
        let both = [Placed::of(&Body::of(BodyKind::Ring)), Placed::of(&planet), Placed::of(&moon)];
        assert!(!both[1].moon && both[2].moon && !both[0].moon);
        assert_eq!(planet_of(&both), Some(1));
        // A moon only: no planet, and so no orbit.
        let lone = [both[0], both[2]];
        assert_eq!(planet_of(&lone), None);
        assert_eq!(moon_orbit_days(&lone), None);
        // A moon as large as the planet (the renderer's old tie): still the moon.
        let tied = Placed { radius: both[1].radius, ..both[2] };
        assert_eq!(planet_of(&[both[0], tied, both[1]]), Some(2), "the planet by role, wherever it stands in the list");
        // The GPU is told: flag 128 on the moon, none on the planet.
        let out = rows(&both, 1.0, [0.0; 3], [0.0, 0.0, 1.0], &[], false, false);
        let flags = |i: usize| out[HEADER_ROWS + BODY_ROWS * i + 2][3];
        assert_eq!((flags(1), flags(2)), (0.0, 128.0));
    }

    /// With no clock (the sun set by hand) the residual follows the sun: the
    /// painter's sun keeps the painted day whole, a night sun none.
    #[test]
    fn a_dragged_sun_no_longer_keeps_the_whole_painted_day() {
        let then = unit([0.0, 0.6, 0.8]);
        assert_eq!(residual_of(Some(12.0), [0.0, 0.0, -1.0], then), 1.0, "a clock rules");
        assert_eq!(residual_of(None, then, then), 1.0, "the painter's sun");
        assert_eq!(residual_of(None, [0.0, 0.0, -1.0], then), 0.0, "a night sun");
        let near = rotate(then, [1.0, 0.0, 0.0], 0.5 * TAG_PULL);
        let mid = residual_of(None, near, then);
        assert!(mid > 0.0 && mid < 1.0, "{mid}");
        assert_eq!(residual_of(None, rotate(then, [1.0, 0.0, 0.0], 1.5 * TAG_PULL), then), 0.0);
    }

    /// A body read from a part that wears no paint casts nothing and draws
    /// nothing (its rows stand nowhere), so the disc is not eclipsed by an
    /// invisible body; one placed by hand, and one that wears, keep theirs.
    #[test]
    fn a_body_with_no_paint_to_wear_stands_nowhere() {
        use crate::sky_paint::{Look, Wear};
        let bodies = [Body::of(BodyKind::Planet), Body::of(BodyKind::Moon), Body::of(BodyKind::Ring)].map(|b| Placed::of(&b));
        let wear = Wear { part: bodies[0], look: Look::default(), first: 0, count: 1, margin: 1.0, band: None, phase: false };
        let sources = [
            (BodyKind::Planet, Some("a\\planet".to_owned())),
            (BodyKind::Moon, Some("a\\moon".to_owned())),
            (BodyKind::Ring, None),
        ];
        let before = rows(&bodies, 0.0, [1.0; 3], [0.0, 0.0, 1.0], &[Some(wear), None, None], true, false);
        let mut after = before;
        inert_unworn(&mut after, &sources, &[Some(wear), None, None]);
        let at = |i: usize| HEADER_ROWS + BODY_ROWS * i;
        assert_eq!(after[at(0)], before[at(0)], "a body that wears its part keeps its rows");
        assert_eq!(after[at(1)][3], 0.0, "no radius");
        assert_eq!(after[at(1) + 1][3], 0.0, "no width");
        assert_eq!(after[at(2)], before[at(2)], "a body with no source part is the hand's, an occluder as ever");
        assert_eq!(after[0][3], before[0][3], "the count is the bodies in force");
    }
}
