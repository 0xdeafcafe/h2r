//! The brush engine: a stroke as coverage, before any colour.
//!
//! A [`PaintBrush`] is stamped along the pointer's path into a sheet of
//! coverage of its own ([`BrushStroke`]), and whoever paints (the document,
//! a mesh) puts its colour through that sheet over the pixels as they were
//! when the stroke began. So opacity caps a whole stroke however often it
//! crosses itself, and flow is how much of the way there one stamp goes, as
//! CS4 has them.
//!
//! The sheet is in tiles, made as the stroke reaches them: a stroke costs
//! what it touches, whatever the picture's size.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::blend::BlendMode;
use crate::brush::{Falloff, Walker, round_cover};
use crate::color::Channels;
use crate::error::Error;
use crate::mesh::{MeshHit, MeshMap, MeshStamp, Trail};
use crate::rect::Rect;
use crate::tiles::{MAX_SIZE, TILE, check_size};

/// A place the pointer was, in pixels (a pixel's centre at `x + 0.5`), and
/// how hard it pressed (0 to 1; a mouse is 1).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub x: f32,
    pub y: f32,
    #[serde(default = "full")]
    pub pressure: f32,
}

fn full() -> f32 {
    1.0
}

impl Sample {
    pub const fn new(x: f32, y: f32, pressure: f32) -> Sample {
        Sample { x, y, pressure }
    }

    fn validate(&self) -> Result<(), Error> {
        // Far enough off the largest picture for any drag, near enough that
        // the way there is not walked for ever.
        let limit = 4.0 * MAX_SIZE as f32;
        if ![self.x, self.y].iter().all(|v| v.abs() <= limit) {
            return Err(Error::Params(format!(
                "the stroke point {}, {} is not near the picture",
                self.x, self.y
            )));
        }
        if !(0.0..=1.0).contains(&self.pressure) {
            return Err(Error::Params(format!(
                "a pressure of {} is not in 0 to 1",
                self.pressure
            )));
        }
        Ok(())
    }
}

impl From<[f32; 2]> for Sample {
    fn from(p: [f32; 2]) -> Sample {
        Sample::new(p[0], p[1], 1.0)
    }
}

/// What pressing harder does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pressure {
    pub size: bool,
    pub opacity: bool,
    pub flow: bool,
    /// The share of the brush's size at no pressure, 0 to 1.
    pub least_size: f32,
}

/// How the stamps of one stroke build on each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Build {
    /// Each goes `flow` of the way that is left to the opacity.
    #[default]
    Flow,
    /// A pixel has the greatest cover of the stamps on it: a stroke never
    /// builds up where it crosses itself, and has a stamp on every point.
    Greatest,
}

/// Where else on the flat picture a stroke paints as it goes. A stroke on a
/// model goes over its own seams, and has none of this.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Across {
    /// The other side of the picture's middle too, as a mirror has it.
    pub mirror: bool,
    /// What goes over an edge comes in at the opposite one.
    pub repeat: bool,
}

/// A brush's own picture: how much each of its pixels paints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tip {
    width: u32,
    height: u32,
    cover: Vec<u8>,
}

impl Tip {
    /// A tip of `width * height` bytes, 255 where it paints whole.
    pub fn new(width: u32, height: u32, cover: Vec<u8>) -> Result<Tip, Error> {
        check_size(width, height)?;
        if cover.len() != width as usize * height as usize {
            return Err(Error::Rect(format!(
                "a {width}x{height} tip needs {} bytes, got {}",
                width as usize * height as usize,
                cover.len()
            )));
        }
        Ok(Tip {
            width,
            height,
            cover,
        })
    }

    /// A tip from a picture: black paints whole and white not at all, as
    /// CS4 defines a brush; a clear pixel paints nothing.
    pub fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Tip, Error> {
        let cover = rgba
            .chunks_exact(4)
            .map(|p| {
                let luma = crate::Channel::Luma.of([p[0], p[1], p[2], p[3]]);
                ((u32::from(255 - luma) * u32::from(p[3]) + 127) / 255) as u8
            })
            .collect();
        Tip::new(width, height, cover)
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// The tip and its halves down to a pixel, so a small stamp of a large
    /// tip is an average of it.
    fn levels(&self) -> Vec<Level> {
        let (wide, high) = (self.width as f32, self.height as f32);
        let mut out = vec![Level {
            w: self.width as usize,
            h: self.height as usize,
            wide,
            high,
            v: self.cover.iter().map(|v| f32::from(*v) / 255.0).collect(),
        }];
        while let Some(up) = out.last().filter(|l| l.w > 1 || l.h > 1) {
            let (w, h) = (up.w.div_ceil(2), up.h.div_ceil(2));
            let mut v = Vec::with_capacity(w * h);
            for y in 0..h {
                for x in 0..w {
                    // Past the edge of an odd side there is nothing.
                    let sum: f32 = [(0, 0), (1, 0), (0, 1), (1, 1)]
                        .iter()
                        .map(|(i, j)| up.at((2 * x + i) as i64, (2 * y + j) as i64))
                        .sum();
                    v.push(sum * 0.25);
                }
            }
            let (wide, high) = (up.wide * 0.5, up.high * 0.5);
            out.push(Level {
                w,
                h,
                wide,
                high,
                v,
            });
        }
        out
    }
}

#[derive(Clone, Debug)]
struct Level {
    w: usize,
    h: usize,
    /// The tip's own size at this level, not rounded up to whole pixels.
    wide: f32,
    high: f32,
    v: Vec<f32>,
}

impl Level {
    fn at(&self, x: i64, y: i64) -> f32 {
        if x < 0 || y < 0 || x >= self.w as i64 || y >= self.h as i64 {
            return 0.0;
        }
        self.v[y as usize * self.w + x as usize]
    }

    /// The tip at a point of it, between its pixels.
    fn between(&self, x: f32, y: f32) -> f32 {
        let (x, y) = (x - 0.5, y - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (s, t) = (x - x0, y - y0);
        let (i, j) = (x0 as i64, y0 as i64);
        let top = self.at(i, j) * (1.0 - s) + self.at(i + 1, j) * s;
        let low = self.at(i, j + 1) * (1.0 - s) + self.at(i + 1, j + 1) * s;
        top * (1.0 - t) + low * t
    }
}

/// A brush of the picture document and of mesh painting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaintBrush {
    /// Across, in pixels: a round tip's diameter, a picture's longer side.
    pub size: f32,
    /// 0 is a soft edge across the whole radius, 1 a hard one. A tip
    /// picture has its own edge.
    pub hardness: f32,
    /// The most a stroke covers, 0 to 1.
    pub opacity: f32,
    /// How much of the way there one stamp goes, 0 to 1.
    pub flow: f32,
    /// Distance between stamps as a fraction of `size`.
    pub spacing: f32,
    /// How round the tip is: its height as a share of its width.
    pub roundness: f32,
    /// The tip's turn, clockwise in degrees.
    pub angle: f32,
    pub falloff: Falloff,
    pub build: Build,
    pub pressure: Pressure,
    pub colour: [u8; 4],
    /// How the colour meets the layer painted.
    pub blend: BlendMode,
    /// The channels written.
    pub channels: Channels,
    pub across: Across,
    /// The tip's picture; without one the tip is round.
    #[serde(skip)]
    pub tip: Option<Arc<Tip>>,
}

impl Default for PaintBrush {
    fn default() -> Self {
        PaintBrush {
            size: 16.0,
            hardness: 0.8,
            opacity: 1.0,
            flow: 1.0,
            spacing: 0.25,
            roundness: 1.0,
            angle: 0.0,
            falloff: Falloff::Smooth,
            build: Build::Flow,
            pressure: Pressure::default(),
            colour: [0, 0, 0, 255],
            blend: BlendMode::Normal,
            channels: Channels::ALL,
            across: Across::default(),
            tip: None,
        }
    }
}

impl PaintBrush {
    /// Checks the parameters are finite and in range.
    pub fn validate(&self) -> Result<(), Error> {
        let within = |what: &str, v: f32, lo: f32, hi: f32| {
            if v.is_finite() && v >= lo && v <= hi {
                Ok(())
            } else {
                Err(Error::Params(format!("{what} {v} is not in {lo} to {hi}")))
            }
        };
        within("size", self.size, 0.0, 4096.0)?;
        within("hardness", self.hardness, 0.0, 1.0)?;
        within("opacity", self.opacity, 0.0, 1.0)?;
        within("flow", self.flow, 0.0, 1.0)?;
        within("spacing", self.spacing, 0.0, 10.0)?;
        within("roundness", self.roundness, 0.01, 1.0)?;
        within("angle", self.angle, -360.0, 360.0)?;
        within("least_size", self.pressure.least_size, 0.0, 1.0)?;
        if self.size <= 0.0 {
            return Err(Error::Params("a brush needs a size".to_owned()));
        }
        if !self.channels.any() {
            return Err(Error::Params("no channel is written".to_owned()));
        }
        Ok(())
    }

    /// Its size at a pressure.
    pub(crate) fn size_at(&self, pressure: f32) -> f32 {
        if !self.pressure.size {
            return self.size;
        }
        let least = self.pressure.least_size;
        self.size * (least + (1.0 - least) * pressure)
    }

    /// The most a stamp at a pressure covers, and how much of the way there
    /// it goes.
    fn strength(&self, pressure: f32) -> (f32, f32) {
        let on = |by: bool, v: f32| if by { v * pressure } else { v };
        (
            on(self.pressure.opacity, self.opacity),
            on(self.pressure.flow, self.flow),
        )
    }

    /// Distance between stamps at a pressure, in pixels (at least half).
    fn step(&self, pressure: f32) -> f32 {
        (self.size_at(pressure) * self.spacing).max(0.5)
    }
}

/// The coverage of a stroke in progress.
#[derive(Clone, Debug)]
pub struct BrushStroke {
    brush: PaintBrush,
    tip: Vec<Level>,
    /// The cosine and sine of the tip's angle.
    turn: (f32, f32),
    walker: Walker,
    /// Where it is on a model, when it is painted on one.
    trail: Trail,
    bounds: Rect,
    /// The sheet, a full tile of 0 to 1 for each tile reached.
    sheet: BTreeMap<(u32, u32), Vec<f32>>,
}

impl BrushStroke {
    /// A stroke over a picture of `width` by `height`.
    pub fn new(brush: &PaintBrush, width: u32, height: u32) -> Result<BrushStroke, Error> {
        brush.validate()?;
        check_size(width, height)?;
        let turn = if brush.angle == 0.0 {
            (1.0, 0.0)
        } else {
            let a = brush.angle.to_radians();
            (a.cos(), a.sin())
        };
        Ok(BrushStroke {
            brush: brush.clone(),
            tip: brush.tip.as_ref().map(|t| t.levels()).unwrap_or_default(),
            turn,
            walker: Walker::default(),
            trail: Trail::default(),
            bounds: Rect::new(0, 0, width, height),
            sheet: BTreeMap::new(),
        })
    }

    /// Extends the stroke to `s`. Returns the rectangles whose coverage may
    /// have changed, each inside one tile.
    pub fn to(&mut self, s: Sample) -> Result<Vec<Rect>, Error> {
        s.validate()?;
        let mut dabs = Vec::new();
        let brush = &self.brush;
        self.walker
            .to([s.x, s.y, s.pressure], &|p| brush.step(p), &mut |d| {
                dabs.push(d);
            });
        if brush.build == Build::Greatest {
            dabs.push([s.x, s.y, s.pressure]);
        }
        let mut touched = BTreeMap::new();
        for d in dabs {
            self.dab(d, &mut touched);
        }
        Ok(touched.into_values().collect())
    }

    /// Extends the stroke to a place on a model, whose map is of a picture of
    /// this size. Returns what [`BrushStroke::to`] does.
    pub fn to_model(&mut self, map: &MeshMap, hit: &MeshHit) -> Result<Vec<Rect>, Error> {
        self.over_model(map, hit, &mut |_| {})
    }

    /// Has the next place on a model begin anew.
    pub(crate) fn lift(&mut self) {
        self.trail.lift();
    }

    /// [`BrushStroke::to_model`], with each stamp for `see` before it is
    /// laid.
    pub(crate) fn over_model(
        &mut self,
        map: &MeshMap,
        hit: &MeshHit,
        see: &mut dyn FnMut(&MeshStamp),
    ) -> Result<Vec<Rect>, Error> {
        if (map.width(), map.height()) != (self.bounds.w, self.bounds.h) {
            return Err(Error::Params(format!(
                "the model is laid on {}x{}, the picture is {}x{}",
                map.width(),
                map.height(),
                self.bounds.w,
                self.bounds.h
            )));
        }
        let stamps = self.trail.go(&mut self.walker, &self.brush, map, hit)?;
        let mut touched = BTreeMap::new();
        for s in &stamps {
            see(s);
            self.lay(s, &mut touched);
        }
        Ok(touched.into_values().collect())
    }

    /// Lays a stamp whose pixels are worked out already.
    fn lay(&mut self, s: &MeshStamp, touched: &mut BTreeMap<(u32, u32), Rect>) {
        let (most, flow) = self.brush.strength(s.pressure);
        for &(x, y, c) in &s.pixels {
            let tile = (x / TILE, y / TILE);
            let sheet = self
                .sheet
                .entry(tile)
                .or_insert_with(|| vec![0.0; (TILE * TILE) as usize]);
            let a = &mut sheet[within_tile(x, y)];
            *a = built(self.brush.build, *a, c, most, flow);
            let r = Rect::new(x, y, 1, 1);
            touched
                .entry(tile)
                .and_modify(|t| *t = t.union(r))
                .or_insert(r);
        }
    }

    /// The coverage of the pixels of `r`, which lies inside one tile.
    pub fn cover(&self, r: Rect) -> Vec<f32> {
        let mut out = Vec::with_capacity(r.w as usize * r.h as usize);
        let sheet = self.sheet.get(&(r.x / TILE, r.y / TILE));
        for y in r.y..r.bottom() {
            for x in r.x..r.right() {
                out.push(sheet.map_or(0.0, |s| s[within_tile(x, y)]));
            }
        }
        out
    }

    /// Every rectangle of a tile the stroke has reached.
    pub(crate) fn reached(&self) -> Vec<Rect> {
        self.sheet
            .keys()
            .map(|(tx, ty)| Rect::new(tx * TILE, ty * TILE, TILE, TILE).intersect(self.bounds))
            .collect()
    }

    /// Lays a stamp, and the ones it has across the picture.
    fn dab(&mut self, [x, y, p]: [f32; 3], touched: &mut BTreeMap<(u32, u32), Rect>) {
        let (w, h) = (self.bounds.w as f32, self.bounds.h as f32);
        let Across { mirror, repeat } = self.brush.across;
        for (x, flip) in [(x, false), (w - x, true)] {
            if flip && !mirror {
                continue;
            }
            if !repeat {
                self.stamp([x, y, p], flip, touched);
                continue;
            }
            let (x, y) = (x.rem_euclid(w), y.rem_euclid(h));
            for dy in [-h, 0.0, h] {
                for dx in [-w, 0.0, w] {
                    self.stamp([x + dx, y + dy, p], flip, touched);
                }
            }
        }
    }

    /// Lays one stamp, turned over left to right when `flip`.
    fn stamp(
        &mut self,
        [x, y, p]: [f32; 3],
        flip: bool,
        touched: &mut BTreeMap<(u32, u32), Rect>,
    ) {
        let size = self.brush.size_at(p);
        if size <= 0.0 {
            return;
        }
        let (most, flow) = self.brush.strength(p);
        // A picture reaches its corners, a round tip its rim.
        let reach = if self.tip.is_empty() {
            size * 0.5 + 1.0
        } else {
            size * std::f32::consts::FRAC_1_SQRT_2 + 1.0
        };
        let x0 = (x - reach).floor().max(0.0) as u32;
        let y0 = (y - reach).floor().max(0.0) as u32;
        let x1 = ((x + reach).ceil().max(0.0) as u32).min(self.bounds.w);
        let y1 = ((y + reach).ceil().max(0.0) as u32).min(self.bounds.h);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let whole = Rect::new(x0, y0, x1 - x0, y1 - y0);
        let tip = self.level(size);
        for ty in y0 / TILE..=(y1 - 1) / TILE {
            for tx in x0 / TILE..=(x1 - 1) / TILE {
                let part = Rect::new(tx * TILE, ty * TILE, TILE, TILE).intersect(whole);
                let (brush, turn, tips) = (&self.brush, self.turn, &self.tip);
                let sheet = self
                    .sheet
                    .entry((tx, ty))
                    .or_insert_with(|| vec![0.0; (TILE * TILE) as usize]);
                for py in part.y..part.bottom() {
                    for px in part.x..part.right() {
                        let (dx, dy) = (px as f32 + 0.5 - x, py as f32 + 0.5 - y);
                        let dx = if flip { -dx } else { dx };
                        // Into the tip's own upright axes.
                        let u = dx * turn.0 + dy * turn.1;
                        let v = (dy * turn.0 - dx * turn.1) / brush.roundness;
                        let c = match tip {
                            None => round_cover(
                                brush.falloff,
                                size * 0.5,
                                brush.hardness,
                                (u * u + v * v).sqrt(),
                            ),
                            Some(i) => {
                                let l = &tips[i];
                                let k = l.wide.max(l.high) / size;
                                l.between(u * k + l.wide * 0.5, v * k + l.high * 0.5)
                            }
                        };
                        if c <= 0.0 {
                            continue;
                        }
                        let a = &mut sheet[within_tile(px, py)];
                        *a = built(brush.build, *a, c, most, flow);
                    }
                }
                touched
                    .entry((tx, ty))
                    .and_modify(|r| *r = r.union(part))
                    .or_insert(part);
            }
        }
    }

    /// The level of the tip's picture a stamp of `size` reads: the smallest
    /// that is still as large as the stamp. `None` for a round tip.
    fn level(&self, size: f32) -> Option<usize> {
        if self.tip.is_empty() {
            return None;
        }
        let i = self.tip.iter().rposition(|l| l.wide.max(l.high) >= size);
        Some(i.unwrap_or(0))
    }
}

/// What a pixel's coverage `was` is once a stamp covers `c` of it.
fn built(build: Build, was: f32, c: f32, most: f32, flow: f32) -> f32 {
    match build {
        Build::Flow => was.max(was + (most - was) * c * flow),
        Build::Greatest => was.max(c * most * flow),
    }
}

fn within_tile(x: u32, y: u32) -> usize {
    ((y % TILE) * TILE + x % TILE) as usize
}
