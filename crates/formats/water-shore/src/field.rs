//! How deep a body of water is and how far its shore is, texel by texel.
//!
//! Every face is laid on the texels it covers, seen from above: the nearest
//! one under the surface is the bed, and one over it that is seen from above
//! means the place is inside the ground. The shore is the line the faces
//! cross the surface in, to less than a texel, and not the edge of a texel.

use crate::{BEACH, BLOCK, DEEP, Face, Ground, Point, SAME, SIDE, Triangle};

const NONE: u32 = u32::MAX;
/// Further than any shore.
const FAR: f32 = 1e5;
/// How far from the water the depth beside a wall is taken on into it. Nothing
/// is seen further in.
const INLAND: f32 = 4.0;
/// A bank is no steeper than this where the ground over a place still counts
/// as the beach going on up, and not as a wall or something overhead.
const STEEP: f32 = 3.0;

/// Where a map's texels are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub lo: [f32; 2],
    /// World units a side.
    pub texel: f32,
    pub width: usize,
    pub height: usize,
}

impl Frame {
    /// Over the box `lo` to `hi`, with texels of `texel` or larger.
    pub fn over([lo, hi]: [[f32; 2]; 2], texel: f32) -> Frame {
        let long = [0, 1].map(|k| (hi[k] - lo[k]).max(0.0));
        let texel = texel.max(long[0].max(long[1]) / SIDE as f32).max(1e-3);
        let texels = long.map(|v| ((v / texel).ceil().max(1.0) as usize).next_multiple_of(BLOCK).min(SIDE));
        Frame { lo, texel, width: texels[0], height: texels[1] }
    }

    /// Where a place is on the map, 0 to 1 over it.
    pub fn uv(&self, at: [f32; 2]) -> [f32; 2] {
        let long = [self.width, self.height].map(|n| n as f32 * self.texel);
        [0, 1].map(|k| (at[k] - self.lo[k]) / long[k])
    }

    fn middle(&self, i: usize) -> [f32; 2] {
        [self.lo[0] + ((i % self.width) as f32 + 0.5) * self.texel, self.lo[1] + ((i / self.width) as f32 + 0.5) * self.texel]
    }

    /// The texel over a place, or the nearest one.
    fn near(&self, at: [f32; 2]) -> usize {
        let [x, y] = [0, 1].map(|k| (at[k] - self.lo[k]) / self.texel);
        let on = |v: f32, n: usize| (v.max(0.0) as usize).min(n - 1);
        on(y, self.height) * self.width + on(x, self.width)
    }

    /// The texels whose middles are from `a` to `b` along one side.
    fn span(&self, k: usize, a: f32, b: f32) -> std::ops::Range<usize> {
        let n = [self.width, self.height][k];
        let on = |v: f32| (v - self.lo[k]) / self.texel - 0.5;
        let first = on(a).ceil().max(0.0) as usize;
        let last = (on(b).floor() + 1.0).max(0.0) as usize;
        first.min(n)..last.min(n)
    }

    /// Calls `each` with every texel `p` covers seen from above, and how high
    /// `p` is there.
    pub(crate) fn cover(&self, p: &Triangle, mut each: impl FnMut(usize, f32)) {
        let [a, b, c] = *p;
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if area.abs() < 1e-9 {
            return;
        }
        let of = |k: usize| (a[k].min(b[k]).min(c[k]), a[k].max(b[k]).max(c[k]));
        let (xs, ys) = (of(0), of(1));
        let columns = self.span(0, xs.0, xs.1);
        for y in self.span(1, ys.0, ys.1) {
            let v = self.lo[1] + (y as f32 + 0.5) * self.texel;
            for x in columns.clone() {
                let u = self.lo[0] + (x as f32 + 0.5) * self.texel;
                let side = |p: Point, q: Point| ((q[0] - p[0]) * (v - p[1]) - (q[1] - p[1]) * (u - p[0])) / area;
                // A place on the line between two faces is on both.
                let part = [side(b, c), side(c, a), side(a, b)];
                if part.iter().all(|w| *w >= -1e-4) {
                    each(y * self.width + x, part[0] * a[2] + part[1] * b[2] + part[2] * c[2]);
                }
            }
        }
    }
}

/// How deep it is and how far the shore is at every texel, rows from `lo`.
#[derive(Clone, Debug)]
pub struct Field {
    pub frame: Frame,
    /// World units of water; 0 and below where a beach is above it. In a wall
    /// it is as deep as the water beside it.
    pub depth: Vec<f32>,
    /// World units to the line where the ground meets the surface, on either
    /// side of it; far more past what was asked for.
    pub shore: Vec<f32>,
}

impl Field {
    pub fn of(ground: &Ground, water: &[Triangle], frame: Frame, reach: f32) -> Field {
        let top = Top::of(water, &frame);
        let faces: Vec<Face> = ground.faces.iter().filter(|face| !top.is_same(&frame, &face.p)).copied().collect();
        let n = frame.width * frame.height;
        let (mut under, mut over) = (vec![(f32::NEG_INFINITY, false); n], vec![(f32::INFINITY, false); n]);
        for face in &faces {
            frame.cover(&face.p, |i, z| {
                if z <= top.at(i) {
                    if z > under[i].0 {
                        under[i] = (z, face.up);
                    }
                } else if z < over[i].0 {
                    over[i] = (z, face.up);
                }
            });
        }
        let dry: Vec<bool> = over.iter().map(|(_, up)| *up).collect();
        let mut depth: Vec<f32> = under.iter().enumerate().map(|(i, &(z, up))| if up { top.at(i) - z } else { DEEP }).collect();

        let lines = lines(&faces, &top, &frame);
        let shore = away(&frame, &lines, &dry, reach);
        let seeds = dry.iter().enumerate().map(|(i, dry)| if *dry { NONE } else { i as u32 }).collect();
        let apart = |i: usize, seed: u32| distance(frame.middle(i), frame.middle(seed as usize));
        let (wet, far) = sweep(&frame, seeds, INLAND, apart);
        for i in 0..n {
            if !dry[i] {
                continue;
            }
            let Some(beside) = depth.get(wet[i] as usize).copied() else {
                depth[i] = DEEP;
                continue;
            };
            let rise = over[i].0 - top.at(i);
            // A beach goes on up from its line. A wall does not come from it,
            // nor does what hangs over the water, and neither fades.
            let beach = beside < BEACH && shore[i] <= far[i] + 2.0 * frame.texel && rise <= STEEP * shore[i] + frame.texel;
            depth[i] = if beach { beside.min(0.0) - rise } else { beside };
        }
        Field { frame, depth, shore }
    }
}

/// How high the water stands at each texel.
enum Top {
    Flat(f32),
    /// A stream. Past its sides it is as high as at them.
    Sloped(Vec<f32>),
}

impl Top {
    fn of(water: &[Triangle], frame: &Frame) -> Top {
        let heights = || water.iter().flatten().map(|p| p[2]);
        let (lo, hi) = (heights().fold(f32::INFINITY, f32::min), heights().fold(f32::NEG_INFINITY, f32::max));
        if hi - lo <= SAME {
            return Top::Flat((lo + hi) / 2.0);
        }
        let mut z = vec![f32::NEG_INFINITY; frame.width * frame.height];
        for p in water {
            frame.cover(p, |i, at| z[i] = z[i].max(at));
        }
        let seeds = z.iter().enumerate().map(|(i, z)| if z.is_finite() { i as u32 } else { NONE }).collect();
        let (near, _) = sweep(frame, seeds, f32::INFINITY, |i, seed| distance(frame.middle(i), frame.middle(seed as usize)));
        Top::Sloped(near.iter().map(|&i| z.get(i as usize).copied().unwrap_or(lo)).collect())
    }

    fn at(&self, i: usize) -> f32 {
        match self {
            Top::Flat(z) => *z,
            Top::Sloped(z) => z[i],
        }
    }

    fn over(&self, frame: &Frame, p: Point) -> f32 {
        p[2] - self.at(frame.near([p[0], p[1]]))
    }

    /// Whether a face lies in the surface: the sea's own floor of water, or a
    /// leaf on it.
    fn is_same(&self, frame: &Frame, p: &Triangle) -> bool {
        p.iter().all(|&corner| self.over(frame, corner).abs() <= SAME)
    }
}

type Line = [[f32; 2]; 2];

/// Where the faces cross the surface.
fn lines(faces: &[Face], top: &Top, frame: &Frame) -> Vec<Line> {
    let mut out = Vec::new();
    let hi = [frame.lo[0] + frame.width as f32 * frame.texel, frame.lo[1] + frame.height as f32 * frame.texel];
    let there = |p: &Triangle| (0..2).all(|k| p.iter().any(|c| c[k] >= frame.lo[k]) && p.iter().any(|c| c[k] <= hi[k]));
    // A stream is not level under a large face, so that is cut small first.
    let small = match top {
        Top::Flat(_) => f32::INFINITY,
        Top::Sloped(_) => 8.0 * frame.texel,
    };
    let mut open: Vec<Triangle> = Vec::new();
    for face in faces {
        open.push(face.p);
        while let Some(p) = open.pop() {
            if !there(&p) {
                continue;
            }
            let long = [0, 1, 2].map(|k| distance([p[k][0], p[k][1]], [p[(k + 1) % 3][0], p[(k + 1) % 3][1]]));
            let k = (0..3).max_by(|&a, &b| long[a].total_cmp(&long[b])).unwrap_or(0);
            if long[k] > small {
                let [a, b, c] = [p[k], p[(k + 1) % 3], p[(k + 2) % 3]];
                let middle = std::array::from_fn(|n| (a[n] + b[n]) / 2.0);
                open.extend([[a, middle, c], [middle, b, c]]);
                continue;
            }
            let over = p.map(|corner| top.over(frame, corner));
            let mut ends = (0..3).filter_map(|k| {
                let (a, b) = (k, (k + 1) % 3);
                let t = over[a] / (over[a] - over[b]);
                ((over[a] >= 0.0) != (over[b] >= 0.0)).then(|| [0, 1].map(|n| p[a][n] + (p[b][n] - p[a][n]) * t))
            });
            if let (Some(a), Some(b)) = (ends.next(), ends.next()) {
                out.push([a, b]);
            }
        }
    }
    out
}

/// The way from every texel to the nearest of `lines` that has water beside
/// it: one inside the ground is no shore.
fn away(frame: &Frame, lines: &[Line], dry: &[bool], reach: f32) -> Vec<f32> {
    let (w, h) = (frame.width as i64, frame.height as i64);
    let mut seeds = vec![NONE; dry.len()];
    let mut least = vec![f32::INFINITY; dry.len()];
    let mut round = Vec::with_capacity(9);
    for (id, line) in (0u32..).zip(lines) {
        let steps = (2.0 * distance(line[0], line[1]) / frame.texel).ceil().max(1.0) as usize;
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            let [x, y] = [0, 1].map(|k| ((line[0][k] + (line[1][k] - line[0][k]) * t - frame.lo[k]) / frame.texel).floor() as i64);
            round.clear();
            for (dx, dy) in (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy))) {
                if (0..w).contains(&(x + dx)) && (0..h).contains(&(y + dy)) {
                    round.push(((y + dy) * w + x + dx) as usize);
                }
            }
            if round.iter().all(|&i| dry[i]) {
                continue;
            }
            for &i in &round {
                let far = to_line(frame.middle(i), line);
                if far < least[i] {
                    (least[i], seeds[i]) = (far, id);
                }
            }
        }
    }
    sweep(frame, seeds, reach, |i, id| to_line(frame.middle(i), &lines[id as usize])).1
}

/// The nearest seed of every texel no further than `reach` and how far it is, each handed on from
/// texel to texel: down the rows and back up, twice.
fn sweep(frame: &Frame, mut seeds: Vec<u32>, reach: f32, apart: impl Fn(usize, u32) -> f32) -> (Vec<u32>, Vec<f32>) {
    let (w, n) = (frame.width, seeds.len());
    let mut far: Vec<f32> = seeds.iter().enumerate().map(|(i, &seed)| if seed == NONE { FAR } else { apart(i, seed) }).collect();
    for pass in 0..4 {
        let back = pass % 2 == 1;
        for k in 0..n {
            let i = if back { n - 1 - k } else { k };
            let (x, y) = (i % w, i / w);
            // Those passed already on this way over.
            let (row, side, last) = if back { (y + 1 < n / w, x + 1 < w, x > 0) } else { (y > 0, x > 0, x + 1 < w) };
            let step = |by: usize| if back { i + by } else { i - by };
            let beside = [side.then(|| step(1)), row.then(|| step(w)), (row && side).then(|| step(w + 1)), (row && last).then(|| step(w - 1))];
            for j in beside.into_iter().flatten() {
                let seed = seeds[j];
                if seed == NONE || seed == seeds[i] {
                    continue;
                }
                let to = apart(i, seed);
                if to < far[i].min(reach) {
                    (seeds[i], far[i]) = (seed, to);
                }
            }
        }
    }
    (seeds, far)
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    let [x, y] = [a[0] - b[0], a[1] - b[1]];
    (x * x + y * y).sqrt()
}

fn to_line(p: [f32; 2], [a, b]: &Line) -> f32 {
    let along = [b[0] - a[0], b[1] - a[1]];
    let long = along[0] * along[0] + along[1] * along[1];
    let t = if long > 0.0 { (((p[0] - a[0]) * along[0] + (p[1] - a[1]) * along[1]) / long).clamp(0.0, 1.0) } else { 0.0 };
    distance(p, [a[0] + along[0] * t, a[1] + along[1] * t])
}
