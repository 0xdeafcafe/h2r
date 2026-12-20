//! Retail ground over a Delta destination. The destination's own surface
//! keeps its large shapes (the canyon, its banks, the shelves, the ports)
//! and everything the route and the installation stand on; away from them
//! its smaller shapes give way to retail relief: a chain of varied Delta
//! windows laid along the destination (`region::retail_field`).
//! Design: docs/apps/studio-director/retail-ground.md, "In the game".

use super::super::region::retail_field::{self, Field, LOW_PASS};
use super::super::region::retail_ground::Style;
use super::{BED, Layout, Point, ease, mix};

/// The span of the destination the retail regions cover, local u: three
/// 64 wu regions joined over 16 wu, clear of both ports' throats.
pub(super) const SPAN: [f32; 2] = [24., 184.];
/// The destination's surface is kept this far from every route line and
/// stop, wu, and gives way fully to retail ground this much further out.
const KEEP: f32 = 9.;
const RAMP: f32 = 8.;
/// Stops (the yard, deck, side room, arrivals) keep a disc this wide, wu.
const STOP: f32 = 6.;
/// Sample spacing, wu (the patches').
const STEP: f32 = 0.5;
/// The rows of the mainland grid, local v: the patches' -3..3.
const V: [f32; 2] = [-96., 96.];

/// A destination's surface with its retail ground: final heights on the
/// patches' 0.5 wu lattice over the mainland, local u from 0.
pub(super) struct Overlay {
    cols: usize,
    rows: usize,
    heights: Vec<f32>,
    /// The regions laid, for the destination's report: each its origin
    /// and the two retail windows drawn on (level, window origin, turn).
    pub report: serde_json::Value,
}

impl Overlay {
    /// The height at local `(u, y)`, when it is on the grid.
    pub(super) fn at(&self, u: f32, y: f32) -> Option<f32> {
        let (c, r) = (u / STEP, (y - V[0]) / STEP);
        if c < -0.01 || r < -0.01 {
            return None;
        }
        let (c, r) = (c.round() as usize, r.round() as usize);
        (c < self.cols && r < self.rows).then(|| self.heights[r * self.cols + c])
    }
}

impl Layout {
    /// Every line the route, the crews and the checks walk, and the stops
    /// they stand at, world: as `assemble` lays them.
    fn walked(&self) -> (Vec<Vec<Point>>, Vec<Point>) {
        let x = self.x;
        let y = self.side() * self.depth();
        let mut lines = vec![
            (0..=self.len as i32).step_by(2).map(|u| self.line(u as f32, false)).collect::<Vec<_>>(),
            (0..=96).step_by(2).map(|u| self.line(u as f32, true)).collect(),
        ];
        let yard = [x + 96., 0., BED];
        let deck = [x + 116., y, BED];
        lines.push(vec![yard, [x + 76., y * 0.4, BED], [x + 62., y, BED], [x + 68., y, BED], [x + 104., y, BED], deck]);
        // The checks' walks around the installation (check.rs: the east
        // return, the dispatch shortcut, the loading turn) and the fork's
        // crosslink from rim to wash.
        let s = self.side();
        let back = y + s * 7.5;
        lines.push(vec![deck, [x + 126.75, y, BED], [x + 126.75, back, BED], [x + 107.4, back, BED], [x + 107.4, y, BED], [x + 111.4, y, BED], [x + 111.4, 3. * s, BED], yard]);
        lines.push(vec![yard, [x + 105.15, 3. * s, BED], [x + 105.15, 19.35 * s, BED], [x + 105.15, y, BED], deck]);
        lines.push(vec![self.line(super::CROSSING, false), self.line(super::CROSSING, true)]);
        let mut stops = vec![yard, deck, [x + 8., 0., BED], [x + self.len, 0., BED]];
        if let Some(environment) = self.design.environment
            && let Some(path) = pathfind::incursion::environment::route(self.index as u8, environment.offset() * self.side() as i32)
        {
            stops.extend([path.outbound[0], *path.outbound.last().unwrap()]);
            lines.extend([path.outbound, path.back, path.intel, path.drive]);
        }
        let side = self.side();
        stops.extend([12., 16., 21.].map(|v| [x + 140., side * v, BED]));
        stops.extend([(-8., -8.), (-4., -8.), (4., -8.), (8., -8.)].map(|(a, b)| [yard[0] + a, yard[1] + b * side, BED]));
        (lines, stops)
    }

    /// The overlay for a Delta destination when the Director has a Delta
    /// library installed; `None` keeps the procedural surface.
    pub(super) fn retail(&self) -> Option<Overlay> {
        if self.index == 0 || self.design.biome != Some(super::super::Biome::Delta) {
            return None;
        }
        if self.design.environment.is_some_and(super::super::Environment::is_coast) {
            return None;
        }
        let library = retail_field::installed(Style::Delta)?;
        let cols = (self.len / STEP) as usize + 1;
        let rows = ((V[1] - V[0]) / STEP) as usize + 1;
        let at = |c: usize, r: usize| (c as f32 * STEP, V[0] + r as f32 * STEP);
        let mut surface = Vec::with_capacity(cols * rows);
        for r in 0..rows {
            for c in 0..cols {
                let (u, y) = at(c, r);
                surface.push(self.sample(u, y)[0]);
            }
        }
        let low = retail_field::blur(&surface, cols, rows, (LOW_PASS / STEP / 2.) as usize);
        // Distance to what is walked: marked on the grid, then spread.
        let (lines, stops) = self.walked();
        let mut dist = vec![f32::INFINITY; cols * rows];
        let mut mark = |p: [f32; 2], radius: f32| {
            let (u, y) = (p[0] - self.x, p[1]);
            let reach = (radius / STEP).ceil() as i64;
            let (c0, r0) = ((u / STEP).round() as i64, ((y - V[0]) / STEP).round() as i64);
            for dr in -reach..=reach {
                for dc in -reach..=reach {
                    let (c, r) = (c0 + dc, r0 + dr);
                    if c < 0 || r < 0 || c >= cols as i64 || r >= rows as i64 {
                        continue;
                    }
                    let d = ((dc * dc + dr * dr) as f32).sqrt() * STEP - radius;
                    let k = r as usize * cols + c as usize;
                    dist[k] = dist[k].min(d.max(0.));
                }
            }
        };
        for line in &lines {
            for w in line.windows(2) {
                let n = ((w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]) / (STEP * 0.5)).ceil().max(1.) as usize;
                for i in 0..=n {
                    let t = i as f32 / n as f32;
                    mark([w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t], 0.);
                }
            }
        }
        for s in &stops {
            mark([s[0], s[1]], STOP);
        }
        // The installation and its stores, from the yard's line back past
        // the deck.
        let far = self.side() * (self.depth() + 12.);
        for r in 0..rows {
            for c in 0..cols {
                let (u, y) = at(c, r);
                if (100. ..=132.).contains(&u) && y * far >= 0. && y.abs() <= far.abs() {
                    dist[r * cols + c] = 0.;
                }
            }
        }
        chamfer(&mut dist, cols, rows);
        let seed = self.index.wrapping_mul(0x9e37_79b9) ^ self.design.shape.map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])) ^ self.design.kind as u32;
        let field = Field::lay(&library, [self.x + SPAN[0], V[0], self.x + SPAN[1], V[1]], seed);
        let heights = (0..cols * rows)
            .map(|k| {
                let (u, y) = at(k % cols, k / cols);
                let along = ease((u - SPAN[0] - 4.) / 12.) * (1. - ease((u - SPAN[1] + 16.) / 12.));
                let w = along * ease((dist[k] - KEEP) / RAMP);
                match field.at(self.x + u, y) {
                    Some(f) if w > 0. => mix(surface[k], low[k] + f, w),
                    _ => surface[k],
                }
            })
            .collect();
        let report = serde_json::json!({ "span": SPAN, "overlap": retail_field::OVERLAP, "regions": field.regions });
        Some(Overlay { cols, rows, heights, report })
    }
}

/// Spreads distances (wu) from the marked samples across the grid:
/// a two-pass chamfer with steps of 1 and sqrt 2 samples.
fn chamfer(d: &mut [f32], cols: usize, rows: usize) {
    let (a, b) = (STEP, STEP * std::f32::consts::SQRT_2);
    for r in 0..rows {
        for c in 0..cols {
            let k = r * cols + c;
            let mut v = d[k];
            if c > 0 {
                v = v.min(d[k - 1] + a);
            }
            if r > 0 {
                v = v.min(d[k - cols] + a);
                if c > 0 {
                    v = v.min(d[k - cols - 1] + b);
                }
                if c + 1 < cols {
                    v = v.min(d[k - cols + 1] + b);
                }
            }
            d[k] = v;
        }
    }
    for r in (0..rows).rev() {
        for c in (0..cols).rev() {
            let k = r * cols + c;
            let mut v = d[k];
            if c + 1 < cols {
                v = v.min(d[k + 1] + a);
            }
            if r + 1 < rows {
                v = v.min(d[k + cols] + a);
                if c + 1 < cols {
                    v = v.min(d[k + cols + 1] + b);
                }
                if c > 0 {
                    v = v.min(d[k + cols - 1] + b);
                }
            }
            d[k] = v;
        }
    }
}
