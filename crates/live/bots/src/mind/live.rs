//! Walking orders on terrain that did not exist when the BSP was built.
//! Read the same immutable grids and convex solids as collision. A floor
//! is local to the walker's height: a roof above the road is not the road.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::Arc;

use rustc_hash::FxHashMap;
use sim_collision::{
    hulls::{self, Hull},
    patches::{self, Set},
};

use super::{Vec3, dist_xy, sub};

const RADIUS: f32 = 0.20;
const STEP: f32 = 0.11;
const SAMPLE: f32 = 0.18;
const CELL: f32 = 0.5;
const MAX_VISITS: usize = 4096;
const MAX_SPAN: f32 = 256.0;

/// Live walls and ridges extend the static sight test, including when the
/// host's cached observation predates a new structure.
pub(crate) fn clear(eye: Vec3, target: Vec3, require_ground: bool) -> bool {
    let Some(ground) = patches::current() else {
        return !require_ground;
    };
    if require_ground
        && [eye, target]
            .iter()
            .any(|p| patches::height(&ground, p[0], p[1]).is_none_or(|floor| floor.hole))
    {
        return false;
    }
    let delta = sub(target, eye);
    patches::segment(&ground, eye, delta, 1.0).is_none()
        && hulls::current().is_none_or(|h| hulls::segment(&h, eye, delta, 1.0).is_none())
}

/// Validate a proposed local destination against the published collision
/// and return waypoints in walking order, excluding the start. Z is feet.
pub fn route(from: Vec3, to: Vec3) -> Result<Vec<Vec3>, String> {
    let ground = patches::current().ok_or("no live walking surface")?;
    World::new(ground, hulls::current())
        .path(from, to)
        .ok_or_else(|| format!("no live walking route from {from:?} to {to:?}"))
}

/// Intersect a vertical column with a convex solid. Expand its sides by
/// the walker's radius for clearance, but use its true top for support.
fn interval(hull: &Hull, x: f32, y: f32, radius: f32) -> Option<(f32, f32, bool)> {
    let (mut low, mut high, mut walkable) = (f32::NEG_INFINITY, f32::INFINITY, false);
    for &[a, b, c, d] in &hull.planes {
        let limit = d - a * x - b * y + radius * (a.abs() + b.abs());
        if c > 1e-5 {
            let top = limit / c;
            if top < high {
                high = top;
                walkable = c >= 0.90;
            }
        } else if c < -1e-5 {
            low = low.max(limit / c);
        } else if limit < 0.0 {
            return None;
        }
        if low > high {
            return None;
        }
    }
    Some((low, high, walkable))
}

type Node = [i32; 3];

#[derive(Clone, Debug)]
struct World {
    ground: Arc<Set>,
    solids: Option<Arc<Vec<Hull>>>,
    // Only visit the hulls near this 4 wu tile for each footstep.
    tiles: FxHashMap<Node, Vec<usize>>,
}

impl World {
    fn new(ground: Arc<Set>, solids: Option<Arc<Vec<Hull>>>) -> Self {
        Self {
            ground,
            solids,
            tiles: FxHashMap::default(),
        }
    }

    fn unchanged(&self, ground: &Arc<Set>, solids: &Option<Arc<Vec<Hull>>>) -> bool {
        Arc::ptr_eq(&self.ground, ground)
            && match (&self.solids, solids) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }

    fn floor(&mut self, [x, y, z]: Vec3, reach: f32) -> Option<Vec3> {
        let base = patches::height(&self.ground, x, y).filter(|p| !p.hole);
        let mut floor = base
            .as_ref()
            .filter(|p| p.normal[2] >= 0.90 && (p.z - z).abs() <= reach)
            .map(|p| p.z);
        let hulls = self
            .solids
            .as_deref()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let tile = [x, y, z].map(|a| (a / 4.).floor() as i32);
        let near = self.tiles.entry(tile).or_insert_with(|| {
            let [cx, cy, cz] = tile.map(|n| n as f32 * 4. + 2.);
            hulls
                .iter()
                .enumerate()
                .filter_map(|(i, h)| {
                    // Discard only if one plane separates the entire tile.
                    h.planes
                        .iter()
                        .all(|&[a, b, c, d]| {
                            a * cx + b * cy + c * cz - d
                                <= (2. + RADIUS) * (a.abs() + b.abs()) + 4. * c.abs()
                        })
                        .then_some(i)
                })
                .collect()
        });
        for &i in near.iter() {
            if let Some((_, top, true)) = interval(&hulls[i], x, y, 0.)
                && (top - z).abs() <= reach
                && floor.is_none_or(|f| top > f)
            {
                floor = Some(top);
            }
        }
        let floor = floor?;
        if base.is_some_and(|p| p.z > floor + STEP) {
            return None;
        }
        for &i in near.iter() {
            if let Some((bottom, top, _)) = interval(&hulls[i], x, y, RADIUS)
                && bottom < floor + crate::nav::STANDING
                && top > floor + STEP
            {
                return None;
            }
        }
        Some([x, y, floor])
    }

    /// Probe more often than the radius and the terrain cell pitch. This
    /// also checks the interior of a diagonal edge and both sides of seams.
    fn walk(&mut self, from: Vec3, x: f32, y: f32) -> Option<Vec3> {
        let (dx, dy) = (x - from[0], y - from[1]);
        let n = (dx.hypot(dy) / SAMPLE).ceil().max(1.) as usize;
        let mut at = from;
        for i in 1..=n {
            let t = i as f32 / n as f32;
            at = self.floor([from[0] + t * dx, from[1] + t * dy, at[2]], STEP)?;
        }
        Some(at)
    }

    fn reaches(&mut self, from: Vec3, to: Vec3) -> bool {
        self.walk(from, to[0], to[1])
            .is_some_and(|p| (p[2] - to[2]).abs() <= STEP)
    }

    fn path(&mut self, from: Vec3, to: Vec3) -> Option<Vec<Vec3>> {
        if !from.iter().chain(&to).all(|v| v.is_finite()) || dist_xy(from, to) > MAX_SPAN {
            return None;
        }
        let from = self.floor(from, 0.5)?;
        let to = self.floor(to, 0.5)?;
        if self.reaches(from, to) {
            return Some(vec![to]);
        }
        // Search downhill from a deck to find its ramp before exploring
        // a whole open yard. Recheck the return direction at every edge.
        if to[2] - from[2] > 0.6 {
            let mut reverse = self.search(to, from)?;
            reverse.pop();
            reverse.reverse();
            reverse.push(to);
            let mut at = from;
            for &next in &reverse {
                if !self.reaches(at, next) {
                    return None;
                }
                at = next;
            }
            return Some(reverse);
        }
        self.search(from, to)
    }

    fn search(&mut self, from: Vec3, to: Vec3) -> Option<Vec<Vec3>> {
        // A* on a half-unit lattice anchored at the actor. The height key
        // distinguishes a bridge from the path below it at the same XY.
        let key = |x, y, z: f32| [x, y, (z * 512.).round() as i32];
        let point = |[x, y, z]: Node| {
            [
                from[0] + x as f32 * CELL,
                from[1] + y as f32 * CELL,
                z as f32 / 512.,
            ]
        };
        let start = key(0, 0, from[2]);
        let mut open = BinaryHeap::from([Reverse((0, 0, start))]);
        let mut best = FxHashMap::default();
        best.insert(start, (0, start));
        let mut visits = 0;
        while let Some(Reverse((score, h, node))) = open.pop() {
            let cost = best[&node].0;
            if cost != score - h {
                continue;
            }
            visits += 1;
            if visits > MAX_VISITS {
                break;
            }
            let at = point(node);
            if dist_xy(at, to) <= CELL && self.reaches(at, to) {
                let mut path = vec![to];
                let mut here = node;
                while here != start {
                    path.push(point(here));
                    here = best[&here].1;
                }
                path.reverse();
                return Some(path);
            }
            for (dx, dy) in [
                (1, 0),
                (0, 1),
                (-1, 0),
                (0, -1),
                (1, 1),
                (1, -1),
                (-1, 1),
                (-1, -1),
            ] {
                let (x, y) = (node[0] + dx, node[1] + dy);
                let Some(next) =
                    self.walk(at, from[0] + x as f32 * CELL, from[1] + y as f32 * CELL)
                else {
                    continue;
                };
                let edge = key(x, y, next[2]);
                let g = cost + if dx == 0 || dy == 0 { 10 } else { 14 };
                if best.get(&edge).is_some_and(|&(old, _)| old <= g) {
                    continue;
                }
                best.insert(edge, (g, node));
                let h = (dist_xy(next, to) * 10. / CELL) as i32;
                open.push(Reverse((g + h, h, edge)));
            }
        }
        None
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Route {
    world: Option<World>,
    goal: Option<Vec3>,
    path: Vec<Vec3>,
    next: usize,
}

impl Route {
    /// None delegates to the ordinary map. Zero stops on the live floor
    /// when a gate closes or the destination cannot be reached.
    pub(super) fn steer(&mut self, at: Vec3, goal: Vec3, bodies: &[Vec3]) -> Option<[f32; 2]> {
        let Some(ground) = patches::current() else {
            return self.world.is_some().then_some([0.; 2]);
        };
        if patches::height(&ground, at[0], at[1]).is_none()
            && patches::height(&ground, goal[0], goal[1]).is_none()
        {
            return self.world.is_some().then_some([0.; 2]);
        }
        Some(self.direction(ground, hulls::current(), at, goal, bodies))
    }

    fn direction(
        &mut self,
        ground: Arc<Set>,
        hulls: Option<Arc<Vec<Hull>>>,
        at: Vec3,
        goal: Vec3,
        bodies: &[Vec3],
    ) -> [f32; 2] {
        if self
            .world
            .as_ref()
            .is_none_or(|w| !w.unchanged(&ground, &hulls))
        {
            self.world = Some(World::new(ground, hulls));
            self.goal = None;
        }
        let world = self.world.as_mut().unwrap();
        let Some(at) = world.floor(at, 0.5) else {
            return [0.; 2];
        };
        if self.goal != Some(goal)
            || self
                .path
                .get(self.next)
                .is_some_and(|&to| !world.reaches(at, to))
        {
            self.goal = Some(goal);
            self.path = world.path(at, goal).unwrap_or_default();
            self.next = 0;
        }
        let Some(mut target) = self.path.get(self.next).copied() else {
            return [0.; 2];
        };
        // Cut corners only after testing the whole shortcut. Advance past
        // the next point without forcing the player to stop on each one.
        for i in self.next + 1..self.path.len() {
            let next = self.path[i];
            if dist_xy(at, next) > 2.5 || !world.reaches(at, next) {
                break;
            }
            target = next;
            self.next = i;
        }
        let d = dist_xy(at, target);
        if d < 0.05 {
            return [0.; 2];
        }
        let dir = [(target[0] - at[0]) / d, (target[1] - at[1]) / d];
        let bend = crate::moves::around_bodies_safe(None, at, dir, bodies);
        if bend != dir
            && world
                .walk(at, at[0] + bend[0] * 0.7, at[1] + bend[1] * 0.7)
                .is_some()
        {
            bend
        } else {
            dir
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use patches::{Grid, SAMPLES};

    fn ground(offset: i32, gap: bool) -> Arc<Set> {
        let patch = |x, z| {
            let holes = if gap && x == 0 {
                [1 << 63; 64]
            } else {
                [0; 64]
            };
            Arc::new(Grid::new([x, 0], z, vec![0; SAMPLES * SAMPLES], holes).unwrap())
        };
        Arc::new(Set::new().with(&[patch(0, 0), patch(1, offset)]))
    }

    fn block([x, y, z]: Vec3, [u, v, w]: Vec3) -> Hull {
        Hull {
            planes: vec![
                [-1., 0., 0., -x],
                [1., 0., 0., u],
                [0., -1., 0., -y],
                [0., 1., 0., v],
                [0., 0., -1., -z],
                [0., 0., 1., w],
            ],
        }
    }

    #[test]
    fn seams_require_support_on_both_sides() {
        let a = [31., 12., 0.];
        let b = [34., 12., 0.];
        assert!(World::new(ground(0, false), None).reaches(a, b));
        assert!(!World::new(ground(0, true), None).reaches(a, b));
        assert!(!World::new(ground(512, false), None).reaches(a, [34., 12., 1.]));
    }

    #[test]
    fn ramp_leads_to_the_upper_floor_and_preserves_the_passage_below() {
        let mut ramp = block([14., 10., -0.5], [34., 16., 2.]);
        // Ten percent uphill, crossing the patch seam at x=32.
        ramp.planes[5] = [-0.1, 0., 1., -1.4];
        let deck = block([34., 10., 1.7], [43., 16., 2.]);
        let roof = block([44., 10., 0.6], [46., 16., 1.2]);
        let mut world = World::new(ground(0, false), Some(Arc::new(vec![ramp, deck, roof])));
        let yard = [21., 6., 0.];
        let control = [39., 13., 2.];
        let route = world.path(yard, control).expect("reachable via the ramp");
        assert_eq!(route.last(), Some(&control));
        assert!(route.iter().any(|p| p[0] < 16. && p[1] > 9.));
        assert!(route.iter().any(|p| p[0] > 30. && p[2] > 1.5));
        assert!(world.reaches([39., 8., 0.], [39., 19., 0.]));
        assert!(!world.reaches([45., 8., 0.], [45., 19., 0.]));
    }

    #[test]
    fn a_redirect_or_new_collision_invalidates_the_cached_walk() {
        let g = ground(0, false);
        let mut route = Route::default();
        let actor = [28., 12., 0.];
        let east = [35., 12., 0.];
        assert_eq!(route.direction(g.clone(), None, actor, east, &[]), [1., 0.]);
        let gate = Arc::new(vec![block([29., 10., 0.], [29.05, 14., 2.])]);
        let detour = route.direction(g.clone(), Some(gate.clone()), actor, east, &[]);
        assert!(detour[1].abs() > 0.5);
        let west = [24., 12., 0.];
        assert_eq!(
            route.direction(g.clone(), Some(gate), actor, west, &[]),
            [-1., 0.]
        );
        assert_eq!(route.direction(g.clone(), None, actor, east, &[]), [1., 0.]);
        let no_landing = ground(512, false);
        assert_eq!(route.direction(no_landing, None, actor, east, &[]), [0.; 2]);
    }

    #[test]
    fn movement_order_drives_the_stick_across_a_live_seam_and_redirects() {
        use crate::brain::{Me, Order, Perception};
        use crate::mind::{Mind, RoutePad, Skill};
        // Keep these two live cells clear of every other bot fixture.
        let grids = [800, 801].map(|x| {
            Arc::new(Grid::new([x, 800], 0, vec![0; SAMPLES * SAMPLES], [0; 64]).unwrap())
        });
        struct Clear;
        impl Drop for Clear {
            fn drop(&mut self) {
                patches::publish(vec![]);
            }
        }
        let _clear = Clear;
        patches::publish(grids.into());
        let me = Me {
            position: [25630., 25610., 0.],
            ..Default::default()
        };
        assert!(crate::perceive::in_view(
            me,
            [25635., 25610., 0.],
            0.5,
            None
        ));
        assert!(!crate::perceive::in_view(
            me,
            [25670., 25610., 0.],
            0.5,
            None
        ));
        let mut mind = Mind::new(Skill::Normal, 1);
        let mut pad = RoutePad::default();
        let map = crate::cache::MapData::default();
        let mut walk = |tick, x, goal| {
            mind.decisions
                .set_order(Some(Order::GoUntilCleared([goal, 25610., 0.])));
            let p = Perception {
                tick,
                me: Some(Me {
                    position: [x, 25610., 0.],
                    ..Default::default()
                }),
                ..Default::default()
            };
            mind.navigate_order(&p, Some(&map), &mut pad).left_stick.1
        };
        assert!(walk(1, 25630., 25635.) > 0.);
        assert!(walk(2, 25633., 25635.) > 0.);
        assert!(walk(3, 25633., 25630.) < 0.);
    }
}
