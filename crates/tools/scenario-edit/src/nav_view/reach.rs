//! What the AI's pathfinding reaches (docs/apps/studio/encounters.md,
//! "Checks" and "Fill"): the sector a point stands on, the islands of
//! sectors that links join, and points on floor sectors to put firing
//! positions on.
//!
//! A firing position's `sector` (`scnr` zone firing position `+0x14`) is a
//! sector index in its BSP's pathfinding data, as the Halo 1 converter
//! binds them (`h1-campaign/src/ai/floors.rs`). Islands follow the links
//! alone: a jump, climb or hoist hint can join two islands in the game, so
//! an island check is a warning, not proof.
use std::collections::HashMap;

use super::LevelPathfinding;
use crate::geometry::Vec3;

/// How far from a sector's plane (world units) a point may be and still
/// stand on it: a firing position sits on the floor, a spawn a little
/// above it.
pub const ON_SECTOR: f32 = 0.75;
/// The smallest grid step [`LevelPathfinding::floor_points`] samples at.
pub const MIN_STEP: f32 = 0.25;
/// The most points [`LevelPathfinding::floor_points`] answers.
pub const MAX_FLOOR_POINTS: usize = 20_000;

/// The sector a point stands on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OnSector {
    /// Index into [`LevelPathfinding::sectors`].
    pub index: usize,
    pub bsp: usize,
    /// The sector's index in its BSP's data: what a firing position keeps.
    pub sector: usize,
    /// How far the point is from the sector's plane.
    pub distance: f32,
    pub normal: Vec3,
    pub floor: bool,
}

impl OnSector {
    /// The surface's facing as a firing position keeps it: yaw and pitch,
    /// radians (`h1-campaign/src/ai/floors.rs`, `bind`).
    pub fn normal_angles(&self) -> [f32; 2] {
        let n = self.normal;
        [n[1].atan2(n[0]), n[2].clamp(-1.0, 1.0).asin()]
    }
}

fn xy_bounds(ring: &[Vec3]) -> [f32; 4] {
    ring.iter().fold(
        [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY],
        |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])],
    )
}

fn z_span(ring: &[Vec3]) -> (f32, f32) {
    ring.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| (lo.min(p[2]), hi.max(p[2])))
}

/// Whether `(x, y)` is inside the ring seen from above (even-odd).
pub fn inside_xy(ring: &[Vec3], x: f32, y: f32) -> bool {
    let mut inside = false;
    let n = ring.len();
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + n - 1) % n]);
        if (a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
    }
    inside
}

impl LevelPathfinding {
    /// The sector `p` stands on: over it and within [`ON_SECTOR`] of its
    /// plane, a floor before a wall, then the nearest. `bsp` keeps one
    /// BSP's sectors (a zone fixed to a BSP).
    pub fn locate(&self, p: Vec3, bsp: Option<usize>) -> Option<OnSector> {
        let mut best: Option<OnSector> = None;
        for (index, s) in self.sectors.iter().enumerate() {
            if bsp.is_some_and(|b| s.bsp != b) {
                continue;
            }
            let (lo, hi) = z_span(&s.ring);
            if p[2] < lo - ON_SECTOR || p[2] > hi + ON_SECTOR {
                continue;
            }
            let [x0, y0, x1, y1] = xy_bounds(&s.ring);
            if s.floor() && (p[0] < x0 || p[0] > x1 || p[1] < y0 || p[1] > y1) {
                continue;
            }
            let Some(distance) = s.distance(p).filter(|d| *d <= ON_SECTOR) else {
                continue;
            };
            let here = OnSector {
                index,
                bsp: s.bsp,
                sector: s.sector,
                distance,
                normal: s.normal,
                floor: s.floor(),
            };
            let better = match best {
                None => true,
                Some(b) => (!here.floor, here.distance) < (!b.floor, b.distance),
            };
            if better {
                best = Some(here);
            }
        }
        best
    }

    /// An island number for each sector ([`Self::sectors`]' order): two
    /// sectors share one when links join them, walking. Islands are
    /// numbered by their first sector.
    pub fn islands(&self) -> Vec<usize> {
        let at: HashMap<(usize, usize), usize> =
            self.sectors.iter().enumerate().map(|(i, s)| ((s.bsp, s.sector), i)).collect();
        let mut parent: Vec<usize> = (0..self.sectors.len()).collect();
        fn root(parent: &mut [usize], mut i: usize) -> usize {
            while parent[i] != i {
                parent[i] = parent[parent[i]];
                i = parent[i];
            }
            i
        }
        for l in &self.links {
            let (Some(a), Some(b)) = (l.left, l.right) else { continue };
            let (Some(&a), Some(&b)) = (at.get(&(l.bsp, a)), at.get(&(l.bsp, b))) else {
                continue;
            };
            let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
            if ra != rb {
                let (lo, hi) = (ra.min(rb), ra.max(rb));
                parent[hi] = lo;
            }
        }
        (0..parent.len()).map(|i| root(&mut parent, i)).collect()
    }

    /// Points on floor sectors in a disc of `radius` round `centre` (and
    /// within `height` of it up or down), on a grid of `step` world units
    /// that every sector shares, each with its index in [`Self::sectors`].
    /// `bsp` keeps one BSP's sectors. At most [`MAX_FLOOR_POINTS`].
    pub fn floor_points(
        &self,
        centre: Vec3,
        radius: f32,
        height: f32,
        step: f32,
        bsp: Option<usize>,
    ) -> Vec<(Vec3, usize)> {
        let step = step.max(MIN_STEP);
        let mut out = Vec::new();
        for (index, s) in self.sectors.iter().enumerate() {
            if !s.floor() || bsp.is_some_and(|b| s.bsp != b) {
                continue;
            }
            let [x0, y0, x1, y1] = xy_bounds(&s.ring);
            let (lo, hi) = z_span(&s.ring);
            if x1 < centre[0] - radius
                || x0 > centre[0] + radius
                || y1 < centre[1] - radius
                || y0 > centre[1] + radius
                || hi < centre[2] - height
                || lo > centre[2] + height
            {
                continue;
            }
            let (n, c) = (s.normal, s.ring[0]);
            let (i0, i1) = ((x0 / step).ceil() as i64, (x1 / step).floor() as i64);
            let (j0, j1) = ((y0 / step).ceil() as i64, (y1 / step).floor() as i64);
            for i in i0..=i1 {
                for j in j0..=j1 {
                    let (x, y) = (i as f32 * step, j as f32 * step);
                    if (x - centre[0]).hypot(y - centre[1]) > radius || !inside_xy(&s.ring, x, y) {
                        continue;
                    }
                    let z = c[2] - (n[0] * (x - c[0]) + n[1] * (y - c[1])) / n[2];
                    if (z - centre[2]).abs() > height {
                        continue;
                    }
                    out.push(([x, y, z], index));
                    if out.len() >= MAX_FLOOR_POINTS {
                        return out;
                    }
                }
            }
        }
        out
    }
}

/// Up to `count` of `candidates`, in a seeded random order, each at least
/// `spacing` from every one of `keep` and from each other.
pub fn pick_spaced(candidates: &[Vec3], keep: &[Vec3], count: usize, spacing: f32, seed: u64) -> Vec<Vec3> {
    let mut order: Vec<usize> = (0..candidates.len()).collect();
    let mut state = seed ^ 0x9e37_79b9_7f4a_7c15;
    for i in (1..order.len()).rev() {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        order.swap(i, ((state >> 33) % (i as u64 + 1)) as usize);
    }
    let far = |p: Vec3, q: &Vec3| {
        let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() >= spacing
    };
    let mut out: Vec<Vec3> = Vec::new();
    for i in order {
        if out.len() >= count {
            break;
        }
        let p = candidates[i];
        if keep.iter().all(|q| far(p, q)) && out.iter().all(|q| far(p, q)) {
            out.push(p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::{PathLink, Sector, ring_normal};
    use super::*;

    fn square(bsp: usize, sector: usize, x: f32, z: f32) -> Sector {
        let ring = vec![[x, 0.0, z], [x + 4.0, 0.0, z], [x + 4.0, 4.0, z], [x, 4.0, z]];
        Sector { bsp, sector, flags: 0, hint: 0xffff, links: vec![], normal: ring_normal(&ring), ring }
    }

    fn level() -> LevelPathfinding {
        // Sectors 0 and 1 side by side and linked; sector 2 a floor above
        // with no link: an island of its own.
        let mut l = LevelPathfinding::default();
        l.sectors = vec![square(0, 0, 0.0, 0.0), square(0, 1, 4.0, 0.0), square(0, 2, 0.0, 10.0)];
        l.links = vec![PathLink {
            bsp: 0,
            link: 0,
            a: [4.0, 0.0, 0.0],
            b: [4.0, 4.0, 0.0],
            flags: 0,
            left: Some(0),
            right: Some(1),
        }];
        l
    }

    #[test]
    fn a_point_stands_on_the_sector_under_it_and_not_one_far_above() {
        let l = level();
        let on = l.locate([5.0, 1.0, 0.1], None).unwrap();
        assert_eq!((on.bsp, on.sector), (0, 1));
        assert!(on.distance < 0.11);
        assert!((on.normal_angles()[1] - std::f32::consts::FRAC_PI_2).abs() < 1e-5, "a floor faces up");
        assert_eq!(l.locate([1.0, 1.0, 10.2], None).unwrap().sector, 2);
        assert_eq!(l.locate([1.0, 1.0, 5.0], None), None, "between the floors");
        assert_eq!(l.locate([20.0, 1.0, 0.0], None), None, "off the mesh");
        assert_eq!(l.locate([5.0, 1.0, 0.0], Some(3)), None, "another BSP's sectors only");
    }

    #[test]
    fn links_join_islands() {
        let i = level().islands();
        assert_eq!(i[0], i[1]);
        assert_ne!(i[0], i[2]);
    }

    #[test]
    fn floor_points_lie_on_the_sectors_in_the_disc() {
        let l = level();
        let pts = l.floor_points([4.0, 2.0, 0.0], 2.0, 3.0, 1.0, None);
        assert!(!pts.is_empty());
        for (p, i) in &pts {
            assert!((p[0] - 4.0).hypot(p[1] - 2.0) <= 2.0);
            assert_eq!(p[2], 0.0, "on the lower floor, not the one 10 up");
            assert!(*i < 2);
        }
        assert!(l.floor_points([100.0, 0.0, 0.0], 2.0, 3.0, 1.0, None).is_empty());
    }

    #[test]
    fn picks_keep_their_spacing_and_the_seed_decides() {
        let c: Vec<Vec3> = (0..20).map(|i| [i as f32 * 0.5, 0.0, 0.0]).collect();
        let a = pick_spaced(&c, &[[0.0, 0.0, 0.0]], 5, 1.5, 7);
        assert!(a.len() <= 5 && !a.is_empty());
        for (k, p) in a.iter().enumerate() {
            assert!(p[0] >= 1.5, "kept clear of the existing one");
            for q in &a[k + 1..] {
                assert!((p[0] - q[0]).abs() >= 1.5);
            }
        }
        assert_eq!(a, pick_spaced(&c, &[[0.0, 0.0, 0.0]], 5, 1.5, 7));
    }
}
