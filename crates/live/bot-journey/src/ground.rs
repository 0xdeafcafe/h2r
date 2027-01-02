//! The ground it can walk, in cells, and how far each is from here.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use crate::apart;
use crate::sight::Vec3;

/// Aims further than this from any cell are off the ground.
const OFF: f32 = 3.0;

/// A way is all but straight while it is no longer than this much of the line
/// across, and this much more.
const STRAIGHT: f32 = 1.2;
const SLACK: f32 = 1.0;
/// It is led at least this far.
const AT_LEAST: f32 = 3.0;

/// The level's walkable ground, in cells.
pub trait Ground {
    /// The ground has been read. Until then it walks straight.
    fn ready(&self) -> bool;
    /// The cell a body at `p` stands on.
    fn on(&self, p: Vec3) -> Option<u32>;
    /// The cells beside `p`, each with the place on it nearest `p`: for a
    /// thing on a wall, the ground on each side of it.
    fn beside(&self, p: Vec3) -> Vec<(u32, Vec3)> {
        self.on(p).map(|cell| (cell, p)).into_iter().collect()
    }
    /// The cell nearest `p`, wherever it is.
    fn near(&self, p: Vec3) -> Option<u32>;
    /// Adds the cells that can be walked to from `cell`.
    fn next(&self, cell: u32, out: &mut Vec<u32>);
    fn middle(&self, cell: u32) -> Vec3;
    /// How many cells there are, numbered from 0.
    fn count(&self) -> u32;
}

/// How far each cell is from where it stands, over the ground.
#[derive(Clone, Debug, Default)]
pub struct Reach {
    far: HashMap<u32, f32>,
    /// The cell each is walked to from.
    from: HashMap<u32, u32>,
}

impl Reach {
    pub fn from(ground: &dyn Ground, at: Vec3, shut: &dyn Fn(u32) -> bool) -> Self {
        Self::over(ground, at, shut, &|_| 0.0)
    }

    /// The same, where a cell can also be worth a longer way round: `slow`.
    pub fn over(ground: &dyn Ground, at: Vec3, shut: &dyn Fn(u32) -> bool, slow: &dyn Fn(u32) -> f32) -> Self {
        let (mut far, mut from) = (HashMap::new(), HashMap::new());
        let Some(start) = ground.on(at).or_else(|| ground.near(at)) else {
            return Self { far, from };
        };
        let mut open = BinaryHeap::from([(Reverse(0u32), start)]);
        let mut around = Vec::new();
        far.insert(start, 0.0);
        while let Some((Reverse(way), cell)) = open.pop() {
            // Hundredths of a unit, so the heap has a whole order.
            if way as f32 / 100.0 > far[&cell] + 0.011 {
                continue;
            }
            around.clear();
            ground.next(cell, &mut around);
            for &n in &around {
                if shut(n) {
                    continue;
                }
                let way = far[&cell] + apart(ground.middle(cell), ground.middle(n)).max(0.01) + slow(n);
                if far.get(&n).is_none_or(|&w| way < w - 0.001) {
                    far.insert(n, way);
                    from.insert(n, cell);
                    open.push((Reverse((way * 100.0) as u32), n));
                }
            }
        }
        Self { far, from }
    }

    /// The point to walk to now on the way from `at` to `goal`: as far along
    /// as the way is all but straight. Who walks there by the shortest way
    /// keeps to this one. None when that is `goal` itself.
    pub fn lead(&self, ground: &dyn Ground, at: Vec3, goal: Vec3) -> Option<Vec3> {
        let mut way = vec![ground.on(goal).or_else(|| ground.near(goal))?];
        while let Some(&before) = self.from.get(way.last()?) {
            way.push(before);
        }
        // The cell it stands on is no step.
        way.pop();
        let (mut last, mut long, mut best) = (at, 0.0, None);
        for &cell in way.iter().rev() {
            let here = ground.middle(cell);
            long += apart(last, here);
            last = here;
            if long > AT_LEAST && long > apart(at, here) * STRAIGHT + SLACK {
                return best.or(Some(here));
            }
            best = Some(here);
        }
        None
    }

    /// It knows the ground here.
    pub fn known(&self) -> bool {
        !self.far.is_empty()
    }

    /// Where to walk for `at`, and how far, when there is a way.
    pub fn to(&self, ground: &dyn Ground, at: Vec3) -> Option<(Vec3, f32)> {
        let cell = ground.on(at).or_else(|| {
            ground
                .near(at)
                .filter(|&c| apart(ground.middle(c), at) <= OFF)
        })?;
        Some((at, *self.far.get(&cell)?))
    }

    /// Where to stand to reach a thing at `at` that is on a wall, and how
    /// far that is: of the ground beside it no more than `within` off, the
    /// shortest walk.
    pub fn beside(&self, ground: &dyn Ground, at: Vec3, within: f32) -> Option<(Vec3, f32)> {
        let near = ground.beside(at).into_iter().filter(|(_, stand)| crate::across(*stand, at) <= within);
        let with_a_way = near.filter_map(|(cell, stand)| Some((stand, *self.far.get(&cell)?)));
        with_a_way.min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// The one of `spots` to walk to, of those with a way: the nearest the
    /// place's `middle`, since one at its edge can be reached and not be in it.
    pub fn best(&self, ground: &dyn Ground, spots: &[Vec3], middle: Vec3) -> Option<Vec3> {
        spots
            .iter()
            .copied()
            .filter(|&at| self.to(ground, at).is_some())
            .min_by(|&a, &b| apart(a, middle).total_cmp(&apart(b, middle)))
    }

    /// The reachable ground nearest `at`, and how far it is.
    pub fn towards(&self, ground: &dyn Ground, at: Vec3) -> Option<(Vec3, f32)> {
        self.far
            .iter()
            .map(|(&c, &way)| (ground.middle(c), way, c))
            .min_by(|a, b| {
                apart(a.0, at)
                    .total_cmp(&apart(b.0, at))
                    .then(a.2.cmp(&b.2))
            })
            .map(|(p, way, _)| (p, way))
    }

    /// The nearest ground it has not seen.
    pub fn unseen(&self, ground: &dyn Ground, seen: &HashSet<u32>) -> Option<(u32, Vec3)> {
        self.far
            .iter()
            .filter(|(c, _)| !seen.contains(c))
            .min_by(|a, b| a.1.total_cmp(b.1).then(a.0.cmp(b.0)))
            .map(|(&c, _)| (c, ground.middle(c)))
    }

    /// The nearest ground it has never been on that feet can't reach.
    pub fn beyond(
        &self,
        ground: &dyn Ground,
        at: Vec3,
        ever: &HashSet<u32>,
    ) -> Option<(u32, Vec3)> {
        (0..ground.count())
            .filter(|c| !ever.contains(c) && !self.far.contains_key(c))
            .map(|c| (c, ground.middle(c)))
            .min_by(|a, b| apart(a.1, at).total_cmp(&apart(b.1, at)))
    }
}
