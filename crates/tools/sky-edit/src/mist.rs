//! Mist that stands somewhere (docs/apps/studio/design/fog.md, "Mist"): the
//! document's part, and what an eye sees of it.
//!
//! ```text
//!  Mist ─┬─ Plan    its shape, edge and brush as one picture from above
//!        └─ Veil ── its numbers at a moment ─► Veils::between(eye, place)
//! ```
//!
//! A view sums the same [`Veil`]s for each pixel
//! (`crates/tools/level-picture/src/mist.wgsl`), with the same [`grain`] and
//! the same [`STEPS`].

use std::sync::{Arc, OnceLock};

use forge_shapes::noise::{hash, unit as part};
use ground_edit::stamp::turned;
use serde::{Deserialize, Serialize};

use crate::air::{Air, Frame, Shape, Standing, Tint};
use crate::{Now, Number, Result, Sky, Vec3, bad, day, mix, scaled, smooth, way, within};

/// The most mists a map has.
pub const MAX_MISTS: usize = 32;
/// Cells a side of a brush's amounts and of a [`Plan`].
pub const SIDE: usize = 64;
/// Steps a line of sight through one mist is summed in.
pub const STEPS: usize = 24;
/// Texels a side of [`grain`].
pub const GRAIN: usize = 32;
/// A brushed amount of 1.
const PLAIN: u8 = 128;
/// Mist hides 19 parts in 20 of what is `sight` off: `exp(-3)` is left.
const GONE: f32 = 3.0;
/// The table of noise repeats after so many patches across, and up.
const REPEAT: [f32; 2] = [4.0, 1.5];
/// A second reading of the table, finer and slower, so the first does not
/// show that it repeats: its scale, how fast it goes, and its share.
const FINER: [f32; 3] = [2.7, 0.55, 0.4];

/// How torn a mist is.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Patches {
    /// 0 is even, 1 patches with clear air between them.
    pub torn: f32,
    /// How large a patch is, in world units.
    pub size: f32,
    #[serde(default)]
    pub seed: u32,
}

impl Default for Patches {
    fn default() -> Patches {
        Patches { torn: 0.35, size: 8.0, seed: 0 }
    }
}

/// How a mist's patches move. The mist stays in its shape.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Drift {
    /// With so much of the map's wind.
    Wind(f32),
    /// An azimuth, and world units a second.
    Own { towards: f32, speed: f32 },
}

/// What a brush did to a mist: [`SIDE`] rows of as many cells over the box
/// round its shape, south to north and west to east before its turn. The box
/// goes with the shape, and what is brushed with the box.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Brushed(Arc<Vec<u8>>);

impl Default for Brushed {
    fn default() -> Brushed {
        Brushed(Arc::new(vec![PLAIN; SIDE * SIDE]))
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    bytes.iter().flat_map(|b| [b >> 4, b & 15]).map(|d| DIGITS[usize::from(d)] as char).collect()
}

fn unhex(text: &str) -> std::result::Result<Arc<Vec<u8>>, String> {
    let digits: Option<Vec<u8>> = text.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect();
    let digits = digits.filter(|d| d.len() == 2 * SIDE * SIDE);
    let digits = digits.ok_or_else(|| format!("it takes {} digits of base 16", 2 * SIDE * SIDE))?;
    Ok(Arc::new(digits.chunks_exact(2).map(|d| d[0] << 4 | d[1]).collect()))
}

impl TryFrom<String> for Brushed {
    type Error = String;

    fn try_from(text: String) -> std::result::Result<Brushed, String> {
        unhex(&text).map(Brushed)
    }
}

impl From<Brushed> for String {
    fn from(brushed: Brushed) -> String {
        hex(&brushed.0)
    }
}

impl Brushed {
    /// How much there is of the mist in a cell, 0 to 2.
    pub fn at(&self, x: usize, y: usize) -> f32 {
        f32::from(self.0[y * SIDE + x]) / f32::from(PLAIN)
    }

    /// Nothing was brushed, or all of it was brushed back.
    pub fn is_plain(&self) -> bool {
        self.0.iter().all(|v| *v == PLAIN)
    }
}

/// One dab of a brush.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dab {
    pub at: [f32; 2],
    /// World units.
    pub radius: f32,
    /// How much more there is in its middle, of the mist's own amount; below
    /// 0 is less.
    pub by: f32,
}

/// Fog that stands somewhere. An eye sees it from outside, and in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mist {
    pub id: String,
    #[serde(default)]
    pub hidden: bool,
    pub shape: Shape,
    pub floor: Number,
    pub ceiling: Number,
    /// It comes in over this many world units inside its sides.
    pub edge: f32,
    /// It thins out over this share of its height, from the ceiling down.
    pub top: f32,
    /// How far one sees in it, in world units: 19 parts in 20 are hidden
    /// there.
    pub sight: Number,
    /// 0 is none of it, 1 all of it.
    pub amount: Number,
    pub colour: Tint,
    pub patches: Patches,
    pub drift: Drift,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brushed: Option<Brushed>,
}

impl Mist {
    /// Mist in the sky's colour, from a floor up to a ceiling.
    pub fn new(id: impl Into<String>, shape: Shape, floor: f32, ceiling: f32) -> Mist {
        let size = shape.frame().size;
        Mist {
            id: id.into(),
            hidden: false,
            shape,
            floor: floor.into(),
            ceiling: ceiling.into(),
            edge: (size[0].min(size[1]) * 0.2).clamp(0.0, 8.0),
            top: 0.6,
            sight: 18.0.into(),
            amount: 1.0.into(),
            colour: Tint::Sky,
            patches: Patches::default(),
            drift: Drift::Wind(0.25),
            brushed: None,
        }
    }

    pub(crate) fn check(&self) -> Result<()> {
        let part = |what: &str, v: f32, lo: f32, hi: f32| within(&format!("{}'s {what}", self.id), v, lo, hi);
        self.shape.check(&self.id)?;
        part("soft edge", self.edge, 0.0, 10_000.0)?;
        part("thin top", self.top, 0.0, 1.0)?;
        part("patches", self.patches.torn, 0.0, 1.0)?;
        part("size of a patch", self.patches.size, 0.1, 10_000.0)?;
        match self.drift {
            Drift::Wind(by) => part("share of the wind", by, 0.0, 10.0),
            Drift::Own { towards, speed } => {
                part("way", towards, -360.0, 360.0)?;
                part("speed", speed, 0.0, 1_000.0)
            }
        }
    }

    /// Its floor and its ceiling at an hour. Keys that cross leave it a
    /// sliver.
    pub fn heights(&self, hour: f32) -> [f32; 2] {
        let floor = day::at(&self.floor, hour);
        [floor, day::at(&self.ceiling, hour).max(floor + 0.01)]
    }

    /// The mist with a brush gone over it. One brushed back to what it was
    /// keeps no brush.
    pub fn dabbed(&self, dabs: &[Dab]) -> Mist {
        let frame = self.shape.frame();
        let mut brushed = self.brushed.clone().unwrap_or_default();
        let cells = Arc::make_mut(&mut brushed.0);
        for dab in dabs.iter().filter(|d| d.radius > 0.0 && d.by.is_finite()) {
            for (i, cell) in cells.iter_mut().enumerate() {
                let [x, y] = frame.place(middle_of(i));
                let far = (x - dab.at[0]).hypot(y - dab.at[1]) / dab.radius;
                let to = f32::from(*cell) + dab.by * f32::from(PLAIN) * smooth(1.0 - far);
                *cell = to.round().clamp(0.0, 255.0) as u8;
            }
        }
        Mist { brushed: (!brushed.is_plain()).then_some(brushed), ..self.clone() }
    }

    /// Its [`Plan`]. It costs a walk round the shape for each cell, so one
    /// who draws keeps it ([`Plans`]).
    pub fn plan(&self) -> Plan {
        let (frame, outline) = (self.shape.frame(), self.shape.outline());
        let cell = |i: usize| {
            let depth = outline.depth(frame.place(middle_of(i)).map(f64::from)) as f32;
            let inside = if self.edge > 0.0 { smooth(depth / self.edge) } else { f32::from(u8::from(depth >= 0.0)) };
            let amount = self.brushed.as_ref().map_or(1.0, |b| b.at(i % SIDE, i / SIDE));
            (inside * amount * f32::from(PLAIN)).round().clamp(0.0, 255.0) as u8
        };
        Plan(Arc::new((0..SIDE * SIDE).map(cell).collect()))
    }

    /// The way its patches go, in world units a second north and west. The
    /// wind is the hour's the map starts at, without its gusts: with another
    /// speed each moment the patches would jump.
    fn blown(&self, sky: &Sky) -> [f32; 2] {
        let (towards, speed) = match self.drift {
            Drift::Own { towards, speed } => (towards, speed),
            Drift::Wind(by) => {
                let hour = sky.day.hour(0.0);
                (day::at(&sky.wind.towards, hour), day::at(&sky.wind.speed, hour) * by)
            }
        };
        let [x, y, _] = way(towards, 0.0);
        [x * speed, y * speed]
    }
}

/// The middle of a cell, in the box round a shape.
fn middle_of(i: usize) -> [f32; 2] {
    [i % SIDE, i / SIDE].map(|k| (k as f32 + 0.5) / SIDE as f32)
}

/// A mist seen from above: how much of it there is in each cell of the box
/// round its shape, 0 to 2, with its soft edge and its brush.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Plan(Arc<Vec<u8>>);

impl TryFrom<String> for Plan {
    type Error = String;

    fn try_from(text: String) -> std::result::Result<Plan, String> {
        unhex(&text).map(Plan)
    }
}

impl From<Plan> for String {
    fn from(plan: Plan) -> String {
        hex(&plan.0)
    }
}

impl Plan {
    /// All of it everywhere.
    pub fn whole() -> Plan {
        Plan(Arc::new(vec![PLAIN; SIDE * SIDE]))
    }

    /// [`SIDE`] rows of as many bytes, 128 for all of the mist.
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// Between the cells' middles, as a texture is read.
    fn at(&self, [u, v]: [f32; 2]) -> f32 {
        let cell = |x: i64, y: i64| {
            let held = |k: i64| k.clamp(0, SIDE as i64 - 1) as usize;
            f32::from(self.0[held(y) * SIDE + held(x)]) / f32::from(PLAIN)
        };
        let (x, y) = (u * SIDE as f32 - 0.5, v * SIDE as f32 - 0.5);
        let (i, j) = (x.floor() as i64, y.floor() as i64);
        let (s, t) = (x - x.floor(), y - y.floor());
        mix(mix(cell(i, j), cell(i + 1, j), s), mix(cell(i, j + 1), cell(i + 1, j + 1), s), t)
    }
}

/// Plans by what they were made of, for one who asks for a sky's veils again
/// and again.
#[derive(Clone, Debug, Default)]
pub struct Plans(Vec<(Shape, u32, Option<Brushed>, Plan)>);

impl Plans {
    fn of(&mut self, mist: &Mist) -> Plan {
        let same = |p: &(Shape, u32, Option<Brushed>, Plan)| {
            p.0 == mist.shape && p.1 == mist.edge.to_bits() && p.2 == mist.brushed
        };
        if let Some(i) = self.0.iter().position(same) {
            let kept = self.0.remove(i);
            let plan = kept.3.clone();
            self.0.push(kept);
            return plan;
        }
        let plan = mist.plan();
        if self.0.len() >= 2 * MAX_MISTS {
            self.0.remove(0);
        }
        self.0.push((mist.shape.clone(), mist.edge.to_bits(), mist.brushed.clone(), plan.clone()));
        plan
    }
}

/// Smooth noise that repeats, [`GRAIN`] texels a side, x first: about half in
/// its middle.
pub fn grain() -> &'static [u8] {
    static TABLE: OnceLock<Vec<u8>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let octave = |cells: i32, seed: u32, p: [usize; 3]| {
            let at = p.map(|v| v as f32 * cells as f32 / GRAIN as f32);
            let base = at.map(|v| v.floor() as i32);
            let t: [f32; 3] = std::array::from_fn(|a| smooth(at[a] - base[a] as f32));
            let corner = |d: [i32; 3]| {
                let [x, y, z]: [i32; 3] = std::array::from_fn(|a| (base[a] + d[a]).rem_euclid(cells));
                part(hash(seed, x, y, z))
            };
            let along = |y: i32, z: i32| mix(corner([0, y, z]), corner([1, y, z]), t[0]);
            mix(mix(along(0, 0), along(1, 0), t[1]), mix(along(0, 1), along(1, 1), t[1]), t[2])
        };
        let mut out = Vec::with_capacity(GRAIN * GRAIN * GRAIN);
        for z in 0..GRAIN {
            for y in 0..GRAIN {
                for x in 0..GRAIN {
                    let p = [x, y, z];
                    let v = (octave(4, 71, p) + 0.5 * octave(8, 72, p) + 0.25 * octave(16, 73, p)) / 1.75;
                    out.push((v * 255.0).round() as u8);
                }
            }
        }
        out
    })
}

/// The noise at a place in turns of its table, as a texture that repeats is
/// read.
fn grain_at(p: [f32; 3]) -> f32 {
    let at = p.map(|v| v * GRAIN as f32 - 0.5);
    let base = at.map(f32::floor);
    let t: [f32; 3] = std::array::from_fn(|a| at[a] - base[a]);
    let texel = |d: [i64; 3]| {
        let [x, y, z]: [usize; 3] = std::array::from_fn(|a| (base[a] as i64 + d[a]).rem_euclid(GRAIN as i64) as usize);
        f32::from(grain()[(z * GRAIN + y) * GRAIN + x]) / 255.0
    };
    let along = |y: i64, z: i64| mix(texel([0, y, z]), texel([1, y, z]), t[0]);
    mix(mix(along(0, 0), along(1, 0), t[1]), mix(along(0, 1), along(1, 1), t[1]), t[2])
}

/// A mist at one moment, with nothing left to look up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Veil {
    /// The box round its shape: its middle, its size, and the cosine and the
    /// sine of its turn.
    pub at: [f32; 2],
    pub size: [f32; 2],
    pub turn: [f32; 2],
    pub floor: f32,
    pub ceiling: f32,
    pub top: f32,
    /// What a world unit of it takes of what is behind it, as an exponent.
    pub thick: f32,
    /// How much it hides at the most, 0 to 1.
    pub most: f32,
    /// Linear light.
    pub colour: Vec3,
    pub torn: f32,
    /// World units after which its noise repeats, across and up.
    pub repeats: [f32; 2],
    /// Where in the noise it begins, in turns of the table.
    pub begins: Vec3,
    /// World units a second.
    pub blown: [f32; 2],
    pub plan: Plan,
}

impl Veil {
    /// Where its two readings of [`grain`] begin after so many seconds, in
    /// turns of the table: north and west of the first, then of the second,
    /// which is `FINER[0]` times as fine.
    pub fn begun(&self, seconds: f32) -> [f32; 4] {
        let at = |a: usize, finer: f32, speed: f32| {
            let gone = f64::from(self.blown[a]) * f64::from(seconds) * f64::from(speed);
            let turns = f64::from(self.begins[a]) - gone / f64::from(self.repeats[0]) * f64::from(finer);
            turns.rem_euclid(1.0) as f32
        };
        let [finer, slower, _] = FINER;
        [at(0, 1.0, 1.0), at(1, 1.0, 1.0), at(0, finer, slower), at(1, finer, slower)]
    }

    /// How thick it is at a place, as [`Veil::thick`] is.
    pub fn thick_at(&self, p: Vec3, seconds: f32) -> f32 {
        let up = (p[2] - self.floor) / (self.ceiling - self.floor);
        let (x, y) = (p[0] - self.at[0], p[1] - self.at[1]);
        let [c, s] = self.turn;
        let uv = [(x * c + y * s) / self.size[0] + 0.5, (y * c - x * s) / self.size[1] + 0.5];
        if !(0.0..=1.0).contains(&up) || !uv.iter().all(|v| (0.0..=1.0).contains(v)) {
            return 0.0;
        }
        let top = if self.top > 0.0 { 1.0 - smooth((up - (1.0 - self.top)) / self.top) } else { 1.0 };
        let mut out = self.thick * self.plan.at(uv) * top;
        if self.torn > 0.0 && out > 0.0 {
            out *= mix(1.0, 2.0 * smooth((self.noise(p, seconds) - 0.38) / 0.24), self.torn);
        }
        out
    }

    fn noise(&self, p: Vec3, seconds: f32) -> f32 {
        let [x, y, finer_x, finer_y] = self.begun(seconds);
        let read = |finer: f32, begun: [f32; 2]| {
            let across = |a: usize| p[a] / self.repeats[0] * finer + begun[a];
            grain_at([across(0), across(1), p[2] / self.repeats[1] * finer + self.begins[2]])
        };
        mix(read(1.0, [x, y]), read(FINER[0], [finer_x, finer_y]), FINER[2])
    }

    /// Where a line from an eye goes through its box: how far off, as shares
    /// of the line.
    pub fn crossed(&self, eye: Vec3, to: Vec3) -> Option<[f32; 2]> {
        let [c, s] = self.turn;
        let along = |v: [f32; 2]| [v[0] * c + v[1] * s, v[1] * c - v[0] * s];
        let from = along([eye[0] - self.at[0], eye[1] - self.at[1]]);
        let way = along([to[0], to[1]]);
        let (mut near, mut far) = (0.0f32, 1.0f32);
        for (from, way, lo, hi) in [
            (from[0], way[0], -self.size[0] / 2.0, self.size[0] / 2.0),
            (from[1], way[1], -self.size[1] / 2.0, self.size[1] / 2.0),
            (eye[2], to[2], self.floor, self.ceiling),
        ] {
            if way.abs() < 1e-6 {
                if from < lo || from > hi {
                    return None;
                }
                continue;
            }
            let (a, b) = ((lo - from) / way, (hi - from) / way);
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
        (far > near).then_some([near, far])
    }

    /// How much of a place it hides from an eye, 0 to 1, and how far off its
    /// middle is there.
    pub fn between(&self, eye: Vec3, place: Vec3, seconds: f32) -> (f32, f32) {
        let to = [0, 1, 2].map(|a| place[a] - eye[a]);
        let long = crate::dot(to, to).sqrt();
        let Some([near, far]) = self.crossed(eye, to) else { return (0.0, 0.0) };
        let step = (far - near) / STEPS as f32;
        let sum: f32 = (0..STEPS)
            .map(|k| near + step * (k as f32 + 0.5))
            .map(|t| self.thick_at([0, 1, 2].map(|a| eye[a] + to[a] * t), seconds))
            .sum();
        (self.most * (1.0 - (-sum * step * long).exp()), (near + far) / 2.0 * long)
    }

    /// How far its middle is from an eye.
    fn far(&self, eye: Vec3) -> f32 {
        let up = (eye[2] - (self.floor + self.ceiling) / 2.0).abs();
        (self.at[0] - eye[0]).hypot(self.at[1] - eye[1]).hypot(up)
    }
}

/// All of a sky's fog and mist at one moment: what a view is given.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Veils {
    /// The first leads by its share, as in the document.
    pub airs: Vec<Standing>,
    pub mists: Vec<Veil>,
    /// The air goes by the depth of the view and not by the distance, as a
    /// game's does.
    pub by_depth: bool,
    /// The level draws the air itself, from its own tags. Here it only lies
    /// before the mists.
    pub air_is_drawn: bool,
}

impl Veils {
    pub fn is_empty(&self) -> bool {
        self.airs.is_empty() && self.mists.is_empty()
    }

    /// Whether patches of it go by: a view that is looked at is drawn again.
    pub fn moves(&self) -> bool {
        self.mists.iter().any(|m| m.torn > 0.0 && m.blown != [0.0; 2])
    }

    /// Refuses numbers no picture can be made of.
    pub fn check(&self) -> std::result::Result<(), String> {
        if self.mists.len() > MAX_MISTS {
            return Err(format!("{} mists; a view draws {MAX_MISTS}", self.mists.len()));
        }
        if !self.airs.iter().all(Standing::is_sound) {
            return Err("a fog has a number that cannot be drawn".into());
        }
        for (i, m) in self.mists.iter().enumerate() {
            let numbers = [&m.at[..], &m.size, &m.turn, &m.colour, &m.repeats, &m.begins, &m.blown].concat();
            let alone = [m.floor, m.ceiling, m.top, m.thick, m.most, m.torn];
            if !numbers.iter().chain(&alone).all(|v| v.is_finite())
                || m.ceiling <= m.floor
                || m.size.iter().chain(&m.repeats).any(|v| *v <= 0.0)
            {
                return Err(format!("mist {i} has a number that cannot be drawn"));
            }
        }
        Ok(())
    }

    /// The fog at a place, which is what an eye there sees through.
    pub fn air(&self, eye: Vec3) -> Air {
        Air::of(&self.airs, eye)
    }

    /// The mists in the order they are laid over each other: the furthest
    /// from an eye first.
    pub fn order(&self, eye: Vec3) -> Vec<usize> {
        let mut out: Vec<usize> = (0..self.mists.len()).collect();
        out.sort_by(|a, b| self.mists[*b].far(eye).total_cmp(&self.mists[*a].far(eye)));
        out
    }

    /// What there is between an eye and a place: its colour, and how much of
    /// the place it hides, 0 to 1. The air before a mist lies over it.
    pub fn between(&self, eye: Vec3, place: Vec3, seconds: f32) -> (Vec3, f32) {
        let to = [0, 1, 2].map(|a| place[a] - eye[a]);
        let long = crate::dot(to, to).sqrt().max(1e-6);
        let air = self.air(eye);
        let none = |_: Vec3| [0.0; 3];
        let (mut colour, mut hides) = if self.air_is_drawn { ([0.0; 3], 0.0) } else { air.sum(eye, place, none) };
        for i in self.order(eye) {
            let mist = &self.mists[i];
            let (hid, far) = mist.between(eye, place, seconds);
            if hid <= 0.0 {
                continue;
            }
            let at = [0, 1, 2].map(|a| eye[a] + to[a] / long * far);
            let (over_it, gone) = air.sum(eye, at, none);
            let seen: Vec3 = std::array::from_fn(|c| mist.colour[c] * (1.0 - gone) + over_it[c]);
            (colour, hides) =
                (std::array::from_fn(|c| colour[c] * (1.0 - hid) + seen[c] * hid), 1.0 - (1.0 - hides) * (1.0 - hid));
        }
        if hides > 0.0 { (scaled(colour, 1.0 / hides), hides) } else { ([0.0; 3], 0.0) }
    }
}

impl Now<'_> {
    /// The sky's fog and mist at its hour. What has the sky's colour has the
    /// mean of it over the horizon.
    pub fn veils(&self, plans: &mut Plans) -> Veils {
        let sky = self.sky;
        let low = self.light().horizon;
        let airs = sky.fog.iter().filter(|f| !f.hidden).map(|f| f.standing(self.hour, low)).collect();
        let mists = sky.mist.iter().filter(|m| !m.hidden).filter_map(|m| self.veil(m, low, plans)).collect();
        Veils { airs, mists, ..Veils::default() }
    }

    fn veil(&self, mist: &Mist, low: Vec3, plans: &mut Plans) -> Option<Veil> {
        let hour = self.hour;
        let thick = GONE / day::at(&mist.sight, hour).max(0.01) * day::at(&mist.amount, hour);
        if thick <= 0.0 {
            return None;
        }
        let Frame { at, size, turn } = mist.shape.frame();
        let (c, s) = turned(f64::from(turn));
        let [floor, ceiling] = mist.heights(hour);
        let seed = |a: i32| part(hash(mist.patches.seed, a, 0, 0));
        Some(Veil {
            at,
            size,
            turn: [c as f32, s as f32],
            floor,
            ceiling,
            top: mist.top,
            thick,
            most: 1.0,
            colour: match &mist.colour {
                Tint::Sky => low,
                Tint::Own(c) => day::at(c, hour),
            },
            torn: mist.patches.torn,
            repeats: REPEAT.map(|by| by * mist.patches.size),
            begins: [seed(1), seed(2), seed(3)],
            blown: mist.blown(self.sky),
            plan: plans.of(mist),
        })
    }
}

/// Mist over a whole level, everything lower than a height: what the game's
/// own `fog ` tag holds, on a level of the disc as on one made here
/// (docs/apps/studio/design/fog.md, "In a game").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plane {
    /// It lies up to here.
    pub height: f32,
    /// Linear light, no part over 1: the game holds a fog's colour to white.
    pub colour: Vec3,
    /// How much it hides at the most, 0 to 1.
    pub thickest: f32,
    /// How far one sees in it, in world units.
    pub sight: f32,
    /// How far under its height it is whole; it thins out from there up.
    pub deep: f32,
    /// Sheets that drift by an eye in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheets: Option<Sheets>,
}

/// Torn sheets of a [`Plane`]'s colour before an eye in it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sheets {
    /// How much they hide, 0 to 1.
    pub amount: f32,
    /// How far off they are whole, in world units.
    pub far: f32,
    /// How fast the wind takes them, in world units a second. Which way it
    /// goes wanders.
    pub speed: f32,
}

impl Default for Sheets {
    fn default() -> Sheets {
        Sheets { amount: 0.4, far: 20.0, speed: 0.5 }
    }
}

impl Plane {
    /// Mist up to so far over the lowest ground.
    pub fn over(low: f32) -> Plane {
        Plane { height: low + 2.5, colour: [0.36, 0.42, 0.46], thickest: 0.85, sight: 12.0, deep: 2.5, sheets: None }
    }

    pub fn check(&self) -> Result<()> {
        let part = |what: &str, v: f32, lo: f32, hi: f32| within(&format!("the level mist's {what}"), v, lo, hi);
        part("height", self.height, -1e5, 1e5)?;
        self.colour.iter().try_for_each(|v| part("colour", *v, 0.0, 1.0))?;
        part("thickness", self.thickest, 0.0, 1.0)?;
        part("sight", self.sight, 0.1, 1e4)?;
        part("depth", self.deep, 0.01, 1e3)?;
        let Some(sheets) = self.sheets else { return Ok(()) };
        part("sheets", sheets.amount, 0.0, 1.0)?;
        part("sheets' distance", sheets.far, 0.1, 1e4)?;
        part("sheets' speed", sheets.speed, 0.0, 100.0)
    }

    /// It for a view: near to what the game draws, whose sum over the way
    /// through it is a ramp by distance times one by depth.
    pub fn veil(&self) -> Veil {
        /// Deeper than any level's ground lies under its mist.
        const DOWN: f32 = 2000.0;
        let sheets = self.sheets.filter(|s| s.amount > 0.0);
        Veil {
            at: [0.0; 2],
            size: [4e4; 2],
            turn: [1.0, 0.0],
            floor: self.height - DOWN,
            ceiling: self.height,
            top: (self.deep / DOWN).min(1.0),
            thick: GONE / self.sight.max(0.01),
            most: self.thickest,
            colour: self.colour,
            torn: sheets.map_or(0.0, |s| s.amount),
            repeats: REPEAT.map(|by| by * sheets.map_or(8.0, |s| s.far / 2.0)),
            begins: [0.0; 3],
            blown: [sheets.map_or(0.0, |s| s.speed), 0.0],
            plan: Plan::whole(),
        }
    }
}

impl Now<'_> {
    /// What a map built with this sky shows of its fog, and its level mist
    /// under it: the air at one eye over all of it, by depth.
    pub fn as_built(&self, eye: Vec3) -> Veils {
        let ramps = self.sky.air(self.hour, eye).ramps(eye, self);
        Veils { airs: Standing::built(ramps).into_iter().collect(), by_depth: true, ..Veils::default() }
    }
}

/// A shape the ground gave: its corners, and how high it may be filled.
/// `Err` says why there is none.
pub fn hollow(corners: Vec<[f32; 2]>, id: impl Into<String>, floor: f32, brim: f32) -> Result<Mist> {
    let id = id.into();
    if corners.len() < 3 {
        return Err(bad(id, "the ground there holds nothing"));
    }
    let mut mist = Mist::new(id, Shape::Outline { points: corners }, floor, brim);
    mist.check()?;
    mist.top = 0.35;
    Ok(mist)
}
