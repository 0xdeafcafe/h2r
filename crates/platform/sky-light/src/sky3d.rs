//! The 3D sky's bodies (docs/engine/native-render/notes/2026-12-07-3d-sky.md,
//! "The bodies from the level's own sky"): the level's existing skybox
//! rebuilt as distant 3D bodies, so the sun can pass behind them and they
//! are lit by the live sun. Never an invented sky: a body is one part of
//! the retail sky model (a Halo level's ring, its one planet and its one
//! moon), placed where that part is painted, as large as it is painted and
//! in its bitmap's colour ([`bodies_from_survey`]). The owner moves them
//! from there in Studio's Environment tool (Sky, 3D sky).
//!
//! Saved with the map's environment (`environment::EnvDoc::bodies`), drawn
//! only while the map's sky is [`crate::environment::SkyChoice::Threed`].
//! Directions are z up, yaw about z from +x, degrees.

use serde_json::{Value, json};

/// The most bodies a sky holds: the ring, one planet, one moon.
pub const MAX_BODIES: usize = 3;

// The model's figures (docs/engine/native-render/notes/2026-12-07-3d-sky.md,
// "3a. Scale and the day"). A body's apparent size is the retail sky's; its true size is a
// figure here; its distance follows from the two ([`Body::distance_km`]).

/// Installation 05 (Delta Halo, Coagulation's ring)'s radius, km: 10,000
/// km across (Halopedia, Installation 05, citing Halo: The Essential
/// Visual Guide).
pub const RING_KM: f32 = 5_000.0;
/// Installation 05's width, km (the same source).
pub const RING_WIDTH_KM: f32 = 318.0;
/// The planet's true radius, km: Substance (Coelest IV), the ice giant
/// Installation 05 orbits, 82,749 km across (Halopedia, Substance, citing
/// Halo: The Essential Visual Guide p. 190).
pub const PLANET_RADIUS_KM: f32 = 41_374.5;
/// The planet's mean density, kg/m3, for its mass and so the ring's
/// orbital period: Neptune's (NASA planetary fact sheet). **Stand-in**:
/// no source gives Substance's mass.
pub const PLANET_DENSITY: f64 = 1_638.0;
/// The moon's true radius, km: Ganymede's (NASA). **Stand-in** for
/// Opusculus, Substance's one moon (Halo Encyclopedia 2022 p. 346), whose
/// size no source gives.
pub const MOON_RADIUS_KM: f32 = 2_634.0;
/// One astronomical unit, km (IAU 2012).
pub const AU_KM: f64 = 149_597_870.7;
/// The star's distance, km: 2.4 AU. **Inference**: the asteroid field near
/// Substance lies "at 2.4 AU from Coelest" (Halo: Ghosts of Onyx ch. 22);
/// Substance's own distance is not stated.
pub const SUN_KM: f64 = 2.4 * AU_KM;
/// The star's radius, km: the Sun's (IAU 2015 nominal). **Stand-in**:
/// Coelest's type is not stated. Seen from [`SUN_KM`] it is 0.111 degrees
/// ([`sun_disc_degrees`]); its light comes in parallel at this scale.
pub const SUN_RADIUS_KM: f64 = 695_700.0;

/// The star's true angular radius from the ring, degrees: 0.111.
pub fn sun_disc_degrees() -> f32 {
    (SUN_RADIUS_KM / SUN_KM).atan().to_degrees() as f32
}

/// How far the star stands off the ring's plane, degrees: a Halo is lit
/// nearly edge-on, day and night coming from its spin. **Choice**: just
/// past the far arch's half-width overhead (0.91 degrees), so the noon sun
/// clears the arch and every morning and evening it passes behind the
/// arch's legs (`native_render::sky_bodies::sun_on_spin`).
pub const SUN_OFF_PLANE_DEGREES: f32 = 3.0;

/// The gravitational constant, m3 / (kg s2) (CODATA 2018).
const G: f64 = 6.674_30e-11;

/// The ring's orbital period round its planet, hours, for a planet of
/// true radius `radius_km` whose centre is `distance_km` from the ring's
/// (Kepler's third law, the mass from [`PLANET_DENSITY`]). Substance at
/// 297,300 km (an 8 degree disc) gives 49.7 hours.
pub fn orbit_period_hours(radius_km: f64, distance_km: f64) -> f64 {
    let r = radius_km * 1000.0;
    let mass = PLANET_DENSITY * 4.0 / 3.0 * std::f64::consts::PI * r * r * r;
    let a = distance_km * 1000.0;
    std::f64::consts::TAU * (a * a * a / (G * mass)).sqrt() / 3600.0
}

/// What a body is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    /// The ring the level stands on: an arch rising from the horizon over
    /// the sky, `yaw` and `tilt` its spin axis, `size` its band's width
    /// overhead and `radius_km` its radius.
    Ring,
    /// A sphere: `yaw` and `pitch` where its centre is, `size` its angular
    /// radius, `tilt` its bands' lean.
    Planet,
    /// A smaller sphere, placed and drawn as a planet.
    Moon,
}

impl BodyKind {
    pub const ALL: [BodyKind; 3] = [BodyKind::Ring, BodyKind::Planet, BodyKind::Moon];

    pub fn name(self) -> &'static str {
        match self {
            Self::Ring => "ring",
            Self::Planet => "planet",
            Self::Moon => "moon",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Ring => "Ring",
            Self::Planet => "Planet",
            Self::Moon => "Moon",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name().eq_ignore_ascii_case(text))
    }

    pub fn sphere(self) -> bool {
        self != Self::Ring
    }
}

/// One body of the 3D sky.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub kind: BodyKind,
    /// Sphere: the centre's yaw (the orbit angle round the horizon). Ring:
    /// its spin axis's yaw (the arch turns about the zenith). Degrees.
    pub yaw: f32,
    /// Sphere: the centre's height over the level horizon, -90 to 90.
    /// Ring: unused (the arch stands on the level).
    pub pitch: f32,
    /// Sphere: angular radius, degrees (0.05 to 60). Ring: the band's
    /// width overhead, degrees (0.05 to 30).
    pub size: f32,
    /// Its true radius, km (a sphere's, or the ring's about its axis). A
    /// sphere's distance follows from it and `size` ([`Self::distance_km`]),
    /// so the body looks as large as the retail sky paints it.
    pub radius_km: f32,
    /// Sphere: its bands' lean, degrees. Ring: the spin axis's lean off
    /// the level, degrees (-60 to 60).
    pub tilt: f32,
    /// Its albedo, linear RGB 0 to 1 (the painted part's mean colour).
    pub colour: [f32; 3],
    /// The sky model's shader it was read from (the painted twin), if any.
    pub source: Option<String>,
}

impl Body {
    pub fn json(&self) -> Value {
        json!({
            "kind": self.kind.name(),
            "yaw": self.yaw,
            "pitch": self.pitch,
            "size": self.size,
            "radius_km": self.radius_km,
            "distance_km": self.distance_km(),
            "tilt": self.tilt,
            "colour": self.colour,
            "source": self.source,
        })
    }

    /// A body from its JSON, as saved. A body saved with `radius_km` keeps
    /// it (its `distance_km` is the one that radius and `size` give); one
    /// saved with only a `distance_km` takes the radius that distance means
    /// at its size ([`Self::edit`]); one with neither takes its kind's true
    /// radius ([`Self::of`]).
    pub fn from_json(v: &Value) -> Result<Self, String> {
        let kind = v.get("kind").and_then(Value::as_str).ok_or("a body's kind is ring, planet or moon")?;
        let kind = BodyKind::parse(kind).ok_or_else(|| format!("a body's kind is ring, planet or moon, not {kind:?}"))?;
        let mut b = Self::of(kind);
        b.edit(v)?;
        Ok(b)
    }

    /// A kind's starting body: its usual size and its true radius.
    pub fn of(kind: BodyKind) -> Self {
        let (size, radius_km, pitch) = match kind {
            BodyKind::Ring => (2.0 * (RING_WIDTH / 4.0).atan().to_degrees(), RING_KM, 0.0),
            BodyKind::Planet => (8.0, PLANET_RADIUS_KM, 20.0),
            BodyKind::Moon => (1.5, MOON_RADIUS_KM, 30.0),
        };
        Self { kind, yaw: 0.0, pitch, size, radius_km, tilt: 0.0, colour: [0.6; 3], source: None }
    }

    /// How far it is, km: a sphere's centre, `radius_km / sin(size)` (as
    /// large as it looks at its true size); the ring's radius.
    pub fn distance_km(&self) -> f32 {
        match self.kind {
            BodyKind::Ring => self.radius_km,
            _ => self.radius_km / self.size.to_radians().sin().max(1e-6),
        }
    }

    /// Sets the fields `v` names (`yaw`, `pitch`, `size`, `radius_km`,
    /// `distance_km`, `tilt`, `colour`), then checks the body. Unknown keys
    /// are refused. A sphere's `distance_km` (when `radius_km` is not also
    /// given) sets its true radius at its size, so it looks as large as
    /// before; the ring's is its radius.
    pub fn edit(&mut self, v: &Value) -> Result<(), String> {
        let Some(m) = v.as_object() else { return Err("a body is an object".into()) };
        let mut b = self.clone();
        let mut distance = None;
        for (k, x) in m {
            let num = || x.as_f64().map(|f| f as f32).ok_or_else(|| format!("{k} is a number"));
            match k.as_str() {
                "kind" | "index" => {}
                "yaw" => b.yaw = num()?,
                "pitch" => b.pitch = num()?,
                "size" => b.size = num()?,
                "radius_km" => b.radius_km = num()?,
                "distance_km" => distance = Some(num()?),
                "tilt" => b.tilt = num()?,
                "colour" => {
                    let c: Vec<f32> = x.as_array().ok_or("colour is [r, g, b]")?.iter().filter_map(Value::as_f64).map(|f| f as f32).collect();
                    b.colour = <[f32; 3]>::try_from(c.as_slice()).map_err(|_| "colour is [r, g, b], each 0 to 1")?;
                }
                "source" => b.source = x.as_str().map(str::to_owned),
                other => return Err(format!("a body has no field {other:?} (yaw, pitch, size, radius_km, distance_km, tilt, colour)")),
            }
        }
        if let Some(d) = distance.filter(|_| !m.contains_key("radius_km")) {
            b.radius_km = match b.kind {
                BodyKind::Ring => d,
                _ => d * b.size.to_radians().sin(),
            };
        }
        b.check()?;
        *self = b;
        Ok(())
    }

    /// Each field finite and in its kind's range.
    pub fn check(&self) -> Result<(), String> {
        let (size, _, tilt) = self.ranges();
        for (name, v, (lo, hi)) in [
            ("yaw", self.yaw, (-360.0, 360.0)),
            ("pitch", self.pitch, (-90.0, 90.0)),
            ("size", self.size, size),
            ("radius_km", self.radius_km, self.radius_range()),
            ("tilt", self.tilt, tilt),
        ] {
            if !(v.is_finite() && (lo..=hi).contains(&v)) {
                return Err(format!("{} {name} is {lo} to {hi}, not {v}", self.kind.name()));
            }
        }
        if !self.colour.iter().all(|c| c.is_finite() && (0.0..=1.0).contains(c)) {
            return Err("colour is [r, g, b], each 0 to 1".into());
        }
        Ok(())
    }

    /// The ranges of `size`, `distance_km` and `tilt` for the kind: what
    /// Studio's bars run over.
    pub fn ranges(&self) -> ((f32, f32), (f32, f32), (f32, f32)) {
        match self.kind {
            BodyKind::Ring => ((0.05, 30.0), self.radius_range(), (-60.0, 60.0)),
            _ => {
                // A sphere's distance is its radius over `sin(size)`, so the
                // radius limits at this size are the distance's.
                let (lo, hi) = self.radius_range();
                let s = self.size.to_radians().sin().max(1e-6);
                ((0.05, 60.0), (lo / s, hi / s), (-90.0, 90.0))
            }
        }
    }

    /// The range of `radius_km` for the kind.
    pub fn radius_range(&self) -> (f32, f32) {
        match self.kind {
            BodyKind::Ring => (100.0, 100_000.0),
            _ => (1.0, 1_000_000.0),
        }
    }

    /// Direction towards a sphere's centre (unit).
    pub fn direction(&self) -> [f32; 3] {
        let (y, p) = (self.yaw.to_radians(), self.pitch.to_radians());
        [p.cos() * y.cos(), p.cos() * y.sin(), p.sin()]
    }

    /// A ring's spin axis (unit).
    pub fn axis(&self) -> [f32; 3] {
        let (y, t) = (self.yaw.to_radians(), self.tilt.to_radians());
        [t.cos() * y.cos(), t.cos() * y.sin(), t.sin()]
    }

    /// A ring's width over its radius, from its width overhead (`size`):
    /// the far arch, at twice the radius, is `2 atan(w / 4)` wide.
    pub fn ring_width(&self) -> f32 {
        4.0 * (self.size.to_radians() / 2.0).tan()
    }
}

/// A Halo installation's width over its radius ([`RING_WIDTH_KM`] over
/// [`RING_KM`]).
pub const RING_WIDTH: f32 = RING_WIDTH_KM / RING_KM;

/// The bodies as JSON.
pub fn json(bodies: &[Body]) -> Value {
    Value::Array(bodies.iter().map(Body::json).collect())
}

/// Bodies from JSON: at most [`MAX_BODIES`], one ring at most.
pub fn from_json(v: &Value) -> Result<Vec<Body>, String> {
    let list = v.as_array().ok_or("bodies is a list")?;
    let bodies: Vec<Body> = list.iter().map(Body::from_json).collect::<Result<_, _>>()?;
    check(&bodies)?;
    Ok(bodies)
}

/// At most [`MAX_BODIES`], at most one of each kind, each checked.
pub fn check(bodies: &[Body]) -> Result<(), String> {
    if bodies.len() > MAX_BODIES {
        return Err(format!("a sky holds at most {MAX_BODIES} bodies (the ring, a planet, a moon)"));
    }
    for k in BodyKind::ALL {
        if bodies.iter().filter(|b| b.kind == k).count() > 1 {
            return Err(format!("a sky holds one {} at most", k.name()));
        }
    }
    bodies.iter().try_for_each(Body::check)?;
    // The renderer takes the larger sphere for the planet (the ring's orbit
    // and shine follow it), so a moon as large as the planet would swap them.
    if let (Some(p), Some(m)) = (bodies.iter().find(|b| b.kind == BodyKind::Planet), bodies.iter().find(|b| b.kind == BodyKind::Moon))
        && m.radius_km >= p.radius_km
    {
        return Err(format!("the moon's radius ({:.0} km) is under the planet's ({:.0} km): the larger sphere is the planet", m.radius_km, p.radius_km));
    }
    Ok(())
}

/// The distance range, km, body `index` of `bodies` can take: its own
/// ([`Body::ranges`]) kept where a moon stays smaller than the planet (and
/// the planet larger than the moon), so moving one never swaps their roles
/// ([`check`]).
pub fn distance_range(bodies: &[Body], index: usize) -> (f32, f32) {
    let Some(b) = bodies.get(index) else { return (0.0, 0.0) };
    let (mut lo, mut hi) = b.ranges().1;
    let s = b.size.to_radians().sin().max(1e-6);
    let other = |k: BodyKind| bodies.iter().find(|o| o.kind == k).map(|o| o.radius_km);
    match b.kind {
        BodyKind::Moon => {
            if let Some(p) = other(BodyKind::Planet) {
                hi = hi.min(p * 0.999 / s);
            }
        }
        BodyKind::Planet => {
            if let Some(m) = other(BodyKind::Moon) {
                lo = lo.max(m * 1.001 / s);
            }
        }
        BodyKind::Ring => {}
    }
    (lo, hi.max(lo))
}

/// One part of the level's sky model, as the survey reads it: the shader
/// it draws with, the directions of its vertices from the model's origin
/// (where the camera stands) and what its picture holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SurveyPart {
    /// The shader's tag name.
    pub shader: String,
    /// Unit directions of the part's vertices.
    pub directions: Vec<[f32; 3]>,
    /// The mean linear colour of its picture's drawn texels.
    pub colour: [f32; 3],
    /// The share of its picture's texels that are drawn (alpha and not
    /// black), 0 to 1: how much of a painted quad the body fills.
    pub coverage: f32,
    /// Directions where its picture is drawn ([`drawn_directions`]): the
    /// painted body itself, not the card it is painted on. Empty when the
    /// part's triangles or picture are not known; the vertices stand in.
    pub drawn: Vec<[f32; 3]>,
    /// The bitmap tag its picture stage reads, when the sky's source names
    /// it (`None`: unknown; a preset's bitmap is then not checked).
    pub bitmap: Option<String>,
}

/// Samples a side of each triangle's barycentric grid (`SAMPLES * (SAMPLES
/// + 1) / 2` points a triangle).
const SAMPLES: usize = 24;

/// The directions over `corners` (three a triangle: direction, base map
/// coordinate) where the RGBA8 picture `rgba` (`width` by `height`, rows
/// down from v = 0, coordinates wrapping) is drawn as [`picture_stats`]
/// counts a texel: the painted body as the retail sky shows it, so a body's
/// place and size are the art's and not its card's.
pub fn drawn_directions(corners: &[([f32; 3], [f32; 2])], rgba: &[u8], width: u32, height: u32) -> Vec<[f32; 3]> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return Vec::new();
    }
    let drawn = |uv: [f32; 2]| {
        let x = ((uv[0].rem_euclid(1.0) * w as f32) as usize).min(w - 1);
        let y = ((uv[1].rem_euclid(1.0) * h as f32) as usize).min(h - 1);
        let p = &rgba[(y * w + x) * 4..][..4];
        p[3] > 127 && p[..3].iter().any(|&c| c > 10)
    };
    let mut out = Vec::new();
    for t in corners.chunks_exact(3) {
        for i in 0..SAMPLES {
            for j in 0..SAMPLES - i {
                let (a, b) = ((i as f32 + 1.0 / 3.0) / SAMPLES as f32, (j as f32 + 1.0 / 3.0) / SAMPLES as f32);
                let c = 1.0 - a - b;
                let uv = [0, 1].map(|k| t[0].1[k] * c + t[1].1[k] * a + t[2].1[k] * b);
                if drawn(uv) {
                    out.push(unit([0, 1, 2].map(|k| t[0].0[k] * c + t[1].0[k] * a + t[2].0[k] * b)));
                }
            }
        }
    }
    out
}

/// The mean colour and coverage of an RGBA8 picture (sRGB): a texel is
/// drawn when its alpha is over half and it is not black (an additive
/// sky's background is black).
pub fn picture_stats(rgba: &[u8]) -> ([f32; 3], f32) {
    let lin = |c: u8| {
        let c = f32::from(c) / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    let (mut sum, mut n, mut all) = ([0.0f32; 3], 0usize, 0usize);
    for p in rgba.chunks_exact(4) {
        all += 1;
        if p[3] > 127 && p[..3].iter().any(|&c| c > 10) {
            for c in 0..3 {
                sum[c] += lin(p[c]);
            }
            n += 1;
        }
    }
    if n == 0 {
        return ([0.5; 3], if all == 0 { 1.0 } else { 0.0 });
    }
    (sum.map(|s| (s / n as f32).clamp(0.0, 1.0)), n as f32 / all as f32)
}

/// Whether an RGBA8 picture draws at the survey's opacity threshold: at least
/// one lit texel in [`DRAWS_SHARE`] has alpha over half. A lone stray texel
/// does not make a picture drawn: Sanctuary's `ring_cloudy` has seven bright
/// texels of 65,536 with alpha over 127 (the most is 135) off the arch's
/// footprint, and its arch is translucent throughout.
fn draws_as_is(rgba: &[u8]) -> bool {
    let (mut lit, mut opaque) = (0usize, 0usize);
    for p in rgba.chunks_exact(4) {
        if p[..3].iter().any(|&c| c > 10) {
            lit += 1;
            opaque += usize::from(p[3] > 127);
        }
    }
    opaque > 0 && opaque * DRAWS_SHARE >= lit
}

/// One lit texel in this many must be opaque for a picture to draw as it is.
const DRAWS_SHARE: usize = 100;

/// An RGBA8 picture that draws nothing as it is (no texel with alpha over
/// half and colour) but holds colour: an additive part's bitmap, whose
/// drawing is its light and whose alpha is left clear. The same picture
/// with each texel's brightest channel as its alpha and its colour scaled
/// up to match, so [`drawn_directions`] and [`picture_stats`] read the
/// drawing as the sky's additive combiner draws it. `None` for a picture
/// that holds no colour, or that already has texels drawn.
pub fn alpha_from_light(rgba: &[u8]) -> Option<Vec<u8>> {
    let lit = |p: &[u8]| p[..3].iter().any(|&c| c > 10);
    if draws_as_is(rgba) || !rgba.chunks_exact(4).any(lit) {
        return None;
    }
    let mut out = Vec::with_capacity(rgba.len());
    for p in rgba.chunks_exact(4) {
        let peak = p[..3].iter().copied().max().unwrap_or(0);
        if peak <= 10 {
            out.extend_from_slice(&[p[0], p[1], p[2], 0]);
        } else {
            let up = |c: u8| (f32::from(c) * 255.0 / f32::from(peak)).round().min(255.0) as u8;
            out.extend_from_slice(&[up(p[0]), up(p[1]), up(p[2]), peak]);
        }
    }
    Some(out)
}

/// The least alpha, of 255, a picture's lit texels must reach for
/// [`alpha_relative`] to read the picture by its own brightest opacity: below
/// it the picture is too faint to be a drawing.
const RELATIVE_ALPHA_FLOOR: u8 = 24;

/// An RGBA8 picture that draws nothing at the survey's opacity threshold
/// (no texel with alpha over half and colour) but whose lit texels are
/// translucent throughout (Sanctuary's, 05a's, 05b's and Desolation's
/// `ring_cloudy`: the most alpha any texel has is 126 of 255): the same
/// picture with its alpha rescaled so its most opaque lit texel is opaque,
/// for [`drawn_directions`] and [`picture_stats`] to read where it is drawn.
/// The authored alpha is for display and stays with the picture; this copy
/// is the survey's. `None` for a picture that draws as it is, holds no lit
/// texel, or whose lit texels are all under [`RELATIVE_ALPHA_FLOOR`].
pub fn alpha_relative(rgba: &[u8]) -> Option<Vec<u8>> {
    let lit = |p: &[u8]| p[..3].iter().any(|&c| c > 10);
    if draws_as_is(rgba) {
        return None;
    }
    let peak = rgba.chunks_exact(4).filter(|p| lit(p)).map(|p| p[3]).max().unwrap_or(0);
    if peak < RELATIVE_ALPHA_FLOOR {
        return None;
    }
    let k = 255.0 / f32::from(peak);
    Some(
        rgba.chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2], (f32::from(p[3]) * k).round().min(255.0) as u8])
            .collect(),
    )
}

/// The words a part's shader name (its last path segment) is read by.
const RING_WORDS: [&str; 2] = ["ring", "halo_arc"];
/// A part named for broken debris is no body of any kind (Burial Mounds'
/// `ring_shard` is a fragment spanning 191 degrees, never an arch to fill
/// round the world).
const FRAGMENT_WORDS: [&str; 3] = ["shard", "debris", "fragment"];
/// A sphere part named for weather is a cloud layer, not a body (Burial
/// Mounds' `moon_clouds` samples a tiled cloud and would read as a 61 degree
/// moon).
const WEATHER_WORDS: [&str; 1] = ["cloud"];
/// A ring round the sun or a glow is no Halo: H3 Narrows' (chill), Isolation's,
/// Valhalla's (riverworld) and Construct's `sun_ring` is the sun's halo.
const NOT_RING_WORDS: [&str; 5] = ["sun", "glow", "flare", "corona", "lens"];
const PLANET_WORDS: [&str; 7] = ["planet", "gasgiant", "gas_giant", "substance", "threshold", "earth", "jupiter"];
const MOON_WORDS: [&str; 3] = ["moon", "luna", "basis"];

fn leaf(shader: &str) -> String {
    shader.rsplit(['\\', '/']).next().unwrap_or(shader).to_ascii_lowercase()
}

/// What a part's shader name (its last path segment) reads as: a ring
/// (named for one, and not for the sun or a glow), a planet (planet, earth,
/// gas giant and the like), a moon (moon, luna), or none. The survey
/// ([`bodies_from_survey`]) and the renderer's paint of a body
/// (`native_render::sky_paint`) read a part by the same words; the survey
/// also asks a ring to be shaped as one ([`ring_shaped`]).
pub fn part_kind(shader: &str) -> Option<BodyKind> {
    let l = leaf(shader);
    let has = |words: &[&str]| words.iter().any(|w| l.contains(w));
    if has(&FRAGMENT_WORDS) {
        return None;
    }
    if has(&RING_WORDS) && !has(&NOT_RING_WORDS) {
        Some(BodyKind::Ring)
    } else if has(&WEATHER_WORDS) {
        None
    } else if has(&PLANET_WORDS) {
        Some(BodyKind::Planet)
    } else if has(&MOON_WORDS) {
        Some(BodyKind::Moon)
    } else {
        None
    }
}

/// Whether part `p` is shaped as a Halo ring's painted arch: a long thin
/// band along a great circle through the eye (the ring's centre line and
/// the eye lie in one plane). Its drawn texels (else its vertices) span
/// at least [`RING_SPAN_DEGREES`] round that plane and stand off it by at
/// most [`RING_THIN`] of that span (all but the farthest 5 percent). A
/// ring round the sun is a small circle: as thick off any plane through
/// the eye as half its span.
pub fn ring_shaped(p: &SurveyPart) -> bool {
    let ds = if p.drawn.len() >= 16 { &p.drawn } else { &p.directions };
    if ds.len() < 3 {
        return false;
    }
    let a = plane_axis(ds);
    let e1 = unit(if a[2].abs() < 0.9 { cross([0.0, 0.0, 1.0], a) } else { cross([1.0, 0.0, 0.0], a) });
    let e2 = cross(a, e1);
    let mut round: Vec<f32> = ds.iter().map(|d| dot(*d, e2).atan2(dot(*d, e1))).collect();
    round.sort_by(f32::total_cmp);
    let widest_gap = round.windows(2).map(|w| w[1] - w[0]).fold(std::f32::consts::TAU - (round[round.len() - 1] - round[0]), f32::max);
    let span = std::f32::consts::TAU - widest_gap;
    let mut off: Vec<f32> = ds.iter().map(|d| dot(*d, a).clamp(-1.0, 1.0).asin().abs()).collect();
    off.sort_by(f32::total_cmp);
    let thick = off[((off.len() - 1) as f32 * 0.95) as usize];
    if span < RING_SPAN_DEGREES.to_radians() {
        return false;
    }
    if thick <= RING_THIN * span {
        return true;
    }
    // A short arch seen low is wider off its plane for its span (a band of
    // constant width shows `atan(w / 4 sin e)` either side near the horizon):
    // Lockout's `ring_dusk` spans 73.5 degrees and stands 32.6 off its plane.
    // It is still an open arc: a short span, never the closed small circle a
    // halo round the sun makes.
    span <= RING_SHORT_SPAN_DEGREES.to_radians() && thick <= RING_SHORT_THIN * span && !round_a_point(ds)
}

/// The least span of a painted ring's arch round its plane, degrees.
pub const RING_SPAN_DEGREES: f32 = 40.0;
/// The most a painted ring's arch stands off its plane, of its span.
pub const RING_THIN: f32 = 1.0 / 6.0;
/// The most a short arch's span is, degrees, for [`RING_SHORT_THIN`].
pub const RING_SHORT_SPAN_DEGREES: f32 = 120.0;
/// The most a short arch ([`RING_SHORT_SPAN_DEGREES`]) stands off its plane,
/// of its span.
pub const RING_SHORT_THIN: f32 = 0.5;

/// Whether directions `ds` lie round a point and leave it empty: a ring
/// drawn round the sun (a small circle) is hollow, with all but its nearest
/// tenth at least 60 percent as far from its middle as its farthest tenth;
/// an arc of art is filled across its middle.
fn round_a_point(ds: &[[f32; 3]]) -> bool {
    let c = unit(ds.iter().fold([0.0f32; 3], |s, d| [s[0] + d[0], s[1] + d[1], s[2] + d[2]]));
    let mut off: Vec<f32> = ds.iter().map(|d| dot(*d, c).clamp(-1.0, 1.0).acos()).collect();
    off.sort_by(f32::total_cmp);
    let at = |q: f32| off[((off.len() - 1) as f32 * q) as usize];
    at(0.9) > 1e-4 && at(0.1) >= 0.6 * at(0.9)
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// Part `p` as a body of `kind`, placed where its picture is drawn: a ring
/// by its painted arch, else a sphere by its painted disc. What
/// [`bodies_from_survey`] makes of the part.
pub fn part_body(p: &SurveyPart, kind: BodyKind) -> Body {
    if kind == BodyKind::Ring {
        return ring_of(p);
    }
    let (c, r) = disc_of(p);
    let (yaw, pitch) = yaw_pitch(c);
    let radius_km = if kind == BodyKind::Planet { PLANET_RADIUS_KM } else { MOON_RADIUS_KM };
    Body {
        kind,
        yaw,
        pitch,
        size: r.to_degrees().clamp(0.05, 60.0),
        radius_km,
        tilt: 0.0,
        colour: p.colour.map(|c| c.clamp(0.0, 1.0)),
        source: Some(p.shader.clone()),
    }
}

/// The level's own bodies, read from its sky model's parts: the ring (the
/// largest part named for one, [`part_kind`], and shaped as one,
/// [`ring_shaped`]), then the spheres by their names: the largest part
/// named for a planet is the planet and the largest named for a moon the
/// moon. Only where names leave a kind empty does size decide: two parts
/// named for moons and none for a planet (Coagulation's `coag_moon` is
/// Substance), the larger is the planet; two named for planets and none
/// for a moon, the smaller is the moon. A lone moon stays a moon. Nothing
/// invented and nothing past one of each. With the parts' names said in
/// the second list for what was read and what was left.
pub fn bodies_from_survey(parts: &[SurveyPart]) -> (Vec<Body>, Vec<String>) {
    let mut said = Vec::new();
    let mut bodies = Vec::new();
    let mut rings: Vec<&SurveyPart> = Vec::new();
    for p in parts.iter().filter(|p| part_kind(&p.shader) == Some(BodyKind::Ring) && p.directions.len() >= 3) {
        if ring_shaped(p) {
            rings.push(p);
        } else {
            said.push(format!("left {}: named for a ring but not a long thin band arc across the sky", leaf(&p.shader)));
        }
    }
    if let Some(p) = rings.iter().max_by_key(|p| p.directions.len()) {
        bodies.push(part_body(p, BodyKind::Ring));
        said.push(format!("ring from {}", leaf(&p.shader)));
    }
    // By kind as named, the largest first.
    let named = |kind: BodyKind| {
        let mut v: Vec<(&SurveyPart, f32)> =
            parts.iter().filter(|p| !p.directions.is_empty() && part_kind(&p.shader) == Some(kind)).map(|p| (p, disc_of(p).1)).collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        v
    };
    let (mut planets, mut moons) = (named(BodyKind::Planet), named(BodyKind::Moon));
    if planets.is_empty() && moons.len() >= 2 {
        planets.push(moons.remove(0));
    } else if moons.is_empty() && planets.len() >= 2 {
        moons.push(planets.remove(1));
    }
    for (kind, list) in [(BodyKind::Planet, &planets), (BodyKind::Moon, &moons)] {
        for (i, (p, _)) in list.iter().enumerate() {
            if i > 0 {
                said.push(format!("left {}: a sky has one planet and one moon", leaf(&p.shader)));
                continue;
            }
            bodies.push(part_body(p, kind));
            said.push(format!("{} from {}", kind.name(), leaf(&p.shader)));
        }
    }
    (bodies, said)
}

fn yaw_pitch(d: [f32; 3]) -> (f32, f32) {
    let (y, p) = crate::sun::yaw_pitch(d);
    (y.to_degrees(), p.to_degrees())
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = dot(v, v).sqrt();
    if l > 1e-9 { v.map(|c| c / l) } else { [0.0, 0.0, 1.0] }
}

/// A painted sphere's centre and angular radius (radians). From where its
/// picture is drawn ([`SurveyPart::drawn`]) when known: the drawn texels'
/// mean direction and the angle that holds all but the farthest 1 percent
/// (a stray texel of glow does not grow the body). Else from its vertices:
/// their mean direction and the farthest vertex's angle; a painted quad
/// (eight vertices at most) is a square whose corners stand `sqrt 2` half-
/// sides out, the body the disc of the picture's coverage inside it.
pub(crate) fn disc_of(p: &SurveyPart) -> ([f32; 3], f32) {
    if p.drawn.len() >= 16 {
        if let Some(limb) = limb_disc(&p.drawn) {
            return limb;
        }
        let sum = p.drawn.iter().fold([0.0f32; 3], |s, d| [s[0] + d[0], s[1] + d[1], s[2] + d[2]]);
        let c = unit(sum);
        let mut off: Vec<f32> = p.drawn.iter().map(|d| dot(*d, c).clamp(-1.0, 1.0).acos()).collect();
        off.sort_by(f32::total_cmp);
        let r = off[((off.len() - 1) as f32 * 0.99) as usize];
        return (c, r.max(0.05f32.to_radians()));
    }
    let sum = p.directions.iter().fold([0.0f32; 3], |s, d| [s[0] + d[0], s[1] + d[1], s[2] + d[2]]);
    let c = unit(sum);
    let far = p.directions.iter().map(|d| dot(*d, c).clamp(-1.0, 1.0).acos()).fold(0.0f32, f32::max);
    let r = if p.directions.len() <= 8 {
        let half_side = far / std::f32::consts::SQRT_2;
        half_side * (4.0 * p.coverage.clamp(0.05, 1.0) / std::f32::consts::PI).sqrt().min(std::f32::consts::SQRT_2)
    } else {
        far * p.coverage.clamp(0.25, 1.0).sqrt()
    };
    (c, r.max(0.05f32.to_radians()))
}

/// The disc a set of drawn directions is part of, from its outer limb alone:
/// the circle through the convex hull's vertices, which for a half-lit or
/// crescent picture are the lit side's limb and the two tips and never the
/// terminator (a concave or straight inner edge lies inside or on the hull's
/// chord). The centroid of the lit texels sits off the disc's middle (about
/// 0.42 radii for a half-lit disc) and its farthest-1-percent radius is
/// biased the same way; the limb fit is not. `None` when the arc is too
/// short to fit (under 90 degrees round the fitted middle), the disc is too
/// large for the tangent plane (a body past 35 degrees from its mean) or the
/// fit is not a disc the drawn texels fit in; [`disc_of`] then reads the
/// centroid. Returns the middle direction and the angular radius, radians.
fn limb_disc(ds: &[[f32; 3]]) -> Option<([f32; 3], f32)> {
    let c0 = unit(ds.iter().fold([0.0f32; 3], |s, d| [s[0] + d[0], s[1] + d[1], s[2] + d[2]]));
    let e1 = unit(if c0[2].abs() < 0.9 { cross([0.0, 0.0, 1.0], c0) } else { cross([1.0, 0.0, 0.0], c0) });
    let e2 = cross(c0, e1);
    let mut far = 0.0f32;
    let mut pts: Vec<[f64; 2]> = Vec::with_capacity(ds.len());
    for d in ds {
        let z = dot(*d, c0);
        far = far.max(z.clamp(-1.0, 1.0).acos());
        if z <= 0.05 {
            return None;
        }
        pts.push([f64::from(dot(*d, e1) / z), f64::from(dot(*d, e2) / z)]);
    }
    if far > 35f32.to_radians() {
        return None;
    }
    let hull = convex_hull(&mut pts);
    if hull.len() < 5 {
        return None;
    }
    // Kasa's fit: x^2 + y^2 + D x + E y + F = 0 in least squares.
    let (mut sx, mut sy, mut sxx, mut syy, mut sxy) = (0.0f64, 0.0, 0.0, 0.0, 0.0);
    let (mut sxz, mut syz, mut sz) = (0.0f64, 0.0, 0.0);
    for &[x, y] in &hull {
        let z = x * x + y * y;
        sx += x;
        sy += y;
        sxx += x * x;
        syy += y * y;
        sxy += x * y;
        sxz += x * z;
        syz += y * z;
        sz += z;
    }
    let n = hull.len() as f64;
    // Normal equations of [x y 1] [D E F]^T = -z.
    let m = [[sxx, sxy, sx], [sxy, syy, sy], [sx, sy, n]];
    let rhs = [-sxz, -syz, -sz];
    let det3 = |a: [[f64; 3]; 3]| {
        a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1]) - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
            + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0])
    };
    let det = det3(m);
    if det.abs() < 1e-18 {
        return None;
    }
    let col = |k: usize| {
        let mut a = m;
        for r in 0..3 {
            a[r][k] = rhs[r];
        }
        det3(a) / det
    };
    let (d, e, f) = (col(0), col(1), col(2));
    let (cx, cy) = (-d / 2.0, -e / 2.0);
    let r2 = cx * cx + cy * cy - f;
    if !(r2 > 0.0) {
        return None;
    }
    // At least 90 degrees of the limb must be there to fit: the hull's
    // vertices' largest gap about the fitted middle is under 270.
    let mut round: Vec<f64> = hull.iter().map(|&[x, y]| (y - cy).atan2(x - cx)).collect();
    round.sort_by(f64::total_cmp);
    let gap = round
        .windows(2)
        .map(|w| w[1] - w[0])
        .fold(std::f64::consts::TAU - (round[round.len() - 1] - round[0]), f64::max);
    if gap > 1.5 * std::f64::consts::PI {
        return None;
    }
    let centre = unit([0, 1, 2].map(|k| c0[k] + e1[k] * cx as f32 + e2[k] * cy as f32));
    let radius = hull
        .iter()
        .map(|&[x, y]| {
            let v = unit([0, 1, 2].map(|k| c0[k] + e1[k] * x as f32 + e2[k] * y as f32));
            dot(v, centre).clamp(-1.0, 1.0).acos()
        })
        .sum::<f32>()
        / hull.len() as f32;
    // The fit holds the drawn texels: all but the farthest percent are
    // inside it, with a little margin for the grid's stair steps.
    let mut off: Vec<f32> = ds.iter().map(|d| dot(*d, centre).clamp(-1.0, 1.0).acos()).collect();
    off.sort_by(f32::total_cmp);
    if off[((off.len() - 1) as f32 * 0.99) as usize] > radius * 1.15 || radius < 1e-4 {
        return None;
    }
    Some((centre, radius.max(0.05f32.to_radians())))
}

/// The convex hull of `pts` (Andrew's monotone chain), counter-clockwise,
/// without collinear vertices.
fn convex_hull(pts: &mut Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    pts.dedup();
    if pts.len() < 3 {
        return pts.clone();
    }
    let cross2 = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let chain = |iter: &mut dyn Iterator<Item = [f64; 2]>| {
        let mut out: Vec<[f64; 2]> = Vec::new();
        for p in iter {
            // Turns under a milliradian are collinear: the f32 directions'
            // noise must not make a straight terminator's texels corners.
            while out.len() >= 2 && {
                let (o, a) = (out[out.len() - 2], out[out.len() - 1]);
                let span = ((a[0] - o[0]).hypot(a[1] - o[1])) * ((p[0] - o[0]).hypot(p[1] - o[1]));
                cross2(o, a, p) <= 1e-3 * span
            } {
                out.pop();
            }
            out.push(p);
        }
        out.pop();
        out
    };
    let mut hull = chain(&mut pts.iter().copied());
    hull.extend(chain(&mut pts.iter().rev().copied()));
    hull
}

/// A painted ring arch as a body: the spin axis is the normal of the plane
/// through the eye its vertices lie closest to (the least eigenvector of
/// their directions' second moment), and the band's width overhead its
/// vertices' spread off that plane high in the sky.
fn ring_of(p: &SurveyPart) -> Body {
    if p.drawn.len() >= 64 {
        return ring_of_drawn(p);
    }
    let a = plane_axis(&p.directions);
    let high: Vec<f32> = p
        .directions
        .iter()
        .filter(|d| {
            let along = dot(**d, a);
            let in_plane = unit([d[0] - along * a[0], d[1] - along * a[1], d[2] - along * a[2]]);
            in_plane[2] > 0.7
        })
        .map(|d| dot(*d, a).clamp(-1.0, 1.0).asin().abs())
        .collect();
    let spread = if high.is_empty() {
        p.directions.iter().map(|d| dot(*d, a).clamp(-1.0, 1.0).asin().abs()).fold(0.0f32, f32::max)
    } else {
        high.iter().copied().fold(0.0f32, f32::max)
    };
    let (yaw, _) = yaw_pitch([a[0], a[1], 0.0]);
    let tilt = a[2].clamp(-1.0, 1.0).asin().to_degrees();
    Body {
        kind: BodyKind::Ring,
        yaw,
        pitch: 0.0,
        size: (2.0 * spread).to_degrees().clamp(0.05, 30.0),
        radius_km: RING_KM,
        tilt: tilt.clamp(-60.0, 60.0),
        colour: p.colour.map(|c| c.clamp(0.0, 1.0)),
        source: Some(p.shader.clone()),
    }
}

/// The spin axis of directions `ds` lying near a plane through the eye:
/// the least eigenvector of their second moment, upward. Found by power
/// iteration on the moment's adjugate, whose largest eigenvector is the
/// moment's least and whose convergence goes as the least eigenvalue over
/// the next (a thin arc's: fast). Iterating on `trace I - M` instead goes
/// as the ratio of the two largest of that, near 1 for an arc of a few
/// tens of degrees, and left the plane a fraction of a degree off, which
/// tilts a fitted ring off its painted band away from the zenith.
fn plane_axis(ds: &[[f32; 3]]) -> [f32; 3] {
    let mut m = [[0.0f64; 3]; 3];
    for d in ds {
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += f64::from(d[i]) * f64::from(d[j]);
            }
        }
    }
    let n = ds.len().max(1) as f64;
    let m = m.map(|r| r.map(|v| v / n));
    // adj(M)[i][j] = cofactor of M[j][i]; M is symmetric.
    let c = |i: usize, j: usize| {
        let (r0, r1) = ((i + 1) % 3, (i + 2) % 3);
        let (c0, c1) = ((j + 1) % 3, (j + 2) % 3);
        m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0]
    };
    let adj = [[c(0, 0), c(1, 0), c(2, 0)], [c(0, 1), c(1, 1), c(2, 1)], [c(0, 2), c(1, 2), c(2, 2)]];
    let mut a = [0.3f64, 0.5, 0.1];
    for _ in 0..64 {
        let v = [0, 1, 2].map(|i| adj[i][0] * a[0] + adj[i][1] * a[1] + adj[i][2] * a[2]);
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if !(l > 1e-300) {
            break;
        }
        a = v.map(|x| x / l);
    }
    let a = unit(a.map(|x| x as f32));
    if a[2] < 0.0 { a.map(|c| -c) } else { a }
}

/// The ring from where its picture is drawn: the spin axis is the drawn
/// texels' plane, and the width is the one the painted band shows at every
/// height. The width is the Width dial's default only: the median is one
/// number for the whole arch and no longer the band's shape. The band's
/// edges are the half-angle law at this width blended, over ten degrees of
/// arc, into the width the art measures along the ring's own coordinates
/// inside its solid run (`native_render::sky_ring`), so the strip's
/// per-column measure, not this median, shapes the band where the art is. A band of width `w` (over the radius) seen from its floor is
/// `atan(w / (4 sin e))` either side of its plane at in-plane elevation
/// `e`; each 2 degree step of `e` from 8 to 88 degrees that the art covers
/// gives `w = 4 sin e tan h` from its widest drawn texel `h`, and the
/// median of the steps is the ring's, so the 3D band lies on the painted
/// one from the horizon to the zenith.
fn ring_of_drawn(p: &SurveyPart) -> Body {
    let a = plane_axis(&p.drawn);
    let mut widest = [0.0f32; 45];
    let mut seen = [false; 45];
    for d in &p.drawn {
        let along = dot(*d, a);
        let flat = unit([d[0] - along * a[0], d[1] - along * a[1], d[2] - along * a[2]]);
        let e = flat[2].clamp(-1.0, 1.0).asin().to_degrees();
        if !(8.0..88.0).contains(&e) {
            continue;
        }
        let bin = ((e - 8.0) / 2.0) as usize;
        widest[bin] = widest[bin].max(along.clamp(-1.0, 1.0).asin().abs());
        seen[bin] = true;
    }
    let mut ws: Vec<f32> = (0..40)
        .filter(|&i| seen[i])
        .map(|i| {
            let e = (8.0 + 2.0 * i as f32 + 1.0).to_radians();
            4.0 * e.sin() * widest[i].tan()
        })
        .collect();
    ws.sort_by(f32::total_cmp);
    let w = if ws.is_empty() { RING_WIDTH } else { ws[ws.len() / 2] };
    let (yaw, _) = yaw_pitch([a[0], a[1], 0.0]);
    let tilt = a[2].clamp(-1.0, 1.0).asin().to_degrees();
    Body {
        kind: BodyKind::Ring,
        yaw,
        pitch: 0.0,
        size: (2.0 * (w / 4.0).atan()).to_degrees().clamp(0.05, 30.0),
        radius_km: RING_KM,
        tilt: tilt.clamp(-60.0, 60.0),
        colour: p.colour.map(|c| c.clamp(0.0, 1.0)),
        source: Some(p.shader.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(yaw: f32, pitch: f32) -> [f32; 3] {
        let (y, p) = (yaw.to_radians(), pitch.to_radians());
        [p.cos() * y.cos(), p.cos() * y.sin(), p.sin()]
    }

    /// A painted quad of half-side `h` degrees about `c`.
    fn quad(shader: &str, yaw: f32, pitch: f32, h: f32, coverage: f32, colour: [f32; 3]) -> SurveyPart {
        let directions = [(-h, -h), (h, -h), (h, h), (-h, h)].map(|(a, b)| dir(yaw + a / pitch.to_radians().cos(), pitch + b)).to_vec();
        SurveyPart { shader: shader.into(), directions, colour, coverage, drawn: Vec::new(), bitmap: None }
    }

    /// An arch about the axis at `yaw`, `w` degrees wide overhead.
    fn arch(yaw: f32, w: f32) -> SurveyPart {
        let a = dir(yaw, 0.0);
        let side = dir(yaw + 90.0, 0.0);
        let mut directions = Vec::new();
        for i in 0..=36 {
            let e = (i as f32 * 5.0).to_radians();
            let in_plane = [side[0] * e.cos(), side[1] * e.cos(), e.sin()];
            for s in [-1.0, 1.0] {
                let off = (s * w / 2.0).to_radians();
                directions.push(unit([0, 1, 2].map(|k| in_plane[k] * off.cos() + a[k] * off.sin())));
            }
        }
        SurveyPart { shader: r"scenarios\skies\multi\halo\coagulation\shaders\coag_ring".into(), directions, colour: [0.7, 0.75, 0.8], coverage: 0.9, drawn: Vec::new(), bitmap: None }
    }

    #[test]
    fn a_ring_level_reads_its_ring_one_planet_and_one_moon_from_its_sky() {
        let parts = vec![
            arch(30.0, 1.8),
            quad(r"x\shaders\coag_moon", 200.0, 15.0, 10.0, 0.785, [0.5, 0.55, 0.7]),
            quad(r"x\shaders\coag_moon2", 150.0, 40.0, 2.0, 0.785, [0.8, 0.8, 0.8]),
            quad(r"x\shaders\coag_moon3", 100.0, 40.0, 1.0, 0.785, [0.8, 0.8, 0.8]),
            quad(r"x\shaders\coag_cloudcover", 0.0, 30.0, 40.0, 1.0, [1.0; 3]),
        ];
        let (bodies, said) = bodies_from_survey(&parts);
        let kinds: Vec<BodyKind> = bodies.iter().map(|b| b.kind).collect();
        assert_eq!(kinds, [BodyKind::Ring, BodyKind::Planet, BodyKind::Moon], "{said:?}");
        check(&bodies).unwrap();
        let ring = &bodies[0];
        let yaw = ring.yaw.rem_euclid(180.0);
        assert!((yaw - 30.0).abs() < 1.0, "the spin axis: {}", ring.yaw);
        assert!(ring.tilt.abs() < 1.0);
        assert!((ring.size - 1.8).abs() < 0.2, "the band overhead: {}", ring.size);
        let planet = &bodies[1];
        assert!((planet.yaw.rem_euclid(360.0) - 200.0).abs() < 0.5 && (planet.pitch - 15.0).abs() < 0.5, "{planet:?}");
        // A disc filling pi/4 of its quad is the quad's inscribed circle.
        assert!((planet.size - 10.0).abs() < 0.6, "{}", planet.size);
        assert_eq!(planet.colour, [0.5, 0.55, 0.7]);
        assert_eq!(bodies[2].source.as_deref(), Some(r"x\shaders\coag_moon2"));
        assert!(said.iter().any(|s| s.contains("coag_moon3")), "the third sphere is left: {said:?}");
    }

    /// A ring painted as Coagulation's is: its art cut out in alpha on a
    /// card twice as wide as the band. The body is read from the art (the
    /// drawn texels), so the 3D band lies on the painted one, not on the
    /// card; a sphere's size likewise comes from its disc, not its quad.
    #[test]
    fn the_bodies_are_read_from_where_the_picture_is_drawn_not_from_the_card() {
        let w = RING_WIDTH * 2.0;
        let axis = dir(30.0, 0.0);
        let side = dir(120.0, 0.0);
        // At in-plane elevation e, the point `off` band-widths off the plane.
        let at = |e: f32, off: f32| {
            let e = e.to_radians();
            let flat = [side[0] * e.cos(), side[1] * e.cos(), e.sin()];
            let h = (off * w / (4.0 * e.sin())).atan();
            unit([0, 1, 2].map(|k| flat[k] * h.cos() + axis[k] * h.sin()))
        };
        let mut corners = Vec::new();
        for i in 0..40 {
            let (e0, e1) = (8.0 + 2.0 * i as f32, 10.0 + 2.0 * i as f32);
            // The card spans twice the band: v 0..1 across, art in v 0.25..0.75.
            let q = [(at(e0, -1.0), [0.0, 0.0]), (at(e0, 1.0), [0.0, 1.0]), (at(e1, 1.0), [1.0, 1.0]), (at(e1, -1.0), [1.0, 0.0])];
            corners.extend([q[0], q[1], q[2], q[0], q[2], q[3]]);
        }
        // 4 x 8 texels, rows down from v = 0: rows 2 to 5 drawn.
        let rgba: Vec<u8> = (0..8).flat_map(|row| [if (2..6).contains(&row) { [90u8, 110, 200, 255] } else { [255, 255, 255, 0] }; 4]).flatten().collect();
        let drawn = drawn_directions(&corners, &rgba, 4, 8);
        let card = SurveyPart { shader: r"x\shaders\coag_ring".into(), directions: corners.iter().map(|c| c.0).collect(), colour: [0.3; 3], coverage: 0.5, drawn, bitmap: None };
        let (bodies, _) = bodies_from_survey(std::slice::from_ref(&card));
        let ring = &bodies[0];
        assert!((ring.yaw.rem_euclid(180.0) - 30.0).abs() < 1.0 && ring.tilt.abs() < 1.0, "the spin axis: {ring:?}");
        let half = 2.0 * (RING_WIDTH / 4.0).atan().to_degrees();
        assert!((ring.size - half).abs() < 0.1 * half, "the band's drawn width overhead {half}, not the card's: {}", ring.size);
        let (from_card, _) = bodies_from_survey(&[SurveyPart { drawn: Vec::new(), ..card }]);
        assert!(from_card[0].size > 1.6 * half, "the card alone reads twice as wide: {}", from_card[0].size);
    }

    /// A small circle round the sun of the same name (H3's `sun_ring`).
    fn sun_ring(shader: &str) -> SurveyPart {
        let s = dir(40.0, 30.0);
        let (u, v) = (unit(cross([0.0, 0.0, 1.0], s)), unit(cross(s, unit(cross([0.0, 0.0, 1.0], s)))));
        let rho = 22f32.to_radians();
        let directions = (0..72)
            .map(|k| {
                let a = k as f32 * 5f32.to_radians();
                unit([0, 1, 2].map(|i| s[i] * rho.cos() + (u[i] * a.cos() + v[i] * a.sin()) * rho.sin()))
            })
            .collect();
        SurveyPart { shader: shader.into(), directions, colour: [1.0; 3], coverage: 0.3, drawn: Vec::new(), bitmap: None }
    }

    /// A ring round the sun is no Halo: not by its name, and not by its
    /// shape when its name reads as a ring; a painted arch is one.
    #[test]
    fn a_ring_round_the_sun_is_no_halo() {
        for name in [r"halo3\levels\multi\chill\sky\shaders\sun_ring", r"x\shaders\ring_glow", r"x\shaders\ring_flare"] {
            assert_eq!(part_kind(name), None, "{name}");
        }
        assert!(!ring_shaped(&sun_ring(r"x\shaders\halo_ring")), "a small circle is not an arch");
        let (bodies, said) = bodies_from_survey(&[sun_ring(r"x\shaders\halo_ring")]);
        assert!(bodies.is_empty(), "{said:?}");
        assert!(said.iter().any(|s| s.contains("not a long thin band arc")), "{said:?}");
        assert!(ring_shaped(&arch(30.0, 1.8)), "the painted arch is");
    }

    /// A sphere is a planet or a moon by its name; size decides only where
    /// names leave a kind empty.
    #[test]
    fn spheres_are_named_planet_or_moon() {
        assert_eq!(part_kind(r"scenarios\skies\multi\zanzibar\shaders\moon"), Some(BodyKind::Moon));
        assert_eq!(part_kind(r"x\shaders\luna_far"), Some(BodyKind::Moon));
        assert_eq!(part_kind(r"x\shaders\earth_matte"), Some(BodyKind::Planet));
        assert_eq!(part_kind(r"x\shaders\planetoid@none"), Some(BodyKind::Planet));
        // Zanzibar's: Earth's moon alone, large in the sky, is a moon.
        let (bodies, said) = bodies_from_survey(&[quad(r"x\shaders\moon", 21.0, 63.0, 12.0, 0.785, [0.8; 3])]);
        assert_eq!(bodies.iter().map(|b| b.kind).collect::<Vec<_>>(), [BodyKind::Moon], "{said:?}");
        // The space station's: earth and moon by name, whatever their size.
        let (bodies, _) = bodies_from_survey(&[
            quad(r"x\shaders\earth_matte", 300.0, -45.0, 2.0, 0.785, [0.3, 0.4, 0.8]),
            quad(r"x\shaders\moon_matte", 151.0, 21.0, 6.0, 0.785, [0.8; 3]),
        ]);
        let kinds: Vec<_> = bodies.iter().map(|b| (b.kind, b.source.clone().unwrap())).collect();
        assert_eq!(kinds, [(BodyKind::Planet, r"x\shaders\earth_matte".into()), (BodyKind::Moon, r"x\shaders\moon_matte".into())]);
        // Snowbound's: two named planets, the smaller the moon.
        let (bodies, _) = bodies_from_survey(&[
            quad(r"x\shaders\planet_horizon@none", 44.0, 5.0, 3.0, 0.785, [0.8; 3]),
            quad(r"x\shaders\planet_huge@none", 103.0, 31.0, 15.0, 0.785, [0.8; 3]),
        ]);
        assert_eq!(bodies.iter().map(|b| b.kind).collect::<Vec<_>>(), [BodyKind::Planet, BodyKind::Moon]);
        assert_eq!(bodies[0].source.as_deref(), Some(r"x\shaders\planet_huge@none"));
    }

    #[test]
    fn a_sky_with_no_named_parts_has_no_bodies() {
        let (bodies, _) = bodies_from_survey(&[quad("x\\clouds", 0.0, 20.0, 30.0, 1.0, [1.0; 3])]);
        assert!(bodies.is_empty(), "nothing invented");
    }

    #[test]
    fn bodies_round_trip_and_refuse_out_of_range() {
        let b = vec![Body::of(BodyKind::Ring), Body { yaw: 120.0, source: Some("s".into()), ..Body::of(BodyKind::Planet) }];
        assert_eq!(from_json(&json(&b)).unwrap(), b);
        assert!((Body::of(BodyKind::Ring).ring_width() - RING_WIDTH).abs() < 1e-4);
        let mut p = Body::of(BodyKind::Planet);
        assert!(p.edit(&json!({"size": 90})).is_err());
        assert!(p.edit(&json!({"wobble": 1})).is_err());
        p.edit(&json!({"size": 12, "pitch": 4})).unwrap();
        assert_eq!((p.size, p.pitch), (12.0, 4.0));
        assert!(check(&[Body::of(BodyKind::Moon), Body::of(BodyKind::Moon)]).is_err(), "one moon");
    }

    #[test]
    fn the_model_is_to_scale_and_a_body_looks_as_large_at_any_true_size() {
        // Installation 05: 10,000 km across, 318 km wide, 1.82 degrees
        // overhead.
        assert_eq!((2.0 * RING_KM, RING_WIDTH_KM), (10_000.0, 318.0));
        let ring = Body::of(BodyKind::Ring);
        assert!((ring.size - 1.822).abs() < 0.01, "{}", ring.size);
        assert_eq!(ring.distance_km(), RING_KM);
        // Coelest at 2.4 AU: 0.111 degrees across its radius.
        assert!((sun_disc_degrees() - 0.111).abs() < 1e-3, "{}", sun_disc_degrees());
        // A sphere's distance from its painted size: Substance at 8 degrees
        // is 297,300 km off; the moon, Ganymede's radius at 1.5 degrees, a
        // hundred thousand.
        let planet = Body::of(BodyKind::Planet);
        assert!((planet.distance_km() - 297_290.0).abs() < 500.0, "{}", planet.distance_km());
        // The ring's orbit there: 49.7 hours round an ice giant of
        // Neptune's density.
        let period = orbit_period_hours(PLANET_RADIUS_KM.into(), planet.distance_km().into());
        assert!((period - 49.7).abs() < 0.2, "{period}");
        let moon = Body::of(BodyKind::Moon);
        assert!((moon.distance_km() - 100_600.0).abs() < 500.0, "{}", moon.distance_km());
        // Far past the ring either way: no body inside the installation.
        assert!(moon.distance_km() > 10.0 * RING_KM);
        // Moving it out keeps its look: the true radius grows instead.
        let mut p = planet.clone();
        p.edit(&json!({"distance_km": 2.0 * planet.distance_km()})).unwrap();
        assert_eq!(p.size, planet.size);
        assert!((p.radius_km / planet.radius_km - 2.0).abs() < 1e-3, "{}", p.radius_km);
        // A saved body with a radius keeps it, and its distance is derived;
        // one saved with only a distance takes the radius that distance means.
        let mut saved = json!({"kind": "planet", "yaw": 10, "pitch": 5, "size": 8, "distance_km": 400_000, "radius_km": PLANET_RADIUS_KM, "tilt": 0, "colour": [0.5, 0.5, 0.5]});
        assert_eq!(Body::from_json(&saved).unwrap().radius_km, PLANET_RADIUS_KM);
        saved.as_object_mut().unwrap().remove("radius_km");
        let far = Body::from_json(&saved).unwrap();
        assert!((far.distance_km() - 400_000.0).abs() < 50.0, "{}", far.distance_km());
    }

    /// A sphere's distance bar runs over what its radius limits allow at its
    /// size, and a moon moved out never becomes the larger sphere.
    #[test]
    fn distance_bounds_follow_the_radius_limits_and_keep_the_roles() {
        let moon = Body::of(BodyKind::Moon);
        let (lo, hi) = moon.ranges().1;
        let s = moon.size.to_radians().sin();
        assert!((lo * s - 1.0).abs() < 1e-3 && (hi * s - 1_000_000.0).abs() < 1.0, "{lo} {hi}");
        let planet = Body::of(BodyKind::Planet);
        let sky = [planet.clone(), moon.clone()];
        let (_, cap) = distance_range(&sky, 1);
        let mut far = moon.clone();
        far.edit(&json!({"distance_km": cap})).unwrap();
        assert!(far.radius_km < planet.radius_km);
        assert!(check(&[planet.clone(), far]).is_ok());
        let mut over = moon.clone();
        over.edit(&json!({"distance_km": 2_000_000.0})).unwrap();
        assert!(over.radius_km > planet.radius_km, "{}", over.radius_km);
        assert!(check(&[planet.clone(), over]).unwrap_err().contains("larger sphere is the planet"));
        let mut equal = moon.clone();
        equal.radius_km = planet.radius_km;
        assert!(check(&[planet.clone(), equal]).is_err(), "equal radii are refused");
        let (floor, _) = distance_range(&sky, 0);
        assert!(floor >= moon.radius_km / planet.size.to_radians().sin());
        assert!(check(&[Body::of(BodyKind::Ring), moon]).is_ok(), "a ring with only a moon is fine");
    }

    /// Sanctuary's ring is the part `ring_afternoon`: a ring named by a
    /// suffix after `ring_` reads as a ring, and its survey makes the body.
    #[test]
    fn a_ring_named_ring_and_a_suffix_is_read_as_a_ring() {
        let afternoon = r"scenarios\skies\solo\deltatemple\shaders\ring_afternoon";
        assert_eq!(part_kind(afternoon), Some(BodyKind::Ring));
        for name in ["ring_morning", "ring_dusk_2", "x\\Ring_Afternoon"] {
            assert_eq!(part_kind(name), Some(BodyKind::Ring), "{name}");
        }
        for name in ["sun_ring_afternoon", "ring_glow", "afternoon"] {
            assert_eq!(part_kind(name), None, "{name}");
        }
        let part = SurveyPart { shader: afternoon.into(), ..arch(30.0, 1.8) };
        let (bodies, said) = bodies_from_survey(&[part]);
        assert_eq!(bodies.len(), 1, "{said:?}");
        assert_eq!((bodies[0].kind, bodies[0].source.as_deref()), (BodyKind::Ring, Some(afternoon)));
        assert!(said.iter().any(|s| s == "ring from ring_afternoon"), "{said:?}");
    }

    /// An additive part's bitmap holds its drawing in colour and clear alpha:
    /// the survey reads it as the brightness drawn.
    #[test]
    fn a_picture_that_draws_in_colour_alone_is_read_by_its_light() {
        // Two texels of light with alpha 0, two empty.
        let px = [200u8, 180, 100, 0, 0, 0, 0, 0, 40, 60, 80, 0, 5, 5, 5, 0];
        assert_eq!(picture_stats(&px).1, 0.0, "as it is, it draws nothing");
        let lit = alpha_from_light(&px).unwrap();
        assert_eq!(&lit[..4], &[255, 230, 128, 200], "the brightest channel is the alpha, the colour scaled to it");
        assert_eq!(lit[7], 0);
        assert_eq!(picture_stats(&lit).1, 0.25, "the 200-bright texel draws; the 80-bright one is too dim");
        // A picture that draws already, or holds no light, is left as it is.
        assert_eq!(alpha_from_light(&[255, 255, 255, 255, 0, 0, 0, 0]), None);
        assert_eq!(alpha_from_light(&[0, 0, 0, 255, 4, 4, 4, 0]), None);
    }

    #[test]
    fn a_pictures_drawn_texels_give_its_colour_and_coverage() {
        let px = [255u8, 255, 255, 255, 0, 0, 0, 255, 255, 0, 0, 0, 255, 255, 255, 255];
        let (c, f) = picture_stats(&px);
        assert_eq!(f, 0.5);
        assert!(c.iter().all(|v| (v - 1.0).abs() < 1e-5));
    }

    /// A disc of angular radius `r` degrees about `centre`, sampled on the
    /// tangent plane at 0.05 radii, keeping the samples `keep` takes
    /// (disc coordinates in radii, x right, y up).
    fn lit_disc(centre: [f32; 3], r: f32, keep: impl Fn(f32, f32) -> bool) -> Vec<[f32; 3]> {
        let e1 = unit(cross([0.0, 0.0, 1.0], centre));
        let e2 = cross(centre, e1);
        let t = r.to_radians().tan();
        let mut out = Vec::new();
        for i in -20..=20 {
            for j in -20..=20 {
                let (x, y) = (i as f32 * 0.05, j as f32 * 0.05);
                if x * x + y * y <= 1.0 && keep(x, y) {
                    out.push(unit([0, 1, 2].map(|k| centre[k] + (e1[k] * x + e2[k] * y) * t)));
                }
            }
        }
        out
    }

    fn off_by(a: [f32; 3], b: [f32; 3]) -> f32 {
        dot(unit(a), unit(b)).clamp(-1.0, 1.0).acos().to_degrees()
    }

    /// A half-lit disc's body is the disc, not its lit half: the centroid of
    /// the drawn texels is 0.42 radii off its middle, the limb is not.
    #[test]
    fn a_half_lit_disc_is_fitted_from_its_outer_limb() {
        let c = dir(100.0, 20.0);
        let drawn = lit_disc(c, 10.0, |x, _| x <= 0.0);
        let part = SurveyPart { shader: r"x\shaders\moon".into(), directions: drawn.clone(), colour: [0.8; 3], coverage: 0.4, drawn, bitmap: None };
        let (centre, radius) = disc_of(&part);
        assert!(off_by(centre, c) < 0.8, "the middle is {} degrees off", off_by(centre, c));
        assert!((radius.to_degrees() - 10.0).abs() < 0.7, "the radius {}", radius.to_degrees());
        // Through the body the survey makes: the same place and size.
        let body = part_body(&part, BodyKind::Moon);
        assert!((body.size - 10.0).abs() < 0.7, "{}", body.size);
    }

    /// A crescent (a disc minus a second disc of its own size shifted over)
    /// is fitted from its outer limb too, not from the terminator's inner
    /// edge.
    #[test]
    fn a_crescent_is_fitted_from_its_outer_limb_not_its_terminator() {
        let c = dir(250.0, -10.0);
        let drawn = lit_disc(c, 8.0, |x, y| (x - 0.55) * (x - 0.55) + y * y > 1.0);
        let part = SurveyPart { shader: r"x\shaders\moon".into(), directions: drawn.clone(), colour: [0.8; 3], coverage: 0.2, drawn, bitmap: None };
        let (centre, radius) = disc_of(&part);
        assert!(off_by(centre, c) < 0.9, "the middle is {} degrees off", off_by(centre, c));
        assert!((radius.to_degrees() - 8.0).abs() < 1.0, "the radius {}", radius.to_degrees());
    }

    /// A whole disc reads as before.
    #[test]
    fn a_whole_disc_is_fitted_where_it_is() {
        let c = dir(30.0, 50.0);
        let drawn = lit_disc(c, 6.0, |_, _| true);
        let part = SurveyPart { shader: r"x\shaders\moon".into(), directions: drawn.clone(), colour: [0.8; 3], coverage: 0.8, drawn, bitmap: None };
        let (centre, radius) = disc_of(&part);
        assert!(off_by(centre, c) < 0.3 && (radius.to_degrees() - 6.0).abs() < 0.4, "{} {}", off_by(centre, c), radius.to_degrees());
    }

    /// Burial Mounds' broken ring and its cloud layer are no bodies, by name:
    /// the shard is debris and `moon_clouds` is weather. Their neighbours
    /// by the same words stay.
    #[test]
    fn debris_and_cloud_layers_are_no_bodies() {
        assert_eq!(part_kind(r"multi\burial_mounds\shaders\ring_shard"), None);
        assert_eq!(part_kind(r"multi\burial_mounds\shaders\moon_clouds"), None);
        assert_eq!(part_kind(r"x\shaders\ring_debris"), None);
        assert_eq!(part_kind(r"x\shaders\ring_cloudy"), Some(BodyKind::Ring), "a ring's own art may be cloudy");
        assert_eq!(part_kind(r"x\shaders\moon"), Some(BodyKind::Moon));
        // And the survey leaves them out.
        let (bodies, _) = bodies_from_survey(&[quad(r"multi\burial_mounds\shaders\moon_clouds", 10.0, 40.0, 30.0, 1.0, [0.9; 3])]);
        assert!(bodies.is_empty());
    }

    /// An arc of Lockout's shape (73 degrees along its plane, standing off
    /// it by a third of its span at the farthest) is a ring; a ring drawn
    /// round the sun is still not.
    #[test]
    fn a_short_wide_arch_is_a_ring_and_a_halo_round_the_sun_is_not() {
        let plane = dir(30.0, 0.0);
        let side = dir(120.0, 0.0);
        let mut directions = Vec::new();
        for i in 0..=36 {
            let e = (10.0 + i as f32 * 73.0 / 36.0).to_radians();
            let flat = [side[0] * e.cos(), side[1] * e.cos(), e.sin()];
            for j in -8..=8 {
                let off = (j as f32 * 3.2).to_radians();
                directions.push(unit([0, 1, 2].map(|k| flat[k] * off.cos() + plane[k] * off.sin())));
            }
        }
        let lockout = SurveyPart { shader: r"multi\lockout\shaders\ring_dusk".into(), directions, colour: [0.7; 3], coverage: 0.8, drawn: Vec::new(), bitmap: None };
        assert!(!round_a_point(&lockout.directions));
        assert!(ring_shaped(&lockout), "a short wide arch is a ring");
        let (bodies, said) = bodies_from_survey(&[lockout]);
        assert_eq!(bodies.len(), 1, "{said:?}");
        assert!(!ring_shaped(&sun_ring(r"x\shaders\halo_ring")), "the sun's ring stays out");
    }

    /// A picture whose lit texels are all translucent (alpha 126 at most:
    /// Sanctuary's ring) is read at its own opacity; one that draws already,
    /// or holds nothing, is left alone.
    #[test]
    fn a_translucent_picture_is_read_by_its_own_opacity() {
        let px = [200u8, 180, 100, 126, 0, 0, 0, 0, 40, 60, 80, 60, 5, 5, 5, 120];
        assert_eq!(picture_stats(&px).1, 0.0, "as it is it draws nothing");
        let rel = alpha_relative(&px).expect("rescaled");
        assert_eq!(rel[3], 255, "the most opaque lit texel is opaque");
        assert_eq!(&rel[..3], &px[..3], "the colour is kept");
        assert!(rel[11] > 100 && rel[11] < 255, "the others keep their ratio: {}", rel[11]);
        assert_eq!(picture_stats(&rel).1, 0.25, "the brightest texel draws; the 60-alpha one stays under half");
        assert_eq!(alpha_relative(&[255, 255, 255, 255]), None, "it draws already");
        assert_eq!(alpha_relative(&[255, 255, 255, 10]), None, "too faint to be a drawing");
        assert_eq!(alpha_relative(&[0, 0, 0, 200]), None, "no light");
    }

    /// Sanctuary's `ring_cloudy` as measured: 65,536 texels, the arch's lit
    /// texels translucent (alpha 126), seven bright texels elsewhere with
    /// alpha 135. The stray seven do not veto the picture's own-opacity
    /// reading, and a picture most of whose lit texels are opaque still draws
    /// as it is.
    #[test]
    fn a_few_stray_opaque_texels_do_not_make_a_translucent_picture_drawn() {
        let mut px = vec![0u8; 256 * 256 * 4];
        for (i, p) in px.chunks_exact_mut(4).enumerate() {
            if i < 6000 {
                p.copy_from_slice(&[200, 180, 100, 126]);
            } else if (60_000..60_007).contains(&i) {
                p.copy_from_slice(&[255, 255, 255, 135]);
            }
        }
        assert!(!draws_as_is(&px), "7 opaque of 6007 lit texels");
        let rel = alpha_relative(&px).expect("read at its own opacity");
        assert_eq!(rel[3], 238, "126 rescaled so the brightest lit texel (135) is opaque");
        let mut opaque = px.clone();
        for p in opaque.chunks_exact_mut(4).take(3000) {
            p[3] = 255;
        }
        assert!(draws_as_is(&opaque));
        assert_eq!(alpha_relative(&opaque), None);
        // An additive part's light-only picture, with the same stray texels.
        let mut additive = vec![0u8; 256 * 256 * 4];
        for p in additive.chunks_exact_mut(4).take(6000) {
            p.copy_from_slice(&[200, 180, 100, 0]);
        }
        for p in additive.chunks_exact_mut(4).skip(60_000).take(7) {
            p.copy_from_slice(&[255, 255, 255, 200]);
        }
        assert!(alpha_from_light(&additive).is_some(), "the light is its alpha");
    }
}
