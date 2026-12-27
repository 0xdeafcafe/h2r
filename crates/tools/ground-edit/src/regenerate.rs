//! New ground from a seed and a style.
//!
//! A style is a shape, laid at a height and eased into the
//! ground round it, and then some weather to wear it in. The same seed and style on
//! the same ground give the same ground.

use forge_shapes::noise::hash;
use serde::{Deserialize, Serialize};

use crate::area::Area;
use crate::brush::MAX_BY;
use crate::erode::{Weather, steepness};
use crate::field::Field;
use crate::shape::Shape;
use crate::sheet::{CELL, Ground, Z_UNITS};
use crate::{Result, bad, within};

/// The steps the new shape comes up in, before the weather.
pub const RISES: u32 = 12;

/// The kind of ground to make.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// Hills either side of a winding valley, one clearly the highest, with
    /// open ground between and rock where they are steep.
    Hills,
    /// High ground cut by a winding floor, its walls in two cliffs with a
    /// shelf between. The floor passes through the middle of the area and
    /// right across it, and roads climb out of it on both sides.
    Canyon,
    /// Sea on one side and hills on the other. Headlands stand out in cliffs
    /// over a strip of beach, some with stacks off them, and the coves
    /// between have wide beaches. The shore passes near the middle, the way
    /// the seed turns it.
    Coast,
    /// A flat floor with flat-topped, steep-sided hills, one of them in the
    /// middle, each with a ramp to its top.
    Mesa,
    /// One great ridge with a summit and a pass, arms and spurs down from it,
    /// and smaller ridges apart from it, with drifts between.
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
    /// The south-west and north-east corners of the ground its shape is laid
    /// out on, for land that goes on from it; the area's own when not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub laid_on: Option<[[f32; 2]; 2]>,
    /// How many of [`Regenerate::steps`] are done; all when not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<u32>,
}

impl Style {
    pub const ALL: [Style; 5] = [Style::Hills, Style::Canyon, Style::Coast, Style::Mesa, Style::SnowRidges];

    /// How high and how large it is, in world units, when not told.
    pub fn size(self) -> (f32, f32) {
        match self {
            Style::Hills => (16.0, 56.0),
            Style::Canyon => (12.0, 64.0),
            Style::Coast => (12.0, 64.0),
            Style::Mesa => (11.0, 52.0),
            Style::SnowRidges => (15.0, 64.0),
        }
    }

    /// The weather that wears it in, and for how many steps.
    fn weather(self, seed: u32) -> (Weather, u32) {
        let (rain, settle, rest, steps) = match self {
            Style::Hills => (0.35, 0.3, 58.0, 24),
            Style::Canyon => (0.4, 0.3, 64.0, 20),
            Style::Coast => (0.4, 0.3, 64.0, 24),
            Style::Mesa => (0.4, 0.3, 64.0, 20),
            Style::SnowRidges => (0.9, 0.4, 50.0, 40),
        };
        (Weather { rain, settle, rest: steepness(rest), seed: hash(seed, 0x7a11, 0, 0) }, steps)
    }
}

impl Regenerate {
    pub fn new(area: Area, style: Style, seed: u32) -> Regenerate {
        Regenerate { area, style, seed, soft: soft(), rise: None, scale: None, level: None, laid_on: None, stop: None }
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
        let [a0, b0] = self.laid_on.map_or([lo, hi], |on| on.map(|p| p.map(f64::from)));
        if !(0..2).all(|a| a0[a].abs() <= 200_000.0 && b0[a].abs() <= 200_000.0 && a0[a] < b0[a]) {
            return Err(bad("new ground", "what its shape is laid out on is on no map"));
        }
        let middle = [0, 1].map(|a| (a0[a] + b0[a]) / 2.0);
        // From there to the end of what is made.
        let half = [0, 1].map(|a| match self.laid_on {
            Some(_) => (hi[a] - middle[a]).max(middle[a] - lo[a]),
            None => (hi[a] - lo[a]) / 2.0,
        });
        let shape = Shape::new(self.style, self.seed, [rise, scale], middle, half);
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
