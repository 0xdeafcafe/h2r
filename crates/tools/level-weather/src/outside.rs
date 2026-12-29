//! A level looked at from straight above: what is under the open sky, and
//! what has something over it.
//!
//! ```text
//!   lattice of points over the clusters that see the sky
//!        │ straight down through every surface
//!        ▼
//!   ▔▔ up   roof        air between a surface and one under it is covered;
//!   ▁▁ down its underside    rock between an upper face and a lower is not
//!      ▒    air
//!   ▔▔ up   floor
//! ```

/// A surface of the level's collision that rain would stop at.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    /// Its corners, counter-clockwise seen from the side it faces. A surface
    /// is flat and bulges nowhere inwards.
    ring: Vec<[f32; 3]>,
    /// The height of its normal: over 0 for a floor and the top of a roof,
    /// under 0 for a ceiling.
    up: f32,
}

impl Face {
    /// The surface that faces the way its corners go round it.
    pub fn of(ring: Vec<[f32; 3]>) -> Face {
        let up = normal(&ring).map_or(0.0, |n| n[2]);
        Face { ring, up }
    }

    /// The surface that faces along `way`, its corners either way round.
    pub fn new(mut ring: Vec<[f32; 3]>, way: [f32; 3]) -> Face {
        if normal(&ring).is_some_and(|n| n[0] * way[0] + n[1] * way[1] + n[2] * way[2] < 0.0) {
            ring.reverse();
        }
        Face::of(ring)
    }

    /// Whether it looks down on the level from over every room of it.
    fn lid(&self, over: f32) -> bool {
        self.up < 0.0 && self.ring.iter().all(|p| p[2] > over)
    }

    /// It moved and turned.
    pub fn placed(&self, to: impl Fn([f32; 3]) -> [f32; 3]) -> Face {
        Face::of(self.ring.iter().map(|&p| to(p)).collect())
    }
}

/// A room of the level, as its structure has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cluster {
    /// Its box: x, y and z, the least then the most of each.
    pub bounds: [f32; 6],
    /// Whether it has a sky of its own.
    pub sky: bool,
}

/// How near the points of the lattice are, in world units, and how many
/// there are along a side at the most.
const NEAR: f32 = 0.5;
const ALONG: usize = 320;
/// Air lower than this has no one in it.
const HEADROOM: f32 = 0.5;
/// A surface steeper than this is a wall.
const WALL: f32 = 0.05;
/// How much of a cluster is under the open sky for it to be outside.
const OPEN: f32 = 0.02;

/// Covered air over one place: from its floor up to what is over it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Covered {
    pub floor: f32,
    pub top: f32,
    /// Whether its top is a ceiling. The air between two floors may be the
    /// inside of a rock.
    pub ceiling: bool,
}

/// The level from above.
#[derive(Clone, Debug)]
pub struct Level {
    pub(crate) from: [f32; 2],
    pub(crate) step: f32,
    /// Points along x and along y.
    pub(crate) size: [usize; 2],
    /// The highest surface at each point.
    highest: Vec<Option<f32>>,
    pub(crate) covered: Vec<Option<Covered>>,
    clusters: Vec<Cluster>,
}

impl Level {
    pub fn new(faces: &[Face], clusters: &[Cluster]) -> Level {
        let skies = clusters.iter().filter(|c| c.sky && c.bounds.iter().all(|v| v.is_finite()));
        let mut bounds: Option<[f32; 4]> = None;
        for c in skies {
            let [x0, x1, y0, y1, ..] = c.bounds;
            let b = bounds.get_or_insert([x0, x1, y0, y1]);
            *b = [b[0].min(x0), b[1].max(x1), b[2].min(y0), b[3].max(y1)];
        }
        let mut out = Level {
            from: [0.0; 2],
            step: NEAR,
            size: [0; 2],
            highest: Vec::new(),
            covered: Vec::new(),
            clusters: clusters.to_vec(),
        };
        let Some([x0, x1, y0, y1]) = bounds else { return out };
        let long = (x1 - x0).max(y1 - y0);
        out.step = NEAR.max(long / (ALONG - 3) as f32);
        // One point more on each side, in the open, so an edge has both.
        out.from = [x0 - out.step, y0 - out.step];
        out.size = [x1 - x0, y1 - y0].map(|v| ((v / out.step).ceil() as usize + 3).min(ALONG));
        let hits = out.hits(faces, over(clusters));
        out.highest = hits.iter().map(|h| h.first().map(|h| h.0)).collect();
        out.covered = (0..hits.len()).map(|i| out.under(out.at(i), &hits[i])).collect();
        out
    }

    fn at(&self, i: usize) -> [f32; 2] {
        let [x, y] = [i % self.size[0], i / self.size[0]].map(|v| v as f32 * self.step);
        [self.from[0] + x, self.from[1] + y]
    }

    /// The surfaces under each point, the highest first, and whether each is
    /// a floor. A face over `over` that looks down is the lid that keeps
    /// people in the level, and the sky is under it.
    fn hits(&self, faces: &[Face], over: f32) -> Vec<Vec<(f32, bool)>> {
        let mut out = vec![Vec::new(); self.size[0] * self.size[1]];
        for face in faces.iter().filter(|f| f.up.abs() > WALL && !f.lid(over)) {
            let (Some(n), Some(on)) = (normal(&face.ring), face.ring.first()) else { continue };
            let side = |axis: usize| {
                let of = face.ring.iter().map(|p| p[axis]);
                let (lo, hi) = of.fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
                let first = ((lo - self.from[axis]) / self.step).ceil().max(0.0) as usize;
                let last = ((hi - self.from[axis]) / self.step).floor();
                first..if last < 0.0 { 0 } else { (last as usize + 1).min(self.size[axis]) }
            };
            for j in side(1) {
                for i in side(0) {
                    let point = j * self.size[0] + i;
                    let at = self.at(point);
                    if inside(&face.ring, at) {
                        let z = on[2] - (n[0] * (at[0] - on[0]) + n[1] * (at[1] - on[1])) / n[2];
                        out[point].push((z, face.up > 0.0));
                    }
                }
            }
        }
        for hits in &mut out {
            hits.sort_by(|a, b| b.0.total_cmp(&a.0));
        }
        out
    }

    /// The covered air over a place: from the lowest floor with a roof over it
    /// up to the highest roof.
    fn under(&self, at: [f32; 2], hits: &[(f32, bool)]) -> Option<Covered> {
        let mut out: Option<Covered> = None;
        for pair in hits.windows(2) {
            let [(top, roof), (floor, up)] = [pair[0], pair[1]];
            // Down from a floor to a ceiling is through rock.
            if roof && !up {
                continue;
            }
            if top - floor < HEADROOM || !self.sees_sky(at, floor, top) {
                continue;
            }
            let ceiling = !roof && up;
            let had = out.get_or_insert(Covered { floor, top, ceiling });
            had.floor = floor;
            had.ceiling |= ceiling;
        }
        out
    }

    /// Whether a cluster with a sky has some of the air over a place.
    fn sees_sky(&self, at: [f32; 2], floor: f32, top: f32) -> bool {
        self.clusters.iter().filter(|c| c.sky).any(|c| {
            let [x0, x1, y0, y1, z0, z1] = c.bounds;
            at[0] >= x0 && at[0] <= x1 && at[1] >= y0 && at[1] <= y1 && top > z0 && floor < z1
        })
    }

    /// Which clusters rain falls in: those with a sky of their own and a part
    /// of them under it. A room of a level made with one sky for all its
    /// rooms has a sky and a roof.
    pub fn outside(&self) -> Vec<bool> {
        let mut out: Vec<bool> = self.clusters.iter().map(|c| c.sky).collect();
        for (c, falls) in self.clusters.iter().zip(&mut out).filter(|(c, _)| c.sky) {
            let [x0, x1, y0, y1, _, top] = c.bounds;
            let (mut open, mut all) = (0u32, 0u32);
            for (n, highest) in self.highest.iter().enumerate() {
                let (at, Some(z)) = (self.at(n), highest) else { continue };
                if at[0] >= x0 && at[0] <= x1 && at[1] >= y0 && at[1] <= y1 {
                    all += 1;
                    // A roof reaches past the room under it.
                    open += u32::from(*z <= top + HEADROOM && self.covered[n].is_none_or(|c| c.floor > top));
                }
            }
            *falls = all == 0 || open as f32 >= OPEN * all as f32;
        }
        out
    }
}

/// The height over which there is no room.
fn over(clusters: &[Cluster]) -> f32 {
    clusters.iter().map(|c| c.bounds[5]).fold(f32::MIN, f32::max) + HEADROOM
}

/// The normal of a ring that goes round it counter-clockwise.
fn normal(ring: &[[f32; 3]]) -> Option<[f32; 3]> {
    let first = *ring.first()?;
    let mut n = [0.0f32; 3];
    // About its first corner, so a ring far off loses nothing.
    let from = |p: [f32; 3]| [p[0] - first[0], p[1] - first[1], p[2] - first[2]];
    for (i, a) in ring.iter().enumerate() {
        let (a, b) = (from(*a), from(ring[(i + 1) % ring.len()]));
        for k in 0..3 {
            let (u, v) = ((k + 1) % 3, (k + 2) % 3);
            n[k] += a[u] * b[v] - a[v] * b[u];
        }
    }
    let long = n.iter().map(|v| v * v).sum::<f32>().sqrt();
    (long > 1e-9).then(|| n.map(|v| v / long))
}

/// Whether a place is over or under a ring, whichever way round it goes.
fn inside(ring: &[[f32; 3]], at: [f32; 2]) -> bool {
    let side = |i: usize| {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        (b[0] - a[0]) * (at[1] - a[1]) - (b[1] - a[1]) * (at[0] - a[0])
    };
    let (mut left, mut right) = (false, false);
    for i in 0..ring.len() {
        let v = side(i);
        left |= v > 0.0;
        right |= v < 0.0;
    }
    !(left && right)
}

#[cfg(test)]
#[path = "outside_tests.rs"]
pub(crate) mod tests;
