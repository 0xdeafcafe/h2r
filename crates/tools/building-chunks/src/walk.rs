//! Whether a player can walk into a building
//! (docs/tools/building-chunks/building-chunks.md, "A front").
//!
//! The ground round it and every floor of it are looked at in squares a
//! quarter of a unit wide. A player goes from one to the next where the step
//! is no higher than a stair's, there is room to stand, and no wall between.
//! From the open ground outside that reaches some floors under a roof: how
//! much of them lies well in is what there is to go into. A doorway high up
//! with no stairs to it, a niche and a hole right through one wall have none.

use std::collections::{BTreeMap, VecDeque};

use building_kit::Material;
use building_kit::geom::{Vec2, Vec3, normalize};

use crate::judge::stops;
use crate::mass::Mass;

/// A square's side.
const CELL: f32 = 0.25;
/// Open ground looked at round a building, in squares.
const EDGE: usize = 3;
/// The most squares across.
const WIDEST: usize = 2000;
/// The room a player needs to stand, and the highest step.
const STANDS: f32 = 0.75;
const STEP: f32 = 0.45;
/// What is steeper than about 45 degrees is no floor.
const LEAN: f32 = 0.7;
/// Floors nearer in height than this are one.
const SAME: f32 = 0.05;
/// A wall stops a player who meets it this high above the higher floor.
const BODY: [f32; 2] = [0.5, 0.7];
/// Something over a floor is its roof when it is no higher than this.
const ROOF: f32 = 8.0;
/// Floor this many squares from any that is open to the sky lies well in. The
/// roof may begin anywhere in the first of them, so they are one more than
/// make a unit.
const DEEP: u32 = 5;
/// Ways in nearer to each other than this are one doorway's.
const DOORWAY: f32 = 1.0;
/// How far out from the door, and to its side, someone stands beside it.
const ASIDE: f32 = 0.8;
/// No floor.
const NONE: usize = usize::MAX;

/// Things kept by place.
struct Places<T> {
    from: Vec<usize>,
    all: Vec<T>,
}

impl<T> Places<T> {
    /// In each place they stay in the order they came in.
    fn new(count: usize, mut found: Vec<(usize, T)>) -> Places<T> {
        found.sort_by_key(|(at, _)| *at);
        let mut from = vec![0; count + 1];
        for (at, _) in &found {
            from[at + 1] += 1;
        }
        for i in 0..count {
            from[i + 1] += from[i];
        }
        Places {
            from,
            all: found.into_iter().map(|(_, x)| x).collect(),
        }
    }

    fn range(&self, at: usize) -> std::ops::Range<usize> {
        self.from[at]..self.from[at + 1]
    }

    fn at(&self, at: usize) -> &[T] {
        &self.all[self.range(at)]
    }
}

#[derive(Copy, Clone)]
struct Floor {
    /// Across x and y.
    cell: [usize; 2],
    z: f32,
    roofed: bool,
    /// A face of the building's, and not the bare ground.
    built: bool,
}

struct Grid {
    /// The middle of the first square.
    first: Vec2,
    size: [usize; 2],
    floors: Places<Floor>,
    /// Along x and along y: what stands between a square and the next, from
    /// one height to another.
    walls: [Places<Vec2>; 2],
}

/// The line a triangle makes in the plane across axis `k` at `at`, as places
/// along the other level axis and up, the lower place first.
fn slice(p: &[Vec3; 3], k: usize, at: f32) -> Option<[Vec2; 2]> {
    let mut ends = [[0.0; 2]; 2];
    let mut found = 0;
    for i in 0..3 {
        let (a, b) = (p[i], p[(i + 1) % 3]);
        if (a[k] >= at) == (b[k] >= at) {
            continue;
        }
        let t = (at - a[k]) / (b[k] - a[k]);
        let place = |c: usize| a[c] + t * (b[c] - a[c]);
        ends[found] = [place(1 - k), place(2)];
        found += 1;
    }
    if found < 2 {
        return None;
    }
    if ends[0][0] > ends[1][0] {
        ends.swap(0, 1);
    }
    Some(ends)
}

impl Grid {
    /// `is_there` says which materials stop a player.
    fn new(mass: &Mass, is_there: &dyn Fn(u16) -> bool) -> Option<Grid> {
        let ([low, high], _) = mass.standing()?;
        let margin = (EDGE as f32 + 0.5) * CELL;
        // The middle of the first square.
        let first = [low[0] - margin, low[1] - margin];
        let size = [0, 1].map(|k| ((high[k] - low[k]) / CELL).ceil() as usize + 2 * EDGE + 1);
        if size.iter().any(|n| *n > WIDEST) {
            return None;
        }
        let count = size[0] * size[1];
        // By square: what lies over or under its middle, and what is floor.
        let mut over: Vec<(usize, (f32, bool))> = Vec::new();
        let mut walls: [Vec<(usize, Vec2)>; 2] = [Vec::new(), Vec::new()];
        for s in mass.skins.iter().filter(|s| is_there(s.material)) {
            let p = s.points();
            let is_floor = normalize(s.normal())[2] >= LEAN;
            for k in 0..2 {
                // Along k, one line of squares after the other.
                let o = 1 - k;
                let side = p.map(|p| (p[o] - first[o]) / CELL);
                let from = side.iter().copied().fold(f32::INFINITY, f32::min);
                let to = side.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                let lines = from.ceil().max(0.0) as usize..size[o].min(to.ceil().max(0.0) as usize);
                for line in lines {
                    let Some([a, b]) = slice(&p, o, first[o] + line as f32 * CELL) else {
                        continue;
                    };
                    let [x, y] = [a, b].map(|e| (e[0] - first[k]) / CELL);
                    let z = |at: f32| {
                        let t = (at - x) / (y - x);
                        a[1] + t.clamp(0.0, 1.0) * (b[1] - a[1])
                    };
                    let last = (y.floor().max(0.0) as usize).min(size[k] - 2);
                    for i in x.floor().max(0.0) as usize..=last {
                        let own = if y - x < 1e-4 {
                            [a[1], b[1]]
                        } else {
                            [z(x.max(i as f32)), z(y.min((i + 1) as f32))]
                        };
                        let span = [own[0].min(own[1]), own[0].max(own[1])];
                        walls[k].push((line * size[k] + i, span));
                    }
                    if k == 0 {
                        let end = size[0].min(y.ceil().max(0.0) as usize);
                        for i in x.ceil().max(0.0) as usize..end {
                            over.push((line * size[0] + i, (z(i as f32), is_floor)));
                        }
                    }
                }
            }
        }
        let mut over = Places::new(count, over);
        let mut floors: Vec<(usize, Floor)> = Vec::new();
        for at in 0..count {
            let range = over.range(at);
            let here = &mut over.all[range];
            here.sort_by(|a, b| a.0.total_cmp(&b.0));
            // The ground, and all that is above it.
            let mut last = f32::NEG_INFINITY;
            let own = here.iter().filter(|(z, floor)| *floor && *z > SAME);
            for z in [0.0].into_iter().chain(own.map(|(z, _)| *z)) {
                let is_over = |low: f32, high: f32| here.iter().any(|(o, _)| *o > low && *o < high);
                if z - last < SAME || is_over(z + SAME, z + STANDS) {
                    continue;
                }
                last = z;
                let floor = Floor {
                    cell: [at % size[0], at / size[0]],
                    z,
                    roofed: is_over(z + SAME, z + ROOF),
                    built: here.iter().any(|(o, floor)| *floor && (*o - z).abs() < SAME),
                };
                floors.push((at, floor));
            }
        }
        Some(Grid {
            first,
            size,
            floors: Places::new(count, floors),
            walls: walls.map(|w| Places::new(count, w)),
        })
    }

    /// Whether nothing stands between a square and the next along `k`,
    /// between two heights.
    fn is_clear(&self, k: usize, cell: [usize; 2], [low, high]: [f32; 2]) -> bool {
        let at = cell[1 - k] * self.size[k] + cell[k];
        let mut walls = self.walls[k].at(at).iter();
        walls.all(|[from, to]| *from >= high || *to <= low)
    }

    /// Whether a player comes through there: it is two squares wide.
    fn is_wide(&self, k: usize, cell: [usize; 2], body: [f32; 2]) -> bool {
        let o = 1 - k;
        let beside = |by: i32| {
            let place = cell[o].checked_add_signed(by as isize);
            place.filter(|x| *x < self.size[o]).is_some_and(|x| {
                let mut next = cell;
                next[o] = x;
                self.is_clear(k, next, body)
            })
        };
        self.is_clear(k, cell, body) && (beside(-1) || beside(1))
    }

    /// The floors a player goes on to from one.
    fn next(&self, from: usize, out: &mut Vec<usize>) {
        out.clear();
        let own = self.floors.all[from];
        for k in 0..2 {
            for up in [false, true] {
                let mut to = own.cell;
                if up && to[k] + 1 < self.size[k] {
                    to[k] += 1;
                } else if !up && to[k] > 0 {
                    to[k] -= 1;
                } else {
                    continue;
                }
                let between = if up { own.cell } else { to };
                for i in self.floors.range(to[1] * self.size[0] + to[0]) {
                    let there = self.floors.all[i].z;
                    let body = BODY.map(|b| own.z.max(there) + b);
                    if (there - own.z).abs() <= STEP && self.is_wide(k, between, body) {
                        out.push(i);
                    }
                }
            }
        }
    }

    /// Everything a player can walk to from the open ground outside, nearest
    /// first, and the floor each is walked to from.
    fn reach(&self) -> (Vec<usize>, Vec<usize>) {
        let mut from = vec![NONE; self.floors.all.len()];
        // Nothing of the building is over the outermost squares.
        let [wide, high] = self.size;
        let edge = (0..wide * high).filter(|at| {
            let (x, y) = (at % wide, at / wide);
            x == 0 || y == 0 || x + 1 == wide || y + 1 == high
        });
        let mut queue: VecDeque<usize> =
            edge.flat_map(|at| self.floors.range(at).take(1)).collect();
        queue.iter().for_each(|i| from[*i] = *i);
        let mut next = Vec::new();
        let mut order = Vec::new();
        while let Some(i) = queue.pop_front() {
            order.push(i);
            self.next(i, &mut next);
            for j in &next {
                if from[*j] == NONE {
                    from[*j] = i;
                    queue.push_back(*j);
                }
            }
        }
        (order, from)
    }

    /// The floors under a roof that lie well in, of those in `order`.
    fn deep(&self, order: &[usize]) -> Vec<usize> {
        const FAR: u32 = u32::MAX;
        // How far each is from the nearest that is open to the sky.
        let mut far = vec![FAR; self.floors.all.len()];
        let open = order.iter().filter(|i| !self.floors.all[**i].roofed);
        let mut queue: VecDeque<usize> = open.copied().collect();
        queue.iter().for_each(|i| far[*i] = 0);
        let mut next = Vec::new();
        while let Some(i) = queue.pop_front() {
            self.next(i, &mut next);
            for j in &next {
                if far[*j] == FAR {
                    far[*j] = far[i] + 1;
                    queue.push_back(*j);
                }
            }
        }
        let all = 0..far.len();
        all.filter(|i| far[*i] >= DEEP && far[*i] != FAR).collect()
    }

    fn place(&self, floor: usize) -> Vec3 {
        let Floor { cell, z, .. } = self.floors.all[floor];
        let [x, y] = [0, 1].map(|k| self.first[k] + cell[k] as f32 * CELL);
        [x, y, z]
    }

    fn way_in(&self) -> Option<WayIn> {
        let (order, from) = self.reach();
        // The last floor in the open on the way to each, and the first under
        // a roof.
        let mut entry: Vec<Option<(usize, usize)>> = vec![None; from.len()];
        for i in &order {
            let before = from[*i];
            let goes_in = self.floors.all[*i].roofed && before != *i;
            entry[*i] = entry[before].or(goes_in.then_some((before, *i)));
        }
        // How much of the inside each is the way to, and which way on.
        let mut ways: BTreeMap<usize, (usize, Vec2)> = BTreeMap::new();
        for (open, under) in self.deep(&order).into_iter().filter_map(|i| entry[i]) {
            let (a, b) = (self.place(open), self.place(under));
            let (count, on) = ways.entry(open).or_default();
            *count += 1;
            for k in 0..2 {
                on[k] += b[k] - a[k];
            }
        }
        // One doorway is many squares wide.
        let near = |a: usize, b: usize| {
            let (a, b) = (self.place(a), self.place(b));
            (0..2).all(|k| (a[k] - b[k]).abs() <= DOORWAY) && (a[2] - b[2]).abs() <= STEP
        };
        let of = |door: usize| {
            let own = ways.iter().filter(|(open, _)| near(door, **open));
            own.map(|(open, (count, on))| (self.place(*open), *count, *on))
                .collect::<Vec<_>>()
        };
        let much = |door: &usize| of(*door).iter().map(|(_, count, _)| *count).sum::<usize>();
        let own = of(ways.keys().rev().copied().max_by_key(much)?);
        let all = own.iter().map(|(_, count, _)| *count).sum::<usize>() as f32;
        let (mut middle, mut on) = ([0.0; 2], [0.0; 2]);
        for (place, count, way) in &own {
            for k in 0..2 {
                middle[k] += place[k] * *count as f32 / all;
                on[k] += way[k];
            }
        }
        let away = |p: Vec3, to: Vec2| (p[0] - to[0]).powi(2) + (p[1] - to[1]).powi(2);
        let doors = own.iter().map(|(place, _, _)| *place);
        let door = doors.min_by(|a, b| away(*a, middle).total_cmp(&away(*b, middle)))?;
        let long = on[0].hypot(on[1]);
        let to = if long > 1e-3 {
            on.map(|x| x / long)
        } else {
            [1.0, 0.0]
        };

        let mut at = order.iter().copied().find(|i| self.place(*i) == door)?;
        let mut path = vec![door];
        while from[at] != at {
            at = from[at];
            path.push(self.place(at));
        }
        path.reverse();
        // In the open, and out of the way.
        let open = order.iter().filter(|i| !self.floors.all[**i].roofed);
        let open = open.map(|i| self.place(*i));
        let open: Vec<Vec3> = open
            .filter(|p| (p[2] - door[2]).abs() <= 2.0 * STEP)
            .collect();
        let aside = [-1.0, 1.0].map(|side| {
            let to = [
                door[0] - ASIDE * (to[0] + side * to[1]),
                door[1] - ASIDE * (to[1] - side * to[0]),
            ];
            let places = open.iter().map(|p| (away(*p, to), *p));
            let nearest = places.min_by(|a, b| a.0.total_cmp(&b.0));
            nearest.unwrap_or((f32::INFINITY, door))
        });
        let [a, b] = aside;
        Some(WayIn {
            door,
            to,
            path,
            beside: if b.0 < a.0 { b.1 } else { a.1 },
        })
    }
}

/// Where a player goes into a building.
#[derive(Clone, Debug, PartialEq)]
pub struct WayIn {
    /// The last place in the open, before the roof.
    pub door: Vec3,
    /// The way on in, level and one long.
    pub to: Vec2,
    /// The way there from the open ground outside, a place every quarter of
    /// a unit; the last is the door.
    pub path: Vec<Vec3>,
    /// A place in the open by the door that leaves the way free.
    pub beside: Vec3,
}

/// Of some rooms, given as boxes, which a player walks into from the ground
/// outside. A box may be wider than the walls in it, so bare ground under the
/// open sky is no place in a room that has a floor or a roof anywhere. `None`
/// for a building too wide to be looked at.
pub fn reached(mass: &Mass, materials: &[Material], rooms: &[[Vec3; 2]]) -> Option<Vec<bool>> {
    let grid = Grid::new(mass, &stops(materials))?;
    let is_at = |floor: usize, room: &[Vec3; 2]| {
        let p = grid.place(floor);
        // A floor may lie a little under its room's.
        let is_high = p[2] >= room[0][2] - STEP && p[2] < room[1][2];
        is_high && (0..2).all(|k| p[k] > room[0][k] && p[k] < room[1][k])
    };
    let is_inside = |floor: usize| {
        let Floor { roofed, built, .. } = grid.floors.all[floor];
        roofed || built
    };
    let reached = grid.reach().0;
    let into = |room: &[Vec3; 2]| {
        let has_inside = (0..grid.floors.all.len()).any(|i| is_inside(i) && is_at(i, room));
        reached.iter().any(|i| (is_inside(*i) || !has_inside) && is_at(*i, room))
    };
    Some(rooms.iter().map(into).collect())
}

/// How many square units of floor under a building's roof, a unit or more in
/// from the open, a player can walk to from the ground outside. `is_there`
/// says which materials stop one.
pub(crate) fn inside(mass: &Mass, is_there: &dyn Fn(u16) -> bool) -> f32 {
    let deep = Grid::new(mass, is_there).map(|g| g.deep(&g.reach().0).len());
    deep.unwrap_or(0) as f32 * CELL * CELL
}

/// Its way in: of several, the one that is the nearest for most of what
/// there is inside.
pub(crate) fn way_in(mass: &Mass, is_there: &dyn Fn(u16) -> bool) -> Option<WayIn> {
    Grid::new(mass, is_there)?.way_in()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{hall, quad};

    fn of(mass: &Mass) -> f32 {
        inside(mass, &|_| true)
    }

    /// Upright, seen from -y.
    fn front(m: &mut Mass, [a, b]: Vec2, [c, d]: Vec2, y: f32) {
        quad(m, [[a, y, c], [b, y, c], [b, y, d], [a, y, d]]);
    }

    fn flat(m: &mut Mass, [a, b]: Vec2, [c, d]: Vec2, z: f32) {
        quad(m, [[a, c, z], [b, c, z], [b, d, z], [a, d, z]]);
    }

    /// A room 6 by 6 and 4 high with its floor at `sill`, and a doorway in
    /// its front over `x`, 2 high.
    fn room(x: Vec2, sill: f32) -> Mass {
        let mut m = Mass::default();
        let ([a, b], head) = (x, sill + 2.0);
        front(&mut m, [0.0, a], [0.0, 4.0], 0.0);
        front(&mut m, [b, 6.0], [0.0, 4.0], 0.0);
        front(&mut m, [a, b], [head, 4.0], 0.0);
        if sill > 0.0 {
            front(&mut m, [a, b], [0.0, sill], 0.0);
            flat(&mut m, [0.0, 6.0], [0.0, 6.0], sill);
        }
        front(&mut m, [0.0, 6.0], [0.0, 4.0], 6.0);
        for x in [0.0, 6.0] {
            quad(
                &mut m,
                [[x, 0.0, 0.0], [x, 6.0, 0.0], [x, 6.0, 4.0], [x, 0.0, 4.0]],
            );
        }
        flat(&mut m, [0.0, 6.0], [0.0, 6.0], 4.0);
        m
    }

    #[test]
    fn a_room_is_gone_into_by_a_doorway_on_the_ground() {
        let size = of(&room([2.0, 3.5], 0.0));
        assert!((28.0..=36.5).contains(&size), "{size}");
        assert_eq!(of(&hall(3)), 0.0);
        // Too narrow, and too low.
        assert_eq!(of(&room([2.0, 2.2], 0.0)), 0.0);
        let mut low = room([2.0, 3.5], 0.0);
        front(&mut low, [2.0, 3.5], [0.6, 2.0], 0.0);
        assert_eq!(of(&low), 0.0);
    }

    #[test]
    fn the_ground_beside_a_shut_room_is_not_in_it() {
        let stone = [Material::new("plain_stone", false)];
        // Wider than the walls all round.
        let wide = [[-0.6, -0.6, 0.0], [6.6, 6.6, 5.0]];
        let is_in = |m: &Mass| reached(m, &stone, &[wide]).unwrap()[0];
        let open = room([2.0, 3.5], 0.0);
        assert!(is_in(&open));
        let mut shut = open.clone();
        front(&mut shut, [2.0, 3.5], [0.0, 2.0], 0.0);
        assert!(!is_in(&shut));
        // Four walls with no floor and no roof: the ground is all there is.
        let mut yard = Mass::default();
        front(&mut yard, [0.0, 2.0], [0.0, 4.0], 0.0);
        front(&mut yard, [3.5, 6.0], [0.0, 4.0], 0.0);
        front(&mut yard, [0.0, 6.0], [0.0, 4.0], 6.0);
        for x in [0.0, 6.0] {
            quad(&mut yard, [[x, 0.0, 0.0], [x, 6.0, 0.0], [x, 6.0, 4.0], [x, 0.0, 4.0]]);
        }
        assert!(is_in(&yard));
    }

    #[test]
    fn the_way_in_is_through_the_doorway() {
        let way = way_in(&room([2.0, 3.5], 0.0), &|_| true).unwrap();
        let WayIn {
            door,
            to,
            path,
            beside,
        } = way;
        assert!((2.0..=3.5).contains(&door[0]), "{door:?}");
        assert!((-0.3..=0.0).contains(&door[1]), "{door:?}");
        assert!(to[1] > 0.95, "{to:?}");
        assert_eq!(path.last(), Some(&door));
        assert!(path[0][1] < -0.6, "{path:?}");
        assert!(
            path.iter().all(|p| p[1] <= door[1] && p[2] == 0.0),
            "{path:?}"
        );
        let aside = (beside[0] - door[0]).abs();
        assert!((0.6..=1.0).contains(&aside), "{beside:?}");
        assert!(beside[1] < door[1], "{beside:?}");
        assert_eq!(way_in(&hall(3), &|_| true), None);
    }

    #[test]
    fn a_doorway_up_high_needs_a_way_up() {
        let high = room([2.0, 3.5], 1.2);
        assert_eq!(of(&high), 0.0);
        let mut ramp = high.clone();
        quad(
            &mut ramp,
            [
                [2.0, -4.0, 0.0],
                [3.5, -4.0, 0.0],
                [3.5, 0.0, 1.2],
                [2.0, 0.0, 1.2],
            ],
        );
        assert!(of(&ramp) > 28.0, "{}", of(&ramp));
        let mut steps = high;
        for i in 0..4 {
            let y = -2.0 + 0.5 * i as f32;
            flat(&mut steps, [2.0, 3.5], [y, y + 0.5], 0.3 * (i + 1) as f32);
        }
        assert!(of(&steps) > 28.0, "{}", of(&steps));
    }

    #[test]
    fn a_hole_through_one_wall_and_a_niche_lead_nowhere() {
        // A fin 0.6 thick with an opening right through it.
        let mut fin = Mass::default();
        for y in [0.0, 0.6] {
            front(&mut fin, [0.0, 2.0], [0.0, 4.0], y);
            front(&mut fin, [3.5, 6.0], [0.0, 4.0], y);
            front(&mut fin, [2.0, 3.5], [2.0, 4.0], y);
        }
        flat(&mut fin, [0.0, 6.0], [0.0, 0.6], 4.0);
        flat(&mut fin, [2.0, 3.5], [0.0, 0.6], 2.0);
        for x in [2.0, 3.5] {
            quad(
                &mut fin,
                [[x, 0.0, 0.0], [x, 0.6, 0.0], [x, 0.6, 2.0], [x, 0.0, 2.0]],
            );
        }
        // Its two ends: without them one walks into the wall itself.
        for x in [0.0, 6.0] {
            quad(
                &mut fin,
                [[x, 0.0, 0.0], [x, 0.6, 0.0], [x, 0.6, 4.0], [x, 0.0, 4.0]],
            );
        }
        assert_eq!(of(&fin), 0.0);
        assert_eq!(of(&crate::fixtures::doored(3, 1)), 0.0);
    }

    /// A closed block 8 by 6 and 4 high with a niche 5 wide, 2 high and
    /// `deep` in its front. What stands `out` before it moves the squares.
    fn niched(deep: f32, out: f32) -> Mass {
        let mut m = Mass::default();
        front(&mut m, [0.0, 0.5], [0.0, 4.0], 0.0);
        front(&mut m, [5.5, 8.0], [0.0, 4.0], 0.0);
        front(&mut m, [0.5, 5.5], [2.0, 4.0], 0.0);
        front(&mut m, [0.5, 5.5], [0.0, 2.0], deep);
        front(&mut m, [0.0, 8.0], [0.0, 4.0], 6.0);
        front(&mut m, [7.0, 8.0], [0.0, 4.0], -out);
        for (x, y, z) in [
            (0.5, deep, 2.0),
            (5.5, deep, 2.0),
            (0.0, 6.0, 4.0),
            (8.0, 6.0, 4.0),
        ] {
            quad(&mut m, [[x, 0.0, 0.0], [x, y, 0.0], [x, y, z], [x, 0.0, z]]);
        }
        flat(&mut m, [0.5, 5.5], [0.0, deep], 2.0);
        flat(&mut m, [0.0, 8.0], [0.0, 6.0], 4.0);
        m
    }

    #[test]
    fn a_niche_leads_nowhere_however_the_squares_fall() {
        for out in [0.03, 0.08, 0.13, 0.18, 0.23] {
            for deep in [0.8, 0.95] {
                assert_eq!(of(&niched(deep, out)), 0.0, "{deep} {out}");
            }
            let porch = of(&niched(2.0, out));
            assert!((3.5..=5.5).contains(&porch), "{out}: {porch}");
        }
    }
}
