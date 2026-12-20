//! Retail ground over a Delta destination. The destination's own surface
//! keeps its large shapes (the canyon, its banks, the shelves, the ports)
//! and everything the route and the installation stand on; away from them
//! its smaller shapes give way to retail relief: a chain of varied Delta
//! windows laid along the destination (`region::retail_field`).
//! Design: docs/apps/studio-director/retail-ground.md, "In the game".

use super::super::region::retail_field::{self, Field, LOW_PASS};
use super::super::region::retail_ground::{Area, Style, place_in};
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
/// The paint reads slope over this span where retail ground leads, wu.
const SHADE: f32 = 3.;
/// Banks take retail ground from this far inside each port, local u.
const BANKS: f32 = 8.;
/// A bank is where the destination's low-passed surface stands this far
/// above the bed, fully this much higher, wu...
const BANK_FOOT: f32 = 3.;
const BANK_RISE: f32 = 8.;
/// ...and its retail cliffs are lifted this much, so the skyline stays up.
const BANK_LIFT: f32 = 3.;
/// A bank's retail relief digs at most this far below the destination's
/// own bank and stands at most this far above it, wu: banks rise, and stay
/// inside the patch height range.
const BANK_DIG: f32 = 2.;
const BANK_TOP: f32 = 20.;
/// On the coast retail ground takes the land down to this far below the
/// bed, wu: the bed and above, not the beach and the sea.
const COAST_FOOT: f32 = 0.5;
/// A screening block rises to its height over this much inside its
/// footprint, wu.
const SCREEN_EDGE: f32 = 1.;
/// ...and keeps this far off every walked line, wu, before rising over
/// the next 1: the roads' wheel tracks (1.25 off the centre, `check.rs`)
/// stay even. The sight lines run 3 to 5 wu inside the rim road.
const SCREEN_CLEAR: f32 = 2.;
/// Scenery stands only where retail ground leads at least this much
/// (before the keep mask)...
const DRESS: f32 = 0.9;
/// ...at least the first of these from a walked line, wu; a quarter of
/// each class stands out to the second, in the walker's sightline.
/// Trees are 1 + [`SIGHTLINE`] times likelier on the first rise.
const SIGHT: [f32; 2] = [10., 24.];
const SIGHTLINE: f32 = 6.;
/// At most this many of a scenery class in a destination: the live
/// object budget.
const DRESS_CAP: usize = 64;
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
    /// The heights smoothed over [`SHADE`] where retail ground leads, for
    /// the paint's slope: a shape's face, not each bump.
    shade: Vec<f32>,
    /// How far retail ground leads each sample, 0 to 1.
    weight: Vec<f32>,
    /// The regions laid, for the destination's report: each its origin
    /// and the two retail windows drawn on (level, window origin, turn).
    pub report: serde_json::Value,
    /// Whether the retail paint (grass or moss, rock, cliff by the slope of
    /// a shape) takes the ground.
    pub paint: bool,
    /// Whether sand tiles keep their own paint: the coast.
    pub keep_sand: bool,
}

impl Overlay {
    /// The height, the paint's smoothed height and the retail weight at
    /// local `(u, y)`, when it is on the grid.
    pub(super) fn at(&self, u: f32, y: f32) -> Option<[f32; 3]> {
        let (c, r) = (u / STEP, (y - V[0]) / STEP);
        if c < -0.01 || r < -0.01 {
            return None;
        }
        let (c, r) = (c.round() as usize, r.round() as usize);
        (c < self.cols && r < self.rows).then(|| {
            let k = r * self.cols + c;
            [self.heights[k], self.shade[k], self.weight[k]]
        })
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
        // The fortress rooms walked before the bridge (check.rs, "fortress
        // ingress"): the road and a lane 11.25 wu in, 52 to 28 wu short of
        // the exit (`place.rs`, `end`).
        let end = if self.index == super::super::MAX_INDEX { self.len - 44. } else { self.len };
        let room = |back: f32, offset: f32| {
            let [rx, ry, _] = self.line(end - back, false);
            [rx, ry - offset * ry.signum(), BED]
        };
        lines.push([(52., 0.), (52., 11.25), (48., 11.25), (40., 11.25), (32., 11.25), (28., 11.25), (28., 0.)].map(|(b, o)| room(b, o)).to_vec());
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

    /// The retail family this destination is laid on: Delta's for a Delta
    /// destination inland, the beach family's for the coast, when that
    /// family's library is installed.
    pub(in super::super) fn retail_style(&self) -> Option<Style> {
        let coast = self.design.environment.is_some_and(super::super::Environment::is_coast);
        let style = if coast {
            Style::Beach
        } else if self.design.biome == Some(super::super::Biome::Delta) {
            Style::Delta
        } else {
            return None;
        };
        (self.index != 0 && retail_field::installed(style).is_some()).then_some(style)
    }

    /// Whether this destination is laid on Delta's retail ground, which
    /// also takes the bank rock kit and the station pieces it replaces.
    pub(in super::super) fn retail_leads(&self) -> bool {
        self.retail_style() == Some(Style::Delta)
    }

    /// The overlay for a destination with a [`Self::retail_style`]; `None`
    /// keeps the procedural surface.
    pub(super) fn retail(&self) -> Option<Overlay> {
        let style = self.retail_style()?;
        let library = retail_field::installed(style)?;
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
        let banks = Field::lay_banks(&library, [self.x + BANKS, V[0], self.x + self.len - BANKS, V[1]], seed ^ 0xba45);
        // Where the destination's own large shapes rise above the bed, its
        // banks: retail cliffs and ledges from the steep windows ride them,
        // lifted so the skyline stays up.
        let bank: Vec<f32> = low.iter().map(|z| ease((z - BED - BANK_FOOT) / BANK_RISE)).collect();
        let mut detail = vec![0f32; cols * rows];
        let mut reach = vec![0f32; cols * rows];
        let weight: Vec<f32> = (0..cols * rows)
            .map(|k| {
                let (u, y) = at(k % cols, k / cols);
                let mid = field.at(self.x + u, y).map_or(0., |_| ease((u - SPAN[0] - 4.) / 12.) * (1. - ease((u - SPAN[1] + 16.) / 12.)));
                let side = banks.at(self.x + u, y).map_or(0., |_| ease((u - BANKS - 4.) / 10.) * (1. - ease((u - self.len + BANKS + 14.) / 10.))) * bank[k];
                let f = if mid > 0. { field.at(self.x + u, y).unwrap_or(0.) } else { 0. };
                let b = banks.at(self.x + u, y).unwrap_or(0.).clamp(-BANK_DIG, BANK_TOP) + BANK_LIFT;
                let share = if mid + side > 0. { side / (mid + side) } else { 0. };
                detail[k] = mix(f, b, share);
                // On the coast, only the land: the beach, the shallows and
                // the sea keep their own grades.
                let land = if style == Style::Beach { ease((low[k] - BED + COAST_FOOT) / 1.5) } else { 1. };
                // On the coast's bed the relief only rises: dunes, knolls
                // and grass rises, no ponds.
                if style == Style::Beach && low[k] < BED + 2. {
                    detail[k] = detail[k].max(0.);
                }
                reach[k] = mid.max(side) * land;
                reach[k] * ease((dist[k] - KEEP) / RAMP)
            })
            .collect();
        let heights: Vec<f32> = (0..cols * rows).map(|k| if weight[k] > 0. { mix(surface[k], low[k] + detail[k], weight[k]) } else { surface[k] }).collect();
        // Where the veranda gives way, a retail bank screens the yard and
        // the exit from the rim (`Self::screen`): it stands over the ground
        // and is painted as a face.
        let screen: Vec<f32> = (0..cols * rows).map(|k| { let (u, y) = at(k % cols, k / cols); self.screen(u, y) * ease(dist[k] - SCREEN_CLEAR) }).collect();
        // Its top carries the retail relief, so it reads as ledges.
        let heights: Vec<f32> = (0..cols * rows).map(|k| if screen[k] > 0. { heights[k].max(BED + screen[k] + detail[k].clamp(-1., 2.) * ease(screen[k] / 4.)) } else { heights[k] }).collect();
        let weight: Vec<f32> = weight.iter().zip(&screen).map(|(w, s)| w.max(ease(s / 2.))).collect();
        let smooth = retail_field::blur(&heights, cols, rows, (SHADE / STEP / 2.) as usize);
        let shade = (0..cols * rows).map(|k| mix(heights[k], smooth[k], weight[k])).collect();
        let objects = self.dress(style, &heights, &reach, &dist, seed);
        let report = serde_json::json!({ "span": SPAN, "overlap": retail_field::OVERLAP, "regions": field.regions, "objects": objects });
        Some(Overlay { cols, rows, heights, shade, weight, report, paint: true, keep_sand: style == Style::Beach })
    }
}

impl Layout {
    /// Scenery by the retail placement model on the retail ground off the
    /// walked lines (lead over [`DRESS`], at least [`SIGHT`]`[0]` from a
    /// line), at most [`DRESS_CAP`] of a class, world positions:
    /// `{tag, class, pos, yaw}` for `sim.spawn`. Trees favour the walker's
    /// sightline: [`SIGHT`] off the lines, on the first rise above the bed.
    fn dress(&self, style: Style, heights: &[f32], reach: &[f32], dist: &[f32], seed: u32) -> Vec<serde_json::Value> {
        let Some(model) = retail_field::model(style) else { return Vec::new() };
        let cols = (self.len / STEP) as usize + 1;
        let grid = |u: f32, y: f32| {
            let (c, r) = ((u / STEP).round().max(0.) as usize, ((y - V[0]) / STEP).round().max(0.) as usize);
            (r.min(heights.len() / cols - 1)) * cols + c.min(cols - 1)
        };
        let (u0, u1) = (BANKS, self.len - BANKS);
        let (along, across) = ((u1 - u0) as usize, (V[1] - V[0]) as usize);
        let centre = |c: usize| (u0 + (c % along) as f32 + 0.5, V[0] + (c / along) as f32 + 0.5);
        let open: Vec<bool> = (0..along * across).map(|c| { let (u, y) = centre(c); let k = grid(u, y); reach[k] >= DRESS && dist[k] >= SIGHT[0] }).collect();
        let clear: Vec<f32> = (0..along * across).map(|c| { let (u, y) = centre(c); dist[grid(u, y)] }).collect();
        // Trees favour the first rise above the bed.
        let groves: Vec<f32> = (0..along * across)
            .map(|c| {
                let (u, y) = centre(c);
                let rise = heights[grid(u, y)] - BED;
                1. + SIGHTLINE * ease((rise - 0.5) / 2.) * (1. - ease((rise - 10.) / 4.))
            })
            .collect();
        let z = |x: f32, y: f32| heights[grid(x - self.x, y)];
        // First the walker's sightline, [`SIGHT`] off the lines: a share of
        // each class there, so groves stand where the road sees them...
        let band: Vec<bool> = open.iter().zip(&clear).map(|(o, d)| *o && *d <= SIGHT[1]).collect();
        let near = Area { cols: along, rows: across, origin: [self.x + u0, V[0]], open: band, clear: clear.clone(), groves: groves.clone(), z: &z };
        let mut placed = place_in(style, &model, &near, u64::from(seed) ^ 0x51e1_7e5e, DRESS_CAP / 4);
        // ...then the rest of the ground, around them.
        let open = (0..along * across)
            .map(|c| {
                let (x, y) = (self.x + u0 + (c % along) as f32 + 0.5, V[0] + (c / along) as f32 + 0.5);
                open[c] && placed.iter().all(|o| (o.pos[0] - x).hypot(o.pos[1] - y) >= 3.)
            })
            .collect();
        let area = Area { cols: along, rows: across, origin: [self.x + u0, V[0]], open, clear, groves, z: &z };
        placed.extend(place_in(style, &model, &area, u64::from(seed) ^ 0xd3e5_5ed0, DRESS_CAP - DRESS_CAP / 4));
        placed
            .into_iter()
            .map(|o| {
                let r = |v: f32| (v * 100.).round() / 100.;
                serde_json::json!({"tag": o.tag, "class": pathfind::terrain::CLASSES[o.class], "pos": o.pos.map(r), "yaw": r(o.yaw)})
            })
            .collect()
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

/// Slope, degrees, where Delta's moss gives way to rock on retail ground,
/// and where rock gives way to cliff: a shape's face, read from the
/// smoothed heights (`SHADE`), so rolling ground stays moss.
const MOSS_SLOPE: f32 = 32.;
const CLIFF_SLOPE: f32 = 46.;

/// Cell `k`'s weights where retail ground leads: moss, rock, cliff by the
/// slope of the smoothed surface (the patch samples' first value), with
/// noise breaking the edges. `at` is the cell's world XY.
pub(super) fn paint(shade: &[[f32; 5]], k: usize, at: [f32; 2]) -> [u8; 4] {
    use crate::director::terrain::SAMPLES;
    let z = |i: usize| shade[i][0];
    let dz = (z(k + SAMPLES + 1) - z(k)).abs().max((z(k + 1) - z(k + SAMPLES)).abs());
    let slope = (dz / (STEP * std::f32::consts::SQRT_2)).atan().to_degrees();
    let n = forge_shapes::noise::fbm(5, [at[0] / 6., at[1] / 6., 0.], 3);
    let moss = 1. - ease((slope - MOSS_SLOPE + 6. * n) / 12.);
    let cliff = ease((slope - CLIFF_SLOPE + 6. * n) / 8.);
    let rock = (1. - moss - cliff).max(0.);
    let total = (moss + rock + cliff).max(1e-3);
    let c = (cliff / total * 255.).round() as u8;
    let r = ((rock / total * 255.).round() as u8).min(255 - c);
    [255 - c - r, r, c, 0]
}

impl Layout {
    /// Whether a retail bank stands in for the veranda: a Delta destination
    /// on retail ground whose kit has one and whose checks walk it (no
    /// environment: `check.rs` walks the veranda where the deck is 23 off).
    pub(in super::super) fn screens(&self) -> bool {
        self.retail_leads() && self.design.shape.is_some() && self.design.scale == super::super::Scale::Compact && self.design.environment.is_none()
    }

    /// The screening bank's height above the bed at local `(u, y)`, 0 off
    /// it. Its blocks stand where the veranda's masses do (`veranda.rs`),
    /// leaving the dismount open: down u 64 from the rim road to v 9, east
    /// along v 9 to the mouth at u 76. The block beside the dismount screens
    /// the yard from the rim, the return at the mouth and the headland
    /// screen the exit (`check.rs`, `veranda_walk`).
    pub(in super::super) fn screen(&self, u: f32, y: f32) -> f32 {
        if !self.screens() {
            return 0.;
        }
        let v = y * -self.side();
        let rim = self.line(64., self.design.approach == super::super::Approach::Split)[1].abs();
        let blocks = [
            // The west wall behind the dismount.
            ([56., 62.6], [3., rim - 4.], 12.),
            // Beside the dismount, up to the rim road's inner edge (the
            // walked-line clearance carves the road out).
            ([65.6, 79.], [10.6, rim + 3.], 9.),
            // South of the walk to the mouth.
            ([61., 74.], [2.8, 7.4], 8.),
            // The return at the mouth.
            ([76.5, 79.], [5., 10.], 5.5),
            // The outer headland.
            ([85., 92.], [13., rim + 3.], 15.),
        ];
        blocks
            .iter()
            .map(|([u0, u1], [v0, v1], h)| {
                let inside = (u - u0).min(u1 - u).min(v - v0).min(v1 - v);
                if inside < 0. { 0. } else { h * ease(inside / SCREEN_EDGE) }
            })
            .fold(0., f32::max)
    }
}
