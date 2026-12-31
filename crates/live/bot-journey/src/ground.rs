//! The ground it can walk, in cells, and how far each is from here.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use crate::apart;
use crate::sight::Vec3;

/// Aims further than this from any cell are off the ground.
const OFF: f32 = 3.0;

/// The level's walkable ground, in cells.
pub trait Ground {
    /// The ground has been read. Until then it walks straight.
    fn ready(&self) -> bool;
    /// The cell a body at `p` stands on.
    fn on(&self, p: Vec3) -> Option<u32>;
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
pub struct Reach(HashMap<u32, f32>);

impl Reach {
    pub fn from(ground: &dyn Ground, at: Vec3, shut: &dyn Fn(u32) -> bool) -> Self {
        let mut far = HashMap::new();
        let Some(start) = ground.on(at).or_else(|| ground.near(at)) else {
            return Self(far);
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
                let way = far[&cell] + apart(ground.middle(cell), ground.middle(n)).max(0.01);
                if far.get(&n).is_none_or(|&w| way < w - 0.001) {
                    far.insert(n, way);
                    open.push((Reverse((way * 100.0) as u32), n));
                }
            }
        }
        Self(far)
    }

    /// It knows the ground here.
    pub fn known(&self) -> bool {
        !self.0.is_empty()
    }

    /// Where to walk for `at`, and how far, when there is a way.
    pub fn to(&self, ground: &dyn Ground, at: Vec3) -> Option<(Vec3, f32)> {
        let cell = ground.on(at).or_else(|| {
            ground
                .near(at)
                .filter(|&c| apart(ground.middle(c), at) <= OFF)
        })?;
        Some((at, *self.0.get(&cell)?))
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
        self.0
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
        self.0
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
            .filter(|c| !ever.contains(c) && !self.0.contains_key(c))
            .map(|c| (c, ground.middle(c)))
            .min_by(|a, b| apart(a.1, at).total_cmp(&apart(b.1, at)))
    }
}
