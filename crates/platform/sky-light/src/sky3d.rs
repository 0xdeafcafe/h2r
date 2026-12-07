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

    /// A body from its JSON, as saved. Its `distance_km` is the one its
    /// `radius_km` and `size` give and is not read; a body saved with no
    /// `radius_km` takes its kind's true radius ([`Self::of`]).
    pub fn from_json(v: &Value) -> Result<Self, String> {
        let kind = v.get("kind").and_then(Value::as_str).ok_or("a body's kind is ring, planet or moon")?;
        let kind = BodyKind::parse(kind).ok_or_else(|| format!("a body's kind is ring, planet or moon, not {kind:?}"))?;
        let mut b = Self::of(kind);
        let mut fields = v.clone();
        if let Some(m) = fields.as_object_mut() {
            m.remove("distance_km");
        }
        b.edit(&fields)?;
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
            _ => ((0.05, 60.0), (1_000.0, 100_000_000.0), (-90.0, 90.0)),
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
    bodies.iter().try_for_each(Body::check)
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

/// The words a part's shader name (its last path segment) is read by.
const RING_WORDS: [&str; 2] = ["ring", "halo_arc"];
const PLANET_WORDS: [&str; 7] = ["planet", "gasgiant", "gas_giant", "substance", "threshold", "earth", "jupiter"];
const MOON_WORDS: [&str; 2] = ["moon", "basis"];

fn leaf(shader: &str) -> String {
    shader.rsplit(['\\', '/']).next().unwrap_or(shader).to_ascii_lowercase()
}

/// The level's own bodies, read from its sky model's parts: the ring (the
/// part whose shader is named for it), then the spheres (shaders named
/// planet, moon and the like), the largest the planet and the next the
/// moon; nothing invented and nothing past one of each. With the parts'
/// names said in the second list for what was read and what was left.
pub fn bodies_from_survey(parts: &[SurveyPart]) -> (Vec<Body>, Vec<String>) {
    let mut said = Vec::new();
    let mut bodies = Vec::new();
    let has = |p: &SurveyPart, words: &[&str]| {
        let l = leaf(&p.shader);
        words.iter().any(|w| l.contains(w))
    };
    let ring = parts.iter().filter(|p| has(p, &RING_WORDS) && p.directions.len() >= 3).max_by_key(|p| p.directions.len());
    if let Some(p) = ring {
        bodies.push(ring_of(p));
        said.push(format!("ring from {}", leaf(&p.shader)));
    }
    let mut spheres: Vec<(&SurveyPart, [f32; 3], f32)> = parts
        .iter()
        .filter(|p| !p.directions.is_empty() && (has(p, &PLANET_WORDS) || has(p, &MOON_WORDS)) && !has(p, &RING_WORDS))
        .map(|p| {
            let (c, r) = disc_of(p);
            (p, c, r)
        })
        .collect();
    spheres.sort_by(|a, b| b.2.total_cmp(&a.2));
    // A planet named as such leads; else the largest sphere is the planet.
    if let Some(i) = spheres.iter().position(|s| has(s.0, &PLANET_WORDS)) {
        let s = spheres.remove(i);
        spheres.insert(0, s);
    }
    for (i, (p, c, r)) in spheres.iter().enumerate() {
        let kind = match i {
            0 => BodyKind::Planet,
            1 => BodyKind::Moon,
            _ => {
                said.push(format!("left {}: a sky has one planet and one moon", leaf(&p.shader)));
                continue;
            }
        };
        let (yaw, pitch) = yaw_pitch(*c);
        let radius_km = if kind == BodyKind::Planet { PLANET_RADIUS_KM } else { MOON_RADIUS_KM };
        bodies.push(Body {
            kind,
            yaw,
            pitch,
            size: r.to_degrees().clamp(0.05, 60.0),
            radius_km,
            tilt: 0.0,
            colour: p.colour.map(|c| c.clamp(0.0, 1.0)),
            source: Some(p.shader.clone()),
        });
        said.push(format!("{} from {}", kind.name(), leaf(&p.shader)));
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

/// A painted sphere's centre and angular radius (radians): the mean of its
/// vertices' directions, and the farthest vertex's angle. A painted quad
/// (eight vertices at most) is a square whose corners stand `sqrt 2` half-
/// sides out; the body is the disc of the picture's coverage inside it.
fn disc_of(p: &SurveyPart) -> ([f32; 3], f32) {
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

/// A painted ring arch as a body: the spin axis is the normal of the plane
/// through the eye its vertices lie closest to (the least eigenvector of
/// their directions' second moment), and the band's width overhead its
/// vertices' spread off that plane high in the sky.
fn ring_of(p: &SurveyPart) -> Body {
    let mut m = [[0.0f32; 3]; 3];
    for d in &p.directions {
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += d[i] * d[j];
            }
        }
    }
    let trace = m[0][0] + m[1][1] + m[2][2];
    // The largest eigenvector of trace I - M is M's least.
    let mut a = [0.3f32, 0.5, 0.1];
    for _ in 0..64 {
        let v = [0, 1, 2].map(|i| trace * a[i] - (m[i][0] * a[0] + m[i][1] * a[1] + m[i][2] * a[2]));
        a = unit(v);
    }
    if a[2] < 0.0 {
        a = a.map(|c| -c);
    }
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
        SurveyPart { shader: shader.into(), directions, colour, coverage }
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
        SurveyPart { shader: r"scenarios\skies\multi\halo\coagulation\shaders\coag_ring".into(), directions, colour: [0.7, 0.75, 0.8], coverage: 0.9 }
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
        // A saved body's distance is derived, never read back.
        let saved = json!({"kind": "planet", "yaw": 10, "pitch": 5, "size": 8, "distance_km": 400_000, "tilt": 0, "colour": [0.5, 0.5, 0.5]});
        assert_eq!(Body::from_json(&saved).unwrap().radius_km, PLANET_RADIUS_KM);
    }

    #[test]
    fn a_pictures_drawn_texels_give_its_colour_and_coverage() {
        let px = [255u8, 255, 255, 255, 0, 0, 0, 255, 255, 0, 0, 0, 255, 255, 255, 255];
        let (c, f) = picture_stats(&px);
        assert_eq!(f, 0.5);
        assert!(c.iter().all(|v| (v - 1.0).abs() < 1e-5));
    }
}
