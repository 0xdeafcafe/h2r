//! Rules that paint by themselves: by slope, height, the way the ground
//! faces, distance from water, curve and noise.
//!
//! A rule is worked out from the sheet alone, so it follows every change to
//! it. [`Stale`] finds the cells a change can reach, and only those are
//! worked out again.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::brush::rough;
use crate::edit::Edit;
use crate::paint::{MAX_MATERIALS, Paint, Weights, yes};
use crate::sheet::{Bits, CELL, CELLS, Ground, Z_UNITS};
use crate::{Result, bad, within};

/// The most rules a ground has.
pub const MAX_RULES: usize = 16;
/// The most tests a rule has.
pub const MAX_TESTS: usize = 8;
/// The furthest from water a rule looks, in world units.
pub const MAX_WATER: f32 = 64.0;

/// Ground flatter than this faces no way at all, in degrees.
const FLAT: f64 = 5.0;
/// The size of the patches a ragged edge breaks into, in world units.
const RAGGED: f32 = 3.0;

fn one() -> f32 {
    1.0
}

/// Lays one material where every one of its tests holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    /// Its place in [`Paint::materials`].
    pub material: usize,
    #[serde(default = "yes")]
    pub on: bool,
    /// How much of what is under it a rule covers, 0 to 1.
    #[serde(default = "one")]
    pub strength: f32,
    /// How far noise breaks up its soft edges, 0 to 1. What is wholly in or
    /// wholly out stays so.
    #[serde(default)]
    pub ragged: f32,
    /// With none, it paints everywhere.
    #[serde(default)]
    pub when: Vec<When>,
}

/// A test of the ground: something about it is between two values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct When {
    pub by: By,
    /// No lower limit when not given.
    #[serde(default)]
    pub from: Option<f32>,
    /// No upper limit when not given.
    #[serde(default)]
    pub to: Option<f32>,
    /// How wide each limit is: the test is half met at the limit, and goes
    /// from not at all to wholly over this much about it.
    #[serde(default)]
    pub soft: f32,
}

/// What a [`When`] measures.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    /// Degrees from level.
    Slope,
    /// World height.
    Height,
    /// Degrees between the way the ground falls and a direction, 0 to 180.
    /// Level ground faces no way, so it never passes.
    Facing { toward: [f32; 2] },
    /// World units from the water's edge, 0 in the water. Without water it
    /// never passes.
    Water,
    /// How far the ground stands above what is `reach` world units round it.
    /// Below 0 is a hollow, above 0 a ridge.
    Curve { reach: f32 },
    /// Seeded noise, -1 to 1, with patches of about `scale` world units.
    Noise {
        scale: f32,
        #[serde(default)]
        seed: u32,
    },
}

impl Rule {
    /// A rule at full strength with clean edges.
    pub fn new(material: usize, when: Vec<When>) -> Rule {
        Rule { material, on: true, strength: 1.0, ragged: 0.0, when }
    }

    pub(crate) fn check(&self, materials: usize) -> Result<()> {
        if self.material >= materials {
            return Err(bad("rule", format!("there is no material {}; the list has {materials}", self.material)));
        }
        if self.when.len() > MAX_TESTS {
            return Err(bad("rule", format!("{} tests; it takes up to {MAX_TESTS}", self.when.len())));
        }
        within("rule strength", self.strength, 0.0, 1.0)?;
        within("ragged edge", self.ragged, 0.0, 1.0)?;
        self.when.iter().try_for_each(When::check)
    }

    /// Whether it paints anything at all.
    fn works(&self, paint: &Paint) -> bool {
        self.on && self.strength > 0.0 && paint.materials[self.material].shown
    }
}

impl When {
    fn check(&self) -> Result<()> {
        let (lo, hi) = match self.by {
            By::Slope => (0.0, 90.0),
            By::Height => (-4_096.0, 4_096.0),
            By::Facing { toward } => {
                if !toward.iter().all(|v| v.abs() <= 1e6) || toward.iter().all(|v| v.abs() < 1e-6) {
                    return Err(bad("facing", "it needs a direction"));
                }
                (0.0, 180.0)
            }
            By::Water => (0.0, MAX_WATER),
            By::Curve { reach } => {
                within("curve reach", reach, CELL as f32, 16.0)?;
                (-128.0, 128.0)
            }
            By::Noise { scale, .. } => {
                within("noise size", scale, 0.1, 1_024.0)?;
                (-1.0, 1.0)
            }
        };
        for v in [self.from, self.to].into_iter().flatten() {
            within("rule limit", v, lo, hi)?;
        }
        if let (Some(a), Some(b)) = (self.from, self.to) {
            if a > b {
                return Err(bad("rule limit", format!("it runs from {a} up to {b}, which is lower")));
            }
        }
        within("rule edge", self.soft, 0.0, hi - lo).map(drop)
    }

    /// How far a value passes, 0 to 1.
    fn weight(&self, v: f64) -> f64 {
        let soft = f64::from(self.soft);
        let side = |past: f64| {
            if soft > 0.0 {
                let t = (past / soft + 0.5).max(0.0).min(1.0);
                t * t * (3.0 - 2.0 * t)
            } else if past >= 0.0 {
                1.0
            } else {
                0.0
            }
        };
        self.from.map_or(1.0, |from| side(v - f64::from(from))) * self.to.map_or(1.0, |to| side(f64::from(to) - v))
    }
}

impl Paint {
    fn working(&self) -> impl Iterator<Item = &Rule> {
        self.rules.iter().filter(|r| r.works(self))
    }

    fn tests(&self) -> impl Iterator<Item = &When> {
        self.working().flat_map(|r| &r.when)
    }

    /// How far from water the rules look, in world units; `None` when they
    /// do not.
    fn water_reach(&self) -> Option<f64> {
        self.tests()
            .filter(|t| t.by == By::Water)
            .map(|t| f64::from(t.from.unwrap_or(0.0).max(t.to.unwrap_or(0.0))) + f64::from(t.soft) / 2.0)
            .reduce(f64::max)
    }
}

/// The angle whose tangent is `t`, in degrees, for `t` of 0 or more; from
/// sums, products and roots alone, so it is the same on every machine.
pub(crate) fn angle(t: f64) -> f64 {
    // Halving the angle three times leaves 11.25 degrees at most, where the
    // series is good to 1e-12.
    let x = (0..3).fold(t, |x, _| x / (1.0 + (1.0 + x * x).sqrt()));
    let sum = [15.0, 13.0, 11.0, 9.0, 7.0, 5.0, 3.0, 1.0].iter().fold(0.0, |sum, k| 1.0 / k - x * x * sum);
    x * sum * 8.0 * 180.0 / std::f64::consts::PI
}

/// The cells a curve of `reach` compares with, each with its opposite, so a
/// plain slope has no curve.
fn round_about(reach: f32) -> [[i64; 2]; 4] {
    let straight = (f64::from(reach) / CELL).round().max(1.0);
    let (k, d) = (straight as i64, (straight * std::f64::consts::FRAC_1_SQRT_2).round().max(1.0) as i64);
    [[k, 0], [0, k], [d, d], [d, -d]]
}

/// What the tests read of one cell.
struct Here {
    cell: [usize; 2],
    middle: [f64; 2],
    /// Rise over run along x and y.
    rise: [f64; 2],
    slope: f64,
}

impl Here {
    fn new(g: &Ground, cell: [usize; 2]) -> Here {
        let [c, r] = cell;
        let [sw, se, nw, ne] = [[c, r], [c + 1, r], [c, r + 1], [c + 1, r + 1]].map(|[c, r]| f64::from(g.height(c, r)));
        let run = 2.0 * CELL * Z_UNITS;
        let rise = [(se + ne - sw - nw) / run, (nw + ne - sw - se) / run];
        let slope = angle((rise[0] * rise[0] + rise[1] * rise[1]).sqrt());
        Here { cell, middle: g.cell_middle(cell), rise, slope }
    }

    fn passes(&self, g: &Ground, test: &When, shore: Option<&Shore>) -> f64 {
        match test.by {
            By::Slope => test.weight(self.slope),
            By::Height => test.weight(four(g, self.cell) as f64 / (4.0 * Z_UNITS)),
            By::Facing { toward } => {
                let steep = (self.rise[0] * self.rise[0] + self.rise[1] * self.rise[1]).sqrt();
                if steep == 0.0 {
                    return 0.0;
                }
                let [x, y] = toward.map(f64::from);
                let len = (x * x + y * y).sqrt();
                // Two unit vectors: the way down, and the way asked for.
                let (a, b) = (self.rise.map(|v| -v / steep), [x / len, y / len]);
                let length = |v: [f64; 2]| (v[0] * v[0] + v[1] * v[1]).sqrt();
                let (apart, along) = (length([a[0] - b[0], a[1] - b[1]]), length([a[0] + b[0], a[1] + b[1]]));
                let off = if along > 1e-9 { 2.0 * angle(apart / along) } else { 180.0 };
                test.weight(off) * (self.slope / FLAT).min(1.0)
            }
            By::Water => shore.map_or(0.0, |s| test.weight(s.distance(self.cell))),
            By::Curve { reach } => {
                let [w, h] = g.cells().map(|n| n as i64);
                let at = |x: i64, y: i64| (x >= 0 && y >= 0 && x < w && y < h).then(|| four(g, [x as usize, y as usize]));
                let [c, r] = self.cell.map(|v| v as i64);
                let (mut round, mut n) = (0, 0);
                for [x, y] in round_about(reach) {
                    if let (Some(a), Some(b)) = (at(c + x, r + y), at(c - x, r - y)) {
                        round += a + b;
                        n += 2;
                    }
                }
                let above = n * four(g, self.cell) - round;
                test.weight(if n > 0 { above as f64 / (n as f64 * 4.0 * Z_UNITS) } else { 0.0 })
            }
            By::Noise { scale, seed } => test.weight(rough(seed, self.middle, scale, 4, false)),
        }
    }
}

/// Four times a cell's average height, in height units.
fn four(g: &Ground, [c, r]: [usize; 2]) -> i64 {
    [[c, r], [c + 1, r], [c, r + 1], [c + 1, r + 1]].iter().map(|&[c, r]| i64::from(g.height(c, r))).sum()
}

fn wet(g: &Ground, cell: [usize; 2], level: i32) -> bool {
    four(g, cell) < 4 * i64::from(level)
}

/// What the rules make of a cell, as shares that add up to 1.
fn ruled(g: &Ground, cell: [usize; 2], shore: Option<&Shore>) -> [f64; MAX_MATERIALS] {
    let paint = g.paint();
    let mut out = [0.0; MAX_MATERIALS];
    out[0] = 1.0;
    let mut here = None;
    for rule in paint.working() {
        let here = here.get_or_insert_with(|| Here::new(g, cell));
        let mut w = 1.0;
        for test in &rule.when {
            w *= here.passes(g, test, shore);
            if w == 0.0 {
                break;
            }
        }
        if rule.ragged > 0.0 && w > 0.0 && w < 1.0 {
            let noise = rough(0x9a17 + rule.material as u32, here.middle, RAGGED, 3, false);
            w = (w + f64::from(rule.ragged) * noise * 4.0 * w * (1.0 - w)).max(0.0).min(1.0);
        }
        w *= f64::from(rule.strength);
        for v in &mut out {
            *v *= 1.0 - w;
        }
        out[rule.material] += w;
    }
    out
}

/// How far the cells of a box are from water.
struct Shore {
    first: [usize; 2],
    size: [usize; 2],
    /// The square of the distance to the nearest wet cell, in cells.
    squared: Vec<i64>,
}

/// More cells than any box is wide.
const FAR: i64 = 1 << 14;

impl Shore {
    /// For the cells `lo` to `hi`, right up to `reach` world units; what is
    /// further off is only known to be.
    fn of(g: &Ground, level: i32, lo: [usize; 2], hi: [usize; 2], reach: f64) -> Shore {
        let round = (reach / CELL).ceil() as usize + 2;
        let first = lo.map(|v| v.saturating_sub(round));
        let last = [0, 1].map(|a| (hi[a] + round).min(g.cells()[a] - 1));
        let size = [0, 1].map(|a| last[a] - first[a] + 1);
        let [w, h] = size;
        // Up and down each column first, then along each row the lowest of
        // the parabolas the columns give (Meijster's distance transform).
        let mut up = vec![FAR; w * h];
        for r in 0..h {
            for c in 0..w {
                up[r * w + c] = if wet(g, [first[0] + c, first[1] + r], level) {
                    0
                } else if r > 0 {
                    (up[(r - 1) * w + c] + 1).min(FAR)
                } else {
                    FAR
                };
            }
        }
        for i in (0..w * (h - 1)).rev() {
            up[i] = up[i].min(up[i + w] + 1);
        }
        let mut squared = vec![0; w * h];
        // Each parabola on the lower edge, and the first cell it is lowest at.
        let mut edge: Vec<(usize, usize)> = Vec::with_capacity(w);
        for r in 0..h {
            let row = &up[r * w..(r + 1) * w];
            let of = |x: usize, i: usize| (x as i64 - i as i64).pow(2) + row[i] * row[i];
            edge.clear();
            for u in 0..w {
                while edge.last().is_some_and(|&(i, from)| of(from, i) > of(from, u)) {
                    edge.pop();
                }
                match edge.last() {
                    None => edge.push((u, 0)),
                    Some(&(i, _)) => {
                        let (a, b) = (i as i64, u as i64);
                        let meet = (b * b - a * a + row[u] * row[u] - row[i] * row[i]).div_euclid(2 * (b - a)) + 1;
                        if meet < w as i64 {
                            edge.push((u, meet as usize));
                        }
                    }
                }
            }
            for x in (0..w).rev() {
                let Some(&(i, from)) = edge.last() else { break };
                squared[r * w + x] = of(x, i);
                if x == from {
                    edge.pop();
                }
            }
        }
        Shore { first, size, squared }
    }

    /// World units from the middle of a cell to the edge of the nearest wet
    /// one.
    fn distance(&self, cell: [usize; 2]) -> f64 {
        let [c, r] = [0, 1].map(|a| cell[a] - self.first[a]);
        match self.squared[r * self.size[0] + c] {
            0 => 0.0,
            d if d >= FAR * FAR => f64::INFINITY,
            d => (d as f64).sqrt() * CELL - CELL / 2.0,
        }
    }
}

/// The cells whose paint a change can reach.
pub(crate) struct Stale {
    all: bool,
    marked: Bits,
    cells: Vec<u32>,
    /// With rules that look for water: the cells whose ground moves, and
    /// whether each was wet.
    wet: Vec<([usize; 2], bool)>,
}

impl Stale {
    /// Everything, for a ground with no weights yet.
    pub fn all() -> Stale {
        Stale { all: true, marked: Bits::default(), cells: Vec::new(), wet: Vec::new() }
    }

    /// What `edit` can reach, read before it is on the ground.
    pub fn before(g: &Ground, edit: &Edit) -> Stale {
        let paint = g.paint();
        let reach = paint.water_reach();
        if edit.paint.is_some() || (edit.water.is_some() && reach.is_some()) {
            return Stale::all();
        }
        let mut out = Stale { all: false, marked: Bits::new(g.coat().mix.len()), cells: Vec::new(), wet: Vec::new() };
        let wide = g.cells()[0];
        // Without rules the shape of the ground changes nothing here.
        if paint.working().next().is_some() {
            for h in &edit.heights {
                let (c, r) = (h.at as usize % (wide + 1), h.at as usize / (wide + 1));
                for (dx, dy) in [(1, 1), (0, 1), (1, 0), (0, 0)] {
                    out.mark(g, [c as i64 - dx, r as i64 - dy]);
                }
            }
            let moved: Vec<[usize; 2]> = out.cells.iter().map(|&i| [i as usize % wide, i as usize / wide]).collect();
            for test in paint.tests() {
                let By::Curve { reach } = test.by else { continue };
                for [x, y] in round_about(reach) {
                    for &[c, r] in &moved {
                        out.mark(g, [c as i64 + x, r as i64 + y]);
                        out.mark(g, [c as i64 - x, r as i64 - y]);
                    }
                }
            }
            if let (Some(level), Some(_)) = (g.water_units(), reach) {
                out.wet = moved.into_iter().map(|cell| (cell, wet(g, cell, level))).collect();
            }
        }
        for h in &edit.hand {
            out.mark(g, [h.at as i64 % wide as i64, h.at as i64 / wide as i64]);
        }
        out
    }

    fn mark(&mut self, g: &Ground, [c, r]: [i64; 2]) {
        let [w, h] = g.cells().map(|n| n as i64);
        if c >= 0 && r >= 0 && c < w && r < h {
            let i = (r * w + c) as usize;
            if !self.marked.get(i) {
                self.marked.set(i, true);
                self.cells.push(i as u32);
            }
        }
    }

    /// Adds the land round every cell that became wet or dry.
    fn follow_water(&mut self, g: &Ground) {
        let (Some(level), Some(reach)) = (g.water_units(), g.paint().water_reach()) else { return };
        // A box a block, so a long stroke does not take in all it passes.
        let mut turned: BTreeMap<[usize; 2], [[usize; 2]; 2]> = BTreeMap::new();
        for (cell, was) in std::mem::take(&mut self.wet) {
            if wet(g, cell, level) != was {
                let [lo, hi] = turned.entry(cell.map(|v| v / CELLS)).or_insert([cell, cell]);
                for a in 0..2 {
                    lo[a] = lo[a].min(cell[a]);
                    hi[a] = hi[a].max(cell[a]);
                }
            }
        }
        let round = (reach / CELL).ceil() as i64 + 1;
        for [lo, hi] in turned.into_values() {
            for r in lo[1] as i64 - round..=hi[1] as i64 + round {
                for c in lo[0] as i64 - round..=hi[0] as i64 + round {
                    self.mark(g, [c, r]);
                }
            }
        }
    }

    /// Works out the paint of every cell here again, now the edit is on `g`,
    /// into `mix`, and marks the blocks (row by row) where it differs. Gives
    /// how many cells it looked at.
    pub fn repaint(mut self, g: &Ground, mix: &mut [Weights], touched: &mut [bool]) -> usize {
        self.follow_water(g);
        let (wide, across) = (g.cells()[0], g.blocks()[0]);
        let mut blocks: Vec<Vec<u32>> = vec![Vec::new(); touched.len()];
        let mut put = |i: u32| blocks[i as usize / wide / CELLS * across + i as usize % wide / CELLS].push(i);
        if self.all {
            (0..mix.len() as u32).for_each(&mut put);
        } else {
            self.cells.iter().copied().for_each(&mut put);
        }
        let water = g.water_units().zip(g.paint().water_reach());
        let mut looked = 0;
        for (cells, touched) in blocks.iter().zip(touched) {
            let place = |i: u32| [i as usize % wide, i as usize / wide];
            let Some(&first) = cells.first() else { continue };
            let shore = water.map(|(level, reach)| {
                let (mut lo, mut hi) = (place(first), place(first));
                for cell in cells.iter().map(|&i| place(i)) {
                    lo = [0, 1].map(|a| lo[a].min(cell[a]));
                    hi = [0, 1].map(|a| hi[a].max(cell[a]));
                }
                Shore::of(g, level, lo, hi, reach)
            });
            looked += cells.len() + shore.as_ref().map_or(0, |s| s.squared.len());
            for &i in cells {
                let now = g.paint().mix(ruled(g, place(i), shore.as_ref()), g.coat().hand[i as usize]);
                if mix[i as usize] != now {
                    mix[i as usize] = now;
                    *touched = true;
                }
            }
        }
        looked
    }
}
