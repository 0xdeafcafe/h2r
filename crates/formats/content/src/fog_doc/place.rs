//! Mist that stands somewhere on a level: a box, a round, an outline or what
//! a brush painted, each with its own numbers. Only a renderer with a fog
//! volume draws one; the game's tags hold none.
use std::sync::Arc;

use key_curves::Keyed;
use serde::{Deserialize, Serialize};

use super::keys::{Held, at, colours, each, out_of_range, round, round_keyed};
use super::level::FAR;

/// The most of them a level has.
pub const MAX_PLACES: usize = 32;
/// The most corners an outline has.
pub const MAX_CORNERS: usize = 512;
/// Cells a side of a brush's amounts and of a [`Plan`].
pub const SIDE: usize = 64;
/// The byte that says all of the mist.
pub const WHOLE: u8 = 128;

/// A number that may have keys over the day, by the hour.
pub type Number = Keyed<f32>;

/// A shape seen from above, in world units. A turn is in degrees
/// counter-clockwise.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Shape {
    Rectangle {
        /// Its middle.
        at: [f32; 2],
        size: [f32; 2],
        #[serde(default)]
        turn: f32,
    },
    /// As long and as wide as its size says.
    Round {
        at: [f32; 2],
        size: [f32; 2],
        #[serde(default)]
        turn: f32,
    },
    Outline {
        points: Vec<[f32; 2]>,
    },
    /// Only what the brush put there. The box grows with the brush.
    Painted {
        at: [f32; 2],
        size: [f32; 2],
    },
}

/// The box round a shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub at: [f32; 2],
    pub size: [f32; 2],
    /// The cosine and the sine of its turn.
    pub turn: [f32; 2],
}

impl Frame {
    /// The place on the map of a share of the box, each 0 to 1.
    pub fn place(&self, share: [f32; 2]) -> [f32; 2] {
        let [x, y] = [0, 1].map(|a| (share[a] - 0.5) * self.size[a]);
        let [c, s] = self.turn;
        [self.at[0] + x * c - y * s, self.at[1] + x * s + y * c]
    }

    /// The share of the box of a place on the map: [`Frame::place`] the
    /// other way.
    pub fn share(&self, at: [f32; 2]) -> [f32; 2] {
        let [x, y] = [at[0] - self.at[0], at[1] - self.at[1]];
        let [c, s] = self.turn;
        [
            (x * c + y * s) / self.size[0] + 0.5,
            (y * c - x * s) / self.size[1] + 0.5,
        ]
    }
}

impl Shape {
    pub fn frame(&self) -> Frame {
        match self {
            Shape::Rectangle { at, size, turn } | Shape::Round { at, size, turn } => {
                let (s, c) = f64::from(*turn).to_radians().sin_cos();
                Frame {
                    at: *at,
                    size: *size,
                    turn: [c as f32, s as f32],
                }
            }
            Shape::Painted { at, size } => Frame {
                at: *at,
                size: *size,
                turn: [1.0, 0.0],
            },
            Shape::Outline { points } => {
                let over = |a: usize, start: f32, f: fn(f32, f32) -> f32| {
                    points.iter().map(|p| p[a]).fold(start, f)
                };
                let lo = [0, 1].map(|a| over(a, f32::INFINITY, f32::min));
                let hi = [0, 1].map(|a| over(a, f32::NEG_INFINITY, f32::max));
                Frame {
                    at: [0, 1].map(|a| (lo[a] + hi[a]) / 2.0),
                    size: [0, 1].map(|a| hi[a] - lo[a]),
                    turn: [1.0, 0.0],
                }
            }
        }
    }

    /// How far inside its sides a place is, in world units; below 0 outside.
    pub fn depth(&self, at: [f32; 2]) -> f32 {
        let frame = self.frame();
        let [u, v] = frame.share(at).map(|s| s - 0.5);
        let [x, y] = [u * frame.size[0], v * frame.size[1]];
        let half = frame.size.map(|s| s / 2.0);
        match self {
            Shape::Rectangle { .. } | Shape::Painted { .. } => {
                (half[0] - x.abs()).min(half[1] - y.abs())
            }
            // Along the way out of the middle, which is near enough for a
            // soft edge.
            Shape::Round { .. } => {
                let out = (x / half[0]).hypot(y / half[1]);
                if out < 1e-6 {
                    half[0].min(half[1])
                } else {
                    x.hypot(y) * (1.0 / out - 1.0)
                }
            }
            Shape::Outline { points } => outline_depth(points, at),
        }
    }

    fn problem(&self) -> Option<String> {
        let sound = |v: &f32| (-1e5..=1e5).contains(v);
        match self {
            Shape::Rectangle { at, size, .. }
            | Shape::Round { at, size, .. }
            | Shape::Painted { at, size } => {
                let turn = match self {
                    Shape::Rectangle { turn, .. } | Shape::Round { turn, .. } => *turn,
                    _ => 0.0,
                };
                let holds = at.iter().all(sound)
                    && turn.is_finite()
                    && size.iter().all(|v| (0.1..=1e5).contains(v));
                (!holds).then(|| "its place or its size is out of the world".into())
            }
            Shape::Outline { points } => {
                if !(3..=MAX_CORNERS).contains(&points.len()) {
                    return Some(format!(
                        "it has {} corners, and takes 3 to {MAX_CORNERS}",
                        points.len()
                    ));
                }
                if !points.iter().flatten().all(sound) {
                    return Some("a corner is out of the world".into());
                }
                let size = self.frame().size;
                (size[0] < 0.1 || size[1] < 0.1).then(|| "its corners are in a line".into())
            }
        }
    }
}

/// How far a place is inside a ring of corners; below 0 outside.
fn outline_depth(points: &[[f32; 2]], at: [f32; 2]) -> f32 {
    let (mut inside, mut nearest) = (false, f32::INFINITY);
    for (i, a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        if (a[1] > at[1]) != (b[1] > at[1])
            && at[0] < a[0] + (at[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        {
            inside = !inside;
        }
        let (ab, ap) = ([b[0] - a[0], b[1] - a[1]], [at[0] - a[0], at[1] - a[1]]);
        let long = (ab[0] * ab[0] + ab[1] * ab[1]).max(1e-12);
        let along = ((ap[0] * ab[0] + ap[1] * ab[1]) / long).clamp(0.0, 1.0);
        nearest = nearest.min((ap[0] - ab[0] * along).hypot(ap[1] - ab[1] * along));
    }
    if inside { nearest } else { -nearest }
}

/// How torn a mist is: noise thins it, and never makes more of it.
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

/// How a mist's patches move. The mist stays in its shape.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drift {
    /// The way they go, in degrees counter-clockwise from the world's x.
    pub towards: f32,
    /// World units a second.
    pub speed: f32,
    /// How much of the level's wind they go with. The way and the speed are
    /// what that comes to: who edits the document keeps them so
    /// ([`super::LevelFog::blow`]), and who draws it reads them alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind: Option<f32>,
}

impl Drift {
    /// It in a wind that goes `towards` at `speed`.
    #[must_use]
    pub fn in_wind(self, towards: f32, speed: f32) -> Self {
        match self.wind {
            Some(by) => Self { towards, speed: (speed * by).clamp(0.0, 100.0), ..self },
            None => self,
        }
    }
}

/// What a fog volume draws of a mist besides what the game's own fog can.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Body {
    /// The light it gives by itself, in its own colour: 0 is none, and at 1
    /// mist one cannot see through is as bright as its colour on a screen.
    pub glow: f32,
    /// How much of the light that falls on it comes back, as a multiple of
    /// its colour.
    pub takes: f32,
    /// How much brighter it is towards the light than away from it: 0 is the
    /// same all round.
    pub towards: f32,
    /// Light and shadow show as shafts in it.
    pub shafts: bool,
    pub patches: Patches,
    pub drift: Drift,
}

impl Default for Body {
    fn default() -> Self {
        Self {
            glow: 0.0,
            takes: 1.0,
            towards: 0.5,
            shafts: true,
            patches: Patches {
                torn: 0.35,
                size: 8.0,
                seed: 0,
            },
            drift: Drift {
                towards: 0.0,
                speed: 0.25,
                wind: None,
            },
        }
    }
}

impl Body {
    pub(super) fn held(&self) -> Vec<Held> {
        vec![
            ("glow", self.glow, 0.0, 64.0),
            ("light it takes", self.takes, 0.0, 16.0),
            ("light towards the sun", self.towards, 0.0, 0.9),
            ("tear", self.patches.torn, 0.0, 1.0),
            ("size of a patch", self.patches.size, 0.1, 1e4),
            ("way", self.drift.towards, -360.0, 360.0),
            ("speed", self.drift.speed, 0.0, 100.0),
            ("share of the wind", self.drift.wind.unwrap_or(1.0), 0.0, 16.0),
        ]
    }

    pub(super) fn numbers(&mut self) -> Vec<&mut f32> {
        let mut out = vec![
            &mut self.glow,
            &mut self.takes,
            &mut self.towards,
            &mut self.patches.torn,
            &mut self.patches.size,
            &mut self.drift.towards,
            &mut self.drift.speed,
        ];
        out.extend(self.drift.wind.as_mut());
        out
    }
}

/// [`SIDE`] rows of as many bytes over the box round a shape, [`WHOLE`] for
/// all of the mist and 255 for twice it. Cell `y * SIDE + x` has its middle at
/// the share `(x + 0.5, y + 0.5) / SIDE` of the box ([`Frame::place`]): row 0
/// is on the side of the box's lowest y, before its turn. In a file it is
/// digits of base 16.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Plan(Arc<Vec<u8>>);

impl TryFrom<String> for Plan {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        unhex(&text, SIDE * SIDE).map(|cells| Self(Arc::new(cells)))
    }
}

impl From<Plan> for String {
    fn from(plan: Plan) -> Self {
        hex(&plan.0)
    }
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let digit = |d: u8| DIGITS[usize::from(d)] as char;
    bytes
        .iter()
        .flat_map(|b| [digit(b >> 4), digit(b & 15)])
        .collect()
}

fn unhex(text: &str, bytes: usize) -> Result<Vec<u8>, String> {
    let digits: Option<Vec<u8>> = text
        .chars()
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect();
    let digits = digits
        .filter(|d| d.len() == 2 * bytes)
        .ok_or_else(|| format!("it takes {} digits of base 16", 2 * bytes))?;
    let pairs = digits.chunks_exact(2);
    Ok(pairs.map(|d| (d[0] << 4) | d[1]).collect())
}

/// What cells hold at a share of the box, between their middles.
fn between([u, v]: [f32; 2], held: impl Fn(usize) -> f32) -> f32 {
    let inside = |k: f32| k.clamp(0.0, SIDE as f32 - 1.0) as usize;
    let cell = |x: f32, y: f32| held(inside(y) * SIDE + inside(x));
    let (x, y) = (u * SIDE as f32 - 0.5, v * SIDE as f32 - 0.5);
    let (i, j, s, t) = (x.floor(), y.floor(), x - x.floor(), y - y.floor());
    let along = |j: f32| cell(i, j) * (1.0 - s) + cell(i + 1.0, j) * s;
    along(j) * (1.0 - t) + along(j + 1.0) * t
}

impl Plan {
    /// The same all over: 1 is all of the mist.
    pub fn even(amount: f32) -> Self {
        Self(Arc::new(vec![byte(amount); SIDE * SIDE]))
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// How much there is where it is thinnest and where it is thickest.
    pub fn ends(&self) -> [f32; 2] {
        let ends = [self.0.iter().min(), self.0.iter().max()];
        ends.map(|v| v.map_or(0.0, |v| f32::from(*v) / f32::from(WHOLE)))
    }

    /// How much there is at a share of the box, 0 to 2, read between the
    /// cells' middles as a texture is.
    pub fn at(&self, share: [f32; 2]) -> f32 {
        between(share, |i| f32::from(self.0[i])) / f32::from(WHOLE)
    }

    /// One made of an amount for each cell's middle, as a share of the box.
    fn of(amount: impl Fn([f32; 2]) -> f32) -> Self {
        Self::cells(|i| amount(middle(i)))
    }

    /// One made of an amount for each cell.
    pub(super) fn cells(amount: impl Fn(usize) -> f32) -> Self {
        Self(Arc::new(
            (0..SIDE * SIDE).map(|i| byte(amount(i))).collect(),
        ))
    }
}

/// What a brush did in one box as it is in another: it stays where it is on
/// the map. `outside` is how much there is where the first box was not.
pub(super) fn carried(held: &Plan, was: &Frame, now: &Frame, outside: f32) -> Plan {
    Plan::of(|share| {
        let there = was.share(now.place(share));
        let inside = there.iter().all(|v| (0.0..=1.0).contains(v));
        if inside { held.at(there) } else { outside }
    })
}

/// The middle of a cell as a share of the box.
pub(super) fn middle(i: usize) -> [f32; 2] {
    [i % SIDE, i / SIDE].map(|k| (k as f32 + 0.5) / SIDE as f32)
}

fn byte(amount: f32) -> u8 {
    (amount * f32::from(WHOLE)).round().clamp(0.0, 255.0) as u8
}

/// 0 at 0 and below, 1 at 1 and above, and level at both.
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How high the ground is under a mist: a height of the world for each cell,
/// which are where a [`Plan`]'s are.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Rows", into = "Rows")]
pub struct Under {
    low: f32,
    high: f32,
    heights: Arc<Vec<f32>>,
}

/// [`Under`] in a file: four digits of base 16 a cell, `0000` for the lowest
/// and `ffff` for the highest.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rows {
    low: f32,
    high: f32,
    cells: String,
}

/// The height a file keeps as `step`.
fn height(low: f32, high: f32, step: u16) -> f32 {
    low + (high - low) * (f32::from(step) / f32::from(u16::MAX))
}

/// The step nearest a height.
fn step(low: f32, high: f32, z: f32) -> u16 {
    ((z - low) / (high - low).max(1e-6) * f32::from(u16::MAX)).round() as u16
}

impl TryFrom<Rows> for Under {
    type Error = String;

    fn try_from(rows: Rows) -> Result<Self, String> {
        let bytes = unhex(&rows.cells, 2 * SIDE * SIDE)?;
        let Rows { low, high, .. } = rows;
        let sound = |v: f32| (-1e5..=1e5).contains(&v);
        if !sound(low) || !sound(high) || high < low {
            return Err("the ground under it is out of the world".into());
        }
        let steps = bytes
            .chunks_exact(2)
            .map(|b| u16::from_be_bytes([b[0], b[1]]));
        Ok(Self {
            low,
            high,
            heights: Arc::new(steps.map(|s| height(low, high, s)).collect()),
        })
    }
}

impl From<Under> for Rows {
    fn from(under: Under) -> Self {
        let Under { low, high, heights } = under;
        let steps = heights.iter().map(|z| step(low, high, *z));
        let bytes: Vec<u8> = steps.flat_map(u16::to_be_bytes).collect();
        Self {
            low,
            high,
            cells: hex(&bytes),
        }
    }
}

impl Under {
    /// From the ground's height at each share of the box. `None` when there
    /// is no ground in all of it; a cell with none is as low as the lowest.
    fn of(ground: impl Fn([f32; 2]) -> Option<f32>) -> Option<Self> {
        let found: Vec<Option<f32>> = (0..SIDE * SIDE)
            .map(|i| ground(middle(i)).filter(|z| z.is_finite()))
            .collect();
        let there = || found.iter().flatten().copied();
        let low = there().min_by(f32::total_cmp)?;
        let high = there().max_by(f32::total_cmp)?;
        // As a file gives it back, so that a saved one is the same.
        let kept = |z: &Option<f32>| height(low, high, step(low, high, z.unwrap_or(low)));
        Some(Self {
            low,
            high,
            heights: Arc::new(found.iter().map(kept).collect()),
        })
    }

    /// [`SIDE`] rows of as many heights of the world.
    pub fn heights(&self) -> &[f32] {
        &self.heights
    }

    /// The height at a share of the box, read as [`Plan::at`].
    pub fn at(&self, share: [f32; 2]) -> f32 {
        between(share, |i| self.heights[i])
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

/// Mist that stands somewhere. An eye sees it from outside, and in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub id: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// It is no mist: it keeps the others out of its shape, as a room the
    /// mist does not come in. Its amount is how much of them it keeps out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keeps_out: bool,
    /// It lies from this height up to that one, in world units. With
    /// [`Place::ground`] they are over the ground at each place.
    pub floor: Number,
    pub ceiling: Number,
    /// It comes in over this many world units inside its sides.
    pub edge: f32,
    /// It thins out over this many world units under its ceiling.
    pub soft: f32,
    /// As [`super::AirFog::colour`].
    pub colour: Keyed<[f32; 3]>,
    /// How far one sees in it, in world units: 19 parts in 20 are hidden
    /// there.
    pub sight: Number,
    /// 0 is none of it, 1 all of it.
    pub amount: Number,
    pub shape: Shape,
    #[serde(default)]
    pub body: Body,
    /// What a brush thinned and thickened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brushed: Option<Plan>,
    /// The ground it goes up and down with; none for one that is level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<Under>,
}

impl Place {
    /// Mist from a floor up to a ceiling, in a shape.
    pub fn new(id: impl Into<String>, shape: Shape, floor: f32, ceiling: f32) -> Self {
        let size = shape.frame().size;
        let painted = matches!(shape, Shape::Painted { .. });
        Self {
            id: id.into(),
            hidden: false,
            keeps_out: false,
            floor: Keyed::Fixed(floor),
            ceiling: Keyed::Fixed(ceiling),
            edge: if painted {
                0.0
            } else {
                (size[0].min(size[1]) * 0.2).clamp(0.0, 8.0)
            },
            soft: (ceiling - floor).max(0.0) * 0.6,
            colour: Keyed::Fixed([0.62, 0.68, 0.70]),
            sight: Keyed::Fixed(14.0),
            amount: Keyed::Fixed(1.0),
            shape,
            body: Body::default(),
            brushed: painted.then(|| Plan::even(0.0)),
            ground: None,
        }
    }

    /// It on the ground, whose height at a place of the map `ground` gives.
    /// One with no ground under it is level.
    #[must_use]
    pub fn laid(&self, ground: impl Fn([f32; 2]) -> Option<f32>) -> Self {
        let frame = self.shape.frame();
        Self {
            ground: Under::of(|share| ground(frame.place(share))),
            ..self.clone()
        }
    }

    /// The mist with a brush gone over it. One with a shape keeps it, and
    /// what was painted grows to where the brush went: one on the ground is
    /// then to be [`Place::laid`] again.
    #[must_use]
    pub fn dabbed(&self, dabs: &[Dab]) -> Self {
        let dabs: Vec<Dab> = dabs
            .iter()
            .copied()
            .filter(|d| d.radius > 0.0 && d.by.is_finite() && d.at.iter().all(|v| v.is_finite()))
            .collect();
        let mut next = self.clone();
        let was = self.shape.frame();
        if let Shape::Painted { at, size } = &mut next.shape {
            let mut lo = [0, 1].map(|a| at[a] - size[a] / 2.0);
            let mut hi = [0, 1].map(|a| at[a] + size[a] / 2.0);
            for d in dabs.iter().filter(|d| d.by > 0.0) {
                for a in 0..2 {
                    // A cell more, so the last cells of the box are clear.
                    lo[a] = lo[a].min(d.at[a] - d.radius * 1.05);
                    hi[a] = hi[a].max(d.at[a] + d.radius * 1.05);
                }
            }
            *at = [0, 1].map(|a| (lo[a] + hi[a]) / 2.0);
            *size = [0, 1].map(|a| hi[a] - lo[a]);
        }
        let grown = matches!(next.shape, Shape::Painted { .. });
        let outside = if grown { 0.0 } else { 1.0 };
        let frame = next.shape.frame();
        let held = self.brushed.clone().unwrap_or_else(|| Plan::even(outside));
        let base = if frame == was {
            held
        } else {
            carried(&held, &was, &frame, outside)
        };
        let mut cells = Arc::unwrap_or_clone(base.0);
        for dab in &dabs {
            for (i, cell) in cells.iter_mut().enumerate() {
                let [x, y] = frame.place(middle(i));
                let far = (x - dab.at[0]).hypot(y - dab.at[1]) / dab.radius;
                let to = f32::from(*cell) + dab.by * f32::from(WHOLE) * smooth(1.0 - far);
                *cell = to.round().clamp(0.0, 255.0) as u8;
            }
        }
        let plain = !grown && cells.iter().all(|v| *v == WHOLE);
        next.brushed = (!plain).then(|| Plan(Arc::new(cells)));
        next
    }

    /// How much of it there is in each cell of the box round its shape, with
    /// its soft edge and its brush. It walks round the shape for each cell,
    /// so [`super::Volumes`] keeps it.
    pub fn plan(&self) -> Plan {
        let frame = self.shape.frame();
        Plan::of(|share| {
            let depth = self.shape.depth(frame.place(share));
            let inside = if self.edge > 0.0 {
                smooth(depth / self.edge)
            } else {
                f32::from(u8::from(depth >= 0.0))
            };
            inside * self.brushed.as_ref().map_or(1.0, |b| b.at(share))
        })
    }

    /// Its floor and its ceiling at an hour. Keys that cross leave it a
    /// sliver.
    pub fn heights(&self, hour: f32) -> [f32; 2] {
        let floor = at(&self.floor, hour);
        [floor, at(&self.ceiling, hour).max(floor + 0.01)]
    }

    pub(super) fn round(&mut self) {
        round_keyed(&mut self.colour);
        for number in [
            &mut self.floor,
            &mut self.ceiling,
            &mut self.sight,
            &mut self.amount,
        ] {
            round_keyed(number);
        }
        let mut alone = vec![&mut self.edge, &mut self.soft];
        alone.extend(self.body.numbers());
        match &mut self.shape {
            Shape::Rectangle { at, size, turn } | Shape::Round { at, size, turn } => {
                alone.extend(at.iter_mut().chain(size));
                alone.push(turn);
            }
            Shape::Painted { at, size } => alone.extend(at.iter_mut().chain(size)),
            Shape::Outline { points } => alone.extend(points.iter_mut().flatten()),
        }
        alone.into_iter().for_each(round);
    }

    /// Why it cannot be drawn.
    pub(super) fn problem(&self) -> Option<String> {
        let named = |why: String| format!("the mist {:?}: {why}", self.id);
        let good = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ');
        if self.id.trim().is_empty() || self.id.len() > 64 || !self.id.chars().all(good) {
            return Some(format!(
                "{:?} cannot name a mist: 1 to 64 letters, digits, spaces, '-' and '_'",
                self.id
            ));
        }
        if let Some(why) = self.shape.problem() {
            return Some(named(why));
        }
        let held = [
            each("floor", &self.floor, -1e5, 1e5),
            each("ceiling", &self.ceiling, -1e5, 1e5),
            each("sight", &self.sight, 0.1, FAR),
            each("amount", &self.amount, 0.0, 1.0),
            vec![
                ("soft edge", self.edge, 0.0, 1e4),
                ("soft top", self.soft, 0.0, 1e4),
            ],
            colours(&self.colour),
            self.body.held(),
        ];
        let out = out_of_range(held.into_iter().flatten().collect());
        out.map(|(what, v, lo, hi)| named(format!("its {what} is {v}, and goes from {lo} to {hi}")))
    }
}
