//! Pieces that run into each other (docs/apps/studio/building-tool.md,
//! "Checks"). Every wall is laid out from its main plane, so what stands out
//! of one wall near a corner may stand in what stands out of the next.

use std::collections::BTreeMap;

use crate::geom::{EMPTY, Vec2, Vec3, add, clipped, extent, grow, scale};
use crate::make::Stand;
use crate::need::{Need, What};
use crate::role::Role;

/// How much two pieces may share along x and along y. Pilasters that meet in
/// a corner share as much as they stand out.
const INTO: f32 = 0.5;
/// The cells they are compared by: along a wall, and up.
const CELL: f32 = 0.125;
const BAND: f32 = 0.5;
/// How near a wall a piece is looked at at all.
const BESIDE: f32 = 2.0;
/// The cells a piece closes at least of a wall it is part of.
const CLOSES: usize = 4;

/// Two pieces in one place.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Crowd {
    pub stands: [usize; 2],
    /// The middle of what they share, and its size along x and y.
    pub at: Vec3,
    pub size: Vec2,
}

/// The walls a piece is part of, one of each room: the one it was put there
/// for, else the one it closes the most of.
pub(crate) fn walls_of(needs: &[Need], stand: &Stand) -> Vec<usize> {
    if !matches!(
        stand.role,
        Role::Wall | Role::Doorway | Role::Buttress | Role::Broken
    ) {
        return Vec::new();
    }
    let mut best: BTreeMap<[usize; 2], (usize, usize)> = BTreeMap::new();
    for (n, need) in needs.iter().enumerate() {
        let Some([f, r, _]) = need.wall else { continue };
        let closes = if need.name == stand.placed.closes {
            usize::MAX
        } else if is_beside(need, stand) {
            let mut on = need.sheet();
            need.draw(&stand.faces, &mut on);
            on.count()
        } else {
            0
        };
        let most = best.get(&[f, r]).map_or(CLOSES - 1, |b| b.0);
        if closes > most {
            best.insert([f, r], (closes, n));
        }
    }
    best.into_values().map(|(_, n)| n).collect()
}

fn is_beside(need: &Need, stand: &Stand) -> bool {
    let mut wall = EMPTY;
    for [u, v] in [[0.0, 0.0], need.size] {
        grow(&mut wall, need.point([u, v, 0.0]));
    }
    (0..3).all(|k| {
        stand.bounds[0][k] < wall[1][k] + BESIDE && stand.bounds[1][k] > wall[0][k] - BESIDE
    })
}

/// Where two pieces share more of a room than they may.
pub(crate) fn meet(needs: &[Need], a: &Stand, b: &Stand) -> Option<(Vec3, Vec2)> {
    let low: Vec3 = std::array::from_fn(|k| a.bounds[0][k].max(b.bounds[0][k]));
    let high: Vec3 = std::array::from_fn(|k| a.bounds[1][k].min(b.bounds[1][k]));
    if (0..2).any(|k| high[k] - low[k] <= INTO) || high[2] - low[2] <= 0.1 {
        return None;
    }
    let room = |n: usize| needs[n].wall.map(|[f, r, _]| [f, r]);
    let pairs = a.on.iter().flat_map(|&m| b.on.iter().map(move |&n| [m, n]));
    pairs
        .filter(|&[m, n]| m != n && room(m) == room(n))
        .find_map(|[m, n]| {
            let first = Relief::of(&needs[m], a, [low, high]);
            let second = Relief::of(&needs[n], b, [low, high]);
            shared(&first, &second, [low, high])
        })
}

/// Every two pieces that run into each other.
pub(crate) fn crowds(needs: &[Need], stands: &[Stand]) -> Vec<Crowd> {
    let mut out = Vec::new();
    for (j, b) in stands.iter().enumerate() {
        for (i, a) in stands[..j].iter().enumerate() {
            if let Some((at, size)) = meet(needs, a, b) {
                out.push(Crowd {
                    stands: [i, j],
                    at,
                    size,
                });
            }
        }
    }
    out
}

/// How far a piece stands out of a wall, a stretch of it.
struct Relief<'a> {
    need: &'a Need,
    /// The first cell along, and how many.
    from: usize,
    wide: usize,
    bands: usize,
    out: Vec<f32>,
}

impl<'a> Relief<'a> {
    /// Of `stand` out of `need`, where it passes the box `round`.
    fn of(need: &'a Need, stand: &Stand, round: [Vec3; 2]) -> Relief<'a> {
        debug_assert!(need.what == What::Wall);
        let [low, high] = round;
        let corners = [
            low,
            [high[0], low[1], low[2]],
            [low[0], high[1], low[2]],
            high,
        ];
        let along = corners.map(|p| need.place(p)[0].clamp(0.0, need.size[0]) / CELL);
        let from = along.into_iter().fold(f32::INFINITY, f32::min) as usize;
        let to = along.into_iter().fold(0.0, f32::max).ceil() as usize;
        let wide = to.saturating_sub(from);
        let bands = (need.size[1] / BAND - 1e-3).ceil().max(0.0) as usize;
        let mut relief = Relief {
            need,
            from,
            wide,
            bands,
            out: vec![0.0; wide * bands],
        };
        for face in &stand.faces {
            relief.draw(&face.map(|p| need.place(p)));
        }
        relief
    }

    fn draw(&mut self, face: &[Vec3; 3]) {
        let mut bounds = EMPTY;
        for &p in face {
            grow(&mut bounds, p);
        }
        if bounds[1][2] <= 0.0 {
            return;
        }
        let cells = |k: usize, side: f32, first: usize, count: usize| {
            let least = first as f32;
            let end = (first + count) as f32;
            let low = (bounds[0][k] / side).clamp(least, end) as usize;
            let high = (bounds[1][k] / side).ceil().clamp(least, end) as usize;
            low..high
        };
        for band in cells(1, BAND, 0, self.bands) {
            for i in cells(0, CELL, self.from, self.wide) {
                // Less a little, so what ends where a cell starts is not in
                // it.
                let (u, v) = (i as f32 * CELL, band as f32 * BAND);
                let cell = [
                    [u + 1e-3, v + 1e-3, f32::NEG_INFINITY],
                    [u + CELL - 1e-3, v + BAND - 1e-3, f32::INFINITY],
                ];
                let place = band * self.wide + i - self.from;
                for p in clipped(face, &cell, 0..2) {
                    self.out[place] = self.out[place].max(p[2]);
                }
            }
        }
    }

    /// Whether a point is between the wall's plane and the piece's front.
    fn holds(&self, p: Vec3, band: usize) -> bool {
        let [u, _, out] = self.need.place(p);
        if u < 0.0 || out <= 0.0 {
            return false;
        }
        let i = (u / CELL) as usize;
        i >= self.from
            && i < self.from + self.wide
            && out < self.out[band * self.wide + i - self.from]
    }
}

/// The most two pieces share at one height.
fn shared(a: &Relief, b: &Relief, [low, high]: [Vec3; 2]) -> Option<(Vec3, Vec2)> {
    let count = [0, 1].map(|k| ((high[k] - low[k]) / CELL).ceil() as usize);
    let mut best: Option<(usize, Vec3, Vec2)> = None;
    for band in 0..a.bands.min(b.bands) {
        let mut bounds = EMPTY;
        let mut cells = 0;
        for j in 0..count[1] {
            for i in 0..count[0] {
                let [x, y] = [i, j].map(|c| (c as f32 + 0.5) * CELL);
                let p = [low[0] + x, low[1] + y, a.need.origin[2]];
                if a.holds(p, band) && b.holds(p, band) {
                    cells += 1;
                    grow(&mut bounds, p);
                }
            }
        }
        if cells == 0 {
            continue;
        }
        let size = extent(&bounds);
        let size = [size[0] + CELL, size[1] + CELL];
        let much = size[0] > INTO && size[1] > INTO && cells as f32 * CELL * CELL >= INTO * INTO;
        if much && best.is_none_or(|b| cells > b.0) {
            let middle = scale(add(bounds[0], bounds[1]), 0.5);
            let up = (band as f32 + 0.5) * BAND;
            best = Some((cells, add(middle, [0.0, 0.0, up]), size));
        }
    }
    best.map(|(_, at, size)| (at, size))
}

#[cfg(test)]
#[path = "crowd_tests.rs"]
mod tests;
