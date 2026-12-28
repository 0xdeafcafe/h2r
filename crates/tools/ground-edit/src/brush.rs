//! Brushes: a stroke along a path, and a ramp along a path with heights.
//!
//! A stroke's weight is 1 up to where the soft edge begins and falls to 0 at
//! the radius. What it does to a sample depends on the ground before the
//! stroke, the sample's place and that weight, and on nothing else; that is
//! what lets [`crate::Drag`] redo only what the newest part of the path
//! reaches.

use forge_shapes::noise;
use mesh_edit::Falloff;
use serde::{Deserialize, Serialize};

use crate::paint::toward;
use crate::sheet::{CELL, Draft, Ground, Z_UNITS, units};
use crate::swath::{Near, Swath};
use crate::{Result, bad, within};

/// The widest brush, in world units: the game's own stroke limit.
pub const MAX_RADIUS: f32 = 64.0;
/// The most points a stroke or a ramp may have.
pub const MAX_POINTS: usize = 4_096;
/// The most a stroke may raise or lower, in world units: a block's range.
pub const MAX_BY: f32 = 127.0;
/// The steepest a flattening leans, up for each unit along: about 76 degrees.
pub const MAX_LEAN: f32 = 4.0;

/// Which ground a flattening moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Everything.
    #[default]
    Both,
    /// Only what is above.
    Cut,
    /// Only what is below.
    Fill,
}

impl Side {
    fn moves(self, h: f64, target: f64) -> bool {
        match self {
            Side::Both => true,
            Side::Cut => h > target,
            Side::Fill => h < target,
        }
    }
}

fn one() -> f32 {
    1.0
}

fn octaves() -> u32 {
    4
}

fn soft() -> f32 {
    0.6
}

/// What a stroke does. Lengths and heights are world units.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Brush {
    /// Raises by `by` at the centre; below 0 it digs.
    Raise { by: f32 },
    /// Moves each sample toward the average of those round it.
    Smooth {
        /// 0 to 1.
        #[serde(default = "one")]
        amount: f32,
    },
    /// Moves each sample toward one height: `to`, or the height where the
    /// stroke began. With a `lean` that is the height where it began, and the
    /// rest is one slope through it.
    Flatten {
        #[serde(default)]
        to: Option<f32>,
        #[serde(default = "one")]
        amount: f32,
        #[serde(default)]
        side: Side,
        /// How far up it goes for each unit east, and for each north.
        #[serde(default)]
        lean: [f32; 2],
    },
    /// Cuts down to a flat floor, `depth` below where the stroke began. The
    /// soft edge is the pit's wall.
    CutOut { depth: f32 },
    /// Adds seeded roughness, up to `by` either way.
    Noise {
        by: f32,
        /// The size of the largest bumps.
        scale: f32,
        #[serde(default = "octaves")]
        octaves: u32,
        #[serde(default)]
        seed: u32,
        /// Sharp crests in place of round bumps.
        #[serde(default)]
        ridged: bool,
    },
    /// Raises the ground on the left of the stroke by `by`, with a wall along
    /// it, and eases it back down over the soft edge. The right stays.
    Cliff {
        by: f32,
        /// The wall's width from foot to top.
        wall: f32,
        /// How far the wall wanders off the line.
        #[serde(default)]
        rough: f32,
        #[serde(default)]
        seed: u32,
        /// For a stroke of one point: the way the wall runs. East by default.
        #[serde(default)]
        facing: Option<[f32; 2]>,
    },
    /// Takes the ground away in every cell whose middle is in the brush, or
    /// with `fill` puts it back. It has no soft edge.
    Hole {
        #[serde(default)]
        fill: bool,
    },
    /// Lays hand paint, over whatever the rules say.
    Paint {
        /// Its place in [`crate::Paint::materials`]. With none, hand paint
        /// comes off and the rules show again.
        #[serde(default)]
        material: Option<usize>,
        /// How much of what is there one stroke covers, 0 to 1.
        #[serde(default = "one")]
        strength: f32,
    },
    /// Runs the paint there into the paint round it: a hard edge becomes a
    /// soft one. No layer is added.
    BlendPaint {
        /// 0 to 1.
        #[serde(default = "one")]
        amount: f32,
    },
    /// Lays what another place is made of, as it is seen there. The heights
    /// stay.
    CopyPaint {
        /// The place that comes under the first point of the path; the rest
        /// keeps its way and distance from it.
        from: [f32; 2],
        /// How much of what is there one stroke covers, 0 to 1.
        #[serde(default = "one")]
        strength: f32,
    },
}

/// One brush stroke.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub brush: Brush,
    /// Where the brush went. One point is one dab.
    pub path: Vec<[f32; 2]>,
    /// World units from the path to the brush's edge.
    pub radius: f32,
    /// How much of the radius is soft edge, 0 to 1.
    #[serde(default = "soft")]
    pub soft: f32,
    #[serde(default)]
    pub falloff: Falloff,
}

impl Stroke {
    pub fn new(brush: Brush, path: Vec<[f32; 2]>, radius: f32) -> Stroke {
        Stroke { brush, path, radius, soft: soft(), falloff: Falloff::default() }
    }

    /// The weight at `distance` from the path, 0 to 1.
    pub fn weight(&self, distance: f32) -> f32 {
        let core = self.radius * (1.0 - self.soft);
        if distance >= self.radius {
            0.0
        } else if distance <= core {
            1.0
        } else {
            self.falloff.weight((distance - core) / (self.radius - core))
        }
    }

    pub(crate) fn check(&self) -> Result<()> {
        within("brush size", self.radius, 0.01, MAX_RADIUS)?;
        within("soft edge", self.soft, 0.0, 1.0)?;
        check_path(self.path.len(), self.path.iter().flatten())?;
        match self.brush {
            Brush::Raise { by } => within("raise", by, -MAX_BY, MAX_BY).map(drop),
            Brush::Smooth { amount } => within("smooth", amount, 0.0, 1.0).map(drop),
            Brush::Flatten { to, amount, lean, .. } => {
                within("flatten", amount, 0.0, 1.0)?;
                for part in lean {
                    within("flatten's lean", part, -MAX_LEAN, MAX_LEAN)?;
                }
                to.map_or(Ok(()), |z| within("flatten to", z, -4_096.0, 4_096.0).map(drop))
            }
            Brush::CutOut { depth } => within("cut out", depth, 0.0, MAX_BY).map(drop),
            Brush::Noise { by, scale, octaves, .. } => {
                within("noise", by, -MAX_BY, MAX_BY)?;
                within("noise size", scale, 0.1, 1_024.0)?;
                if !(1..=8).contains(&octaves) {
                    return Err(bad("noise detail", format!("{octaves} is not between 1 and 8")));
                }
                Ok(())
            }
            Brush::Cliff { by, wall, rough, facing, .. } => {
                within("cliff", by, -MAX_BY, MAX_BY)?;
                within("cliff wall", wall, 0.01, MAX_RADIUS)?;
                within("cliff roughness", rough, 0.0, MAX_RADIUS)?;
                if facing.is_some_and(|f| !(f.iter().all(|v| v.is_finite()) && f != [0.0; 2])) {
                    return Err(bad("cliff direction", "it needs a direction"));
                }
                Ok(())
            }
            Brush::Hole { .. } => Ok(()),
            Brush::Paint { strength, .. } => within("paint strength", strength, 0.0, 1.0).map(drop),
            Brush::BlendPaint { amount } => within("blend", amount, 0.0, 1.0).map(drop),
            Brush::CopyPaint { from, strength } => {
                check_path(1, from.iter())?;
                within("stamp strength", strength, 0.0, 1.0).map(drop)
            }
        }
    }

    /// How many samples or cells to each side a smoothing looks at.
    fn reach(&self) -> usize {
        (f64::from(self.radius) / CELL / 4.0).round().max(1.0).min(6.0) as usize
    }

    /// New values for the ground the stroke reaches from segment `first` of
    /// its path on.
    pub(crate) fn draft(&self, base: &Ground, first: usize) -> Result<Draft> {
        self.check()?;
        let path: Vec<[f64; 2]> = self.path.iter().map(|p| p.map(f64::from)).collect();
        let start = base.blend_at(base.onto(path[0])).unwrap_or(0.0);
        let swath = Swath::new(path, f64::from(self.radius));
        let mut out = Draft::default();
        let middle = base.origin().map(|v| v + CELL / 2.0);
        if let Brush::Hole { fill } = self.brush {
            swath.scan(first, middle, CELL, base.cells(), |c, r, p| {
                out.visited += 1;
                if swath.near(p).distance <= f64::from(self.radius) {
                    out.holes.push((base.cell_index(c, r) as u32, !fill));
                }
            });
            return Ok(out);
        }
        if let Brush::Paint { material, strength } = self.brush {
            let full = base.only(material)?;
            swath.scan(first, middle, CELL, base.cells(), |c, r, p| {
                out.visited += 1;
                let w = f64::from(self.weight(swath.near(p).distance as f32)) * f64::from(strength);
                if w > 0.0 {
                    let i = base.cell_index(c, r);
                    out.hand.push((i as u32, toward(base.coat().hand[i], full, w)));
                }
            });
            return Ok(out);
        }
        if let Brush::BlendPaint { amount: share } | Brush::CopyPaint { strength: share, .. } = self.brush {
            let reach = self.reach();
            swath.scan(first, middle, CELL, base.cells(), |c, r, p| {
                out.visited += 1;
                let w = f64::from(self.weight(swath.near(p).distance as f32)) * f64::from(share);
                if w <= 0.0 {
                    return;
                }
                let to = match self.brush {
                    Brush::CopyPaint { from, .. } => {
                        let q = [0, 1].map(|k| p[k] + f64::from(from[k]) - f64::from(self.path[0][k]));
                        // Past the edge of the ground there is nothing to lay.
                        if base.onto(q) != q {
                            return;
                        }
                        base.cell_and_part(q).map(|(_, [x, y])| base.weights(x, y))
                    }
                    _ => Some(base.paint_round(c, r, reach)),
                };
                if let Some(to) = to {
                    let i = base.cell_index(c, r);
                    out.hand.push((i as u32, toward(base.coat().hand[i], to, w)));
                }
            });
            return Ok(out);
        }
        swath.scan(first, base.origin(), CELL, [base.columns(), base.rows()], |c, r, p| {
            out.visited += 1;
            let near = swath.near(p);
            let w = f64::from(self.weight(near.distance as f32));
            if w > 0.0 {
                let h = self.shape(base, [c, r], p, near, w, start);
                out.heights.push((base.sample_index(c, r) as u32, h.round() as i32));
            }
        });
        Ok(out)
    }

    /// The height, in height units, a sample at `p` takes under weight `w`.
    fn shape(&self, base: &Ground, [c, r]: [usize; 2], p: [f64; 2], near: Near, w: f64, start: f64) -> f64 {
        let h = f64::from(base.height(c, r));
        let toward = |target: f64, side: Side, amount: f64| if side.moves(h, target) { h + (target - h) * amount * w } else { h };
        match self.brush {
            Brush::Raise { by } => h + f64::from(by) * Z_UNITS * w,
            Brush::Smooth { amount } => {
                toward(average(base, c, r, self.reach()), Side::Both, f64::from(amount))
            }
            Brush::Flatten { to, amount, side, lean } => {
                let from = self.path[0].map(f64::from);
                let up = f64::from(lean[0]) * (p[0] - from[0]) + f64::from(lean[1]) * (p[1] - from[1]);
                toward(to.map_or(start, |z| f64::from(z) * Z_UNITS) + up * Z_UNITS, side, f64::from(amount))
            }
            Brush::CutOut { depth } => toward(start - f64::from(depth) * Z_UNITS, Side::Cut, 1.0),
            Brush::Noise { by, scale, octaves, seed, ridged } => {
                h + f64::from(by) * Z_UNITS * w * rough(seed, p, scale, octaves, ridged)
            }
            Brush::Cliff { by, wall, rough: wander, seed, facing } => {
                let mut left = near.left;
                if self.path.len() == 1 {
                    // A dab has no direction of its own.
                    let [x, y] = facing.unwrap_or([1.0, 0.0]).map(f64::from);
                    let from = self.path[0].map(f64::from);
                    left = (x * (p[1] - from[1]) - y * (p[0] - from[0])) / (x * x + y * y).sqrt();
                }
                if wander > 0.0 {
                    left += f64::from(wander) * rough(seed, p, 4.0, 3, false);
                }
                h + f64::from(by) * Z_UNITS * w * (left / f64::from(wall)).max(0.0).min(1.0)
            }
            Brush::Hole { .. } | Brush::Paint { .. } | Brush::BlendPaint { .. } | Brush::CopyPaint { .. } => h,
        }
    }
}

/// Seeded noise at a place, -1 to 1.
pub(crate) fn rough(seed: u32, p: [f64; 2], scale: f32, octaves: u32, ridged: bool) -> f64 {
    let q = p.map(|v| (v / f64::from(scale)) as f32);
    let n = f64::from(noise::fbm(seed, [q[0], q[1], 0.0], octaves));
    if ridged { 1.0 - 2.0 * n.abs() } else { n }
}

/// The average height round a sample, nearer ones counting more, in height
/// units. Whole-number sums, so the order of adding does not matter.
fn average(base: &Ground, c: usize, r: usize, reach: usize) -> f64 {
    let (mut sum, mut total) = (0i64, 0i64);
    for y in r.saturating_sub(reach)..=(r + reach).min(base.rows() - 1) {
        for x in c.saturating_sub(reach)..=(c + reach).min(base.columns() - 1) {
            let w = ((reach + 1 - x.abs_diff(c)) * (reach + 1 - y.abs_diff(r))) as i64;
            sum += w * i64::from(base.height(x, y));
            total += w;
        }
    }
    sum as f64 / total as f64
}

fn check_path<'a>(len: usize, mut values: impl Iterator<Item = &'a f32>) -> Result<()> {
    if len == 0 || len > MAX_POINTS {
        return Err(bad("path", format!("{len} points; it takes 1 to {MAX_POINTS}")));
    }
    if !values.all(|v| v.abs() <= 200_000.0) {
        return Err(bad("path", "a point is not on any map"));
    }
    Ok(())
}

/// A ramp, a road or a track: ground laid along a path whose points have
/// heights.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ramp {
    /// Two or more points; the height runs straight from one to the next.
    pub path: Vec<[f32; 3]>,
    /// The width of the flat part, in world units.
    pub width: f32,
    /// How far each bank takes to meet the ground, in world units.
    pub soft: f32,
    /// `Cut` only digs through what is above, `Fill` only builds up.
    #[serde(default)]
    pub side: Side,
}

impl Ramp {
    pub(crate) fn draft(&self, base: &Ground) -> Result<Draft> {
        let half = within("ramp width", self.width, 0.01, 2.0 * MAX_RADIUS)? / 2.0;
        let soft = within("ramp bank", self.soft, 0.0, MAX_RADIUS)?;
        check_path(self.path.len(), self.path.iter().flatten())?;
        if self.path.len() < 2 {
            return Err(bad("ramp", "it runs between two points or more"));
        }
        let z: Vec<f64> = self.path.iter().map(|p| f64::from(p[2])).collect();
        let swath = Swath::new(self.path.iter().map(|p| [f64::from(p[0]), f64::from(p[1])]).collect(), half + soft);
        let mut out = Draft::default();
        swath.scan(0, base.origin(), CELL, [base.columns(), base.rows()], |c, r, p| {
            out.visited += 1;
            let near = swath.near(p);
            let w = if near.distance <= half {
                1.0
            } else if soft > 0.0 {
                f64::from(Falloff::Smooth.weight(((near.distance - half) / soft) as f32))
            } else {
                0.0
            };
            let h = f64::from(base.height(c, r));
            let (a, b) = (z[near.segment], z[near.segment + 1]);
            let target = f64::from(units(a + (b - a) * near.along));
            if w > 0.0 && self.side.moves(h, target) {
                out.heights.push((base.sample_index(c, r) as u32, (h + (target - h) * w).round() as i32));
            }
        });
        Ok(out)
    }
}
