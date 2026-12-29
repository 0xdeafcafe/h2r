//! Where a level's open sea is (docs/engine/native-render/water.md, "The open
//! sea"): the ground is laid on a square of cells at the water's height, and
//! the water spreads over them from outside the level until something solid
//! stops it.
//!
//! ```text
//!  the level's faces ─> cells: wet, solid, dry ─┬─> Sea::mesh    what is drawn, from the shore to the horizon
//!  the height, a mark on it ────────────────────┼─> Sea::boxes   what things float in
//!                                               └─> Sea::cover   what a click meets
//! ```
//!
//! A room or a tunnel lower than the sea is dry: no water comes to it. The
//! same faces give the same sea on every player's machine.

use std::collections::{HashMap, HashSet};

use crate::field::Frame;
use crate::{Face, Ground, SAME, bounds};

/// The most cells a side, and the smallest one, world units.
const SIDE: usize = 1_024;
const FINEST: f32 = 0.25;
/// How far past the ground the cells go, so that what is outside is open.
const MARGIN: f32 = 16.0;
/// A place under a roof with at least this much room is one somebody can be in.
const ROOM: f32 = 0.5;
/// The longest side of a square of the mesh near the shore: the renderer puts
/// fifteen points along an edge, and the waves are 0.94 from crest to crest.
const FINE: f32 = 4.0;
/// How far from the shore the squares are that small.
const NEAR: f32 = 64.0;
/// Most triangles of a mesh. Past it [`NEAR`] is halved, and then the squares
/// are twice as wide.
pub const MOST: usize = 40_000;
/// Boxes are looked for on no more than this many places a side.
const PLACES: usize = 256;
/// How far a box goes on where the sea does.
pub const HORIZON: f32 = 4_096.0;
const DIAGONAL: f32 = std::f32::consts::SQRT_2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cell {
    Wet,
    /// Ground, or the edge of it.
    Solid,
    /// Open at the water's height, and no water comes to it.
    Dry,
}

/// The sea at one height.
#[derive(Clone, Debug)]
pub struct Sea {
    height: f32,
    frame: Frame,
    cells: Vec<Cell>,
    /// The height of the bed under each cell; not finite with none.
    bed: Vec<f32>,
    /// The roof of the highest room under a cell's bed, or under its ground.
    roof: Vec<f32>,
    /// World units from each cell to the nearest that is not wet.
    away: Vec<f32>,
    /// The box the ground is in.
    ground: [[f32; 2]; 2],
}

/// A corner of the sea's mesh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    pub at: [f32; 2],
    /// How much of its waves rise there, 0 to 1: none far out, where the
    /// squares are wider than a wave.
    pub waves: f32,
    /// How much of it shows, 0 to 1: none at the horizon.
    pub shows: f32,
}

/// The sea from the shore to the horizon. Each edge is of two triangles with
/// the same corners, so it has no crack.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub corners: Vec<Corner>,
    /// The triangles over the level's own ground and round it, and those past
    /// it, all facing up.
    pub near: Vec<[u32; 3]>,
    pub far: Vec<[u32; 3]>,
}

/// Part of the sea, seen from above.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    pub lo: [f32; 2],
    pub hi: [f32; 2],
    /// The lowest bed in it; none where it has none.
    pub bed: Option<f32>,
    /// The highest roof of a room under it, which it must not go down past.
    pub roof: Option<f32>,
}

impl Sea {
    /// The sea at `height` round and in `ground`. `marks` are places it is
    /// known to be, for a level that shuts it in.
    pub fn of(ground: &Ground, height: f32, marks: &[[f32; 2]]) -> Self {
        // What lies on the water all over is drawn on it, and is no ground.
        let is_film = |f: &&Face| f.p.iter().all(|p| (p[2] - height).abs() <= SAME);
        let faces: Vec<Face> = ground.faces.iter().filter(|f| !is_film(f)).copied().collect();
        let (lo, hi) = bounds(faces.iter().flat_map(|f| f.p)).unwrap_or_default();
        let ground = [[lo[0], lo[1]], [hi[0], hi[1]]];
        let frame = square(ground);
        let n = frame.width * frame.height;

        // The nearest face over each cell and under it, and its bed.
        let (mut over, mut under) = (vec![(f32::INFINITY, false); n], vec![(f32::NEG_INFINITY, true); n]);
        let mut bed = vec![f32::NEG_INFINITY; n];
        for face in &faces {
            frame.cover(&face.p, |i, z| {
                if z > height {
                    if z < over[i].0 {
                        over[i] = (z, face.up);
                    }
                    return;
                }
                if z > under[i].0 {
                    under[i] = (z, face.up);
                }
                if face.up {
                    bed[i] = bed[i].max(z);
                }
            });
        }
        let roof = roofs(&frame, &faces, height, &under, &bed);
        let edge = edges(&frame, &faces, height);
        let is_in_ground = |i: usize| !under[i].1 || (over[i].1 && !under[i].0.is_finite());
        let open: Vec<bool> = (0..n).map(|i| !edge[i] && !is_in_ground(i)).collect();
        let wet = spread(&frame, &open, marks);
        let mut cells: Vec<Cell> = (0..n)
            .map(|i| match (wet[i], open[i] && !over[i].1) {
                (true, _) => Cell::Wet,
                (false, true) => Cell::Dry,
                (false, false) => Cell::Solid,
            })
            .collect();
        // The wall of a dry room is not the sea's.
        let by_dry: Vec<usize> = (0..n).filter(|&i| edge[i] && beside(&frame, i).any(|j| cells[j] == Cell::Dry)).collect();
        for i in by_dry {
            cells[i] = Cell::Dry;
        }
        let away = away(&frame, &cells);
        Self { height, frame, cells, bed, roof, away, ground }
    }

    pub fn height(&self) -> f32 {
        self.height
    }

    /// Whether a place is in the sea. Past the level all is.
    pub fn is_wet(&self, at: [f32; 2]) -> bool {
        self.cell(at).is_none_or(|i| self.cells[i] == Cell::Wet)
    }

    fn cell(&self, at: [f32; 2]) -> Option<usize> {
        cell_of(&self.frame, at)
    }

    /// The place in the sea nearest to the middle of the level.
    pub fn middle(&self) -> [f32; 3] {
        let [lo, hi] = self.ground;
        let middle = [0, 1].map(|k| (lo[k] + hi[k]) * 0.5);
        let far = |i: usize| {
            let at = place(&self.frame, i);
            (at[0] - middle[0]).powi(2) + (at[1] - middle[1]).powi(2)
        };
        let wet = (0..self.cells.len()).filter(|&i| self.cells[i] == Cell::Wet);
        let [x, y] = wet.min_by(|&a, &b| far(a).total_cmp(&far(b))).map_or(middle, |i| place(&self.frame, i));
        [x, y, self.height]
    }

    /// The sea as rectangles that do not overlap, out to the horizon: what a
    /// click on it meets. Ground may stand in them, and no dry room does.
    pub fn cover(&self) -> Vec<[[f32; 2]; 2]> {
        let coarse = Coarse::of(self);
        let mut out: Vec<[[f32; 2]; 2]> = Vec::new();
        // The runs of the row before, to go on with.
        let mut before: HashMap<(usize, usize), usize> = HashMap::new();
        for y in 0..coarse.side {
            let mut now = HashMap::new();
            let mut x = 0;
            while x < coarse.side {
                if !coarse.is_sea(x, y) {
                    x += 1;
                    continue;
                }
                let end = (x..coarse.side).find(|&x| !coarse.is_sea(x, y)).unwrap_or(coarse.side);
                let at = match before.get(&(x, end)) {
                    Some(&at) => at,
                    None => {
                        out.push([coarse.at(x, y), coarse.at(end, y)]);
                        out.len() - 1
                    }
                };
                out[at][1][1] = coarse.at(end, y + 1)[1];
                now.insert((x, end), at);
                x = end;
            }
            before = now;
        }
        let (lo, hi) = (coarse.at(0, 0), coarse.at(coarse.side, coarse.side));
        let (a, b) = (lo.map(|v| v - HORIZON), hi.map(|v| v + HORIZON));
        out.extend([[a, [b[0], lo[1]]], [[a[0], hi[1]], b], [[a[0], lo[1]], [lo[0], hi[1]]], [[hi[0], lo[1]], [b[0], hi[1]]]]);
        out
    }

    /// The sea in no more than `most` rectangles, the largest first: with that
    /// many, small corners of it may be in none. Ground may stand in them, and
    /// no dry room does, nor a room under the ground. One at the side of the
    /// level goes on to the horizon.
    pub fn boxes(&self, most: usize) -> Vec<Reach> {
        let mut coarse = Coarse::of(self);
        let mut out = Vec::new();
        while out.len() < most {
            let Some([x0, y0, x1, y1]) = coarse.largest() else { break };
            let (mut bed, mut roof) = (f32::INFINITY, f32::NEG_INFINITY);
            for y in y0..y1 {
                for x in x0..x1 {
                    let at = y * coarse.side + x;
                    coarse.left[at] = 0;
                    bed = bed.min(coarse.bed[at]);
                    roof = roof.max(coarse.roof[at]);
                }
            }
            let (mut lo, mut hi) = (coarse.at(x0, y0), coarse.at(x1, y1));
            for (k, (from, to)) in [(x0, x1), (y0, y1)].into_iter().enumerate() {
                if from == 0 {
                    lo[k] -= HORIZON;
                }
                if to == coarse.side {
                    hi[k] += HORIZON;
                }
            }
            out.push(Reach { lo, hi, bed: Some(bed).filter(|v| v.is_finite()), roof: Some(roof).filter(|v| v.is_finite()) });
        }
        out
    }

    /// The sea as triangles: small near the shore, wide far from it, and out
    /// to where it no longer shows, at least `far` world units past the level.
    pub fn mesh(&self, far: f32) -> Mesh {
        let (mut near, mut least) = (NEAR, FINE);
        loop {
            let mesh = self.cut(far, near, least);
            let count = mesh.near.len() + mesh.far.len();
            // The widest squares are as wide as the cells' whole side.
            if count <= MOST || least >= self.side() * 0.25 {
                return mesh;
            }
            if near > FINE {
                near *= 0.5;
            } else {
                least *= 2.0;
            }
        }
    }

    fn side(&self) -> f32 {
        self.frame.width as f32 * self.frame.texel
    }

    /// World units a place past the cells is from the ground.
    fn past(&self, at: [f32; 2]) -> f32 {
        let [lo, hi] = self.ground;
        let [x, y] = [0, 1].map(|k| (lo[k] - at[k]).max(at[k] - hi[k]).max(0.0));
        (x * x + y * y).sqrt()
    }

    fn cut(&self, far: f32, near: f32, least: f32) -> Mesh {
        let side = self.side();
        let mut whole = side * 4.0;
        while whole * 0.25 < side * 0.5 + far {
            whole *= 2.0;
        }
        let mut squares = Squares { sea: self, counts: Counts::of(self), near, least, whole, corners: HashSet::new(), drawn: Vec::new() };
        // In half cells, so that the middle of the smallest square is one.
        let units = (whole / self.frame.texel) as i32 * 2;
        squares.cut([0, 0], units);
        squares.mesh()
    }
}

/// The square of cells over the box `on`. Its sides are powers of two, so that
/// squares of any size fit in it.
fn square([lo, hi]: [[f32; 2]; 2]) -> Frame {
    let long = (hi[0] - lo[0]).max(hi[1] - lo[1]) + 2.0 * MARGIN;
    let mut side = 4.0 * FINE;
    // A level is nowhere near as wide as the last of these.
    while side < long + FINE && side < 65_536.0 {
        side *= 2.0;
    }
    let texel = (side / SIDE as f32).max(FINEST);
    let cells = (side / texel) as usize;
    let lo = [0, 1].map(|k| (((lo[k] + hi[k]) * 0.5) / FINE).floor() * FINE - side * 0.5);
    Frame { lo, texel, width: cells, height: cells }
}

fn place(frame: &Frame, i: usize) -> [f32; 2] {
    let on = |k: usize, n: usize| frame.lo[k] + (n as f32 + 0.5) * frame.texel;
    [on(0, i % frame.width), on(1, i / frame.width)]
}

fn cell_of(frame: &Frame, at: [f32; 2]) -> Option<usize> {
    let [x, y] = [0, 1].map(|k| ((at[k] - frame.lo[k]) / frame.texel).floor());
    let is_on = x >= 0.0 && y >= 0.0 && x < frame.width as f32 && y < frame.height as f32;
    is_on.then(|| y as usize * frame.width + x as usize)
}

/// The cells round cell `i`, corners too.
fn beside(frame: &Frame, i: usize) -> impl Iterator<Item = usize> + use<> {
    let (w, h) = (frame.width as isize, frame.height as isize);
    let (x, y) = ((i % frame.width) as isize, (i / frame.width) as isize);
    let round = (-1..=1).flat_map(move |v| (-1..=1).map(move |u| (x + u, y + v)));
    round.filter(move |&(u, v)| (u, v) != (x, y) && (0..w).contains(&u) && (0..h).contains(&v)).map(move |(u, v)| (v * w + u) as usize)
}

/// The roof of the highest room under each cell, below its bed, or below the
/// height where it has ground there.
fn roofs(frame: &Frame, faces: &[Face], height: f32, under: &[(f32, bool)], bed: &[f32]) -> Vec<f32> {
    let mut roof = vec![f32::NEG_INFINITY; bed.len()];
    for face in faces.iter().filter(|f| !f.up) {
        frame.cover(&face.p, |i, z| {
            let from = if under[i].1 && bed[i].is_finite() { bed[i] } else { height };
            if z < from && z > roof[i] {
                roof[i] = z;
            }
        });
    }
    let mut is_room = vec![false; bed.len()];
    for face in faces.iter().filter(|f| f.up) {
        frame.cover(&face.p, |i, z| is_room[i] |= z <= roof[i] - ROOM);
    }
    roof.into_iter().zip(is_room).map(|(z, room)| if room { z } else { f32::NEG_INFINITY }).collect()
}

/// The cells in which a face crosses `height`. Each line of them holds the
/// water: it does not go through where two meet at a corner.
fn edges(frame: &Frame, faces: &[Face], height: f32) -> Vec<bool> {
    let mut out = vec![false; frame.width * frame.height];
    for face in faces {
        let cut: Vec<[f32; 2]> = (0..3)
            .filter_map(|i| {
                let (mut a, mut b) = (face.p[i], face.p[(i + 1) % 3]);
                if (a[2] > height) == (b[2] > height) {
                    return None;
                }
                // The same point from both faces of an edge.
                if a[2] > b[2] {
                    (a, b) = (b, a);
                }
                let t = (height - a[2]) / (b[2] - a[2]);
                Some([0, 1].map(|k| a[k] + (b[k] - a[k]) * t))
            })
            .collect();
        let [a, b] = cut[..] else { continue };
        let long = (b[0] - a[0]).abs().max((b[1] - a[1]).abs());
        let steps = (2.0 * long / frame.texel).ceil().max(1.0) as usize;
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            if let Some(i) = cell_of(frame, [0, 1].map(|k| a[k] + (b[k] - a[k]) * t)) {
                out[i] = true;
            }
        }
    }
    out
}

/// The open cells water comes to from the sides and from `marks`.
fn spread(frame: &Frame, open: &[bool], marks: &[[f32; 2]]) -> Vec<bool> {
    let (w, h) = (frame.width, frame.height);
    let mut wet = vec![false; open.len()];
    let rim = (0..w).flat_map(|x| [x, (h - 1) * w + x]).chain((0..h).flat_map(|y| [y * w, y * w + w - 1]));
    let mut next: Vec<usize> = rim.chain(marks.iter().filter_map(|&at| cell_of(frame, at))).collect();
    while let Some(i) = next.pop() {
        if !open[i] || wet[i] {
            continue;
        }
        wet[i] = true;
        let (x, y) = (i % w, i / w);
        next.extend([(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)].into_iter().flatten());
    }
    wet
}

/// World units from each cell to the nearest that is not wet, near enough.
fn away(frame: &Frame, cells: &[Cell]) -> Vec<f32> {
    let (w, h) = (frame.width, frame.height);
    let mut out: Vec<f32> = cells.iter().map(|c| if *c == Cell::Wet { f32::MAX } else { 0.0 }).collect();
    let step = |out: &mut [f32], i: usize, from: Option<usize>, far: f32| {
        if let Some(from) = from {
            out[i] = out[i].min(out[from] + far * frame.texel);
        }
    };
    for i in 0..w * h {
        let (x, y) = (i % w, i / w);
        step(&mut out, i, (x > 0).then(|| i - 1), 1.0);
        step(&mut out, i, (y > 0).then(|| i - w), 1.0);
        step(&mut out, i, (x > 0 && y > 0).then(|| i - w - 1), DIAGONAL);
        step(&mut out, i, (x + 1 < w && y > 0).then(|| i - w + 1), DIAGONAL);
    }
    for i in (0..w * h).rev() {
        let (x, y) = (i % w, i / w);
        step(&mut out, i, (x + 1 < w).then(|| i + 1), 1.0);
        step(&mut out, i, (y + 1 < h).then(|| i + w), 1.0);
        step(&mut out, i, (x + 1 < w && y + 1 < h).then(|| i + w + 1), DIAGONAL);
        step(&mut out, i, (x > 0 && y + 1 < h).then(|| i + w - 1), DIAGONAL);
    }
    out
}

/// The cells by blocks, no more than [`PLACES`] a side.
struct Coarse {
    side: usize,
    lo: [f32; 2],
    block: f32,
    /// How many wet cells of a block no box has yet.
    left: Vec<u32>,
    /// Whether some of it is in no box: a dry room, or one under ground.
    barred: Vec<bool>,
    /// Whether some of it is dry at the water's height.
    dry: Vec<bool>,
    wet: Vec<bool>,
    bed: Vec<f32>,
    roof: Vec<f32>,
}

impl Coarse {
    fn of(sea: &Sea) -> Self {
        let cells = sea.frame.width;
        let per = cells.div_ceil(PLACES);
        let side = cells / per;
        let n = side * side;
        let mut out = Self {
            side,
            lo: sea.frame.lo,
            block: per as f32 * sea.frame.texel,
            left: vec![0; n],
            barred: vec![false; n],
            dry: vec![false; n],
            wet: vec![false; n],
            bed: vec![f32::INFINITY; n],
            roof: vec![f32::NEG_INFINITY; n],
        };
        for (i, cell) in sea.cells.iter().enumerate() {
            let at = (i / cells) / per * side + (i % cells) / per;
            match cell {
                Cell::Wet => {
                    out.left[at] += 1;
                    out.wet[at] = true;
                    if sea.bed[i].is_finite() {
                        out.bed[at] = out.bed[at].min(sea.bed[i]);
                    }
                    out.roof[at] = out.roof[at].max(sea.roof[i]);
                }
                Cell::Dry => (out.barred[at], out.dry[at]) = (true, true),
                Cell::Solid => out.barred[at] |= sea.roof[i].is_finite(),
            }
        }
        out
    }

    fn at(&self, x: usize, y: usize) -> [f32; 2] {
        [self.lo[0] + x as f32 * self.block, self.lo[1] + y as f32 * self.block]
    }

    fn is_sea(&self, x: usize, y: usize) -> bool {
        let at = y * self.side + x;
        self.wet[at] && !self.dry[at]
    }

    /// The rectangle with nothing barred in it that has the most of what is
    /// left, as `[x0, y0, x1, y1]`; none when nothing is.
    fn largest(&self) -> Option<[usize; 4]> {
        let n = self.side;
        // How much is left over and to the left of each corner.
        let mut sum = vec![0u32; (n + 1) * (n + 1)];
        for y in 0..n {
            let mut row = 0;
            for x in 0..n {
                row += self.left[y * n + x];
                sum[(y + 1) * (n + 1) + x + 1] = sum[y * (n + 1) + x + 1] + row;
            }
        }
        let count = |[x0, y0, x1, y1]: [usize; 4]| {
            let at = |x: usize, y: usize| sum[y * (n + 1) + x];
            at(x1, y1) + at(x0, y0) - at(x0, y1) - at(x1, y0)
        };
        let mut best = (0, [0; 4]);
        let mut tall = vec![0usize; n];
        for y in 0..n {
            for (x, tall) in tall.iter_mut().enumerate() {
                *tall = if self.barred[y * n + x] { 0 } else { *tall + 1 };
            }
            // Each start of a run and how tall it is, ever taller.
            let mut open: Vec<(usize, usize)> = Vec::new();
            for x in 0..=n {
                let now = if x < n { tall[x] } else { 0 };
                let mut from = x;
                while let Some(&(start, high)) = open.last().filter(|(_, high)| *high > now) {
                    open.pop();
                    from = start;
                    let found = [start, y + 1 - high, x, y + 1];
                    let has = count(found);
                    if has > best.0 {
                        best = (has, found);
                    }
                }
                if now > 0 && open.last().is_none_or(|(_, high)| *high < now) {
                    open.push((from, now));
                }
            }
        }
        (best.0 > 0).then_some(best.1)
    }
}

/// How many cells of a kind are in any box of them.
struct Counts {
    side: usize,
    /// Those the sea is drawn in: the wet ones, and the ground's edge along
    /// them, where a wall or a bank meets it somewhere in the cell.
    drawn: Vec<u32>,
    dry: Vec<u32>,
}

impl Counts {
    fn of(sea: &Sea) -> Self {
        let side = sea.frame.width;
        let is_bank = |i: usize| sea.cells[i] == Cell::Solid && beside(&sea.frame, i).any(|j| sea.cells[j] == Cell::Wet);
        let sum = |is: &dyn Fn(usize) -> bool| {
            let mut out = vec![0u32; (side + 1) * (side + 1)];
            for y in 0..side {
                let mut row = 0;
                for x in 0..side {
                    row += u32::from(is(y * side + x));
                    out[(y + 1) * (side + 1) + x + 1] = out[y * (side + 1) + x + 1] + row;
                }
            }
            out
        };
        Self { side, drawn: sum(&|i| sea.cells[i] == Cell::Wet || is_bank(i)), dry: sum(&|i| sea.cells[i] == Cell::Dry) }
    }

    fn count(&self, of: &[u32], [x, y]: [usize; 2], size: usize) -> u32 {
        let at = |x: usize, y: usize| of[y * (self.side + 1) + x];
        at(x + size, y + size) + at(x, y) - at(x, y + size) - at(x + size, y)
    }
}

/// The squares of a mesh, by their corner and side in half cells from the
/// corner of the whole.
struct Squares<'a> {
    sea: &'a Sea,
    counts: Counts,
    near: f32,
    least: f32,
    whole: f32,
    /// Each corner of each square, drawn or not: where a square has a smaller
    /// one beside it, its edge has that one's corners too.
    corners: HashSet<[i32; 2]>,
    drawn: Vec<([i32; 2], i32, bool)>,
}

impl Squares<'_> {
    fn unit(&self) -> f32 {
        self.sea.frame.texel * 0.5
    }

    /// Where the whole square begins.
    fn lo(&self) -> [f32; 2] {
        let beyond = (self.whole - self.sea.side()) * 0.5;
        self.sea.frame.lo.map(|v| v - beyond)
    }

    fn place(&self, [x, y]: [i32; 2]) -> [f32; 2] {
        let (lo, unit) = (self.lo(), self.unit());
        [lo[0] + x as f32 * unit, lo[1] + y as f32 * unit]
    }

    /// World units from the middle of the whole.
    fn out(&self, at: [f32; 2]) -> f32 {
        let lo = self.lo();
        let [x, y] = [0, 1].map(|k| at[k] - (lo[k] + self.whole * 0.5));
        (x * x + y * y).sqrt()
    }

    /// The widest a square is this far from the shore.
    fn widest(&self, away: f32) -> f32 {
        let far = away / self.near;
        if far <= 1.0 { self.least } else { (FINE * far * far).max(self.least) }
    }

    fn cut(&mut self, at: [i32; 2], size: i32) {
        self.corners.extend([at, [at[0] + size, at[1]], [at[0], at[1] + size], [at[0] + size, at[1] + size]]);
        let wide = size as f32 * self.unit();
        let cells = self.counts.side as i32 * 2;
        // The cells' corner, from the whole's.
        let first = ((self.whole / self.sea.frame.texel) as i32 * 2 - cells) / 2;
        let on = at.map(|v| v - first);
        let is_on = on.iter().all(|&v| v >= 0 && v + size <= cells);
        let is_near = on.iter().all(|&v| v + size > 0 && v < cells);
        let middle = self.place([at[0] + size / 2, at[1] + size / 2]);
        if !is_on {
            if is_near {
                return self.split(at, size);
            }
            let reach = wide * 0.5 * DIAGONAL;
            if self.out(middle) - reach >= self.whole * 0.5 {
                return;
            }
            // The smallest square has a middle to put a corner in.
            if size > 2 && wide > self.widest((self.sea.past(middle) - reach).max(0.0)) {
                return self.split(at, size);
            }
            self.drawn.push((at, size, false));
            return;
        }
        let cell = on.map(|v| v as usize / 2);
        let count = size as usize / 2;
        if self.counts.count(&self.counts.drawn, cell, count) == 0 {
            return;
        }
        if count == 1 {
            self.drawn.push((at, size, true));
            return;
        }
        let has_dry = self.counts.count(&self.counts.dry, cell, count) > 0;
        let i = (cell[1] + count / 2) * self.counts.side + cell[0] + count / 2;
        let away = (self.sea.away[i] - wide * 0.5 * DIAGONAL).max(0.0);
        if has_dry || wide > self.widest(away) {
            return self.split(at, size);
        }
        self.drawn.push((at, size, true));
    }

    fn split(&mut self, at: [i32; 2], size: i32) {
        let half = size / 2;
        for corner in [at, [at[0] + half, at[1]], [at[0], at[1] + half], [at[0] + half, at[1] + half]] {
            self.cut(corner, half);
        }
    }

    /// Puts the corners between `a` and `b` of the squares beside in `out`.
    /// Where there is one at all there is one half way.
    fn between(&self, a: [i32; 2], b: [i32; 2], out: &mut Vec<[i32; 2]>) {
        let long = (b[0] - a[0]).abs() + (b[1] - a[1]).abs();
        let half = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
        if long < 2 || !self.corners.contains(&half) {
            return;
        }
        self.between(a, half, out);
        out.push(half);
        self.between(half, b, out);
    }

    fn mesh(&self) -> Mesh {
        let mut mesh = Mesh::default();
        let mut known: HashMap<[i32; 2], u32> = HashMap::new();
        for &(at, size, is_near) in &self.drawn {
            let [x, y] = at;
            let ring = [at, [x + size, y], [x + size, y + size], [x, y + size]];
            let mut round = Vec::with_capacity(8);
            for i in 0..4 {
                round.push(ring[i]);
                self.between(ring[i], ring[(i + 1) % 4], &mut round);
            }
            let mut index = |corner: [i32; 2]| {
                *known.entry(corner).or_insert_with(|| {
                    mesh.corners.push(self.corner(corner));
                    mesh.corners.len() as u32 - 1
                })
            };
            let middle = index([x + size / 2, y + size / 2]);
            let round: Vec<u32> = round.into_iter().map(index).collect();
            let into = if is_near { &mut mesh.near } else { &mut mesh.far };
            into.extend((0..round.len()).map(|i| [middle, round[i], round[(i + 1) % round.len()]]));
        }
        mesh
    }

    fn corner(&self, corner: [i32; 2]) -> Corner {
        let at = self.place(corner);
        let away = match self.sea.cell(at) {
            Some(i) => self.sea.away[i],
            None => self.sea.past(at),
        };
        let quarter = self.whole * 0.25;
        Corner {
            at,
            waves: (2.0 - away / (2.0 * self.near)).clamp(0.0, 1.0),
            shows: (2.0 - self.out(at) / quarter).clamp(0.0, 1.0),
        }
    }
}

#[cfg(test)]
mod tests;
