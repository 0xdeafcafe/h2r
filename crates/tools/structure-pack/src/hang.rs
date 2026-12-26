//! What of a structure holds together, and what only hangs on it by a line.
//!
//! A level's builder left sheets and strips past where anyone goes: the end
//! of a skyline, a fin that is seen edge on. They run along one straight edge
//! of a building and nothing else, and are no part of it as a thing to place.

use std::collections::{BTreeMap, BTreeSet};

use building_kit::{Face, Part};
use mesh_edit::closest_on_triangle;
use mesh_edit::math::{Vec3, add, cross, dot, length, lerp, normalize, scale, sub};

use crate::foot::through;
use crate::level::{EMPTY, Level, grow, points};
use crate::near::places;
use crate::plan::root;
use crate::rim::{Stretches, shared};
use crate::take::Taken;

/// Two faces of one flat side: their normals' cosine, and how far one's
/// corners lie off the other.
const LEVEL: f32 = 0.9995;
const OFF: f32 = 0.01;
/// A place on a flat side is this near it.
const ON: f32 = 0.01;
/// Edges this near one line are on it.
const LINE: f32 = 0.1;
/// Two things meet when one goes this far past the other's surface.
const REACH: f32 = 0.03;
/// Where they run along each other for less they only touch.
const TOUCH: f32 = 0.05;
/// What does not meet but is no further than this is held by what is near.
const BESIDE: f32 = 0.1;
/// Edges this close run along each other, as `rim` has it.
const ALONG: f32 = 0.004;

/// What nobody goes near and only a line holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hanging {
    /// Into the level's faces.
    pub faces: Vec<u32>,
    pub objects: Vec<u32>,
    /// A place on each flat side of it that is a room's.
    pub flats: Vec<Vec3>,
}

#[derive(Copy, Clone, PartialEq)]
enum Of {
    Ground,
    Object(u32),
    Room,
}

struct Tri {
    p: [Vec3; 3],
    /// On the side that shows.
    normal: Vec3,
    of: Of,
}

impl Tri {
    fn new(face: &Face, ground: bool) -> Option<Tri> {
        let p = points(face);
        let round = cross(sub(p[1], p[0]), sub(p[2], p[0]));
        if length(round) < 1e-7 {
            return None;
        }
        let shown = face.corners.iter().fold([0.0; 3], |n, c| add(n, c.normal));
        let round = normalize(round);
        Some(Tri {
            p,
            normal: if dot(round, shown) < 0.0 {
                scale(round, -1.0)
            } else {
                round
            },
            of: match face.part {
                _ if ground => Of::Ground,
                Part::Object(n) => Of::Object(n),
                Part::Room(_) => Of::Room,
            },
        })
    }

    fn area(&self) -> f32 {
        let p = self.p;
        0.5 * length(cross(sub(p[1], p[0]), sub(p[2], p[0])))
    }

    fn middle(&self) -> Vec3 {
        scale(add(add(self.p[0], self.p[1]), self.p[2]), 1.0 / 3.0)
    }

    fn level_with(&self, other: &Tri) -> bool {
        dot(self.normal, other.normal) > LEVEL
            && other
                .p
                .iter()
                .all(|p| dot(self.normal, sub(*p, self.p[0])).abs() < OFF)
    }

    fn bounds(&self, more: f32) -> [Vec3; 2] {
        let mut bounds = EMPTY;
        self.p.into_iter().for_each(|p| grow(&mut bounds, p));
        [bounds[0].map(|x| x - more), bounds[1].map(|x| x + more)]
    }
}

/// The room faces of every flat side one of `at` is on.
pub(crate) fn flat_sides(level: &Level, at: &[Vec3]) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    if at.is_empty() {
        return out;
    }
    let rooms: Vec<(u32, Tri)> = level
        .structure
        .faces
        .iter()
        .enumerate()
        .filter(|(_, f)| matches!(f.part, Part::Room(_)))
        .filter_map(|(i, f)| Some((i as u32, Tri::new(f, false)?)))
        .collect();
    for place in at {
        let seeds = rooms.iter().filter(|(_, t)| {
            let bounds = t.bounds(ON);
            (0..3).all(|k| place[k] >= bounds[0][k] && place[k] <= bounds[1][k])
                && length(sub(closest_on_triangle(*place, t.p).0, *place)) <= ON
        });
        for seed in seeds {
            if !out.insert(seed.0) {
                continue;
            }
            // All of its plane, then what of that hangs together with it.
            let mut plane: Vec<&(u32, Tri)> = rooms
                .iter()
                .filter(|(i, t)| {
                    !out.contains(i)
                        && dot(t.normal, seed.1.normal) > 0.99
                        && dot(seed.1.normal, sub(t.p[0], seed.1.p[0])).abs() < 0.5
                })
                .collect();
            let mut next = vec![seed];
            while let Some((_, of)) = next.pop() {
                plane.retain(|there| {
                    let joins = of.level_with(&there.1) && run_along(of.p, there.1.p);
                    if joins {
                        out.insert(there.0);
                        next.push(there);
                    }
                    !joins
                });
            }
        }
    }
    out
}

fn edges(p: [Vec3; 3]) -> [[Vec3; 2]; 3] {
    [[p[0], p[1]], [p[1], p[2]], [p[2], p[0]]]
}

fn run_along(a: [Vec3; 3], b: [Vec3; 3]) -> bool {
    let long = |e: &[Vec3; 2]| length(sub(e[1], e[0])) > 1e-4;
    let (a, b) = (edges(a), edges(b));
    a.iter()
        .filter(|e| long(e))
        .any(|e| b.iter().any(|f| shared(*e, *f, ALONG).is_some()))
}

/// A stretch where two parts meet.
struct Link {
    parts: [usize; 2],
    ends: [Vec3; 2],
}

/// Faces as the parts they make: flat sides, placed objects and the ground.
struct Web {
    /// By triangle: its part.
    part: Vec<usize>,
    count: usize,
    links: Vec<Link>,
}

impl Web {
    fn new(tris: &[Tri]) -> Web {
        let mut bounds = EMPTY;
        for p in tris.iter().flat_map(|t| t.p) {
            grow(&mut bounds, p);
        }
        let bounds = [bounds[0].map(|x| x - 0.1), bounds[1].map(|x| x + 0.1)];
        let mut stretches = Stretches::default();
        for (i, t) in tris.iter().enumerate() {
            for e in edges(t.p) {
                stretches.add(e, i as u32, &bounds);
            }
        }
        let mut met: Vec<([usize; 2], [Vec3; 2])> = Vec::new();
        let mut group: Vec<usize> = (0..tris.len()).collect();
        let join = |group: &mut [usize], a: usize, b: usize| {
            let (a, b) = (root(group, a), root(group, b));
            group[a.max(b)] = a.min(b);
        };
        for (i, t) in tris.iter().enumerate() {
            for e in edges(t.p) {
                let far = length(sub(e[1], e[0]));
                if far < 1e-4 {
                    continue;
                }
                for (span, j) in stretches.along(e, &bounds, i as u32) {
                    let j = j as usize;
                    if j < i {
                        continue;
                    }
                    if t.of == Of::Room && tris[j].of == Of::Room && t.level_with(&tris[j]) {
                        join(&mut group, i, j);
                    } else {
                        met.push(([i, j], span.map(|x| lerp(e[0], e[1], x / far))));
                    }
                }
            }
        }
        let mut firsts: BTreeMap<Option<u32>, usize> = BTreeMap::new();
        for (i, t) in tris.iter().enumerate() {
            let lot = match t.of {
                Of::Room => continue,
                Of::Object(n) => Some(n),
                Of::Ground => None,
            };
            let first = *firsts.entry(lot).or_insert(i);
            join(&mut group, first, i);
        }
        met.extend(crossings(tris, &mut group));

        let mut numbers: BTreeMap<usize, usize> = BTreeMap::new();
        let part: Vec<usize> = (0..tris.len())
            .map(|i| {
                let count = numbers.len();
                *numbers.entry(root(&mut group, i)).or_insert(count)
            })
            .collect();
        let links = met
            .into_iter()
            .map(|(pair, ends)| Link {
                parts: pair.map(|i| part[i]),
                ends,
            })
            .filter(|l| l.parts[0] != l.parts[1])
            .filter(|l| length(sub(l.ends[1], l.ends[0])) > TOUCH)
            .collect();
        Web {
            part,
            count: numbers.len(),
            links,
        }
    }
}

/// Where faces of two different parts go through each other or stop against
/// each other.
fn crossings(tris: &[Tri], group: &mut [usize]) -> Vec<([usize; 2], [Vec3; 2])> {
    let bounds: Vec<[Vec3; 2]> = tris.iter().map(|t| t.bounds(REACH)).collect();
    let mut order: Vec<usize> = (0..tris.len()).collect();
    order.sort_by(|a, b| bounds[*a][0][0].total_cmp(&bounds[*b][0][0]).then(a.cmp(b)));
    let mut out = Vec::new();
    // Those that begin before this one does and end after.
    let mut open: Vec<usize> = Vec::new();
    for i in order {
        open.retain(|j| bounds[*j][1][0] >= bounds[i][0][0]);
        for &j in &open {
            let apart = (1..3)
                .any(|k| bounds[i][0][k] > bounds[j][1][k] || bounds[i][1][k] < bounds[j][0][k]);
            if apart || root(group, i) == root(group, j) {
                continue;
            }
            let ends = through(wider(tris[i].p), tris[j].p)
                .or_else(|| through(wider(tris[j].p), tris[i].p));
            if let Some(ends) = ends {
                out.push(([i, j], ends));
            }
        }
        open.push(i);
    }
    out
}

/// A triangle with its corners a little further out.
fn wider(p: [Vec3; 3]) -> [Vec3; 3] {
    let middle = scale(add(add(p[0], p[1]), p[2]), 1.0 / 3.0);
    p.map(|c| add(c, scale(normalize(sub(c, middle)), REACH)))
}

/// Straight lines that stretches lie on.
#[derive(Default)]
struct Lines {
    /// A place on each, and its way.
    list: Vec<(Vec3, Vec3)>,
    /// By the way they run, to a tenth.
    ways: BTreeMap<[i32; 3], Vec<usize>>,
}

impl Lines {
    fn on(&mut self, [a, b]: [Vec3; 2]) -> usize {
        let mut way = normalize(sub(b, a));
        // Either way along is the same line.
        let turn = way.iter().copied().find(|x| x.abs() > 0.2);
        if turn.is_some_and(|x| x < 0.0) {
            way = scale(way, -1.0);
        }
        let cell = way.map(|x| (x * 10.0).round() as i32);
        let off = |(at, way): (Vec3, Vec3), p: Vec3| {
            let to = sub(p, at);
            length(sub(to, scale(way, dot(to, way))))
        };
        for n in 0..27 {
            let near = [
                cell[0] + n % 3 - 1,
                cell[1] + n / 3 % 3 - 1,
                cell[2] + n / 9 - 1,
            ];
            for &i in self.ways.get(&near).into_iter().flatten() {
                if off(self.list[i], a) <= LINE && off(self.list[i], b) <= LINE {
                    return i;
                }
            }
        }
        self.list.push((a, way));
        self.ways.entry(cell).or_default().push(self.list.len() - 1);
        self.list.len() - 1
    }
}

/// What of `faces`, one thing that stands, nobody comes within `reach` of and
/// one straight line holds, or nothing at all. `ground` is the level's ground
/// near it: what stands on that does not hang.
pub(crate) fn hanging(level: &Level, faces: &[u32], ground: &[u32], reach: f32) -> Vec<Hanging> {
    let all = &level.structure.faces;
    let mut from: Vec<u32> = Vec::with_capacity(faces.len());
    let mut tris: Vec<Tri> = Vec::with_capacity(faces.len() + ground.len());
    for (list, is_ground) in [(faces, false), (ground, true)] {
        for i in list {
            if let Some(tri) = Tri::new(&all[*i as usize], is_ground) {
                tris.push(tri);
                from.push(*i);
            }
        }
    }
    let web = Web::new(&tris);

    // How much of each part's area is out of anyone's reach.
    let mut shares = vec![[0.0f32; 2]; web.count];
    for (t, part) in tris.iter().zip(&web.part) {
        let at = places(t.p);
        let out = at.iter().filter(|p| {
            let near = |q: &Vec3| length(sub(*q, **p)) <= reach;
            !level.played.iter().any(near)
        });
        let area = t.area();
        shares[*part][0] += area * out.count() as f32 / at.len().max(1) as f32;
        shares[*part][1] += area;
    }
    let mut held: Vec<bool> = shares.iter().map(|[out, all]| 2.0 * out < *all).collect();
    if !held.contains(&true) {
        return Vec::new();
    }
    for (t, part) in tris.iter().zip(&web.part) {
        held[*part] |= t.of == Of::Ground;
    }

    // Parts and lines as one net: everything held is its first knot. What is
    // past a line that is the only way there hangs on that line.
    let mut knots = vec![0usize; web.count];
    let mut count = 1;
    for (part, knot) in knots.iter_mut().enumerate() {
        if !held[part] {
            *knot = count;
            count += 1;
        }
    }
    let first_line = count;
    let mut lines = Lines::default();
    let mut net: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); count];
    for link in &web.links {
        let [a, b] = link.parts.map(|p| knots[p]);
        if a == b {
            continue;
        }
        let line = first_line + lines.on(link.ends);
        if line >= net.len() {
            net.resize(line + 1, BTreeSet::new());
        }
        for knot in [a, b] {
            net[knot].insert(line);
            net[line].insert(knot);
        }
    }
    let hangs = beyond_a_line(&net, first_line);
    let mut loose: Vec<bool> = knots.iter().map(|k| *k != 0 && hangs[*k]).collect();
    if !loose.contains(&true) {
        return Vec::new();
    }

    // Those that hang together are one.
    let mut group: Vec<usize> = (0..web.count).collect();
    for link in &web.links {
        let [a, b] = link.parts;
        if loose[a] && loose[b] {
            let (a, b) = (root(&mut group, a), root(&mut group, b));
            group[a.max(b)] = a.min(b);
        }
    }
    // One that is close all along to something it does not quite meet is held.
    let kept = tris.iter().zip(&web.part).filter(|(_, p)| !loose[**p]);
    let kept: Vec<(&Tri, [Vec3; 2])> = kept.map(|(t, _)| (t, t.bounds(BESIDE))).collect();
    let is_beside = |p: &Vec3| {
        kept.iter().any(|(t, bounds)| {
            (0..3).all(|k| p[k] >= bounds[0][k] && p[k] <= bounds[1][k])
                && length(sub(closest_on_triangle(*p, t.p).0, *p)) <= BESIDE
        })
    };
    let mut beside: BTreeMap<usize, Vec<Vec3>> = BTreeMap::new();
    for (t, part) in tris.iter().zip(&web.part).filter(|(_, p)| loose[**p]) {
        let near = beside.entry(root(&mut group, *part)).or_default();
        near.extend(places(t.p).into_iter().chain(t.p).filter(is_beside));
    }
    for part in 0..web.count {
        let lot = root(&mut group, part);
        if beside
            .get(&lot)
            .is_some_and(|near| spread(near) > 2.0 * LINE)
        {
            loose[part] = false;
        }
    }

    let mut out: BTreeMap<usize, Hanging> = BTreeMap::new();
    let mut widest: BTreeMap<usize, (f32, Vec3)> = BTreeMap::new();
    for (i, part) in web.part.iter().enumerate() {
        if !loose[*part] {
            continue;
        }
        let lot = out.entry(root(&mut group, *part)).or_default();
        lot.faces.push(from[i]);
        match tris[i].of {
            Of::Object(n) => lot.objects.push(n),
            _ => {
                let best = widest.entry(*part).or_insert((0.0, [0.0; 3]));
                if tris[i].area() > best.0 {
                    *best = (tris[i].area(), tris[i].middle());
                }
            }
        }
    }
    for (part, (_, at)) in widest {
        if let Some(lot) = out.get_mut(&root(&mut group, part)) {
            lot.flats.push(at);
        }
    }
    let mut out: Vec<Hanging> = out.into_values().collect();
    for lot in &mut out {
        lot.objects.sort_unstable();
        lot.objects.dedup();
    }
    out
}

/// How far points spread to the side of the line they lie most along.
fn spread(points: &[Vec3]) -> f32 {
    let Some(first) = points.first() else {
        return 0.0;
    };
    let farthest = |from: Vec3| {
        let far = |p: &&Vec3| length(sub(**p, from));
        *points
            .iter()
            .max_by(|a, b| far(a).total_cmp(&far(b)))
            .unwrap_or(first)
    };
    let one = farthest(*first);
    let way = normalize(sub(farthest(one), one));
    let off = |p: &Vec3| {
        let to = sub(*p, one);
        length(sub(to, scale(way, dot(to, way))))
    };
    points.iter().map(off).fold(0.0, f32::max)
}

/// By knot: whether every way from the first to it goes through one same line,
/// a knot from `first_line` on, or there is none.
fn beyond_a_line(net: &[BTreeSet<usize>], first_line: usize) -> Vec<bool> {
    let n = net.len();
    let ways: Vec<Vec<usize>> = net.iter().map(|to| to.iter().copied().collect()).collect();
    // The order each is come to, the earliest it leads back to, and what it
    // was come to from.
    let mut order = vec![usize::MAX; n];
    let mut back = vec![usize::MAX; n];
    let mut from = vec![0; n];
    let mut hangs = vec![false; n];
    let mut seen = Vec::with_capacity(n);
    let mut path: Vec<(usize, usize)> = vec![(0, 0)];
    (order[0], back[0]) = (0, 0);
    seen.push(0);
    while let Some((at, tried)) = path.pop() {
        if let Some(&to) = ways[at].get(tried) {
            path.push((at, tried + 1));
            if order[to] == usize::MAX {
                (order[to], back[to]) = (seen.len(), seen.len());
                from[to] = at;
                seen.push(to);
                path.push((to, 0));
            } else if to != from[at] {
                back[at] = back[at].min(order[to]);
            }
        } else if at != 0 {
            let up = from[at];
            back[up] = back[up].min(back[at]);
            hangs[at] = up >= first_line && back[at] >= order[up];
        }
    }
    // What is past something that hangs does too.
    for at in seen {
        hangs[at] |= at != 0 && hangs[from[at]];
    }
    for at in 0..n {
        hangs[at] |= order[at] == usize::MAX;
    }
    hangs
}

/// How much of a structure's area holds together, as a share of it.
pub(crate) fn together(taken: &Taken) -> f32 {
    let tris: Vec<Tri> = taken
        .faces
        .iter()
        .filter_map(|f| Tri::new(&f.face, false))
        .collect();
    let web = Web::new(&tris);
    let mut group: Vec<usize> = (0..web.count).collect();
    for link in &web.links {
        let [a, b] = link.parts.map(|p| root(&mut group, p));
        group[a.max(b)] = a.min(b);
    }
    let mut areas: BTreeMap<usize, f32> = BTreeMap::new();
    let mut all = 0.0;
    for (t, part) in tris.iter().zip(&web.part) {
        *areas.entry(root(&mut group, *part)).or_default() += t.area();
        all += t.area();
    }
    areas.into_values().fold(0.0, f32::max) / f32::max(all, 1e-6)
}

/// Where a structure goes on downwards as next to nothing: the height its
/// body ends at, when less than `share` of the most it covers goes on below
/// that for `least` or more, past where anyone goes.
pub(crate) fn stem(level: &Level, faces: &[u32], share: f32, least: f32) -> Option<f32> {
    const STEP: f32 = 0.5;
    let lowest = level
        .played
        .iter()
        .map(|p| p[2])
        .fold(f32::INFINITY, f32::min);
    let mut bounds = EMPTY;
    for i in faces {
        let p = points(&level.structure.faces[*i as usize]);
        p.into_iter().for_each(|p| grow(&mut bounds, p));
    }
    if !lowest.is_finite() || bounds[0][2] > lowest - least {
        return None;
    }
    // The cells its faces cross at each height.
    let low = bounds[0][2];
    let count = ((bounds[1][2] - low) / STEP).floor() as usize + 1;
    let mut cells: Vec<BTreeSet<[i32; 2]>> = vec![BTreeSet::new(); count];
    for i in faces {
        let p = points(&level.structure.faces[*i as usize]);
        let heights = p.map(|p| (p[2] - low) / STEP);
        let first = heights.iter().copied().fold(f32::INFINITY, f32::min);
        let last = heights.iter().copied().fold(0.0, f32::max);
        for at in first.ceil() as usize..=(last.floor() as usize).min(count - 1) {
            let z = low + at as f32 * STEP;
            let crossed: Vec<Vec3> = edges(p)
                .into_iter()
                .filter(|[a, b]| (a[2] - z) * (b[2] - z) < 0.0)
                .map(|[a, b]| lerp(a, b, (z - a[2]) / (b[2] - a[2])))
                .collect();
            if let [a, b] = crossed[..] {
                let steps = length(sub(b, a)).ceil().max(1.0) as usize;
                for k in 0..=steps {
                    let p = lerp(a, b, k as f32 / steps as f32);
                    cells[at].insert([p[0].floor() as i32, p[1].floor() as i32]);
                }
            }
        }
    }
    let most = cells.iter().map(BTreeSet::len).max().unwrap_or(0) as f32;
    let body = cells.iter().position(|c| c.len() as f32 >= share * most)?;
    let ends = low + body.saturating_sub(1) as f32 * STEP;
    (ends - low >= least && ends < lowest).then_some(ends)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{GROUND, STONE, Sketch};

    fn faces(level: &Level, is: impl Fn(&Face) -> bool) -> Vec<u32> {
        let faces = level.structure.faces.iter().enumerate();
        faces
            .filter(|(_, f)| is(f))
            .map(|(i, _)| i as u32)
            .collect()
    }

    fn hung(mut level: Level, played: &[Vec3]) -> (Level, Vec<Hanging>) {
        level.played = played.to_vec();
        let mine = faces(&level, |f| f.material != GROUND);
        let ground = faces(&level, |f| f.material == GROUND);
        let out = hanging(&level, &mine, &ground, 6.0);
        (level, out)
    }

    /// A sheet that hangs from a line at height `z`, down to `low`.
    fn sheet(s: &mut Sketch, y: f32, z: f32, low: f32) {
        s.quad(
            [[2.0, y, low], [4.0, y, low], [4.0, y, z], [2.0, y, z]],
            STONE,
        );
    }

    #[test]
    fn a_sheet_on_one_line_hangs_and_the_building_does_not() {
        let mut s = Sketch::new();
        s.cuboid([0.0, 0.0, 0.0], [8.0, 6.0, 4.0], STONE);
        sheet(&mut s, 3.0, 0.0, -20.0);
        // A leg with four sides is held by more than a line.
        s.cuboid([5.0, 1.0, -20.0], [6.0, 2.0, 0.0], STONE);
        let (level, out) = hung(s.level(), &[[3.0, 3.0, 1.0]]);
        let [one] = out.as_slice() else {
            panic!("{out:?}")
        };
        assert_eq!(one.faces, [12, 13]);
        assert!(one.objects.is_empty());
        assert_eq!(one.flats.len(), 1);
        // The place names that side again, and only it.
        assert_eq!(flat_sides(&level, &one.flats), BTreeSet::from([12, 13]));
    }

    #[test]
    fn what_someone_reaches_or_stands_on_ground_stays() {
        let mut s = Sketch::new();
        s.cuboid([0.0, 0.0, 0.0], [8.0, 6.0, 4.0], STONE);
        sheet(&mut s, 3.0, 0.0, -20.0);
        let near = [[3.0, 3.0, 1.0], [3.0, 1.0, -8.0], [3.0, 1.0, -14.0]];
        assert!(hung(s.level(), &near).1.is_empty());
        s.ground([-20.0, -20.0], [20.0, 20.0], -19.0);
        assert!(hung(s.level(), &near[..1]).1.is_empty());
    }

    #[test]
    fn an_object_in_the_air_beside_nothing_hangs() {
        let mut s = Sketch::new();
        s.cuboid([0.0, 0.0, 0.0], [8.0, 6.0, 4.0], STONE);
        for (n, x) in [(5, 30.0), (6, 8.05)] {
            s.part = Part::Object(n);
            s.cuboid([x, 0.0, 0.0], [x + 9.0, 6.0, 4.0], STONE);
        }
        let (_, out) = hung(s.level(), &[[1.0, 3.0, 1.0]]);
        // The second is as good as against the wall.
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(
            (out[0].objects.as_slice(), out[0].faces.len()),
            (&[5][..], 12)
        );
        assert!(out[0].flats.is_empty());
    }

    #[test]
    fn a_long_thin_stem_ends_where_the_body_begins() {
        let mut s = Sketch::new();
        s.cuboid([0.0, 0.0, 0.0], [40.0, 30.0, 6.0], STONE);
        s.cuboid([10.0, 10.0, -60.0], [11.0, 11.0, 0.0], STONE);
        let mut level = s.level();
        let all = faces(&level, |_| true);
        assert_eq!(stem(&level, &all, 0.08, 8.0), None);
        level.played = vec![[4.0, 4.0, 6.0]];
        let ends = stem(&level, &all, 0.08, 8.0).unwrap();
        assert!((-0.5..=0.0).contains(&ends), "{ends}");
        let body = &all[..12];
        assert_eq!(stem(&level, body, 0.08, 8.0), None);
    }

    #[test]
    fn how_much_holds_together() {
        let taken = |s: Sketch| {
            let level = s.level();
            let recipe = crate::fixtures::recipe(vec![crate::Volume::Prism {
                prism: vec![[-9.0, -9.0], [60.0, -9.0], [60.0, 30.0], [-9.0, 30.0]],
                from: -9.0,
                to: 30.0,
            }]);
            crate::take(&level, &recipe, &crate::Words::default())
        };
        let mut s = Sketch::new();
        s.cuboid([0.0, 0.0, 0.0], [4.0, 4.0, 4.0], STONE);
        s.cuboid([4.0, 1.0, 0.0], [7.0, 3.0, 2.0], STONE);
        assert!((together(&taken(s)) - 1.0).abs() < 1e-5);
        let mut s = Sketch::new();
        s.cuboid([0.0, 0.0, 0.0], [4.0, 4.0, 4.0], STONE);
        s.cuboid([20.0, 0.0, 0.0], [24.0, 4.0, 4.0], STONE);
        assert!((together(&taken(s)) - 0.5).abs() < 1e-5);
    }
}
