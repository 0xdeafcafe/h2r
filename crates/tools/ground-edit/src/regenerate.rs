//! New ground from a seed and a style.
//!
//! A style is a shape in noise, laid at a height and eased into the ground
//! round it, and then some weather to wear it in. The same seed and style on
//! the same ground give the same ground.

use forge_shapes::noise::hash;
use serde::{Deserialize, Serialize};

use crate::area::Area;
use crate::brush::{MAX_BY, rough};
use crate::erode::{Weather, steepness};
use crate::field::{Field, smooth};
use crate::sheet::{CELL, Ground, Z_UNITS};
use crate::stamp::turned;
use crate::{Result, within};

/// The steps the new shape comes up in, before the weather.
pub const RISES: u32 = 12;
/// How wide a coast's beach is, in world units...
const BEACH: f64 = 12.0;
/// ...and how much it rises for each it runs: 5.7 degrees.
const BEACH_RISE: f64 = 0.1;

/// The kind of ground to make.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// Round hills with open ground between.
    Hills,
    /// High ground cut by a winding floor, its walls in ledges. It passes
    /// through the middle of the area.
    Canyon,
    /// Sea on one side, a beach, and hills behind it. The shore passes near
    /// the middle, the way the seed turns it.
    Coast,
    /// A flat floor with flat-topped, steep-sided hills, one of them in the
    /// middle.
    Mesa,
    /// Sharp ridges, long one way, with drifts between.
    SnowRidges,
}

fn soft() -> f32 {
    8.0
}

/// Makes an area anew. Locked ground and joins stay, and it eases to them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Regenerate {
    pub area: Area,
    pub style: Style,
    #[serde(default)]
    pub seed: u32,
    /// How far in from the area's edge, and off locked ground and joins, the
    /// ground is wholly new, in world units.
    #[serde(default = "soft")]
    pub soft: f32,
    /// How high it stands above its low ground, in world units. The style's
    /// own when not given.
    #[serde(default)]
    pub rise: Option<f32>,
    /// How large its hills or bends are, in world units. The style's own when
    /// not given.
    #[serde(default)]
    pub scale: Option<f32>,
    /// The height of its low ground; for a coast, of the sea. When not given,
    /// the average height of the area, and for a coast the ground's water
    /// level when it has one.
    #[serde(default)]
    pub level: Option<f32>,
    /// How many of [`Regenerate::steps`] are done; all when not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<u32>,
}

impl Style {
    pub const ALL: [Style; 5] = [Style::Hills, Style::Canyon, Style::Coast, Style::Mesa, Style::SnowRidges];

    /// How high and how large it is, in world units, when not told.
    fn size(self) -> (f32, f32) {
        match self {
            Style::Hills => (8.0, 56.0),
            Style::Canyon => (18.0, 64.0),
            Style::Coast => (8.0, 64.0),
            Style::Mesa => (14.0, 52.0),
            Style::SnowRidges => (20.0, 64.0),
        }
    }

    /// The weather that wears it in, and for how many steps.
    fn weather(self, seed: u32) -> (Weather, u32) {
        let (rain, settle, rest, steps) = match self {
            Style::Hills => (0.3, 0.3, 32.0, 10),
            Style::Canyon => (0.3, 0.3, 50.0, 12),
            Style::Coast => (0.2, 0.4, 30.0, 10),
            Style::Mesa => (0.2, 0.4, 52.0, 10),
            Style::SnowRidges => (0.5, 0.4, 42.0, 16),
        };
        (Weather { rain, settle, rest: steepness(rest), seed: hash(seed, 0x7a11, 0, 0) }, steps)
    }
}

impl Regenerate {
    pub fn new(area: Area, style: Style, seed: u32) -> Regenerate {
        Regenerate { area, style, seed, soft: soft(), rise: None, scale: None, level: None, stop: None }
    }

    /// How many steps the whole of it takes.
    pub fn steps(&self) -> u32 {
        RISES + self.style.weather(0).1
    }

    /// Checks it and works out what `field` becomes, before the weather.
    pub(crate) fn plan(&self, base: &Ground) -> Result<Plan> {
        let soft = within("new ground's edge", self.soft, 0.0, 1_024.0)?;
        let (rise, scale) = self.style.size();
        let rise = within("new ground's height", self.rise.unwrap_or(rise), 0.5, MAX_BY)?;
        let scale = within("new ground's size", self.scale.unwrap_or(scale), 8.0, 512.0)?;
        let level = self.level.map(|z| within("new ground's level", z, -4_096.0, 4_096.0)).transpose()?;
        let field = Field::new(base, &self.area, soft)?;
        let coast = self.style == Style::Coast;
        let sea = base.water().filter(|_| coast).map(f64::from);
        let mean = field.moving.iter().map(|&i| field.at[i as usize]).sum::<f64>() / field.moving.len() as f64 * CELL;
        let level = level.or(sea).unwrap_or(mean);
        let (lo, hi) = self.area.shape()?.bounds(base);
        let shape = Shape {
            style: self.style,
            seed: self.seed,
            rise,
            scale,
            middle: [0, 1].map(|a| (lo[a] + hi[a]) / 2.0),
            way: turned(f64::from(hash(self.seed, 0xc0a5, 0, 0) % 360)),
        };
        let target = field
            .moving
            .iter()
            .map(|&i| {
                let [c, r] = field.sample(i as usize);
                (level + shape.height(base.place(c, r))) / CELL
            })
            .collect();
        let start = field.moving.iter().map(|&i| field.at[i as usize]).collect();
        // A whole map made a coast has its sea; part of one is left to the
        // caller, for the water is the whole map's.
        let sea = (coast && self.area == Area::All && base.water().is_none()).then(|| (level * Z_UNITS).round() as i32);
        Ok(Plan { field, start, target, sea, weather: self.style.weather(self.seed).0 })
    }
}

/// A checked [`Regenerate`], ready to go.
pub(crate) struct Plan {
    pub field: Field,
    /// Heights of [`Field::moving`], in cells: as they were, and as they come
    /// to be.
    pub start: Vec<f64>,
    pub target: Vec<f64>,
    /// The water level it sets, in height units.
    pub sea: Option<i32>,
    pub weather: Weather,
}

/// A style in one place.
struct Shape {
    style: Style,
    seed: u32,
    rise: f64,
    scale: f64,
    middle: [f64; 2],
    /// The cosine and sine of the way the seed turns it.
    way: (f64, f64),
}

impl Shape {
    /// Noise `k` of this shape, in lumps `scale` across, -1 to 1.
    fn noise(&self, k: u32, p: [f64; 2], scale: f64, octaves: u32, ridged: bool) -> f64 {
        rough(hash(self.seed, k as i32, 0x5a9e, 0), p, scale as f32, octaves, ridged)
    }

    /// `p`, moved about, so what noise makes there does not lie on a grid.
    fn bent(&self, p: [f64; 2]) -> [f64; 2] {
        let by = self.scale * 0.35;
        [p[0] + by * self.noise(1, p, self.scale, 2, false), p[1] + by * self.noise(2, p, self.scale, 2, false)]
    }

    /// World units above the level.
    fn height(&self, p: [f64; 2]) -> f64 {
        let (rise, scale) = (self.rise, self.scale);
        let q = self.bent(p);
        // From the middle, along the seed's way and across it.
        let d = [p[0] - self.middle[0], p[1] - self.middle[1]];
        let along = d[0] * self.way.0 + d[1] * self.way.1;
        let grain = |by: f64| by * rise * self.noise(9, p, scale / 5.0, 3, false);
        match self.style {
            Style::Hills => rise * smooth(0.5 + 0.8 * self.noise(3, q, scale, 4, false)) + grain(0.03),
            Style::Canyon => {
                let bend = |p: [f64; 2]| self.noise(3, self.bent(p), scale, 2, false);
                // The floor winds along where the noise is as it is in the
                // middle.
                let off = ((bend(p) - bend(self.middle)).abs() / 0.35).min(1.0);
                rise * ledges(((off - 0.3) / 0.7).max(0.0), 3.0) + grain(0.04)
            }
            Style::Coast => {
                let inland = along + scale * 0.25 * self.noise(3, p, scale, 3, false);
                if inland < 0.0 {
                    -0.6 * rise * smooth(-inland / scale) + grain(0.02) * smooth(-inland / BEACH)
                } else {
                    let back = (inland - BEACH).max(0.0);
                    let hill = 0.35 + 0.65 * smooth(0.5 + 0.8 * self.noise(4, q, scale * 0.7, 4, false));
                    BEACH_RISE * inland.min(BEACH) + rise * hill * smooth(back / (scale * 0.6))
                }
            }
            Style::Mesa => {
                let far = (d[0] * d[0] + d[1] * d[1]).sqrt();
                let lift = (0.45 - self.noise(3, self.bent(self.middle), scale, 3, false)).max(0.0);
                let n = self.noise(3, q, scale, 3, false) + lift * smooth(1.0 - far / scale);
                rise * (0.6 * smooth((n - 0.12) / 0.1) + 0.4 * smooth((n - 0.3) / 0.1)) + grain(0.04)
            }
            Style::SnowRidges => {
                let across = d[1] * self.way.0 - d[0] * self.way.1;
                let long = [along / 2.2, across];
                let ridge = 0.5 + 0.5 * self.noise(3, long, scale, 4, true);
                rise * ridge * ridge * (0.7 + 0.3 * self.noise(4, q, scale * 1.4, 2, false))
            }
        }
    }
}

/// A slope from 0 to 1 as so many flat ledges, each with a wall up to it.
fn ledges(t: f64, n: f64) -> f64 {
    let t = t.min(1.0) * n;
    let on = t.floor().min(n - 1.0);
    (on + smooth((t - on - 0.5) / 0.5)) / n
}
