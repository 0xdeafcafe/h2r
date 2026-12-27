//! Surfaces to modules (docs/tools/building-kit/building-pieces.md, "Modules"): the
//! flat patches of a level put together into what a builder calls one
//! thing.
//!
//! A patch is wide or narrow. Wide ones only join when they are the same
//! thing: a wall going on, a wall's back, the underside of a slab, the
//! sides of a pier. A narrow one is trim and joins whatever it shares the
//! most edge with. Straight walls are then cut at their doorways and where
//! a bay repeats, along edges the level already has.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::cut::{Cut, Sets, Settings, Soup};
use crate::geom::{self, EMPTY, Vec3, add, dot, length, normalize, scale, sub};
use crate::modules;
use crate::pieces;
use crate::profile::Doorways;
use crate::structure::{MaterialKind, Part, Structure};

/// The limits, in world units (about 3 m each).
///
/// A patch narrower than this, or smaller, is trim. The width is twice the
/// area over the rim: a long strip's own width, half a square's side.
pub(crate) const TRIM_WIDTH: f32 = 0.45;
pub(crate) const TRIM_AREA: f32 = 2.0;
/// The thickest wall, front to back.
const THICK: f32 = 2.0;
/// The thickest slab.
const SLAB: f32 = 1.5;
/// How far a wall may step back and still be one wall.
const SET_BACK: f32 = 1.0;
/// How far a floor may step and still be one floor.
const CURB: f32 = 0.35;
/// A wall's side shorter than this is its end; two longer ones meet at a
/// corner.
const END: f32 = 2.0;
/// The widest pier: something that shows three or four sides and stays
/// whole.
const PIER: f32 = 6.0;
/// A bay is at least this long, and what is narrower than the second goes
/// with the doorway beside it.
const BAY: f32 = 1.0;
const JAMB: f32 = 0.6;
/// What sticks out less than this is flat.
const RELIEF: f32 = 0.05;
/// How far behind a wall its back is looked for, to say why it has none.
const LOOK_BEHIND: f32 = 16.0;
/// The same place along a wall.
const SAME: f32 = 0.01;
/// Cosines: patches this near in direction are parallel, and faces this
/// near are one flat patch.
const PARALLEL: f32 = 0.97;
const FLAT: f32 = 0.985;

/// Whether a module is something with a body.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Solid {
    /// Its faces close on themselves.
    Closed,
    /// It shows a front and a back, or three sides.
    Thick,
    /// One side only: its back is part of another module.
    BackElsewhere,
    /// One side only: the nearest face behind is too far to be its back.
    BackTooFar,
    /// One side only: the level has nothing behind it.
    Shell,
}

impl Solid {
    pub const ALL: [Solid; 5] = [
        Solid::Closed,
        Solid::Thick,
        Solid::BackElsewhere,
        Solid::BackTooFar,
        Solid::Shell,
    ];

    pub fn has_body(self) -> bool {
        matches!(self, Solid::Closed | Solid::Thick)
    }

    pub fn name(self) -> &'static str {
        match self {
            Solid::Closed => "closed on itself",
            Solid::Thick => "a front and a back, or three sides",
            Solid::BackElsewhere => "its back is in another module",
            Solid::BackTooFar => "the face behind is over 2 units away",
            Solid::Shell => "the level has nothing behind it",
        }
    }
}

/// How the modules came about.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Grouping {
    /// Fronts joined to a back, and floors to an underside.
    pub backs: usize,
    /// Piers, buttresses and blocks kept whole.
    pub piers: usize,
    /// Cuts beside a doorway, and between repeats.
    pub door_cuts: usize,
    pub bay_cuts: usize,
    /// Strips joined at the end to what they touch most, and objects that
    /// are strips joined to what they lie on.
    pub strips: usize,
    /// Strips with nothing to join. They are in no module.
    pub lone: usize,
}

impl Grouping {
    pub(crate) fn add(&mut self, o: &Grouping) {
        self.backs += o.backs;
        self.piers += o.piers;
        self.door_cuts += o.door_cuts;
        self.bay_cuts += o.bay_cuts;
        self.strips += o.strips;
        self.lone += o.lone;
    }
}

/// Why a triangle is in no module.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Away {
    /// Rock and ground.
    Ground,
    /// Another builder's material, or a strip with nothing to join.
    LeftOut,
}

pub(crate) struct Group {
    /// Its triangles, in order.
    pub tris: Vec<u32>,
    /// The way its widest upright face looks, level; `None` when it has
    /// none.
    pub looks: Option<Vec3>,
    pub door: bool,
    pub pier: bool,
    pub solid: Solid,
}

pub(crate) struct Groups {
    /// Per triangle, its group or why it has none.
    pub owner: Vec<Result<u32, Away>>,
    pub groups: Vec<Group>,
    pub tally: Grouping,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Way {
    Upright,
    Up,
    Down,
}

/// A flat patch.
struct Patch {
    tris: Vec<u32>,
    way: Way,
    area: f32,
    normal: Vec3,
    /// The same, level; zero for a floor.
    looks: Vec3,
    /// Its middle.
    at: Vec3,
    bounds: [Vec3; 2],
    /// Too curved to have one normal.
    curved: bool,
    /// Wide enough to be something itself.
    wide: bool,
    /// A step or a ramp.
    climbs: bool,
    object: bool,
}

/// Two patches that share edges.
struct Link {
    pair: [u32; 2],
    length: f32,
    /// Of it, over a ridge, and between faces that run smoothly on.
    ridge: f32,
    smooth: f32,
}

/// Patches joined so far.
#[derive(Clone)]
struct Set {
    /// The wide patches that say what it is.
    main: Vec<u32>,
    pier: bool,
    area: f32,
    bounds: [Vec3; 2],
}

struct Joiner<'a> {
    soup: &'a Soup,
    patches: Vec<Patch>,
    sets: Sets,
    /// By a set's name.
    of: Vec<Set>,
}

/// The least and most of `tris` along `way`.
fn span(soup: &Soup, tris: &[u32], way: Vec3) -> [f32; 2] {
    tris.iter()
        .flat_map(|&t| soup.tris[t as usize].v)
        .map(|v| dot(soup.positions[v as usize], way))
        .fold([f32::INFINITY, f32::NEG_INFINITY], |[a, b], x| {
            [a.min(x), b.max(x)]
        })
}

fn wide(span: [f32; 2]) -> f32 {
    (span[1] - span[0]).max(0.0)
}

/// How much two stretches have in common.
fn common(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[1].min(b[1]) - a[0].max(b[0])).max(0.0)
}

fn level(n: Vec3) -> Vec3 {
    normalize([n[0], n[1], 0.0])
}

/// Level, to the right of `n` seen from above turned a quarter left.
fn along(n: Vec3) -> Vec3 {
    [-n[1], n[0], 0.0]
}

fn grown(b: &[Vec3; 2], by: f32) -> [Vec3; 2] {
    [b[0].map(|x| x - by), b[1].map(|x| x + by)]
}

fn holds(outer: &[Vec3; 2], inner: &[Vec3; 2], axes: std::ops::Range<usize>) -> bool {
    axes.into_iter()
        .all(|k| inner[0][k] >= outer[0][k] && inner[1][k] <= outer[1][k])
}

/// The flat patches of `inside`, each within one surface, and the patch of
/// each triangle.
fn patches(soup: &Soup, cut: &Cut, inside: &dyn Fn(u32) -> bool) -> (Vec<Patch>, Vec<u32>) {
    let n = soup.tris.len();
    let mut sets = Sets::new(n);
    let mut flights: BTreeMap<u32, u32> = BTreeMap::new();
    for t in (0..n as u32).filter(|&t| cut.step[t as usize] && inside(t)) {
        let first = *flights.entry(cut.owner[t as usize]).or_insert(t);
        sets.join(first, t);
    }
    for e in 0..soup.edges.len() as u32 {
        let on = soup.on(e);
        for (i, &a) in on.iter().enumerate() {
            for &b in &on[i + 1..] {
                let one = cut.owner[a as usize] == cut.owner[b as usize];
                let (f, g) = (&soup.tris[a as usize], &soup.tris[b as usize]);
                if one && inside(a) && inside(b) && dot(f.normal, g.normal) >= FLAT {
                    sets.join(a, b);
                }
            }
        }
    }
    let mut number: BTreeMap<u32, u32> = BTreeMap::new();
    let mut members: Vec<Vec<u32>> = Vec::new();
    let mut of = vec![u32::MAX; n];
    for t in (0..n as u32).filter(|&t| inside(t)) {
        let p = *number.entry(sets.of(t)).or_insert_with(|| {
            members.push(Vec::new());
            members.len() as u32 - 1
        });
        members[p as usize].push(t);
        of[t as usize] = p;
    }
    let made = members
        .into_iter()
        .enumerate()
        .map(|(p, tris)| patch(soup, cut, &of, p as u32, tris))
        .collect();
    (made, of)
}

fn patch(soup: &Soup, cut: &Cut, of: &[u32], me: u32, tris: Vec<u32>) -> Patch {
    let (mut area, mut sum, mut at) = (0.0, [0.0; 3], [0.0; 3]);
    let (mut rim, mut bounds) = (0.0, EMPTY);
    for &t in &tris {
        let tri = &soup.tris[t as usize];
        area += tri.area;
        sum = add(sum, scale(tri.normal, tri.area));
        for k in 0..3 {
            let p = soup.positions[tri.v[k] as usize];
            geom::grow(&mut bounds, p);
            at = add(at, scale(p, tri.area / 3.0));
            let on = soup.on(tri.edges[k]);
            if on.iter().filter(|&&o| of[o as usize] == me).count() == 1 {
                rim += soup.edges[tri.edges[k] as usize].length;
            }
        }
    }
    let normal = normalize(sum);
    let steps = cut.step[tris[0] as usize];
    let way = if steps || normal[2] > 0.5 {
        Way::Up
    } else if normal[2] < -0.5 {
        Way::Down
    } else {
        Way::Upright
    };
    Patch {
        way,
        area,
        normal,
        looks: if way == Way::Upright {
            level(normal)
        } else {
            [0.0; 3]
        },
        at: scale(at, 1.0 / area),
        bounds,
        curved: !steps && length(sum) < 0.97 * area,
        wide: steps || (area >= TRIM_AREA && 2.0 * area >= TRIM_WIDTH * rim),
        climbs: steps || (way == Way::Up && normal[2] <= 0.966),
        object: matches!(soup.tris[tris[0] as usize].part, Part::Object(_)),
        tris,
    }
}

/// Which patches share edges. Objects share none with anything.
fn links(soup: &Soup, of: &[u32], patches: &[Patch], s: &Settings) -> Vec<Link> {
    let mut all: BTreeMap<[u32; 2], [f32; 3]> = BTreeMap::new();
    for (e, edge) in soup.edges.iter().enumerate() {
        let on = soup.on(e as u32);
        for (i, &a) in on.iter().enumerate() {
            for &b in &on[i + 1..] {
                let (p, q) = (of[a as usize], of[b as usize]);
                if p == q || p == u32::MAX || q == u32::MAX {
                    continue;
                }
                if patches[p as usize].object != patches[q as usize].object {
                    continue;
                }
                let n = |t: u32| soup.tris[t as usize].normal;
                let sums = all.entry([p.min(q), p.max(q)]).or_insert([0.0; 3]);
                sums[0] += edge.length;
                if !soup.valley(a, b) {
                    sums[1] += edge.length;
                }
                if dot(n(a), n(b)) >= s.crease_cos {
                    sums[2] += edge.length;
                }
            }
        }
    }
    all.into_iter()
        .map(|(pair, [length, ridge, smooth])| Link {
            pair,
            length,
            ridge,
            smooth,
        })
        .collect()
}

impl Joiner<'_> {
    fn set(&mut self, patch: u32) -> u32 {
        self.sets.of(patch)
    }

    /// Joins two sets. What they are together is what `main` says, or both.
    fn join(&mut self, a: u32, b: u32, main: Option<u32>) -> u32 {
        let (a, b) = (self.set(a), self.set(b));
        if a == b {
            return a;
        }
        let main = match main {
            Some(host) => self.of[self.sets.of(host) as usize].main.clone(),
            None => [&self.of[a as usize].main[..], &self.of[b as usize].main].concat(),
        };
        let keep = self.sets.join(a, b);
        let gone = self.of[(a + b - keep) as usize].clone();
        let set = &mut self.of[keep as usize];
        set.main = main;
        set.pier |= gone.pier;
        set.area += gone.area;
        geom::grow(&mut set.bounds, gone.bounds[0]);
        geom::grow(&mut set.bounds, gone.bounds[1]);
        keep
    }

    /// How far `g` lies behind `f`, when the two look opposite ways with
    /// something between them.
    fn behind(&self, f: u32, g: u32) -> Option<f32> {
        let (f, g) = (&self.patches[f as usize], &self.patches[g as usize]);
        let (n, m) = match (f.way, g.way) {
            (Way::Upright, Way::Upright) => (f.looks, g.looks),
            (Way::Up, Way::Down) | (Way::Down, Way::Up) => (f.normal, g.normal),
            _ => return None,
        };
        let far = dot(sub(f.at, g.at), n);
        (dot(n, m) <= -PARALLEL && far > SAME && !f.curved && !g.curved).then_some(far)
    }

    fn thickest(&self, f: u32) -> f32 {
        match self.patches[f as usize].way {
            Way::Upright => THICK,
            Way::Up | Way::Down => SLAB,
        }
    }

    /// Whether two wide patches may be one thing.
    fn agree(&self, f: u32, g: u32) -> bool {
        if self.behind(f, g).is_some_and(|far| far <= self.thickest(f)) {
            return true;
        }
        let (f, g) = (&self.patches[f as usize], &self.patches[g as usize]);
        if f.way != g.way || f.curved || g.curved {
            return false;
        }
        let (n, m, step) = match f.way {
            Way::Upright => (f.looks, g.looks, SET_BACK),
            Way::Up => (f.normal, g.normal, CURB),
            Way::Down => (f.normal, g.normal, SET_BACK),
        };
        dot(n, m) >= PARALLEL && dot(sub(g.at, f.at), n).abs() <= step
    }

    fn may_join(&self, a: u32, b: u32) -> bool {
        let (a, b) = (&self.of[a as usize], &self.of[b as usize]);
        if a.main.is_empty() || b.main.is_empty() {
            return true;
        }
        !a.pier
            && !b.pier
            && a.main
                .iter()
                .all(|&f| b.main.iter().all(|&g| self.agree(f, g)))
    }

    /// How much of the smaller of two parallel patches lies over the other.
    fn over(&self, f: u32, g: u32) -> f32 {
        let (f, g) = (&self.patches[f as usize], &self.patches[g as usize]);
        let (a, b) = if f.way == Way::Upright {
            (along(f.looks), [0.0, 0.0, 1.0])
        } else {
            ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
        };
        let of = |p: &Patch| [a, b].map(|way| span(self.soup, &p.tris, way));
        let ([fa, fb], [ga, gb]) = (of(f), of(g));
        let least = (wide(fa) * wide(fb)).min(wide(ga) * wide(gb));
        common(fa, ga) * common(fb, gb) / least.max(1e-6)
    }

    /// Whether `guest`, one wide patch, is only a part of `host`: the top
    /// of a wall or a pier, a wall's end, the side of a flight.
    fn takes(&self, host: u32, guest: u32, link: &Link) -> bool {
        let (h, g) = (&self.of[host as usize], &self.of[guest as usize]);
        let [part] = g.main[..] else { return false };
        let Some(&first) = h.main.first() else {
            return false;
        };
        if g.pier {
            return false;
        }
        let p = &self.patches[part as usize];
        let ridge = link.ridge > 0.5 * link.length;
        let main = &self.patches[first as usize];
        if p.way != Way::Upright {
            if !ridge || main.way != Way::Upright {
                return false;
            }
            if h.pier {
                return holds(&grown(&h.bounds, 0.5), &g.bounds, 0..2);
            }
            let deep = wide(span(self.soup, &p.tris, main.looks));
            let height = h.bounds[1][2] - h.bounds[0][2];
            let u = along(main.looks);
            let long = h
                .main
                .iter()
                .map(|&m| wide(span(self.soup, &self.patches[m as usize].tris, u)))
                .fold(0.0, f32::max);
            return deep <= THICK.min(height) && wide(span(self.soup, &p.tris, u)) <= long + 1.0;
        }
        if h.main.iter().any(|&m| self.patches[m as usize].climbs) {
            let mut room = grown(&h.bounds, 0.6);
            // A flight's side may go down to the ground.
            room[0][2] = f32::NEG_INFINITY;
            return p.area <= h.area && holds(&room, &p.bounds, 0..3);
        }
        ridge
            && !h.pier
            && main.way == Way::Upright
            && wide(span(self.soup, &p.tris, along(p.looks))) < END
    }

    /// How much two patches belong together: how much of the shorter one's
    /// length they share, less for an unlikely pair.
    fn pull(&self, link: &Link) -> f32 {
        let [p, q] = link.pair.map(|p| &self.patches[p as usize]);
        let ridge = link.ridge > 0.5 * link.length;
        let kind = if link.smooth > 0.5 * link.length {
            1.0
        } else if p.way == q.way {
            0.9
        } else if p.way != Way::Upright && q.way != Way::Upright {
            0.3
        } else {
            // A wall and something level. Which of the two is trim?
            let (wall, flat) = if p.way == Way::Upright {
                (p, q)
            } else {
                (q, p)
            };
            match (wall.wide || !flat.wide, ridge) {
                // A cap, a ledge or a lintel, and a strip of floor.
                (true, true) => 0.9,
                (true, false) => 0.5,
                // The edge of a floor, and a plinth standing on one.
                (false, true) => 0.7,
                (false, false) => 0.3,
            }
        };
        let long = |p: &Patch| length(geom::extent(&p.bounds));
        kind * link.length / long(p).min(long(q)).max(1e-3)
    }

    /// The sets, each with its patches.
    fn all(&mut self) -> BTreeMap<u32, Vec<u32>> {
        let mut out: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for p in 0..self.patches.len() as u32 {
            out.entry(self.sets.of(p)).or_default().push(p);
        }
        out
    }

    fn tris(&self, patches: &[u32]) -> Vec<u32> {
        let mut out: Vec<u32> = patches
            .iter()
            .flat_map(|&p| self.patches[p as usize].tris.iter().copied())
            .collect();
        out.sort_unstable();
        out
    }
}

/// Area by the four sides, counter-clockwise from `looks`, then up and
/// down.
pub(crate) fn sides(soup: &Soup, tris: &[u32], looks: Vec3) -> [f32; 6] {
    let mut out = [0.0; 6];
    let u = along(looks);
    for &t in tris {
        let tri = &soup.tris[t as usize];
        let n = tri.normal;
        let side = if n[2] > 0.5 {
            4
        } else if n[2] < -0.5 {
            5
        } else {
            let (a, b) = (dot(n, looks), dot(n, u));
            match (a.abs() >= b.abs(), a > 0.0, b > 0.0) {
                (true, true, _) => 0,
                (true, false, _) => 2,
                (false, _, true) => 1,
                (false, _, false) => 3,
            }
        };
        out[side] += tri.area;
    }
    out
}

/// How many of the four sides show a tenth of the upright area or more.
pub(crate) fn shown(sides: &[f32; 6]) -> usize {
    let upright: f32 = sides[..4].iter().sum();
    sides[..4]
        .iter()
        .filter(|&&a| a > 0.0 && a >= 0.1 * upright)
        .count()
}

/// The way the widest upright patch among `tris` looks.
fn looks(joiner: &Joiner, of: &[u32], tris: &[u32]) -> Option<Vec3> {
    let mut areas: BTreeMap<u32, f32> = BTreeMap::new();
    for &t in tris {
        *areas.entry(of[t as usize]).or_insert(0.0) += joiner.soup.tris[t as usize].area;
    }
    areas
        .into_iter()
        .filter(|&(p, _)| {
            let p = &joiner.patches[p as usize];
            p.way == Way::Upright && length(p.looks) > 0.5
        })
        .reduce(|a, b| if b.1 > a.1 { b } else { a })
        .map(|(p, _)| joiner.patches[p as usize].looks)
}

/// The way a module's front looks, level: as `looks` has it, else the way
/// most of its rim runs, quarter turns apart being one way. The edge two
/// triangles share says how the level was cut up, not how it lies.
pub(crate) fn heading(soup: &Soup, tris: &[u32], looks: Option<Vec3>) -> Vec3 {
    if let Some(looks) = looks {
        return looks;
    }
    let mut sides: BTreeMap<u32, usize> = BTreeMap::new();
    for e in tris.iter().flat_map(|&t| soup.tris[t as usize].edges) {
        *sides.entry(e).or_insert(0) += 1;
    }
    let mut ways: Vec<([f32; 2], f32)> = Vec::new();
    for (&e, _) in sides.iter().filter(|&(_, &n)| n == 1) {
        let [a, b] = soup.edges[e as usize].ends;
        let d = sub(soup.positions[b as usize], soup.positions[a as usize]);
        let long = length([d[0], d[1], 0.0]);
        if long < 1e-3 {
            continue;
        }
        let way = pieces::first_quarter([d[0] / long, d[1] / long]);
        match ways.iter_mut().find(|w| modules::same_angle(w.0, way)) {
            Some(w) => w.1 += long,
            None => ways.push((way, long)),
        }
    }
    ways.into_iter()
        .reduce(|a, b| if b.1 > a.1 { b } else { a })
        .map_or([1.0, 0.0, 0.0], |([x, y], _)| [x, y, 0.0])
}

/// Its depth and width along the way it looks, and its height.
fn size(soup: &Soup, tris: &[u32], looks: Option<Vec3>) -> Vec3 {
    let way = heading(soup, tris, looks);
    [way, along(way), [0.0, 0.0, 1.0]].map(|w| wide(span(soup, tris, w)))
}

/// Long and thin: trim by itself.
fn is_strip(mut size: Vec3) -> bool {
    size.sort_by(f32::total_cmp);
    size[1] < 0.75
}

/// Whatever shows three or four sides over ridges, and is not too wide, is
/// a pier, a buttress or a block, whole.
fn piers(joiner: &mut Joiner, links: &[Link]) -> usize {
    let mut sets = Sets::new(joiner.patches.len());
    let upright = |j: &Joiner, p: u32| {
        let p = &j.patches[p as usize];
        p.way == Way::Upright && !p.object
    };
    for link in links {
        let [a, b] = link.pair;
        let turns = link.ridge.max(link.smooth) > 0.5 * link.length;
        if turns && upright(joiner, a) && upright(joiner, b) {
            sets.join(a, b);
        }
    }
    let mut groups: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for p in (0..joiner.patches.len() as u32).filter(|&p| upright(joiner, p)) {
        groups.entry(sets.of(p)).or_default().push(p);
    }
    let mut count = 0;
    for group in groups.values().filter(|g| g.len() >= 3) {
        let tris = joiner.tris(group);
        let widest = group
            .iter()
            .copied()
            .reduce(|a, b| {
                let area = |p: u32| joiner.patches[p as usize].area;
                if area(b) > area(a) { b } else { a }
            })
            .unwrap_or(group[0]);
        let looks = joiner.patches[widest as usize].looks;
        let sides = sides(joiner.soup, &tris, looks);
        let area: f32 = sides[..4].iter().sum();
        let [deep, across, high] = size(joiner.soup, &tris, Some(looks));
        let shows = |k: usize| sides[k] >= 0.1 * area;
        let whole = match (0..4).filter(|&k| shows(k)).count() {
            4 => deep.min(across) >= 0.25,
            // The side without an opposite says which way it stands out.
            3 if shows(0) && shows(2) => across >= SET_BACK,
            3 => deep >= SET_BACK,
            _ => false,
        };
        if whole && area >= TRIM_AREA && high >= 1.0 && deep.max(across) <= PIER {
            for &p in &group[1..] {
                joiner.join(group[0], p, None);
            }
            let set = joiner.sets.of(group[0]) as usize;
            joiner.of[set].pier = true;
            if joiner.of[set].main.is_empty() {
                joiner.of[set].main.push(widest);
            }
            count += 1;
        }
    }
    count
}

/// Joins fronts to the nearest back behind them, and floors to the
/// underside of their slab.
fn backs(joiner: &mut Joiner) -> usize {
    let wide: Vec<u32> = (0..joiner.patches.len() as u32)
        .filter(|&p| {
            let p = &joiner.patches[p as usize];
            p.wide && !p.object
        })
        .collect();
    let mut pairs: Vec<(f32, u32, u32)> = Vec::new();
    for (i, &f) in wide.iter().enumerate() {
        for &g in &wide[i + 1..] {
            let far = joiner.behind(f, g).filter(|&d| d <= joiner.thickest(f));
            let Some(far) = far else { continue };
            // A slab's two sides are the same piece of floor; a long wall
            // may have several backs.
            let enough = if joiner.patches[f as usize].way == Way::Upright {
                joiner.over(f, g) >= 0.4
            } else {
                let [a, b] = [f, g].map(|p| {
                    let e = geom::extent(&joiner.patches[p as usize].bounds);
                    e[0] * e[1]
                });
                joiner.over(f, g) >= 0.4 && a.min(b) >= 0.4 * a.max(b)
            };
            if enough {
                pairs.push((far, f, g));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let mut count = 0;
    for (_, f, g) in pairs {
        let (a, b) = (joiner.set(f), joiner.set(g));
        if a != b && joiner.may_join(a, b) {
            joiner.join(a, b, None);
            count += 1;
        }
    }
    count
}

/// The places along a straight wall where nothing runs across, and the
/// stretch each triangle is in.
struct Stretches {
    /// The two ends with the places between.
    marks: Vec<f32>,
    of: Vec<usize>,
}

fn stretches(soup: &Soup, tris: &[u32], u: Vec3, doors: &[[f32; 2]]) -> Stretches {
    let spans: Vec<[f32; 2]> = tris
        .iter()
        .map(|&t| span(soup, std::slice::from_ref(&t), u))
        .collect();
    let mut order: Vec<usize> = (0..tris.len()).collect();
    order.sort_by(|&a, &b| spans[a][0].total_cmp(&spans[b][0]).then(a.cmp(&b)));
    let mut marks = vec![spans[order[0]][0]];
    let mut reach = marks[0];
    for &i in &order {
        let [from, to] = spans[i];
        if from >= reach - SAME && to > reach + SAME && reach > marks[0] + SAME {
            marks.push(reach);
        }
        reach = reach.max(to);
    }
    marks.push(reach);
    let inner = &marks[1..marks.len() - 1];
    let of = tris
        .iter()
        .zip(&spans)
        .map(|(&t, &[from, to])| {
            let middle = 0.5 * (from + to);
            let door = doors
                .iter()
                .find(|d| middle > d[0] - 2.0 * SAME && middle < d[1] + 2.0 * SAME);
            // A face square to the wall belongs to what is behind it, and a
            // doorway's reveal to the doorway.
            let at = match door {
                _ if to - from >= 2.0 * SAME => middle,
                Some(d) => middle.clamp(d[0] + 2.0 * SAME, d[1] - 2.0 * SAME),
                None => middle - 2.0 * SAME * dot(soup.tris[t as usize].normal, u).signum(),
            };
            inner.partition_point(|&m| m <= at)
        })
        .collect();
    Stretches { marks, of }
}

/// What a stretch of wall looks like from its start.
#[derive(Copy, Clone, Debug)]
struct Look {
    wide: f32,
    area: f32,
    faces: usize,
    /// Out from the wall, and up.
    deep: [f32; 2],
    high: [f32; 2],
    /// The sum over its corners of how far along they are.
    lean: f32,
    /// The materials' numbers added up by area.
    paint: f32,
}

fn alike(a: &Look, b: &Look) -> bool {
    let near = |x: f32, y: f32, by: f32| (x - y).abs() <= by;
    a.faces == b.faces
        && near(a.wide, b.wide, 0.03)
        && near(a.area, b.area, 0.02 + 0.01 * a.area)
        && (0..2).all(|k| near(a.deep[k], b.deep[k], 0.03) && near(a.high[k], b.high[k], 0.03))
        && near(a.lean, b.lean, 0.03 * (3 * a.faces) as f32)
        && near(a.paint, b.paint, 0.02 + 0.01 * a.paint)
}

/// Where a straight wall is cut: the stretches a new bay starts at. The
/// second list says which bays are doorways.
fn bays(looks: &[Look], marks: &[f32], doors: &[[f32; 2]]) -> (Vec<usize>, Vec<bool>, [usize; 2]) {
    let n = looks.len();
    // Doorways first, each with its jambs.
    let mut is_door = vec![false; n];
    for &[from, to] in doors {
        let holds = |k: &usize| marks[k + 1] > from + SAME && marks[*k] < to - SAME;
        let (Some(mut a), Some(mut b)) = ((0..n).find(holds), (0..n).rev().find(holds)) else {
            continue;
        };
        while a > 0 && looks[a - 1].wide < JAMB {
            a -= 1;
        }
        while b + 1 < n && looks[b + 1].wide < JAMB {
            b += 1;
        }
        is_door[a..=b].fill(true);
    }
    let mut starts: BTreeSet<usize> = BTreeSet::from([0]);
    let mut from = 0;
    let mut repeats = BTreeSet::new();
    for run in is_door.chunk_by(|a, b| a == b) {
        let to = from + run.len();
        starts.insert(from);
        if !run[0] {
            repeats.extend(repeat(&looks[from..to]).into_iter().map(|k| from + k));
        }
        from = to;
    }
    let door_cuts = starts.len() - 1;
    repeats.retain(|k| *k > 0 && *k < n && starts.insert(*k));

    // Nothing narrower than a bay stands alone.
    let mut starts: Vec<usize> = starts.into_iter().collect();
    loop {
        let end = |i: usize| starts.get(i + 1).copied().unwrap_or(n);
        let long = |i: usize| marks[end(i)] - marks[starts[i]];
        let short = (0..starts.len())
            .filter(|&i| starts.len() > 1 && !is_door[starts[i]] && long(i) < BAY)
            .min_by(|&a, &b| long(a).total_cmp(&long(b)));
        let Some(i) = short else { break };
        let next_is_wall = i + 1 < starts.len() && !is_door[starts[i + 1]];
        let gone = if i == 0 || next_is_wall { i + 1 } else { i };
        let door = is_door[starts[gone - 1]] || is_door[starts[gone]];
        let (a, b) = (starts[gone - 1], end(gone));
        is_door[a..b].fill(door);
        starts.remove(gone);
    }
    let doors = starts.iter().map(|&s| is_door[s]).collect();
    let bay_cuts = starts.iter().filter(|&s| repeats.contains(s)).count();
    let cuts = starts.len() - 1;
    (starts, doors, [door_cuts.min(cuts - bay_cuts), bay_cuts])
}

/// The longest run of like groups of stretches: where each starts, and
/// where the last ends. Empty when nothing repeats, or what does is plain.
fn repeat(looks: &[Look]) -> Vec<usize> {
    let n = looks.len();
    let mut best: (f32, Vec<usize>) = (0.0, Vec::new());
    for period in 1..=n / 2 {
        let mut from = 0;
        while from + 2 * period <= n {
            let group = &looks[from..from + period];
            let long: f32 = group.iter().map(|l| l.wide).sum();
            let same = |k: usize| {
                let at = from + k * period;
                at + period <= n && group.iter().zip(&looks[at..]).all(|(a, b)| alike(a, b))
            };
            let times = (1..).take_while(|&k| same(k)).count() + 1;
            let deep = group
                .iter()
                .fold([f32::INFINITY, f32::NEG_INFINITY], |d, l| {
                    [d[0].min(l.deep[0]), d[1].max(l.deep[1])]
                });
            if times >= 2 && long >= BAY && wide(deep) >= RELIEF {
                let covers = long * times as f32;
                if covers > best.0 + SAME {
                    best = (covers, (0..=times).map(|k| from + k * period).collect());
                }
                from += (times - 1) * period;
            }
            from += 1;
        }
    }
    best.1
}

/// The doorways round which `tris` have faces, as stretches along `u`.
fn doors(soup: &Soup, doorways: &Doorways, tris: &[u32], u: Vec3) -> Vec<[f32; 2]> {
    let mut found: BTreeMap<usize, ([Vec3; 2], [f32; 2])> = BTreeMap::new();
    for e in tris.iter().flat_map(|&t| soup.tris[t as usize].edges) {
        let ends = soup.edges[e as usize]
            .ends
            .map(|v| soup.positions[v as usize]);
        let Some(door) = doorways.of(ends) else {
            continue;
        };
        let (bounds, long) = found
            .entry(door)
            .or_insert((EMPTY, [f32::INFINITY, f32::NEG_INFINITY]));
        for p in ends {
            geom::grow(bounds, p);
            let x = dot(p, u);
            *long = [long[0].min(x), long[1].max(x)];
        }
    }
    found
        .into_iter()
        // The jambs, not only the sill.
        .filter(|(door, (bounds, long))| {
            let high = geom::extent(bounds)[2] >= 0.6 * doorways.height(*door);
            high && wide(*long) > 8.0 * SAME
        })
        .map(|(_, (_, long))| long)
        .collect()
}

/// Whether a group has a front and a back, and why not.
fn solid(joiner: &Joiner, of: &[u32], tris: &[u32], pier: bool, looks: Option<Vec3>) -> Solid {
    let soup = joiner.soup;
    let inside: BTreeSet<u32> = tris.iter().copied().collect();
    let closed = inside.iter().all(|&t| {
        soup.tris[t as usize].edges.iter().all(|&e| {
            let on = soup.on(e);
            on.iter().filter(|&o| inside.contains(o)).count() >= 2
        })
    });
    if closed {
        return Solid::Closed;
    }
    let sides = sides(soup, tris, looks.unwrap_or([1.0, 0.0, 0.0]));
    let two = |a: f32, b: f32| a.min(b) >= 0.25 * a.max(b) && a.min(b) > 0.0;
    let whole: f32 = sides.iter().sum();
    let pairs = [(0, 2), (1, 3), (4, 5)];
    let thick = pairs
        .iter()
        .any(|&(a, b)| two(sides[a], sides[b]) && sides[a] + sides[b] >= 0.4 * whole);
    if pier || thick || shown(&sides) >= 3 {
        return Solid::Thick;
    }
    let mut areas: BTreeMap<u32, f32> = BTreeMap::new();
    for &t in tris {
        *areas.entry(of[t as usize]).or_insert(0.0) += soup.tris[t as usize].area;
    }
    let widest = areas
        .into_iter()
        .reduce(|a, b| if b.1 > a.1 { b } else { a })
        .map(|(p, _)| p);
    let Some(f) = widest else {
        return Solid::Shell;
    };
    let nearest = (0..joiner.patches.len() as u32)
        .filter(|&g| joiner.patches[g as usize].wide)
        .filter_map(|g| {
            let far = joiner.behind(f, g).filter(|&d| d <= LOOK_BEHIND)?;
            (joiner.over(f, g) >= 0.4).then_some(far)
        })
        .reduce(f32::min);
    match nearest {
        None => Solid::Shell,
        Some(far) if far <= joiner.thickest(f) => Solid::BackElsewhere,
        Some(_) => Solid::BackTooFar,
    }
}

/// Puts a level's surfaces together. `is_ours` says whether a material is
/// of the style.
pub(crate) fn group(
    structure: &Structure,
    soup: &Soup,
    cut: &Cut,
    doorways: &Doorways,
    is_ours: &dyn Fn(&str) -> bool,
    s: &Settings,
) -> Groups {
    let ours: Vec<bool> = structure
        .materials
        .iter()
        .map(|m| is_ours(&m.name))
        .collect();
    let mut owner: Vec<Result<u32, Away>> = soup
        .tris
        .iter()
        .map(|t| {
            if t.kind == MaterialKind::Natural {
                Err(Away::Ground)
            } else if ours[usize::from(t.material)] {
                Ok(0)
            } else {
                Err(Away::LeftOut)
            }
        })
        .collect();
    let (patches, of) = patches(soup, cut, &|t| owner[t as usize].is_ok());
    let links = links(soup, &of, &patches, s);
    let sets = patches
        .iter()
        .enumerate()
        .map(|(i, p)| Set {
            main: if p.wide { vec![i as u32] } else { Vec::new() },
            pier: false,
            area: p.area,
            bounds: p.bounds,
        })
        .collect();
    let mut joiner = Joiner {
        soup,
        sets: Sets::new(patches.len()),
        patches,
        of: sets,
    };
    let mut tally = Grouping::default();

    // An object is the artists' own module.
    let mut objects: BTreeMap<u32, u32> = BTreeMap::new();
    for p in 0..joiner.patches.len() as u32 {
        let tri = joiner.patches[p as usize].tris[0];
        if let Part::Object(o) = soup.tris[tri as usize].part {
            let first = *objects.entry(o).or_insert(p);
            joiner.join(first, p, None);
        }
    }
    tally.piers = piers(&mut joiner, &links);
    // A surface that goes on smoothly is one, round a curve too.
    for link in &links {
        let [a, b] = link.pair;
        let [p, q] = [a, b].map(|p| &joiner.patches[p as usize]);
        let goes_on = p.wide && q.wide && p.way == q.way && link.smooth > 0.5 * link.length;
        let room = |p: &Patch| soup.tris[p.tris[0] as usize].part;
        // A room's floor stops at its doorways, and where a ramp starts.
        let one_floor = room(p) == room(q) && p.climbs == q.climbs;
        if goes_on && (p.way == Way::Upright || one_floor) {
            let (a, b) = (joiner.set(a), joiner.set(b));
            if !joiner.of[a as usize].pier && !joiner.of[b as usize].pier {
                joiner.join(a, b, None);
            }
        }
    }
    tally.backs = backs(&mut joiner);

    let mut order: Vec<(f32, usize)> = links
        .iter()
        .enumerate()
        .map(|(i, l)| (joiner.pull(l), i))
        .collect();
    order.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    for (_, i) in order {
        let link = &links[i];
        let (a, b) = (joiner.set(link.pair[0]), joiner.set(link.pair[1]));
        if a == b {
            continue;
        }
        if joiner.may_join(a, b) {
            joiner.join(a, b, None);
        } else if joiner.takes(a, b, link) {
            joiner.join(a, b, Some(a));
        } else if joiner.takes(b, a, link) {
            joiner.join(a, b, Some(b));
        }
    }

    // No strip stands alone: it goes with what it touches most.
    let sets = joiner.all();
    let is_strip = |joiner: &Joiner, patches: &[u32]| {
        let tris = joiner.tris(patches);
        let lamp = |&t: &u32| soup.tris[t as usize].kind == MaterialKind::Light;
        let looks = looks(joiner, &of, &tris);
        let object = joiner.patches[patches[0] as usize].object;
        is_strip(size(soup, &tris, looks)) && !(object && tris.iter().any(lamp))
    };
    let mut strips: BTreeSet<u32> = sets
        .iter()
        .filter(|(_, patches)| is_strip(&joiner, patches))
        .map(|(&name, _)| name)
        .collect();
    let mut touches: BTreeMap<u32, BTreeMap<u32, f32>> = BTreeMap::new();
    for link in &links {
        let (a, b) = (joiner.set(link.pair[0]), joiner.set(link.pair[1]));
        if a != b {
            *touches.entry(a).or_default().entry(b).or_insert(0.0) += link.length;
            *touches.entry(b).or_default().entry(a).or_insert(0.0) += link.length;
        }
    }
    let mut queue: Vec<u32> = strips.iter().copied().collect();
    queue.sort_by(|&a, &b| {
        let area = |s: u32| joiner.of[s as usize].area;
        area(b).total_cmp(&area(a)).then(a.cmp(&b))
    });
    // Twice, for a strip that only touches another strip.
    for _ in 0..2 {
        for &strip in &queue {
            if !strips.contains(&strip) {
                continue;
            }
            let near = touches.get(&strip).and_then(|t| {
                t.iter()
                    .filter(|(other, _)| !strips.contains(*other))
                    .max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(a.0)))
            });
            let host = near.map(|(&other, _)| other).or_else(|| {
                // An object shares no edge: it goes with the smallest thing
                // round it.
                let set = &joiner.of[strip as usize];
                let middle = scale(add(set.bounds[0], set.bounds[1]), 0.5);
                let point = [middle, middle];
                sets.keys()
                    .copied()
                    .filter(|&o| o != strip && !strips.contains(&o))
                    .filter(|_| joiner.patches[strip as usize].object)
                    .filter(|&o| holds(&grown(&joiner.of[o as usize].bounds, 0.25), &point, 0..3))
                    .min_by(|&a, &b| {
                        let room = |o: u32| length(geom::extent(&joiner.of[o as usize].bounds));
                        room(a).total_cmp(&room(b)).then(a.cmp(&b))
                    })
            });
            if let Some(host) = host {
                joiner.join(strip, host, Some(host));
                strips.remove(&strip);
                tally.strips += 1;
            }
        }
    }
    tally.lone = strips.len();

    let mut found: Vec<(Vec<u32>, bool, bool)> = Vec::new();
    for (name, patches) in joiner.all() {
        let tris = joiner.tris(&patches);
        if strips.contains(&name) {
            for &t in &tris {
                owner[t as usize] = Err(Away::LeftOut);
            }
            continue;
        }
        let set = &joiner.of[name as usize];
        let (object, pier) = (joiner.patches[name as usize].object, set.pier);
        let main: Vec<&Patch> = set
            .main
            .iter()
            .map(|&p| &joiner.patches[p as usize])
            .collect();
        let front = main
            .iter()
            .copied()
            .reduce(|a, b| if b.area > a.area { b } else { a })
            .filter(|p| p.way == Way::Upright);
        let u = along(front.map_or([1.0, 0.0, 0.0], |p| p.looks));
        let doors = doors(soup, doorways, &tris, u);
        let straight = front.is_some_and(|f| {
            main.iter()
                .all(|p| p.way == Way::Upright && dot(p.looks, f.looks).abs() >= PARALLEL)
        });
        if object || pier || !straight {
            found.push((tris, !doors.is_empty(), pier));
            continue;
        }
        let run = stretches(soup, &tris, u, &doors);
        let count = run.marks.len() - 1;
        let mut parts: Vec<Vec<u32>> = vec![Vec::new(); count];
        for (&t, &k) in tris.iter().zip(&run.of) {
            parts[k].push(t);
        }
        let out = front.map_or([1.0, 0.0, 0.0], |p| p.looks);
        let looks: Vec<Look> = (0..count)
            .map(|k| look(soup, &parts[k], u, out, [run.marks[k], run.marks[k + 1]]))
            .collect();
        let (starts, is_door, cuts) = bays(&looks, &run.marks, &doors);
        tally.door_cuts += cuts[0];
        tally.bay_cuts += cuts[1];
        for (i, &from) in starts.iter().enumerate() {
            let to = starts.get(i + 1).copied().unwrap_or(count);
            let mut bay: Vec<u32> = parts[from..to].concat();
            bay.sort_unstable();
            if !bay.is_empty() {
                found.push((bay, is_door[i], false));
            }
        }
    }
    found.sort_by_key(|(tris, ..)| tris[0]);
    let groups: Vec<Group> = found
        .into_iter()
        .map(|(tris, door, pier)| {
            let looks = looks(&joiner, &of, &tris);
            Group {
                solid: solid(&joiner, &of, &tris, pier, looks),
                tris,
                looks,
                door,
                pier,
            }
        })
        .collect();
    for (g, group) in groups.iter().enumerate() {
        for &t in &group.tris {
            owner[t as usize] = Ok(g as u32);
        }
    }
    Groups {
        owner,
        groups,
        tally,
    }
}

fn look(soup: &Soup, tris: &[u32], u: Vec3, out: Vec3, [from, to]: [f32; 2]) -> Look {
    let of = |way: Vec3| {
        if tris.is_empty() {
            [0.0; 2]
        } else {
            span(soup, tris, way)
        }
    };
    let faces = || tris.iter().map(|&t| &soup.tris[t as usize]);
    Look {
        wide: to - from,
        area: faces().map(|t| t.area).sum(),
        faces: tris.len(),
        deep: of(out),
        high: of([0.0, 0.0, 1.0]),
        lean: faces()
            .flat_map(|t| t.v)
            .map(|v| dot(soup.positions[v as usize], u) - from)
            .sum(),
        paint: faces().map(|t| t.area * f32::from(t.material)).sum(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(wide: f32, deep: f32) -> Look {
        Look {
            wide,
            area: 3.0 * wide,
            faces: 2,
            deep: [0.0, deep],
            high: [0.0, 3.0],
            lean: 3.0 * wide,
            paint: 0.0,
        }
    }

    fn marks(looks: &[Look]) -> Vec<f32> {
        let mut at = 0.0;
        let mut out = vec![at];
        for l in looks {
            at += l.wide;
            out.push(at);
        }
        out
    }

    #[test]
    fn a_wall_is_cut_where_its_pilasters_repeat() {
        let bay = [plain(2.0, 0.0), plain(0.5, 0.3)];
        let looks = [bay, bay, bay].concat();
        assert_eq!(repeat(&looks), [0, 2, 4, 6]);
        let (starts, doors, cuts) = bays(&looks, &marks(&looks), &[]);
        assert_eq!((starts, cuts), (vec![0, 2, 4], [0, 2]));
        assert_eq!(doors, [false; 3]);
    }

    #[test]
    fn a_plain_wall_is_not_cut() {
        let looks = [plain(4.0, 0.0); 3];
        assert!(repeat(&looks).is_empty());
        assert_eq!(bays(&looks, &marks(&looks), &[]).0, [0]);
    }

    #[test]
    fn a_doorway_keeps_its_jambs_and_leaves_no_sliver() {
        // Wall, sliver, jamb, door, jamb, wall.
        let looks = [3.0, 0.7, 0.2, 1.5, 0.2, 4.0].map(|w| plain(w, 0.0));
        let (starts, doors, cuts) = bays(&looks, &marks(&looks), &[[3.9, 5.4]]);
        assert_eq!(starts, [0, 2, 5]);
        assert_eq!(doors, [false, true, false]);
        assert_eq!(cuts, [2, 0]);
        // Beside the wall's end there is only the sliver: it goes with the
        // door.
        let looks = [0.7, 1.5, 4.0].map(|w| plain(w, 0.0));
        let (starts, doors, _) = bays(&looks, &marks(&looks), &[[0.7, 2.2]]);
        assert_eq!((starts, doors), (vec![0, 2], vec![true, false]));
    }

    #[test]
    fn a_strip_is_thin_two_ways() {
        assert!(is_strip([0.1, 8.0, 0.3]) && !is_strip([0.1, 8.0, 3.0]));
    }
}
