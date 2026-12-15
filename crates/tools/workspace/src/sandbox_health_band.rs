//! The health band's shape: a strip that wraps a shield plate's outline
//! (docs/games/h1-runtime/health.md, "The health meter in the HUD").
//!
//! The plate is given as its rows' first and last shown texel. The band is
//! made from them in whole numbers only, so one plate always gives one band:
//!
//! 1. **The outline** ([`path`]) is the convex hull of the plate's texels,
//!    less its edge on the far side: the bottom edge for a band that wraps
//!    the top ([`Side::Above`]), the top edge for one that wraps the bottom.
//!    It runs from that edge's left end around the plate to its right end.
//! 2. **The band** is every texel whose centre is more than `gap` texels
//!    outside an edge of the outline and no further outside any edge than
//!    `gap` plus that edge's weight, in the plate's rows on the far side.
//!    An edge on the wrapped side that is nearer level than upright (the
//!    plate's long run) has the weight `long`, every other edge
//!    `thickness`. Its corners are mitred, so it turns on the outline's own
//!    angles, and the lighter run carries on beside the end of the heavier.
//! 3. **The cuts** split it into segments of one length along the outline
//!    ([`wrap`]). A cut is a quarter of the band's weight wide where it
//!    falls ([`cut_width`]). Near a level or upright edge it is a diagonal
//!    of texels across the band on that edge, rising to the right in the
//!    first half and falling in the second; on a slanted run
//!    it goes square across the band at its own place.
//! 4. **The cross** takes the place of the middle cut: a plus as high as
//!    the band is thick there, a cut's width clear on either side of it.
//!
//! A band that does not come apart into its segments is refused by name.

use std::collections::BTreeMap;

use crate::sandbox_health_meter::Side;

type Point = (i64, i64);

/// One texel of a band.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    /// Nothing is drawn: outside the band, or in a cut.
    Clear,
    /// A texel of the segment of this number, 0 the first to light.
    Segment(u8),
    /// A texel of the cross, which is always shown.
    Cross,
}

/// A band: its texels, and where its top left one is in the plate's texel
/// space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Band {
    pub origin: (i32, i32),
    pub width: usize,
    pub height: usize,
    pub cells: Vec<Cell>,
}

impl Band {
    /// The texel (`x`, `y`) from the band's top left; clear outside it.
    pub fn cell(&self, x: i64, y: i64) -> Cell {
        if !(0..self.width as i64).contains(&x) || !(0..self.height as i64).contains(&y) {
            return Cell::Clear;
        }
        self.cells[y as usize * self.width + x as usize]
    }

    /// How many texels segment `segment` has.
    #[cfg(test)]
    pub fn count(&self, segment: u8) -> usize {
        self.cells.iter().filter(|&&c| c == Cell::Segment(segment)).count()
    }

    /// The fill order texel (`x`, `y`) carries: a segment's own, and a
    /// clear texel's the highest of the segments it touches (corners too),
    /// so a filtered edge of an unlit segment never reads as lit.
    pub fn order(&self, x: usize, y: usize) -> Option<u8> {
        let (x, y) = (x as i64, y as i64);
        match self.cell(x, y) {
            Cell::Segment(n) => Some(n),
            Cell::Cross => None,
            Cell::Clear => {
                let mut best = None;
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        if let Cell::Segment(n) = self.cell(x + dx, y + dy) {
                            best = best.max(Some(n));
                        }
                    }
                }
                best
            }
        }
    }

    /// The band's rows as text: a segment's digit, `+` for the cross.
    #[cfg(test)]
    pub fn rows(&self) -> Vec<String> {
        self.cells
            .chunks(self.width.max(1))
            .map(|row| {
                row.iter()
                    .map(|cell| match cell {
                        Cell::Clear => ' ',
                        Cell::Segment(n) => char::from_digit(u32::from(*n), 36).unwrap_or('?'),
                        Cell::Cross => '+',
                    })
                    .collect()
            })
            .collect()
    }
}

fn turn(o: Point, a: Point, b: Point) -> i64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

/// One chain of the convex hull of `points` (sorted), left to right: over
/// the top for `way` 1 (rows run down), under the bottom for -1.
fn chain(points: &[Point], way: i64) -> Vec<Point> {
    let mut hull: Vec<Point> = Vec::new();
    for &p in points {
        while hull.len() >= 2 && way * turn(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0 {
            hull.pop();
        }
        hull.push(p);
    }
    hull
}

/// The outline a band on `side` of a plate follows, as texel corners: the
/// convex hull of the plate's `rows` (each row's first and last texel),
/// from the left end of the far edge around the plate to its right end.
pub fn path(rows: &BTreeMap<i32, (i32, i32)>, side: Side) -> Result<Vec<Point>, String> {
    let mut points: Vec<Point> = Vec::with_capacity(rows.len() * 4);
    for (&y, &(first, last)) in rows {
        let (y, a, b) = (i64::from(y), i64::from(first), i64::from(last) + 1);
        points.extend([(a, y), (a, y + 1), (b, y), (b, y + 1)]);
    }
    points.sort_unstable();
    points.dedup();
    let (near, far) = match side {
        Side::Above => (chain(&points, 1), chain(&points, -1)),
        Side::Below => (chain(&points, -1), chain(&points, 1)),
    };
    let edge = match side {
        Side::Above => far.iter().map(|p| p.1).max(),
        Side::Below => far.iter().map(|p| p.1).min(),
    };
    let edge = edge.ok_or("the shield plate shows no texel")?;
    let left = far.iter().position(|p| p.1 == edge).unwrap_or(0);
    let right = far.iter().rposition(|p| p.1 == edge).unwrap_or(0);
    let mut out: Vec<Point> = (1..=left).rev().map(|i| far[i]).collect();
    out.extend(near.iter().copied());
    out.extend((right..far.len() - 1).rev().map(|i| far[i]));
    out.dedup();
    if out.len() < 2 {
        return Err("the shield plate has no outline".into());
    }
    Ok(out)
}

/// The whole root of `n`.
fn root(n: i64) -> i64 {
    if n <= 0 {
        return 0;
    }
    let mut x = 1i64 << 32;
    loop {
        let y = (x + n / x) / 2;
        if y >= x {
            return x;
        }
        x = y;
    }
}

/// One edge of the outline.
struct Edge {
    from: Point,
    /// Its end less its start.
    by: Point,
    /// Its length squared, in texels.
    squared: i64,
    /// Where it starts along the outline and how long it is, in 256ths of
    /// a texel.
    start: i64,
    length: i64,
    /// The band's weight on it, in texels.
    weight: i64,
    /// How wide a cut across the band on it is ([`cut_width`]).
    cut: i64,
}

impl Edge {
    /// How far outside the edge the centre of texel (`x`, `y`) is, times
    /// twice the edge's length; `way` is 1 for an outline that runs over
    /// the top and -1 for one under the bottom.
    fn off(&self, x: i64, y: i64, way: i64) -> i64 {
        way * (self.by.1 * (2 * x + 1 - 2 * self.from.0) - self.by.0 * (2 * y + 1 - 2 * self.from.1))
    }

    fn steps(&self) -> i64 {
        self.by.0.abs() + self.by.1.abs()
    }

    /// Whether it is level or upright.
    fn straight(&self) -> bool {
        self.by.0 == 0 || self.by.1 == 0
    }

    /// How far from its ends a diagonal cut stays: the band's plain weight
    /// `thickness`, and half this edge's own.
    fn room(&self, thickness: i64) -> i64 {
        thickness.max((self.weight + 1) / 2)
    }
}

/// How wide a cut is across a band `weight` texels thick: a quarter of it
/// to the nearest texel, one at least (1 for 3 and 4, 2 for 7 and 10).
pub fn cut_width(weight: usize) -> usize {
    ((weight + 1) / 4).max(1)
}

/// The edge texel (`x`, `y`) is furthest outside: the first of equals.
fn owner(edges: &[Edge], x: i64, y: i64, way: i64) -> usize {
    let mut best = 0;
    for (i, edge) in edges.iter().enumerate().skip(1) {
        let (a, b) = (edge.off(x, y, way), edges[best].off(x, y, way));
        let (m, n) = (edge.squared, edges[best].squared);
        let further = match (a > 0, b > 0) {
            (true, false) => true,
            (true, true) => a * a * n > b * b * m,
            (false, false) => a * a * n < b * b * m,
            (false, true) => false,
        };
        if further {
            best = i;
        }
    }
    best
}

/// The edge the place `at` along the outline is on.
fn on(edges: &[Edge], at: i64) -> usize {
    edges.iter().position(|edge| at < edge.start + edge.length).unwrap_or(edges.len().saturating_sub(1))
}

/// Where a diagonal cut nearest `at` along the outline can sit: on a level
/// or upright edge, [`Edge::room`] texels or more from its ends. The edge,
/// the corner along it in texels, and how far from `at` that is in 256ths.
/// `None` when no edge has the room.
fn diagonal(edges: &[Edge], at: i64, thickness: i64) -> Option<(usize, i64, i64)> {
    let mut best: Option<(i64, usize, i64)> = None;
    for (i, edge) in edges.iter().enumerate() {
        let (steps, room) = (edge.steps(), edge.room(thickness));
        if !edge.straight() || steps < 2 * room {
            continue;
        }
        let along = at - edge.start;
        let step = if along > 0 { (2 * along + 256) / 512 } else { room };
        let step = step.clamp(room, steps - room);
        let miss = (at - (edge.start + step * 256)).abs();
        if best.is_none_or(|(least, _, _)| miss < least) {
            best = Some((miss, i, step));
        }
    }
    best.map(|(miss, i, step)| (i, step, miss))
}

/// The texels the band is worked out in.
#[derive(Clone, Copy)]
struct Frame {
    left: i64,
    top: i64,
    width: i64,
    height: i64,
}

impl Frame {
    fn at(self, x: i64, y: i64) -> Option<usize> {
        let (u, v) = (x - self.left, y - self.top);
        ((0..self.width).contains(&u) && (0..self.height).contains(&v)).then(|| (v * self.width + u) as usize)
    }

    /// Every texel, row by row: the order of [`Frame::at`]'s indices.
    fn texels(self) -> impl Iterator<Item = (i64, i64)> {
        (self.top..self.top + self.height).flat_map(move |y| (self.left..self.left + self.width).map(move |x| (x, y)))
    }
}

/// A texel of the cross, among the cut numbers.
const CROSS: u8 = u8::MAX;

/// The band on `side` of the plate whose `rows` are given (each row's
/// first and last texel): `gap` clear texels off its outline, `long` thick
/// along the plate's long run and `thickness` elsewhere, in `segments`
/// segments with the cross at their middle.
pub fn wrap(
    rows: &BTreeMap<i32, (i32, i32)>,
    side: Side,
    gap: usize,
    thickness: usize,
    long: usize,
    segments: usize,
) -> Result<Band, String> {
    let (g, t, k) = (gap as i64, thickness as i64, segments as i64);
    if t < 1 || long < thickness || !(4..=36).contains(&k) || k % 2 != 0 {
        return Err(format!("a health band of {segments} segments, {thickness} and {long} thick, is not made"));
    }
    let way = match side {
        Side::Above => 1,
        Side::Below => -1,
    };
    let line = path(rows, side)?;
    let mut edges = Vec::with_capacity(line.len() - 1);
    let mut total = 0i64;
    for pair in line.windows(2) {
        let by = (pair[1].0 - pair[0].0, pair[1].1 - pair[0].1);
        let squared = by.0 * by.0 + by.1 * by.1;
        // The wrapped side runs left to right: its edges nearer level than
        // upright are the long run.
        let weight = if by.0 > by.1.abs() { long } else { thickness };
        let length = root(squared << 16);
        edges.push(Edge {
            from: pair[0],
            by,
            squared,
            start: total,
            length,
            weight: weight as i64,
            cut: cut_width(weight) as i64,
        });
        total += length;
    }
    let (Some(&first), Some(&last)) = (rows.keys().next(), rows.keys().next_back()) else {
        return Err("the shield plate shows no texel".into());
    };
    let (first, last) = (i64::from(first), i64::from(last));
    let left = line.iter().map(|p| p.0).min().unwrap_or(0);
    let right = line.iter().map(|p| p.0).max().unwrap_or(0);
    let reach = g + edges.iter().map(|edge| edge.weight).max().unwrap_or(t);
    let frame = Frame {
        left: left - reach - 1,
        top: match side {
            Side::Above => first - reach - 1,
            Side::Below => first,
        },
        width: right - left + 2 * reach + 2,
        height: last - first + reach + 2,
    };

    let mut inside = vec![false; (frame.width * frame.height) as usize];
    for (i, (x, y)) in frame.texels().enumerate() {
        let (mut within, mut beyond) = (true, false);
        for edge in &edges {
            let off = edge.off(x, y, way);
            if off > 0 {
                let far = g + edge.weight;
                within &= off * off <= 4 * far * far * edge.squared;
                beyond |= off * off > 4 * g * g * edge.squared;
            }
        }
        inside[i] = within && beyond;
    }

    // The cross sits on the edge the outline's middle is on, which makes
    // room for it and its two clear sides out of the segments' length.
    let centre = on(&edges, total / 2);
    let (weight, clear) = (edges[centre].weight, edges[centre].cut);
    if edges[centre].by.1 != 0 {
        return Err("the shield plate's outline is not level at its middle".into());
    }
    if edges[centre].steps() < weight + 2 * clear {
        return Err("the shield plate's outline has no room for the cross at its middle".into());
    }
    let each = (total - ((weight + 2 * clear) << 8)) / k;
    if each <= 0 {
        return Err(format!("the shield plate's outline is too short for {segments} segments"));
    }

    // The cuts: 0 where there is none, else the cut's number or the cross.
    let mut mark = vec![0u8; inside.len()];
    for cut in 1..k {
        if cut == k / 2 {
            let edge = &edges[centre];
            let half = (weight + 1) / 2;
            let (lo, hi) = (half + clear, edge.steps() - (weight - half) - clear);
            let step = ((2 * (total / 2 - edge.start) + 256) / 512).clamp(lo, hi);
            let left = edge.from.0 + edge.by.0.signum() * step - half;
            let top = match side {
                Side::Above => edge.from.1 - g - weight,
                Side::Below => edge.from.1 + g,
            };
            let inset = weight / 3;
            let arm = |n: i64| (inset..weight - inset).contains(&n);
            for y in top..top + weight {
                for x in left - clear..left + weight + clear {
                    let i = frame
                        .at(x, y)
                        .filter(|&i| inside[i])
                        .ok_or("the health band is not straight where its cross sits")?;
                    let (u, v) = (x - left, y - top);
                    mark[i] = if (0..weight).contains(&u) && (arm(u) || arm(v)) { CROSS } else { cut as u8 };
                }
            }
            continue;
        }
        let rising = cut < k / 2;
        let at = if rising { cut * each } else { total - (k - cut) * each };
        if let Some((index, step, _)) = diagonal(&edges, at, t).filter(|&(_, _, miss)| 2 * miss <= each) {
            // A diagonal through the middle of the band's weight.
            let edge = &edges[index];
            let steps = edge.steps();
            let point = (edge.from.0 + edge.by.0 / steps * step, edge.from.1 + edge.by.1 / steps * step);
            let depth = g + (edge.weight + 1) / 2;
            let middle = (point.0 + way * edge.by.1.signum() * depth, point.1 - way * edge.by.0.signum() * depth);
            let span = 2 * (g + edge.weight) + 2 * edge.cut - 1;
            for (i, (x, y)) in frame.texels().enumerate() {
                if !inside[i] {
                    continue;
                }
                let past = if rising { x + y - (middle.0 + middle.1 - 1) } else { (middle.0 - middle.1) - (x - y) };
                if (0..edge.cut).contains(&past)
                    && (2 * x + 1 - 2 * middle.0).abs() <= span
                    && (2 * y + 1 - 2 * middle.1).abs() <= span
                    && owner(&edges, x, y, way) == index
                {
                    mark[i] = cut as u8;
                }
            }
            continue;
        }
        // No level or upright edge near: square across the band, at the
        // cut's own place on the edge it falls on.
        let edge = &edges[on(&edges, at)];
        let local = at - edge.start;
        let point = (
            edge.from.0 * 256 + (edge.by.0 * local * 256).div_euclid(edge.length),
            edge.from.1 * 256 + (edge.by.1 * local * 256).div_euclid(edge.length),
        );
        let near = (reach + edge.cut + 1) * 256;
        let half = edge.cut * 128;
        for (i, (x, y)) in frame.texels().enumerate() {
            if !inside[i] || edge.off(x, y, way) <= 0 {
                continue;
            }
            // How far along the edge the texel's centre is, in 256ths.
            let along = (((2 * x + 1 - 2 * edge.from.0) * edge.by.0 + (2 * y + 1 - 2 * edge.from.1) * edge.by.1) * 32768)
                .div_euclid(edge.length);
            if (local - half..local + half).contains(&along)
                && (x * 256 + 128 - point.0).abs() <= near
                && (y * 256 + 128 - point.1).abs() <= near
            {
                mark[i] = cut as u8;
            }
        }
    }

    // The segments: what the cuts leave, each named by the cuts it touches.
    let apart = || format!("the health band does not come apart into {segments} segments");
    let mut segment = vec![u8::MAX; inside.len()];
    let mut seen = vec![false; inside.len()];
    let mut found = vec![false; segments];
    for (i, start) in frame.texels().enumerate() {
        if !inside[i] || mark[i] != 0 || seen[i] {
            continue;
        }
        let mut members = vec![i];
        let mut touched = vec![false; segments];
        let mut stack = vec![start];
        seen[i] = true;
        while let Some((x, y)) = stack.pop() {
            for (nx, ny) in [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)] {
                let Some(n) = frame.at(nx, ny).filter(|&n| inside[n]) else { continue };
                match mark[n] {
                    0 => {
                        if !seen[n] {
                            seen[n] = true;
                            members.push(n);
                            stack.push((nx, ny));
                        }
                    }
                    CROSS => touched[segments / 2] = true,
                    cut => touched[usize::from(cut)] = true,
                }
            }
        }
        let lo = touched.iter().position(|&t| t).ok_or_else(apart)?;
        let hi = touched.iter().rposition(|&t| t).ok_or_else(apart)?;
        let number = match (lo, hi) {
            (1, 1) => 0,
            (lo, hi) if lo == hi && lo == segments - 1 => segments - 1,
            (lo, hi) if hi == lo + 1 => lo,
            _ => return Err(apart()),
        };
        if std::mem::replace(&mut found[number], true) {
            return Err(apart());
        }
        for member in members {
            segment[member] = number as u8;
        }
    }
    if found.contains(&false) {
        return Err(apart());
    }

    // Crop to the band.
    let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for (i, (x, y)) in frame.texels().enumerate() {
        if inside[i] {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
    }
    let (width, height) = ((x1 - x0 + 1) as usize, (y1 - y0 + 1) as usize);
    let mut cells = Vec::with_capacity(width * height);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let cell = match frame.at(x, y).filter(|&i| inside[i]) {
                Some(i) if mark[i] == CROSS => Cell::Cross,
                Some(i) if mark[i] == 0 => Cell::Segment(segment[i]),
                _ => Cell::Clear,
            };
            cells.push(cell);
        }
    }
    Ok(Band { origin: (x0 as i32, y0 as i32), width, height, cells })
}
