//! The day cycle (docs/engine/native-render/lighting/dynamic-live-gi.md,
//! "Day and night"): where a map's sun and moon stand at a time of day,
//! from the map's world (a planet, a ring or a fixed sky), and which of
//! the two lights the world.
//!
//! | Part | Where |
//! |---|---|
//! | The map's world (its `wrld` tag, `sky_light::world::SkyWorld`, put in force by `game_core::sky_tag_store`) | [`World`], [`set_world`], [`world`] |
//! | Sun and moon at a clock time | [`World::sun_at`], [`World::moon_at`] |
//! | Below the horizon: the fade over the disc, the moon's crossfade | [`disc_fade`], [`light_of`] |
//! | The `moon.*` and `night.floor` dials | [`Night`], [`night`], [`set_night`] |
//!
//! Everything here is a pure function of its inputs but [`world`] and
//! [`night`], the process's two statics: the sun's state itself is
//! [`crate::sun_live`]'s. Directions are z up, yaw about z from +x, as
//! `sun_live` has them; times are clock hours of the local day, 0 to 24,
//! noon at 12, whatever the world's day length.

use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// The sun's disc's half-width, degrees: the direct sun fades out over
/// the disc's width as it sets (`disc_fade`).
pub const DISC_DEGREES: f32 = 0.2665;
/// How much larger the drawn sun is than the true one. **Guess**: a
/// 0.53 degree disc is a handful of pixels, and Halo's painted suns are
/// larger; the owner's call ("what the owner decides" in the 3D sky note).
pub const DISC_SCALE: f32 = 2.0;

/// The drawn sun's angular radius, radians: [`DISC_DEGREES`] times
/// [`DISC_SCALE`] (the disc the sky shows and the 3D sky's bodies cover);
/// under the 3D sky with a ring, its star's own disc from the ring
/// (`sky_bodies::disc_radius`, Coelest at 2.4 AU).
pub fn drawn_disc_radius() -> f32 {
    if crate::sky_bodies::spins() {
        return crate::sky_bodies::disc_radius();
    }
    DISC_DEGREES.to_radians() * DISC_SCALE
}
/// How far below the horizon the sun goes (degrees past its disc) while
/// the moon's light comes up: the moon casts only once the sun casts
/// nothing, and from nothing.
pub const MOON_RISE_DEGREES: f32 = 6.0;
/// A year's days: the declination's period.
pub const YEAR_DAYS: f32 = 365.25;
/// Earth's axial tilt, degrees: a planet's default.
pub const EARTH_TILT: f32 = 23.44;
/// The spring equinox's day of the year (from 1 January, 0).
pub const EQUINOX_DAY: f32 = 79.0;
/// A Halo installation's spin period, hours: one turn a 1 g floor at a
/// radius of 5,000 km takes (`2 pi sqrt(r / g)`).
pub const RING_DAY_HOURS: f32 = 1.25;
/// A Halo installation's width over its radius (318 km over 5,000 km):
/// the eclipse band's width.
pub const RING_WIDTH: f32 = 0.064;

/// What a map stands on, and so how its sun moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A planet's surface: the sun by latitude, axial tilt and day of the
    /// year (the solar position's standard formula).
    Planet,
    /// A Halo installation's inner floor: the ring's spin carries the sun
    /// round a circle about the spin axis.
    Ring,
    /// A station, a ship, an interior: no cycle, the tag's sun stays.
    Fixed,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Self::Planet => "planet",
            Self::Ring => "ring",
            Self::Fixed => "fixed",
        }
    }

    pub fn of_word(word: &str) -> Option<Self> {
        Some(match word {
            "planet" => Self::Planet,
            "ring" => Self::Ring,
            "fixed" => Self::Fixed,
            _ => return None,
        })
    }
}

/// A map's world. An unset (`None`) angle comes from the tag's sun, so
/// the tag's sun stands at noon (12:00) by default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct World {
    pub kind: Kind,
    /// Planet: latitude, degrees (north +). `None`: the latitude at which
    /// the noon sun on [`Self::day`] stands at the tag's pitch.
    pub latitude: Option<f32>,
    /// Planet: the axial tilt, degrees. Ring: the star's angle off the
    /// spin plane, degrees; `None`: 90 less the tag's pitch, so the noon
    /// sun is the tag's.
    pub tilt: Option<f32>,
    /// Planet: the day of the year, from 1 January (0).
    pub day: f32,
    /// One full day, real hours: what `sun.time.real` runs the clock at.
    pub day_length_hours: f32,
    /// The world yaw, degrees, of the planet's north or the ring's spin
    /// axis. `None`: from the tag's sun's yaw.
    pub axis: Option<f32>,
    /// Ring: whether the far side of the ring eclipses the sun as it
    /// passes behind the arch (`ring_width` wide).
    pub ring_shadow: bool,
    /// Ring: its width over its radius.
    pub ring_width: f32,
}

impl Default for World {
    fn default() -> Self {
        Self::of_kind(Kind::Planet)
    }
}

impl World {
    /// The defaults of a kind.
    pub fn of_kind(kind: Kind) -> Self {
        let (tilt, day_length_hours) = match kind {
            Kind::Planet => (Some(EARTH_TILT), 24.0),
            Kind::Ring => (None, RING_DAY_HOURS),
            Kind::Fixed => (None, 24.0),
        };
        Self { kind, latitude: None, tilt, day: EQUINOX_DAY, day_length_hours, axis: None, ring_shadow: false, ring_width: RING_WIDTH }
    }

    /// The sun's direction at `hours` (clock hours, noon 12) for a tag
    /// whose sun is `tag` (towards the sun), and how much of its disc is
    /// not hidden by the world itself (a ring's far side; 1 elsewhere).
    /// A fixed world's sun is the tag's at every hour.
    pub fn sun_at(&self, tag: [f32; 3], hours: f32) -> ([f32; 3], f32) {
        match self.kind {
            Kind::Fixed => (tag, 1.0),
            Kind::Planet => (self.planet(tag, hour_angle(hours), false), 1.0),
            Kind::Ring => {
                let d = self.ring(tag, hour_angle(hours), false);
                (d, self.ring_visible(tag, d))
            }
        }
    }

    /// The moon's direction at `hours`: the sun's opposite turned on by
    /// `offset` degrees about the world's spin axis (a planet's full moon
    /// at 0; a ring's lit planet at the spin's far side). `None` for a
    /// fixed world.
    pub fn moon_at(&self, tag: [f32; 3], hours: f32, offset: f32) -> Option<[f32; 3]> {
        let h = hour_angle(hours) + PI + offset.to_radians();
        match self.kind {
            Kind::Fixed => None,
            Kind::Planet => Some(self.planet(tag, h, true)),
            Kind::Ring => Some(self.ring(tag, h, true)),
        }
    }

    /// A planet's sun (or with `mirrored` the moon, at minus the
    /// declination) at hour angle `h`: the standard solar position in
    /// east-north-up, turned so north is [`Self::axis`]'s yaw.
    fn planet(&self, tag: [f32; 3], h: f32, mirrored: bool) -> [f32; 3] {
        let (tag_yaw, tag_pitch) = angles(tag);
        let tilt = self.tilt.unwrap_or(EARTH_TILT).to_radians();
        let decl = declination(tilt, self.day);
        let lat = self.latitude.map_or_else(|| latitude_for(tag_pitch, decl), f32::to_radians).clamp(-FRAC_PI_2, FRAC_PI_2);
        let north = self.axis.map_or_else(
            // The noon sun stands south of the zenith north of the
            // subsolar latitude: north is then away from the tag's sun.
            || if lat >= decl { tag_yaw + PI } else { tag_yaw },
            f32::to_radians,
        );
        let decl = if mirrored { -decl } else { decl };
        let (sd, cd) = decl.sin_cos();
        let (sl, cl) = lat.sin_cos();
        let (sh, ch) = h.sin_cos();
        let east = -cd * sh;
        let n = sd * cl - cd * ch * sl;
        let up = sd * sl + cd * ch * cl;
        local_to_world(north, east, n, up)
    }

    /// A ring's sun (or with `mirrored` the moon, on the axis's other
    /// side) at spin phase `h`: `cos b (cos h U - sin h E) + sin b A`, `A`
    /// the spin axis (level), `U` up, `E` the spin's way, `b` the star's
    /// angle off the spin plane.
    fn ring(&self, tag: [f32; 3], h: f32, mirrored: bool) -> [f32; 3] {
        let (axis, b) = self.ring_frame(tag);
        let b = if mirrored { -b } else { b };
        let (sb, cb) = b.sin_cos();
        let (sh, ch) = h.sin_cos();
        let (sa, ca) = axis.sin_cos();
        // A = (cos a, sin a, 0); E = (sin a, -cos a, 0); U = z.
        let d = [cb * (-sh) * sa + sb * ca, cb * (-sh) * (-ca) + sb * sa, cb * ch];
        normalise(d)
    }

    /// The ring's spin axis's yaw and the star's angle off the spin plane
    /// (radians).
    fn ring_frame(&self, tag: [f32; 3]) -> (f32, f32) {
        let (tag_yaw, tag_pitch) = angles(tag);
        let axis = self.axis.map_or(tag_yaw, f32::to_radians);
        let b = self.tilt.map_or(FRAC_PI_2 - tag_pitch.clamp(1f32.to_radians(), FRAC_PI_2), f32::to_radians);
        (axis, b.clamp(-FRAC_PI_2, FRAC_PI_2))
    }

    /// How much of the sun's disc towards `d` the ring's far side leaves
    /// (1 without [`Self::ring_shadow`]): the arch seen at in-plane
    /// elevation `e` is `atan(w / (4 sin e))` wide either side of the
    /// spin plane, `w` the ring's width over its radius.
    fn ring_visible(&self, tag: [f32; 3], d: [f32; 3]) -> f32 {
        if !self.ring_shadow {
            return 1.0;
        }
        let (axis, _) = self.ring_frame(tag);
        let off = (d[0] * axis.cos() + d[1] * axis.sin()).clamp(-1.0, 1.0);
        let in_plane = (1.0 - off * off).max(0.0).sqrt();
        if d[2] <= 0.0 || in_plane < 1e-6 {
            return 1.0;
        }
        let sin_e = (d[2] / in_plane).clamp(1e-4, 1.0);
        let half = (self.ring_width.max(0.0) / (4.0 * sin_e)).atan();
        let r = DISC_DEGREES.to_radians();
        smoothstep(-r, r, off.asin().abs() - half)
    }
}

/// The hour angle of clock hour `hours`: 0 at noon, + in the afternoon.
pub fn hour_angle(hours: f32) -> f32 {
    TAU * (hours.rem_euclid(24.0) / 24.0 - 0.5)
}

/// The sun's declination (radians) for axial tilt `tilt` (radians) on day
/// `day` of the year: `-tilt cos(2 pi (day + 10) / year)`.
pub fn declination(tilt: f32, day: f32) -> f32 {
    -tilt * (TAU * (day + 10.0) / YEAR_DAYS).cos()
}

/// The latitude at which the noon sun at declination `decl` stands at
/// `pitch` (radians), on the pole's side of the subsolar point.
fn latitude_for(pitch: f32, decl: f32) -> f32 {
    (decl + (FRAC_PI_2 - pitch.clamp(0.0, FRAC_PI_2))).clamp(-FRAC_PI_2, FRAC_PI_2)
}

/// East, north, up components to world, north at yaw `north`.
fn local_to_world(north: f32, east: f32, n: f32, up: f32) -> [f32; 3] {
    let (s, c) = north.sin_cos();
    // N = (cos, sin, 0); E = N turned a quarter clockwise = (sin, -cos, 0).
    normalise([east * s + n * c, -east * c + n * s, up])
}

fn normalise(d: [f32; 3]) -> [f32; 3] {
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len > 1e-6 { d.map(|c| c / len) } else { [0.0, 0.0, 1.0] }
}

/// The yaw and pitch (radians) of a direction, pitch -pi/2 to pi/2.
pub fn angles(d: [f32; 3]) -> (f32, f32) {
    sky_light::sun::yaw_pitch(d)
}

/// Hermite's smoothstep from `a` to `b`.
pub fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much of a disc (the sun's or the moon's) towards `d` stands over
/// the horizon: 1 above it by its half-width, 0 below by the same, a
/// smoothstep between, so a set is never a pop.
pub fn disc_fade(d: [f32; 3]) -> f32 {
    let elevation = angles(d).1.to_degrees();
    smoothstep(-DISC_DEGREES, DISC_DEGREES, elevation)
}

/// The moon's and the night's dials (`moon.*`, `night.*`, `ring.shine`).
/// Every value's preset, range and reference is in one table,
/// `sky_light::night::DIALS`; [`Night::default`] is that table's defaults,
/// and a map's saved environment sets some of them over it
/// ([`Night::from_set`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Night {
    /// `moon.on`: the moon lights the night.
    pub moon: bool,
    /// `moon.strength`: the moon's strength over the sun's; `None` the
    /// world's (a planet's 1/25, a ring's planet-shine 1/150).
    pub strength: Option<f32>,
    /// `moon.colour`: its light's colour.
    pub colour: [f32; 3],
    /// `moon.colour` as the dial holds it: 0 white to 1 blue-teal.
    pub cool: f32,
    /// `moon.offset`: degrees past the sun's opposite.
    pub offset: f32,
    /// `night.floor`: the least sky light, over the authored sky's mean,
    /// tinted the moon's colour.
    pub floor: f32,
    /// `ring.shine`: the ringshine's strength (1: the ring's own, 0 off).
    pub ring: f32,
    /// `night.sky.up.*`: the open sky's light from above at full night.
    pub sky_up: [f32; 3],
    /// `night.sky.down.*`: the ground's bounce from below at full night.
    pub sky_down: [f32; 3],
    /// `night.fog.*`: the fog's colour at full night.
    pub fog: [f32; 3],
    /// `night.dusk.day`, `night.dusk.night`: the sun's elevation (degrees)
    /// at which the evening's night begins to come, and is full.
    pub dusk: [f32; 2],
    /// `night.dawn.night`, `night.dawn.day`: the sun's elevation (degrees)
    /// at which the morning's night begins to go, and is gone.
    pub dawn: [f32; 2],
}

/// The moonlight's colour: blue-teal (`sky_light::night::MOON_COLOUR`).
pub const MOON_COLOUR: [f32; 3] = sky_light::night::MOON_COLOUR;
/// A planet's moon over its sun.
pub const MOON_STRENGTH: f32 = 1.0 / 25.0;
/// A ring's planet-shine over its sun.
pub const PLANET_SHINE: f32 = 1.0 / 150.0;

impl Default for Night {
    fn default() -> Self {
        Self::from_set(&sky_light::night::Set::new())
    }
}

impl Night {
    /// The night with the dials `set` holds over the preset.
    pub fn from_set(set: &sky_light::night::Set) -> Self {
        let mut n = Self {
            moon: true,
            strength: None,
            colour: MOON_COLOUR,
            cool: 1.0,
            offset: 0.0,
            floor: 0.0,
            ring: 1.0,
            sky_up: [0.0; 3],
            sky_down: [0.0; 3],
            fog: [0.0; 3],
            dusk: [0.0; 2],
            dawn: [0.0; 2],
        };
        for d in sky_light::night::DIALS {
            n.set_dial(d.name, set.get(d.name).copied().unwrap_or(d.default));
        }
        n
    }

    /// Sets the dial `name` (a `sky_light::night::DIALS` name) to `v`,
    /// clamped to its range; NaN is the preset's (for `moon.strength`,
    /// the world's). False for a name that is no dial.
    pub fn set_dial(&mut self, name: &str, v: f32) -> bool {
        let Some(d) = sky_light::night::dial(name) else { return false };
        let v = if v.is_finite() { v.clamp(d.min, d.max) } else { d.default };
        let channel = "rgb".find(name.rsplit('.').next().unwrap_or(""));
        match name {
            "moon.on" => self.moon = v > 0.5,
            "moon.strength" => self.strength = v.is_finite().then_some(v),
            "moon.colour" => {
                self.cool = v;
                self.colour = Self::colour_of(v);
            }
            "moon.offset" => self.offset = v,
            "ring.shine" => self.ring = v,
            "night.floor" => self.floor = v,
            "night.dusk.day" => self.dusk[0] = v,
            "night.dusk.night" => self.dusk[1] = v,
            "night.dawn.night" => self.dawn[0] = v,
            "night.dawn.day" => self.dawn[1] = v,
            n if n.starts_with("night.sky.up.") => self.sky_up[channel.unwrap_or(0)] = v,
            n if n.starts_with("night.sky.down.") => self.sky_down[channel.unwrap_or(0)] = v,
            n if n.starts_with("night.fog.") => self.fog[channel.unwrap_or(0)] = v,
            _ => return false,
        }
        true
    }

    /// What the dial `name` holds (`moon.strength`: NaN for the world's).
    pub fn dial(&self, name: &str) -> Option<f32> {
        let channel = "rgb".find(name.rsplit('.').next().unwrap_or("")).unwrap_or(0);
        Some(match name {
            "moon.on" => f32::from(u8::from(self.moon)),
            "moon.strength" => self.strength.unwrap_or(f32::NAN),
            "moon.colour" => self.cool,
            "moon.offset" => self.offset,
            "ring.shine" => self.ring,
            "night.floor" => self.floor,
            "night.dusk.day" => self.dusk[0],
            "night.dusk.night" => self.dusk[1],
            "night.dawn.night" => self.dawn[0],
            "night.dawn.day" => self.dawn[1],
            n if n.starts_with("night.sky.up.") => self.sky_up[channel],
            n if n.starts_with("night.sky.down.") => self.sky_down[channel],
            n if n.starts_with("night.fog.") => self.fog[channel],
            _ => return None,
        })
    }

    /// The moon's strength over the sun's on `world`.
    pub fn strength_on(&self, world: &World) -> f32 {
        self.strength.unwrap_or(match world.kind {
            Kind::Ring => PLANET_SHINE,
            _ => MOON_STRENGTH,
        })
    }

    /// `moon.colour` as one number: 0 white to 1 [`MOON_COLOUR`] and on
    /// to 2, twice as far from white.
    pub fn colour_of(coolness: f32) -> [f32; 3] {
        let k = coolness.clamp(0.0, 2.0);
        MOON_COLOUR.map(|c| ((1.0 - k) + c * k).max(0.0))
    }

    /// The floor's radiance colour: `floor` times the moon's colour over
    /// its own luminance.
    pub fn floor_colour(&self) -> [f32; 3] {
        let lum = 0.2126 * self.colour[0] + 0.7152 * self.colour[1] + 0.0722 * self.colour[2];
        let lum = if lum > 1e-6 { lum } else { 1.0 };
        self.colour.map(|c| self.floor.max(0.0) * c / lum)
    }

    /// How much of the night the sun at `elevation` degrees leaves: 0 by
    /// day, 1 at full night, along the dusk's blend while it falls and the
    /// dawn's while it rises (`rate`: how fast it climbs over its mean
    /// angular speed, -1 falling to 1 rising). Each blend is a smoothstep
    /// between its two elevations; where the sun turns (noon, midnight)
    /// the two are mixed by `rate` over [`TURN_RATE`], so the curve has no
    /// step wherever the turn falls inside a blend.
    pub fn weight_at(&self, elevation: f32, rate: f32) -> f32 {
        let blend = |from: f32, to: f32| {
            if (to - from).abs() < 1e-3 {
                f32::from(u8::from(elevation < from))
            } else {
                smoothstep(from, to, elevation)
            }
        };
        let dusk = 1.0 - blend(self.dusk[1], self.dusk[0]);
        let dawn = 1.0 - blend(self.dawn[0], self.dawn[1]);
        let rising = smoothstep(-TURN_RATE, TURN_RATE, rate);
        dusk + (dawn - dusk) * rising
    }

    /// [`night_light`] on these dials, for a tag whose sun is `tag`.
    pub fn light(&self, hour: f32, world: &World, tag: [f32; 3]) -> NightLight {
        let elevation = |h: f32| angles(world.sun_at(tag, h).0).1.to_degrees();
        let e = elevation(hour);
        // How fast the sun climbs over its mean angular speed (a turn of
        // the world in `day_length_hours`), seen over a 60th of an hour
        // either side.
        let speed = 360.0 / world.day_length_hours.max(1e-3);
        let rate = (elevation(hour + 1.0 / 60.0) - elevation(hour - 1.0 / 60.0)) * 30.0 / speed;
        let night = self.weight_at(e, rate);
        let moon = if self.moon { self.colour.map(|c| c * self.strength_on(world) * night) } else { [0.0; 3] };
        NightLight {
            night,
            moon,
            sky_hemi: [self.sky_up, self.sky_down],
            fog_tint: self.fog,
        }
    }
}

/// How fast the sun must climb or fall, over its mean angular speed, to
/// count as rising or setting outright: slower than this, near noon or
/// midnight, the dusk's and the dawn's curves are mixed.
pub const TURN_RATE: f32 = 0.25;

/// The tag sun [`night_light`] takes when the caller names none: a noon
/// sun 45 degrees up, towards +x.
// The literal as written, kept bit for bit (a 45 degree sun, not FRAC_1_SQRT_2).
#[allow(clippy::approx_constant)]
pub const NEUTRAL_TAG: [f32; 3] = [0.707_106_8, 0.0, 0.707_106_8];

/// What the night does to the lighting at one time of day. Lane 1's
/// Dynamic (the per-cluster sky and ground ambient, the fog) mixes its day
/// values towards these by `night`. The exposure is not here: it adapts on
/// its own and may read `night` alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NightLight {
    /// The share of night, 0 by day to 1 at full night, along the dusk's
    /// and the dawn's blends.
    pub night: f32,
    /// The moonlight's radiance over the sun's (colour times strength),
    /// times `night`: 0 by day, and 0 with the moon off.
    pub moon: [f32; 3],
    /// The night's sky and ground hemisphere colours, `[up, down]`: the
    /// targets at full night, in the sky tag's fallback colour units
    /// (`mix(day, target, night)`).
    pub sky_hemi: [[f32; 3]; 2],
    /// The fog's colour at full night, a target as `sky_hemi` is.
    pub fog_tint: [f32; 3],
}

impl NightLight {
    /// `day` mixed towards `night_value` by the share of night.
    pub fn mix(&self, day: [f32; 3], night_value: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|k| day[k] * (1.0 - self.night) + night_value[k] * self.night)
    }
}

/// The night's look at clock `hour` on `world` under the live dials
/// ([`night`]), for a planet whose noon sun is [`NEUTRAL_TAG`]. Pure in
/// its inputs and the dials: the same hour, world and dials give the same
/// answer. A caller that has the level's sun uses [`Night::light`].
pub fn night_light(hour: f32, world: &World) -> NightLight {
    night().light(hour, world, NEUTRAL_TAG)
}

/// What lights the world this frame: the sun or the moon, never both.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// Towards the light that casts (the cascades', the sun block's,
    /// the volumes' and the solve's sun direction).
    pub to_light: [f32; 3],
    /// Towards the true sun (the sky's, the atmosphere's).
    pub to_sun: [f32; 3],
    /// Its strength over the tag's sun, before `sun.scale`: the sun's
    /// disc fade, or the moon's strength times its fade and crossfade.
    pub weight: f32,
    /// The moon's colour while the moon casts; `None` for the sun.
    pub moon: Option<[f32; 3]>,
    /// How much of the sun's disc the world itself leaves (a ring's far
    /// side; 1 elsewhere), whichever light casts: the clouds' twilight
    /// reads it ([`crate::atmosphere::cloud_sun`]).
    pub seen: f32,
    /// The light the sunlit arc of the 3D sky's ring sends the level, as a
    /// colour over the authored sky's mean (the night floor's units, added
    /// to it where the sky takes the floor): `[0; 3]` outside the 3D sky
    /// or with `ring.shine` 0 ([`crate::sky_bodies::ringshine`]).
    pub ringshine: [f32; 3],
}

impl Light {
    /// The sun as the tag has it, at full strength.
    pub fn sun(to_sun: [f32; 3]) -> Self {
        Self { to_light: to_sun, to_sun, weight: 1.0, moon: None, seen: 1.0, ringshine: [0.0; 3] }
    }

    /// Whether a cascade would show anything.
    pub fn casts(&self) -> bool {
        self.weight > 0.0
    }
}

/// The light for the sun towards `to_sun` with `visible` of its disc
/// unhidden by the world, and the moon towards `moon`: the sun while any
/// of its disc is up; then, once it is a disc below, the moon, coming up
/// from nothing over [`MOON_RISE_DEGREES`]. Both weigh 0 where they hand
/// over, so a crossing is never a pop.
pub fn light_of(to_sun: [f32; 3], visible: f32, moon: Option<[f32; 3]>, night: &Night, strength: f32) -> Light {
    let elevation = angles(to_sun).1.to_degrees();
    let seen = visible.clamp(0.0, 1.0);
    if elevation > -DISC_DEGREES {
        let fade = disc_fade(to_sun);
        // Above the disc and unhidden: exactly 1, so the tag's own sun
        // draws as it always has.
        let weight = if fade >= 1.0 && visible >= 1.0 { 1.0 } else { fade * seen };
        return Light { to_light: to_sun, to_sun, weight, moon: None, seen, ringshine: [0.0; 3] };
    }
    match moon.filter(|_| night.moon) {
        Some(m) => {
            let rise = smoothstep(DISC_DEGREES, DISC_DEGREES + MOON_RISE_DEGREES, -elevation);
            let weight = strength.max(0.0) * rise * disc_fade(m);
            Light { to_light: m, to_sun, weight, moon: Some(night.colour), seen, ringshine: [0.0; 3] }
        }
        None => Light { to_light: to_sun, to_sun, weight: 0.0, moon: None, seen, ringshine: [0.0; 3] },
    }
}

/// The skyline the sun sets behind: the highest the world's ground and
/// the things on it stand over the level horizon, a degree figure for each
/// of [`SKYLINE_BINS`] bearings round the eye (docs/engine/native-render/
/// notes/2026-12-07-3d-sky.md, "Phase 1"). Flat 0 is the sea's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skyline {
    pub degrees: [f32; SKYLINE_BINS],
}

/// A skyline's bearings, evenly round from yaw 0 (+x): 10 degrees each.
pub const SKYLINE_BINS: usize = 36;
/// A skyline's ceiling, degrees: past it the sun is never hidden by
/// ground.
pub const SKYLINE_MAX: f32 = 60.0;

impl Skyline {
    pub const FLAT: Self = Self { degrees: [0.0; SKYLINE_BINS] };

    /// A level skyline `degrees` over the horizon all round.
    pub fn level(degrees: f32) -> Self {
        Self { degrees: [degrees.clamp(0.0, SKYLINE_MAX); SKYLINE_BINS] }
    }

    /// The skyline's elevation, degrees, towards `yaw` (radians), the
    /// neighbouring bearings blended.
    pub fn at(&self, yaw: f32) -> f32 {
        let f = yaw.rem_euclid(TAU) / TAU * SKYLINE_BINS as f32;
        let i = (f.floor() as usize) % SKYLINE_BINS;
        let t = f - f.floor();
        self.degrees[i] * (1.0 - t) + self.degrees[(i + 1) % SKYLINE_BINS] * t
    }

    /// How much of the disc towards `d` stands over this skyline: the
    /// disc fades over its width about the line, as [`disc_fade`] does
    /// about the level horizon (which the line never goes under).
    pub fn disc_share(&self, d: [f32; 3]) -> f32 {
        let (yaw, pitch) = angles(d);
        let line = self.at(yaw).clamp(0.0, SKYLINE_MAX);
        smoothstep(line - DISC_DEGREES, line + DISC_DEGREES, pitch.to_degrees())
    }
}

impl Default for Skyline {
    fn default() -> Self {
        Self::FLAT
    }
}

static SKYLINE: Mutex<Skyline> = Mutex::new(Skyline::FLAT);

/// Sets the skyline the sun sets behind (`sun.horizon`, a producer's).
pub fn set_skyline(line: Skyline) {
    *SKYLINE.lock().unwrap_or_else(|e| e.into_inner()) = line;
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

pub fn skyline() -> Skyline {
    *SKYLINE.lock().unwrap_or_else(|e| e.into_inner())
}

/// [`light_of`] with the sun setting behind `line`: while the sun casts, its
/// weight is also the share of its disc over the skyline, so its light,
/// shadows and shafts go out as it meets distant ground, not only the sea's
/// edge. `seen` (the clouds', which stand higher) and the moon's hand-over
/// stay the level horizon's.
pub fn light_over(
    line: &Skyline, to_sun: [f32; 3], visible: f32, moon: Option<[f32; 3]>, night: &Night, strength: f32,
) -> Light {
    let mut light = light_of(to_sun, visible, moon, night, strength);
    // A flat skyline is the level horizon, which `light_of` already fades
    // about: the weight stays as it was, bit for bit.
    let raised = line.at(angles(to_sun).0) > 0.0;
    if raised && light.moon.is_none() && light.weight > 0.0 {
        // `light_of`'s fade about the level horizon, swapped for the line's.
        light.weight = light.weight / disc_fade(to_sun).max(1e-6) * line.disc_share(to_sun);
    }
    light
}

static SKY_3D: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the map is seen under the 3D sky (the saved environment's
/// `sky`, `level_light::sky_light_package::start_environment`): the ring
/// and planets as bodies, the sun occluded by them (notes/2026-12-07-3d-
/// sky.md, phases 2 to 4). False, the default: the original sky, untouched.
/// The sunset's disc and skyline (phase 1) are the same under either.
pub fn set_sky_3d(on: bool) {
    SKY_3D.store(on, Ordering::Relaxed);
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

pub fn sky_3d() -> bool {
    SKY_3D.load(Ordering::Relaxed)
}

/// Counts a change the sky's caches must see that is not the world's or
/// the night's (the 3D sky's bodies, `sky_bodies::set_bodies`).
pub fn touch() {
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

static WORLD: Mutex<Option<World>> = Mutex::new(None);
static NIGHT: Mutex<Option<Night>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(1);

/// The map's world (`None`: the default planet), from its `wrld` tag at
/// the map's load and at each live edit of the tag
/// (`game_core::sky_tag_store`).
pub fn set_world(world: Option<World>) {
    *WORLD.lock().unwrap_or_else(|e| e.into_inner()) = world;
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

pub fn world() -> World {
    WORLD.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or_default()
}

/// Changes one field of the night's dials.
pub fn set_night(edit: impl FnOnce(&mut Night)) {
    let mut n = NIGHT.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = n.unwrap_or_default();
    edit(&mut v);
    *n = Some(v);
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

pub fn night() -> Night {
    NIGHT.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or_default()
}

/// Counts every change of the world or the night's dials (the sky's
/// caches key on it).
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(yaw_deg: f32, pitch_deg: f32) -> [f32; 3] {
        let (y, p) = (yaw_deg.to_radians(), pitch_deg.to_radians());
        [p.cos() * y.cos(), p.cos() * y.sin(), p.sin()]
    }

    fn elevation(d: [f32; 3]) -> f32 {
        angles(d).1.to_degrees()
    }

    #[test]
    fn a_planets_equator_at_the_equinox_has_the_noon_sun_overhead() {
        let w = World { latitude: Some(0.0), day: EQUINOX_DAY + 1.0, ..World::of_kind(Kind::Planet) };
        let (noon, seen) = w.sun_at(dir(30.0, 40.0), 12.0);
        assert!(elevation(noon) > 89.0, "{noon:?}");
        assert_eq!(seen, 1.0);
        // Six hours either side it is on the horizon, east then west; at
        // midnight straight down.
        assert!(elevation(w.sun_at(dir(30.0, 40.0), 6.0).0).abs() < 1.0);
        assert!(elevation(w.sun_at(dir(30.0, 40.0), 18.0).0).abs() < 1.0);
        assert!(elevation(w.sun_at(dir(30.0, 40.0), 0.0).0) < -89.0);
    }

    #[test]
    fn a_polar_summer_has_no_sunset() {
        // 80 north in late June: the sun circles above the horizon.
        let w = World { latitude: Some(80.0), day: 172.0, axis: Some(90.0), ..World::of_kind(Kind::Planet) };
        for i in 0..96 {
            let (d, _) = w.sun_at(dir(0.0, 30.0), i as f32 / 4.0);
            assert!(elevation(d) > 0.0, "{}: {}", i as f32 / 4.0, elevation(d));
        }
        // And in its winter it never rises.
        let w = World { day: 355.0, ..w };
        assert!((0..96).all(|i| elevation(w.sun_at(dir(0.0, 30.0), i as f32 / 4.0).0) < 0.0));
    }

    #[test]
    fn by_default_the_planets_noon_sun_is_the_tags() {
        let tag = dir(57.0, 35.0);
        let (noon, _) = World::default().sun_at(tag, 12.0);
        let ((y, p), (ty, tp)) = (angles(noon), angles(tag));
        assert!((y - ty).abs() < 1e-3 && (p - tp).abs() < 1e-3, "{noon:?} {tag:?}");
        // The morning sun rises on one side, the evening's sets on the other.
        let (am, pm) = (World::default().sun_at(tag, 8.0).0, World::default().sun_at(tag, 16.0).0);
        assert!(elevation(am) < 35.0 && elevation(pm) < 35.0);
        let side = |d: [f32; 3]| d[0] * tag[1] - d[1] * tag[0];
        assert!(side(am) * side(pm) < 0.0, "{am:?} {pm:?}");
    }

    #[test]
    fn a_rings_sun_stays_in_its_plane_over_a_full_spin() {
        let tag = dir(120.0, 50.0);
        let w = World::of_kind(Kind::Ring);
        let (noon, _) = w.sun_at(tag, 12.0);
        assert!(noon.iter().zip(tag).all(|(a, b)| (a - b).abs() < 1e-4), "noon is the tag's: {noon:?}");
        let axis = [120f32.to_radians().cos(), 120f32.to_radians().sin(), 0.0];
        let along = |d: [f32; 3]| d[0] * axis[0] + d[1] * axis[1] + d[2] * axis[2];
        let first = along(noon);
        for i in 0..=48 {
            let (d, seen) = w.sun_at(tag, i as f32 / 2.0);
            assert!((along(d) - first).abs() < 1e-4, "{i}: {}", along(d));
            assert!(((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() - 1.0).abs() < 1e-4);
            assert_eq!(seen, 1.0, "no eclipse band unless asked");
        }
        // It sets: at midnight it is under the floor.
        assert!(elevation(w.sun_at(tag, 0.0).0) < 0.0);
    }

    #[test]
    fn a_rings_shadow_band_eclipses_a_sun_in_its_plane() {
        // The star 0.2 degrees off the spin plane: the noon sun passes
        // behind the far arch.
        let w = World { tilt: Some(0.2), ring_shadow: true, ..World::of_kind(Kind::Ring) };
        let (_, seen) = w.sun_at(dir(0.0, 60.0), 12.0);
        assert!(seen < 0.01, "{seen}");
        let w = World { tilt: Some(10.0), ..w };
        assert_eq!(w.sun_at(dir(0.0, 60.0), 12.0).1, 1.0);
    }

    #[test]
    fn a_fixed_world_ignores_the_time() {
        let tag = dir(10.0, 20.0);
        let w = World::of_kind(Kind::Fixed);
        for h in [0.0, 6.0, 12.0, 23.0] {
            assert_eq!(w.sun_at(tag, h), (tag, 1.0));
        }
        assert_eq!(w.moon_at(tag, 0.0, 0.0), None);
    }

    #[test]
    fn the_moon_is_opposite_the_sun_turned_by_its_offset() {
        let tag = dir(40.0, 30.0);
        for w in [World::default(), World::of_kind(Kind::Ring)] {
            let (sun, _) = w.sun_at(tag, 3.0);
            let moon = w.moon_at(tag, 3.0, 0.0).unwrap();
            let d: f32 = (0..3).map(|i| sun[i] * moon[i]).sum();
            assert!((d + 1.0).abs() < 1e-3, "{:?}: {d}", w.kind);
            let turned = w.moon_at(tag, 3.0, 30.0).unwrap();
            let d: f32 = (0..3).map(|i| sun[i] * turned[i]).sum();
            assert!(d > -0.99, "an offset moves it off the antipode");
        }
    }

    #[test]
    fn the_sun_fades_over_its_disc_and_hands_to_the_moon_without_a_pop() {
        let night = Night::default();
        let moon_up = dir(180.0, 40.0);
        let mut last = light_of(dir(0.0, 5.0), 1.0, Some(moon_up), &night, MOON_STRENGTH).weight;
        assert_eq!(last, 1.0);
        let mut p = 5.0f32;
        while p > -20.0 {
            p -= 0.005;
            let l = light_of(dir(0.0, p), 1.0, Some(moon_up), &night, MOON_STRENGTH);
            assert!((l.weight - last).abs() < 0.02, "a step at {p}: {last} -> {}", l.weight);
            if l.moon.is_some() {
                assert!(l.weight <= MOON_STRENGTH + 1e-6);
            }
            last = l.weight;
        }
        let deep = light_of(dir(0.0, -20.0), 1.0, Some(moon_up), &night, MOON_STRENGTH);
        assert_eq!(deep.moon, Some(MOON_COLOUR));
        assert!((deep.weight - MOON_STRENGTH).abs() < 1e-6);
        assert_eq!(deep.to_light, moon_up);
        // Moon off: nothing casts at night.
        let off = Night { moon: false, ..night };
        assert_eq!(light_of(dir(0.0, -20.0), 1.0, Some(moon_up), &off, MOON_STRENGTH).weight, 0.0);
        // At the very disc's edge both are nothing.
        let edge = light_of(dir(0.0, -DISC_DEGREES - 1e-4), 1.0, Some(moon_up), &night, MOON_STRENGTH);
        assert!(edge.weight < 1e-6);
    }

    #[test]
    fn the_tags_sun_is_full_strength_exactly() {
        let tag = dir(0.0, 30.0);
        assert_eq!(light_of(tag, 1.0, None, &Night::default(), 0.0), Light::sun(tag));
    }

    #[test]
    fn the_moon_colour_dial_runs_from_white() {
        assert_eq!(Night::colour_of(0.0), [1.0; 3]);
        assert!(Night::colour_of(1.0).iter().zip(MOON_COLOUR).all(|(a, b)| (a - b).abs() < 1e-6));
        let f = Night { floor: 0.05, ..Night::default() }.floor_colour();
        let lum = 0.2126 * f[0] + 0.7152 * f[1] + 0.0722 * f[2];
        assert!((lum - 0.05).abs() < 1e-5 && f[2] > f[0], "{f:?}");
    }
    #[test]
    fn the_sun_goes_out_behind_a_raised_skyline() {
        let night = Night::default();
        let line = Skyline::level(4.0);
        let at = |e: f32| light_over(&line, dir(30.0, e), 1.0, None, &night, 0.0).weight;
        assert_eq!(at(10.0), 1.0, "well over the line: the tag's sun, exactly");
        assert!(at(5.0) > 0.95, "{}", at(5.0));
        let (a, b, c) = (at(4.2), at(4.0), at(3.8));
        assert!(a > b && b > c && (b - 0.5).abs() < 0.05, "a smooth set about the line: {a} {b} {c}");
        assert_eq!(at(3.0), 0.0, "behind the hill while the sun is over the level horizon");
        // The level horizon's sun stays bit for bit.
        let flat = light_over(&Skyline::FLAT, dir(30.0, 0.1), 1.0, None, &night, 0.0);
        assert_eq!(flat, light_of(dir(30.0, 0.1), 1.0, None, &night, 0.0));
        // The hand-over to the moon is the level horizon's, not the hill's.
        let moon = Some(dir(210.0, 20.0));
        assert!(light_over(&line, dir(30.0, -10.0), 1.0, moon, &night, MOON_STRENGTH).moon.is_some());
    }

    #[test]
    fn the_original_sky_is_the_default() {
        assert!(!sky_3d());
        set_sky_3d(true);
        assert!(sky_3d());
        set_sky_3d(false);
        assert!(!sky_3d());
    }

    #[test]
    fn a_skyline_is_read_by_bearing() {
        let mut line = Skyline::FLAT;
        line.degrees[9] = 8.0; // 90 degrees: +y
        assert!((line.at(FRAC_PI_2) - 8.0).abs() < 1e-4);
        assert!((line.at(FRAC_PI_2 + 5f32.to_radians()) - 4.0).abs() < 1e-3, "blended to the next bearing");
        assert_eq!(line.at(PI), 0.0);
        let above = line.disc_share(dir(90.0, 20.0));
        let behind = line.disc_share(dir(90.0, 3.0));
        assert!(above == 1.0 && behind == 0.0);
    }

    /// The most the night's weight moves between samples `dh` hours apart,
    /// over a whole day on `world`.
    fn max_jump(world: &World, night: &Night, dh: f32) -> f32 {
        let mut worst: f32 = 0.0;
        let mut last = night.light(0.0, world, NEUTRAL_TAG).night;
        let mut h = dh;
        while h <= 24.0 {
            let now = night.light(h, world, NEUTRAL_TAG).night;
            worst = worst.max((now - last).abs());
            last = now;
            h += dh;
        }
        worst
    }

    #[test]
    fn the_night_curve_is_continuous_through_dusk_and_dawn() {
        let night = Night::default();
        let planet = World::default();
        assert!(max_jump(&planet, &night, 0.002) < 0.01, "a planet's day");
        let ring = World::of_kind(Kind::Ring);
        assert!(max_jump(&ring, &night, 0.0002) < 0.02, "a ring's 1.25 hour day");
        // A summer sun that never goes under -10 degrees turns inside the
        // dusk's blend, where the dusk's and the dawn's curves differ.
        let north = World { latitude: Some(70.0), day: 172.0, ..World::default() };
        assert!(max_jump(&north, &night, 0.002) < 0.01, "a sun that turns inside a blend");
        let odd = Night { dusk: [6.0, -2.0], dawn: [-8.0, 9.0], ..night };
        assert!(max_jump(&north, &odd, 0.002) < 0.01, "and with the blends set apart");
    }

    #[test]
    fn the_night_is_day_at_noon_and_full_at_midnight_and_follows_the_dials() {
        let (planet, night) = (World::default(), Night::default());
        let noon = night.light(12.0, &planet, NEUTRAL_TAG);
        let midnight = night.light(0.0, &planet, NEUTRAL_TAG);
        assert_eq!((noon.night, noon.moon), (0.0, [0.0; 3]));
        assert_eq!(midnight.night, 1.0);
        assert_eq!(midnight.sky_hemi, [night.sky_up, night.sky_down]);
        assert_eq!(midnight.fog_tint, night.fog);
        let moon = night.strength_on(&planet);
        assert!((midnight.moon[2] - night.colour[2] * moon).abs() < 1e-9);
        // Dusk is evening, dawn is morning: the same elevation, another weight.
        let (evening, morning) = (night.light(18.0, &planet, NEUTRAL_TAG), night.light(6.0, &planet, NEUTRAL_TAG));
        assert!(evening.night < 1.0 && morning.night < 1.0);
        let mut off = night;
        off.set_dial("moon.on", 0.0);
        assert_eq!(off.light(0.0, &planet, NEUTRAL_TAG).moon, [0.0; 3]);
        assert_eq!(night_light(12.0, &planet).night, 0.0);
        assert_eq!(midnight.mix([1.0; 3], [0.0; 3]), [0.0; 3]);
    }

    #[test]
    fn every_night_dial_sets_and_reads_back_and_the_preset_is_the_tables() {
        let mut n = Night::default();
        for d in sky_light::night::DIALS {
            let got = n.dial(d.name).unwrap_or_else(|| panic!("{} has a getter", d.name));
            assert!(got == d.default || (got.is_nan() && d.default.is_nan()), "{}: the preset", d.name);
            let v = d.min + (d.max - d.min) * 0.25;
            assert!(n.set_dial(d.name, v), "{}", d.name);
            let back = n.dial(d.name).unwrap();
            // A switch is on above one half.
            let want = if d.name == "moon.on" { 0.0 } else { v };
            assert!((back - want).abs() < 1e-6, "{}: set {v}, got {back}", d.name);
            // Out of range clamps; NaN is the preset's.
            n.set_dial(d.name, d.max + 5.0);
            assert_eq!(n.dial(d.name), Some(d.max), "{}", d.name);
            n.set_dial(d.name, f32::NAN);
            let back = n.dial(d.name).unwrap();
            assert!(back == d.default || back.is_nan(), "{}", d.name);
        }
        assert!(!n.set_dial("night.glow", 1.0) && n.dial("night.glow").is_none());
        let set = sky_light::night::Set::from([("night.fog.b".to_owned(), 0.2), ("night.floor".to_owned(), 0.05)]);
        let m = Night::from_set(&set);
        assert_eq!((m.fog[2], m.floor), (0.2, 0.05));
        assert_eq!(m.fog[0], Night::default().fog[0], "the rest is the preset");
    }
}
