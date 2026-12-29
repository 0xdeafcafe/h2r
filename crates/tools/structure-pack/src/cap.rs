//! Closing a cut across solid parts (docs/apps/studio/structure-pack.md,
//! "Holes").
//!
//! A flat cut through a building shows the inside of its walls. The open
//! edges on that flat side are the outline of what was solid there, with
//! every corridor and room an outline inside it. What lies between them is
//! covered with a flat side of the same level, cut to that shape and laid
//! again beside itself where it is too small. A corridor stays open.
//!
//! A hole beside something left behind is covered the same way when it lies
//! in one plane.

use std::collections::{BTreeMap, BTreeSet};

use building_kit::{Corner, Face};
use mesh_edit::math::{Vec2, Vec3, add, cross, dot, length, normalize, scale, sub};

use crate::close::{Hole, Patch, PatchFace, Unclosed, Was};
use crate::foot::Foot;
use crate::hang::flat_sides;
use crate::joint::{self, Joint};
use crate::level::{EMPTY, Level, grow, points};
use crate::matter::{Matter, Words, matter};
use crate::recipe::{Close, Recipe};
use crate::rim::{Across, OpenEdge, Weld};
use crate::settle::Settled;
use crate::take::Taken;
use crate::volume::{Convex, Node, Side, area, whole};

pub mod plinth;
pub mod shut;

/// Ends this close are one corner.
const WELD: f32 = 0.02;
/// How far from a flat side of the cut an edge on it may lie.
const ON: f32 = 0.02;
/// An outline may be this far from closing where nothing says why.
const GAP: f32 = 0.5;
/// One may be this far from closing when a straight line in the side of the
/// cut closes it and crosses no other, no longer than this share of what is
/// there of it.
const RUN: f32 = 4.0;
const ROUND: f32 = 0.9;
/// How near the ground line a corner is the ground's.
const FOOT: f32 = 0.1;
/// How far off its plane a face of a flat side may be.
const OFF: f32 = 0.05;
/// Twice the least a hole in one plane goes round, in square units.
const LID: f32 = 1e-3;
/// Anything thinner is not covered.
const THIN: f32 = 1e-3;
/// The least a flat side measures to be used, each way.
const LEAST: f32 = 0.25;
/// How much of its rectangle a flat side fills.
const FULL: f32 = 0.995;
/// Rectangles tried of one flat side.
const TRIED: usize = 8;
/// How often a flat side is laid in one section.
const LAID: usize = 400;
/// How far from a section the place that names it may be.
const NAMED: f32 = 1.5;
/// A passage through a section is a joint from this area.
const PASSAGE: f32 = 0.3;
/// An outline that does not close may be a way through when it is this large
/// both ways: what is solid round it is not covered.
const WAY: f32 = 0.5;

/// A flat side of the cut, with its own two axes. Seen from outside, `v` is
/// up and `u` to the right.
#[derive(Copy, Clone, Debug)]
struct Plane {
    n: Vec3,
    far: f32,
    u: Vec3,
    v: Vec3,
}

impl Plane {
    fn new(n: Vec3, far: f32) -> Plane {
        let upright = n[2].abs() < 0.5;
        let u = if upright {
            normalize(cross([0.0, 0.0, 1.0], n))
        } else {
            [1.0, 0.0, 0.0]
        };
        let v = cross(n, u);
        Plane { n, far, u, v }
    }

    fn off(&self, p: Vec3) -> f32 {
        dot(self.n, p) - self.far
    }

    fn flat(&self, p: Vec3) -> Vec2 {
        [dot(self.u, p), dot(self.v, p)]
    }

    fn back(&self, [x, y]: Vec2) -> Vec3 {
        add(
            add(scale(self.u, x), scale(self.v, y)),
            scale(self.n, self.far),
        )
    }

    fn upright(&self) -> bool {
        self.n[2].abs() < 0.5
    }
}

/// A line of a section's outline, with what is solid on its left.
#[derive(Copy, Clone, Debug, PartialEq)]
struct Line {
    ends: [usize; 2],
    /// The open edge it is; none for one that closes an outline.
    edge: Option<u32>,
}

/// A part of a section with level foot and top.
#[derive(Copy, Clone, Debug, PartialEq)]
struct Slab {
    v: [f32; 2],
    /// At the foot and at the top.
    left: [f32; 2],
    right: [f32; 2],
    lines: [usize; 2],
}

/// The section a flat side of the cut makes.
struct Section {
    plane: Plane,
    nodes: Vec<Vec2>,
    lines: Vec<Line>,
    /// The solid parts, and which lot each is of.
    slabs: Vec<(Slab, usize)>,
    /// By line: the lot it goes round.
    lots: Vec<usize>,
    /// The open edges in it that go round no lot, and why.
    open: Vec<(u32, Unclosed)>,
}

/// Closes the solid parts of the sections that are still holes, and those
/// the recipe names, then the holes that lie in one plane.
pub(crate) fn cap(
    level: &Level,
    recipe: &Recipe,
    taken: &Taken,
    words: &Words,
    settled: &mut Settled,
) {
    let materials = &level.structure.materials;
    let matters: Vec<Matter> = materials.iter().map(|m| matter(m, words)).collect();
    let sheets = Sheets {
        level,
        matters: &matters,
    };
    sections(level, recipe, taken, &sheets, settled);
    let Settled {
        edges,
        foot,
        closed,
        ..
    } = settled;
    for (hole, why) in std::mem::take(&mut closed.left) {
        match lid(&hole, taken, edges, foot, &sheets) {
            Some(faces) => {
                let patch = Patch { piece: None, faces };
                closed.closed.push((hole, vec![patch]));
            }
            None => closed.left.push((hole, why)),
        }
    }
}

/// What covers a hole in one plane where something was left behind.
fn lid(
    hole: &Hole,
    taken: &Taken,
    edges: &[OpenEdge],
    foot: &Foot,
    sheets: &Sheets,
) -> Option<Vec<PatchFace>> {
    if hole.was.iter().any(|w| matches!(w, Was::Cut(_))) {
        return None;
    }
    let round: Vec<&OpenEdge> = hole.edges.iter().map(|e| &edges[*e as usize]).collect();
    let section = Section::new(flat(&round)?, &hole.edges, edges, &[], foot);
    let has_slab = |lot: &usize| section.slabs.iter().any(|(_, l)| l == lot);
    if !section.open.is_empty() || section.lots.is_empty() || !section.lots.iter().all(has_slab) {
        return None;
    }
    let lots: BTreeSet<usize> = section.lots.iter().copied().collect();
    let most = sheets.most(taken, edges, &hole.edges);
    let covers = lots
        .iter()
        .map(|lot| section.cover(*lot, sheets, most, None));
    Some(covers.collect::<Option<Vec<_>>>()?.concat())
}

/// The upright or level plane that open edges go round something in, with
/// its front on the side that is outside.
fn flat(round: &[&OpenEdge]) -> Option<Plane> {
    let ends = || round.iter().flat_map(|e| e.ends);
    let middle = scale(ends().fold([0.0; 3], add), 0.5 / round.len() as f32);
    let twice = |e: &&OpenEdge| cross(sub(e.ends[0], middle), sub(e.ends[1], middle));
    let mut n = round.iter().map(twice).fold([0.0; 3], add);
    if length(n) < LID {
        return None;
    }
    n = normalize(n);
    if n[2].abs() < 0.02 {
        n[2] = 0.0;
    } else if n[2].abs() > 0.9998 {
        n = [0.0, 0.0, 1.0];
    } else {
        return None;
    }
    n = normalize(n);
    let out = |e: &&OpenEdge| e.length() * (dot(n, e.facing) + dot(n, e.normal));
    if round.iter().map(out).sum::<f32>() < 0.0 {
        n = scale(n, -1.0);
    }
    let plane = Plane::new(n, dot(n, middle));
    ends().all(|p| plane.off(p).abs() <= ON).then_some(plane)
}

/// The sections the flat sides of the cut make.
fn sections(level: &Level, recipe: &Recipe, taken: &Taken, sheets: &Sheets, settled: &mut Settled) {
    let Settled {
        edges,
        foot,
        closed,
        joints,
        ..
    } = settled;
    let edges: &[OpenEdge] = edges;
    let shapes: Vec<Vec<(Vec3, f32)>> = [&recipe.cut, &recipe.leave.volumes]
        .into_iter()
        .flat_map(|list| {
            list.iter()
                .map(|v| Convex::new(v).map_or(Vec::new(), |c| c.sides))
        })
        .collect();
    let sides = |side: Side| -> Option<(Vec3, f32)> {
        let first = if side.leave { recipe.cut.len() } else { 0 };
        let shape = shapes.get(first + usize::from(side.volume))?;
        let (n, far) = *shape.get(usize::from(side.plane))?;
        // Out of what is left behind is into the structure.
        Some(if side.leave {
            (scale(n, -1.0), -far)
        } else {
            (n, far)
        })
    };
    // The flat sides, those of two volumes that lie in one plane together.
    let mut planes: Vec<(Plane, Vec<u32>)> = Vec::new();
    for (i, e) in edges.iter().enumerate() {
        let Across::Cut(side) = e.across else {
            continue;
        };
        let Some((n, far)) = sides(side) else {
            continue;
        };
        let same = |p: &Plane| dot(p.n, n) > 0.9999 && (p.far - far).abs() < ON;
        match planes.iter_mut().find(|(p, _)| same(p)) {
            Some((_, on)) => on.push(i as u32),
            None => planes.push((Plane::new(n, far), vec![i as u32])),
        }
    }
    if planes.is_empty() {
        return;
    }
    // A half has no end but its line and its heights.
    let mut borders: Vec<(Vec3, f32)> = shapes.concat();
    borders.retain(|(_, far)| far.is_finite());
    let sections: Vec<Section> = planes
        .into_iter()
        .map(|(plane, on)| Section::new(plane, &on, edges, &borders, foot))
        .collect();
    let open = sections.iter().flat_map(|s| &s.open);
    let mut why: BTreeMap<u32, Unclosed> = open.cloned().collect();

    let left: BTreeSet<u32> = closed
        .left
        .iter()
        .flat_map(|(hole, _)| hole.edges.iter().copied())
        .collect();
    // The lots to close, each with the flat side the recipe names for it.
    let mut wanted: BTreeMap<(usize, usize), Option<Vec3>> = BTreeMap::new();
    for (s, section) in sections.iter().enumerate() {
        for (line, lot) in section.lines.iter().zip(&section.lots) {
            if recipe.capped || line.edge.is_some_and(|e| left.contains(&e)) {
                wanted.entry((s, *lot)).or_insert(None);
            }
        }
    }
    for Close { at, with } in &recipe.close {
        let near = sections.iter().enumerate().flat_map(|(s, section)| {
            let lots = section.slabs.iter();
            lots.map(move |(slab, lot)| (section.away(slab, *at), (s, *lot)))
        });
        let near = near.min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((far, key)) = near
            && far <= NAMED
        {
            wanted.insert(key, *with);
        }
    }
    let mut covered: BTreeSet<u32> = BTreeSet::new();
    for ((s, lot), with) in wanted {
        let section = &sections[s];
        let round = section.round(lot);
        if round.is_empty() {
            continue;
        }
        let most = sheets.most(taken, edges, &round);
        let Some(faces) = section.cover(lot, sheets, most, with) else {
            why.extend(round.into_iter().map(|e| (e, Unclosed::NothingFlat)));
            continue;
        };
        covered.extend(&round);
        joints.extend(section.passages(lot, edges));
        let patch = Patch { piece: None, faces };
        closed
            .closed
            .push((Hole::of(level, edges, round), vec![patch]));
    }
    closed.left = std::mem::take(&mut closed.left)
        .into_iter()
        .filter_map(|(hole, had)| {
            // Why a side of the cut stayed open says more than why no piece
            // fits.
            let why = hole.edges.iter().find_map(|e| why.get(e)).cloned();
            let why = why.unwrap_or(had);
            if hole.edges.iter().all(|e| !covered.contains(e)) {
                return Some((hole, why));
            }
            let open: Vec<u32> = hole
                .edges
                .into_iter()
                .filter(|e| !covered.contains(e))
                .collect();
            let rest = Hole::of(level, edges, open);
            (rest.length > WELD).then_some((rest, why))
        })
        .collect();
    if covered.is_empty() {
        return;
    }
    // A joint that was closed is one no more, but for the passages in it.
    let bits = |e: &[Vec3; 2]| e.map(|p| p.map(f32::to_bits));
    let gone: BTreeSet<_> = covered
        .iter()
        .map(|e| bits(&edges[*e as usize].ends))
        .collect();
    // The new ones have no name yet.
    joints.retain(|j| j.name.is_empty() || !j.edges.iter().any(|e| gone.contains(&bits(e))));
    joint::name(joints);
}

impl Section {
    /// Nothing but its plane.
    fn bare(plane: Plane) -> Section {
        Section {
            plane,
            nodes: Vec::new(),
            lines: Vec::new(),
            slabs: Vec::new(),
            lots: Vec::new(),
            open: Vec::new(),
        }
    }

    /// An outline that does not close is left out, and so is what is solid
    /// round it where it may be a way through.
    fn new(
        plane: Plane,
        on: &[u32],
        edges: &[OpenEdge],
        borders: &[(Vec3, f32)],
        foot: &Foot,
    ) -> Section {
        let (nodes, mut lines) = outlines(&plane, on, edges);
        let broken = closing(&plane, &nodes, &mut lines, borders, foot);
        let (slabs, tangled) = filled(&nodes, &lines);
        let lots = lots(nodes.len(), &lines, &slabs);
        let mut slabs: Vec<(Slab, usize)> =
            slabs.into_iter().map(|s| (s, lots[s.lines[0]])).collect();

        let mut open: Vec<(u32, Unclosed)> = Vec::new();
        for (outline, far) in broken {
            let of = outline.iter().filter_map(|l| l.edge);
            open.extend(of.map(|e| (e, Unclosed::Ends(far))));
            let round = around(&nodes, outline.iter());
            if (0..2).any(|k| round[1][k] - round[0][k] < WAY) {
                continue;
            }
            let middles = outline.iter().map(|l| {
                let [a, b] = l.ends.map(|n| nodes[n]);
                [0, 1].map(|k| 0.5 * (a[k] + b[k]))
            });
            let middles: Vec<Vec2> = middles.collect();
            let is_round = |(slab, _): &&(Slab, usize)| middles.iter().any(|p| slab.has(*p));
            let shut: BTreeSet<usize> = slabs.iter().filter(is_round).map(|(_, l)| *l).collect();
            slabs.retain(|(_, lot)| !shut.contains(lot));
            let of = lines.iter().zip(&lots).filter(|(_, l)| shut.contains(l));
            let of = of.filter_map(|(line, _)| line.edge);
            open.extend(of.map(|e| (e, Unclosed::Ends(far))));
        }
        let tangled = tangled.into_iter().filter_map(|i| lines[i].edge);
        open.extend(tangled.map(|e| (e, Unclosed::Tangled)));
        Section {
            plane,
            nodes,
            lines,
            slabs,
            lots,
            open,
        }
    }

    /// The open edges round a lot.
    fn round(&self, lot: usize) -> Vec<u32> {
        if !self.slabs.iter().any(|(_, l)| *l == lot) {
            return Vec::new();
        }
        let of = self
            .lines
            .iter()
            .zip(&self.lots)
            .filter(|(_, l)| **l == lot);
        let mut out: Vec<u32> = of.filter_map(|(line, _)| line.edge).collect();
        out.sort_unstable();
        out
    }

    /// How far `p` is from a part of it.
    fn away(&self, slab: &Slab, p: Vec3) -> f32 {
        let [x, y] = self.plane.flat(p);
        let out = |x: f32, low: f32, high: f32| (low - x).max(x - high).max(0.0);
        let low = slab.left[0].min(slab.left[1]);
        let high = slab.right[0].max(slab.right[1]);
        length([
            out(x, low, high),
            out(y, slab.v[0], slab.v[1]),
            self.plane.off(p),
        ])
    }

    /// The ways through a lot: outlines with what is solid outside them.
    fn passages(&self, lot: usize, edges: &[OpenEdge]) -> Vec<Joint> {
        let mine: Vec<&Line> = self
            .lines
            .iter()
            .zip(&self.lots)
            .filter(|(line, l)| **l == lot && line.edge.is_some())
            .map(|(line, _)| line)
            .collect();
        let mut group = Groups::new(self.nodes.len());
        mine.iter().for_each(|l| group.join(l.ends[0], l.ends[1]));
        let mut outlines: BTreeMap<usize, Vec<&Line>> = BTreeMap::new();
        for line in mine {
            let root = group.root(line.ends[0]);
            outlines.entry(root).or_default().push(line);
        }
        let wedge = |a: Vec2, b: Vec2| 0.5 * (a[0] * b[1] - b[0] * a[1]);
        let mut out = Vec::new();
        for outline in outlines.into_values() {
            let mut size = 0.0;
            let mut net: BTreeMap<usize, i32> = BTreeMap::new();
            for l in &outline {
                let [a, b] = l.ends.map(|n| self.nodes[n]);
                size += wedge(a, b);
                *net.entry(l.ends[0]).or_default() += 1;
                *net.entry(l.ends[1]).or_default() -= 1;
            }
            let loose = |by: i32| {
                net.iter()
                    .find(|(_, n)| **n == by)
                    .map(|(at, _)| self.nodes[*at])
            };
            if let (Some(start), Some(end)) = (loose(1), loose(-1)) {
                size += wedge(end, start);
            }
            if size < -PASSAGE {
                let round: Vec<[Vec3; 2]> = outline
                    .iter()
                    .filter_map(|l| l.edge)
                    .map(|e| edges[e as usize].ends)
                    .collect();
                out.extend(joint::of(&round, self.plane.n));
            }
        }
        out
    }

    /// Covers a lot with a flat side of the level: the one at `with`, or one
    /// of `material`, or any.
    fn cover(
        &self,
        lot: usize,
        sheets: &Sheets,
        material: Option<u16>,
        with: Option<Vec3>,
    ) -> Option<Vec<PatchFace>> {
        let mine = || self.slabs.iter().filter(|(_, l)| *l == lot).map(|(s, _)| s);
        let mut bounds = [[f32::INFINITY; 2], [f32::NEG_INFINITY; 2]];
        for s in mine() {
            for [x, y] in [
                [s.left[0], s.v[0]],
                [s.left[1], s.v[1]],
                [s.right[0], s.v[0]],
                [s.right[1], s.v[1]],
            ] {
                bounds[0] = [bounds[0][0].min(x), bounds[0][1].min(y)];
                bounds[1] = [bounds[1][0].max(x), bounds[1][1].max(y)];
            }
        }
        let size = [bounds[1][0] - bounds[0][0], bounds[1][1] - bounds[0][1]];
        let sheet = sheets.find(&self.plane, size, material, with)?;
        let slabs: Vec<Slab> = mine().copied().collect();
        let (out, done) = self.laid(sheets.level, &sheet, size, bounds[0], &slabs);
        let all: f32 = slabs.iter().map(Slab::area).sum();
        (done >= FULL * all).then_some(out)
    }

    /// `sheet` laid beside itself from `corner` until it covers `size`, cut
    /// to `slabs`. The number is how much of them it covers.
    fn laid(
        &self,
        level: &Level,
        sheet: &Sheet,
        size: [f32; 2],
        corner: Vec2,
        slabs: &[Slab],
    ) -> (Vec<PatchFace>, f32) {
        let times = sheet.times(size);
        let mut out = Vec::new();
        let mut done = 0.0;
        for slab in slabs {
            let [x0, x1] = [
                slab.left[0].min(slab.left[1]),
                slab.right[0].max(slab.right[1]),
            ];
            for i in 0..times[0] {
                for j in 0..times[1] {
                    let at = [
                        corner[0] + i as f32 * sheet.size[0],
                        corner[1] + j as f32 * sheet.size[1],
                    ];
                    let misses = at[0] >= x1
                        || at[0] + sheet.size[0] <= x0
                        || at[1] >= slab.v[1]
                        || at[1] + sheet.size[1] <= slab.v[0];
                    if misses {
                        continue;
                    }
                    for face in &sheet.faces {
                        done += self.lay(level, sheet, *face, at, slab, &mut out);
                    }
                }
            }
        }
        (out, done)
    }

    /// The part of one face of `sheet`, laid with its corner `at`, that is
    /// over `slab`. The answer is how much that is.
    fn lay(
        &self,
        level: &Level,
        sheet: &Sheet,
        face: u32,
        at: Vec2,
        slab: &Slab,
        out: &mut Vec<PatchFace>,
    ) -> f32 {
        let whole_face = &level.structure.faces[face as usize];
        let over = points(whole_face).map(|p| {
            let [x, y] = sheet.flat(p);
            self.plane.back([at[0] + x, at[1] + y])
        });
        let ring = [
            [slab.left[0], slab.v[0]],
            [slab.right[0], slab.v[0]],
            [slab.right[1], slab.v[1]],
            [slab.left[1], slab.v[1]],
        ];
        let [w, h] = sheet.size;
        let tile = [
            at,
            [at[0] + w, at[1]],
            [at[0] + w, at[1] + h],
            [at[0], at[1] + h],
        ];
        let within =
            |polygon: Vec<Node>, ring: &[Vec2; 4]| self.outline(ring).split(polygon, |_| NOWHERE).0;
        let Some(part) = within(whole(over), &tile).and_then(|p| within(p, &ring)) else {
            return 0.0;
        };
        let size = area(&part);
        if size < 1e-6 {
            return 0.0;
        }
        for i in 1..part.len() - 1 {
            let mut three = [part[0], part[i], part[i + 1]];
            let turned = cross(sub(three[1].at, three[0].at), sub(three[2].at, three[0].at));
            if length(turned) < 1e-7 {
                continue;
            }
            if dot(turned, self.plane.n) < 0.0 {
                three.swap(1, 2);
            }
            let corners = three.map(|n| Corner {
                position: n.at,
                normal: self.plane.n,
                uv: std::array::from_fn(|k| {
                    (0..3).map(|c| n.of[c] * whole_face.corners[c].uv[k]).sum()
                }),
            });
            out.push(PatchFace {
                face: Face {
                    corners,
                    ..*whole_face
                },
                from: face,
            });
        }
        size
    }

    /// An outline in the section, counter-clockwise, as a volume with no
    /// front or back.
    fn outline(&self, ring: &[Vec2; 4]) -> Convex {
        let mut bounds = EMPTY;
        // Faces of one plane are not in it to the last bit.
        let grown = |p: Vec3, by: f32| p.map(|x| x + by);
        let mut sides = Vec::new();
        for (i, a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % 4];
            for p in [*a, b] {
                let p = self.plane.back(p);
                [-OFF, OFF]
                    .into_iter()
                    .for_each(|by| grow(&mut bounds, grown(p, by)));
            }
            let far = (b[0] - a[0]).hypot(b[1] - a[1]);
            if far < 1e-5 {
                continue;
            }
            let out = [(b[1] - a[1]) / far, (a[0] - b[0]) / far];
            let normal = add(scale(self.plane.u, out[0]), scale(self.plane.v, out[1]));
            sides.push((normal, out[0] * a[0] + out[1] * a[1]));
        }
        Convex {
            sides,
            bounds,
            open: Vec::new(),
        }
    }
}

/// The open edges that lie in a plane, as lines between its corners.
fn outlines(plane: &Plane, on: &[u32], edges: &[OpenEdge]) -> (Vec<Vec2>, Vec<Line>) {
    let mut weld = Weld::new(WELD);
    let mut lines: Vec<Line> = Vec::new();
    for i in on {
        let e = &edges[*i as usize];
        if e.ends.iter().any(|p| plane.off(*p).abs() > ON) {
            continue;
        }
        let [a, b] = e.ends.map(|p| {
            let [x, y] = plane.flat(p);
            weld.at([x, y, 0.0])
        });
        if a == b {
            continue;
        }
        // Solid is behind the face, or beside one that lies in the plane
        // itself, and belongs on the left.
        let way = sub(e.ends[1], e.ends[0]);
        let solid = if dot(plane.n, e.normal).abs() > 0.7 {
            e.facing
        } else {
            scale(e.normal, -1.0)
        };
        let left = dot(cross(plane.n, way), solid) >= 0.0;
        let ends = if left { [a, b] } else { [b, a] };
        // The two sides of a wall with no thickness are no outline.
        let other = [ends[1], ends[0]];
        if let Some(at) = lines.iter().position(|l| l.ends == other) {
            lines.swap_remove(at);
        } else {
            lines.push(Line {
                ends,
                edge: Some(*i),
            });
        }
    }
    let nodes = weld.points.iter().map(|p| [p[0], p[1]]).collect();
    (nodes, lines)
}

/// The side of a split that is no side of the recipe's cut.
const NOWHERE: Side = Side {
    leave: false,
    volume: 0,
    plane: 0,
};

impl Slab {
    fn area(&self) -> f32 {
        let wide = |k: usize| self.right[k] - self.left[k];
        0.5 * (wide(0) + wide(1)) * (self.v[1] - self.v[0])
    }

    fn has(&self, [x, y]: Vec2) -> bool {
        let t = (y - self.v[0]) / (self.v[1] - self.v[0]).max(1e-6);
        let at = |x: [f32; 2]| x[0] + t * (x[1] - x[0]);
        (0.0..=1.0).contains(&t) && x > at(self.left) && x < at(self.right)
    }
}

/// Which corners hang together.
struct Groups(Vec<usize>);

impl Groups {
    fn new(count: usize) -> Groups {
        Groups((0..count).collect())
    }

    fn root(&self, mut n: usize) -> usize {
        while self.0[n] != n {
            n = self.0[n];
        }
        n
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b)] = a.min(b);
    }
}

/// The box round some lines.
fn around<'a>(nodes: &[Vec2], lines: impl Iterator<Item = &'a Line>) -> [Vec2; 2] {
    let mut out = [[f32::INFINITY; 2], [f32::NEG_INFINITY; 2]];
    for p in lines.flat_map(|l| l.ends).map(|n| nodes[n]) {
        for k in 0..2 {
            out[0][k] = out[0][k].min(p[k]);
            out[1][k] = out[1][k].max(p[k]);
        }
    }
    out
}

/// The lines that hang together, each lot by their places.
fn hanging(nodes: usize, lines: &[Line]) -> Vec<Vec<usize>> {
    let mut group = Groups::new(nodes);
    lines.iter().for_each(|l| group.join(l.ends[0], l.ends[1]));
    let mut out: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, l) in lines.iter().enumerate() {
        out.entry(group.root(l.ends[0])).or_default().push(i);
    }
    out.into_values().collect()
}

/// Closes the outlines that end, and takes out those it can't, each with
/// how far what it ends is from the next end. All their ends lie in the side
/// of the cut, so where nothing else says how one goes on it goes straight
/// along that, if what it then goes round is solid or a way through something
/// solid.
fn closing(
    plane: &Plane,
    nodes: &[Vec2],
    lines: &mut Vec<Line>,
    borders: &[(Vec3, f32)],
    foot: &Foot,
) -> Vec<(Vec<Line>, f32)> {
    let mut broken = Vec::new();
    loop {
        let mut joined = lines.clone();
        let Err(mut stuck) = join(plane, nodes, &mut joined, borders, foot, 0.0) else {
            *lines = joined;
            return broken;
        };
        let mut joined = lines.clone();
        match join(plane, nodes, &mut joined, borders, foot, RUN) {
            Ok(()) if filled(nodes, &joined).1.is_empty() => {
                *lines = joined;
                return broken;
            }
            // The two ways round solid and open are at odds.
            Ok(()) => {}
            Err(fewer) => stuck = fewer,
        }
        let (loose, far) = stuck;
        let mut kept = Vec::new();
        for lot in hanging(nodes.len(), lines) {
            let ends = |i: &usize| lines[*i].ends.iter().any(|n| loose.contains(n));
            if lot.iter().any(ends) {
                broken.push((lot.iter().map(|i| lines[*i]).collect(), far));
            } else {
                kept.extend(lot);
            }
        }
        kept.sort_unstable();
        *lines = kept.into_iter().map(|i| lines[i]).collect();
    }
}

/// What lies between the outlines, and the lines of those that say that
/// something is solid without end. Where some do, each that stands clear of
/// the others is looked at by itself.
fn filled(nodes: &[Vec2], lines: &[Line]) -> (Vec<Slab>, Vec<usize>) {
    let all: Vec<usize> = (0..lines.len()).collect();
    if let Some(slabs) = fill(nodes, lines, &all) {
        return (slabs, Vec::new());
    }
    let mut clear: Vec<([Vec2; 2], Vec<usize>)> = Vec::new();
    for mut lot in hanging(nodes.len(), lines) {
        let mut round = around(nodes, lot.iter().map(|i| &lines[*i]));
        let meets =
            |a: &[Vec2; 2], b: &[Vec2; 2]| (0..2).all(|k| a[0][k] <= b[1][k] && b[0][k] <= a[1][k]);
        while let Some(i) = clear.iter().position(|(r, _)| meets(r, &round)) {
            lot.extend(clear.swap_remove(i).1);
            round = around(nodes, lot.iter().map(|i| &lines[*i]));
        }
        clear.push((round, lot));
    }
    let (mut slabs, mut tangled) = (Vec::new(), Vec::new());
    for (_, lot) in clear {
        match fill(nodes, lines, &lot) {
            Some(found) => slabs.extend(found),
            None => tangled.extend(lot),
        }
    }
    (slabs, tangled)
}

/// Closes the outlines that end: along another side of the cut, along the
/// ground, or over a small gap; those no further apart than `reach` also
/// straight along the side of the cut they are in. Where some can't be, the corners they end at and how near the
/// nearest two are.
fn join(
    plane: &Plane,
    nodes: &[Vec2],
    lines: &mut Vec<Line>,
    borders: &[(Vec3, f32)],
    foot: &Foot,
    reach: f32,
) -> Result<(), (Vec<usize>, f32)> {
    let mut net = vec![0i32; nodes.len()];
    for l in lines.iter() {
        net[l.ends[0]] += 1;
        net[l.ends[1]] -= 1;
    }
    let loose = |sign: i32| -> Vec<usize> {
        let n = net.iter().enumerate();
        n.flat_map(|(i, n)| std::iter::repeat_n(i, (n * sign).max(0) as usize))
            .collect()
    };
    let (mut starts, mut ends) = (loose(1), loose(-1));
    if ends.is_empty() {
        return Ok(());
    }
    // Where another side of the cut crosses this one: a line, and the way
    // along it with the section on the left.
    let borders: Vec<(Vec2, f32, Option<Vec2>)> = borders
        .iter()
        .filter_map(|(n, far)| {
            let m = [dot(*n, plane.u), dot(*n, plane.v)];
            let long = m[0].hypot(m[1]);
            if long < 0.05 {
                return None;
            }
            let m = m.map(|x| x / long);
            let far = (far - dot(*n, plane.n) * plane.far) / long;
            let off = nodes.iter().map(|p| p[0] * m[0] + p[1] * m[1] - far);
            let (low, high) = off.fold((0.0f32, 0.0f32), |(l, h), x| (l.min(x), h.max(x)));
            let way = match (low < -WELD, high > WELD) {
                (true, false) => Some([-m[1], m[0]]),
                (false, true) => Some([m[1], -m[0]]),
                _ => None,
            };
            Some((m, far, way))
        })
        .collect();
    let grounded = |n: usize| {
        let p = plane.back(nodes[n]);
        foot.line.iter().any(|l| from_line(p, *l) <= FOOT)
    };
    let grounded: BTreeMap<usize, bool> = starts
        .iter()
        .chain(&ends)
        .map(|n| (*n, plane.upright() && grounded(*n)))
        .collect();
    let may = |from: usize, to: usize| -> Option<f32> {
        let (a, b) = (nodes[from], nodes[to]);
        let run = [b[0] - a[0], b[1] - a[1]];
        let far = run[0].hypot(run[1]);
        let along = |way: Vec2| run[0] * way[0] + run[1] * way[1] > -WELD;
        let border = borders.iter().any(|(m, at, way)| {
            let on = |p: Vec2| (p[0] * m[0] + p[1] * m[1] - at).abs() <= ON;
            on(a) && on(b) && way.is_none_or(along)
        });
        let ground = grounded[&from] && grounded[&to] && along([1.0, 0.0]);
        (border || ground || far <= GAP).then_some(far)
    };
    let far = |a: usize, b: usize| {
        let [a, b] = [nodes[a], nodes[b]];
        (b[0] - a[0]).hypot(b[1] - a[1])
    };
    // How long the outline each corner is on is.
    let mut group = Groups::new(nodes.len());
    lines.iter().for_each(|l| group.join(l.ends[0], l.ends[1]));
    let mut long = vec![0.0f32; nodes.len()];
    for l in lines.iter() {
        long[group.root(l.ends[0])] += far(l.ends[0], l.ends[1]);
    }
    let along = |lines: &[Line], from: usize, to: usize| -> Option<f32> {
        let run = far(from, to);
        let (a, b) = (group.root(from), group.root(to));
        let there = if a == b { long[a] } else { long[a] + long[b] };
        let is_clear = || !lines.iter().any(|l| crosses(nodes, [from, to], l.ends));
        (run <= reach && run <= ROUND * there && is_clear()).then_some(run)
    };
    while !ends.is_empty() {
        let nearest = |may: &dyn Fn(usize, usize) -> Option<f32>| {
            let mut best: Option<(f32, usize, usize)> = None;
            for (i, end) in ends.iter().enumerate() {
                for (j, start) in starts.iter().enumerate() {
                    if let Some(far) = may(*end, *start)
                        && best.is_none_or(|b| far < b.0)
                    {
                        best = Some((far, i, j));
                    }
                }
            }
            best
        };
        let mut best = nearest(&may);
        if best.is_none() && reach > 0.0 {
            best = nearest(&|from, to| along(&lines[..], from, to));
        }
        let Some((_, i, j)) = best else {
            let between = ends
                .iter()
                .flat_map(|a| starts.iter().map(move |b| far(*a, *b)));
            let nearest = between.fold(f32::INFINITY, f32::min);
            return Err(([ends, starts].concat(), nearest));
        };
        lines.push(Line {
            ends: [ends.swap_remove(i), starts.swap_remove(j)],
            edge: None,
        });
    }
    Ok(())
}

/// Whether two lines between corners cross. Two that meet at one do not.
fn crosses(nodes: &[Vec2], [a, b]: [usize; 2], [c, d]: [usize; 2]) -> bool {
    let turn = |a: usize, b: usize, p: usize| {
        let [a, b, p] = [a, b, p].map(|n| nodes[n]);
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    };
    turn(a, b, c) * turn(a, b, d) < 0.0 && turn(c, d, a) * turn(c, d, b) < 0.0
}

fn from_line(p: Vec3, [a, b]: [Vec3; 2]) -> f32 {
    let run = sub(b, a);
    let far = dot(run, run);
    let t = if far > 0.0 {
        (dot(sub(p, a), run) / far).clamp(0.0, 1.0)
    } else {
        0.0
    };
    length(sub(p, add(a, scale(run, t))))
}

/// What lies between the outlines that `of` the lines make, as parts with
/// level foot and top. `None` when they say that something is solid without
/// end.
fn fill(nodes: &[Vec2], lines: &[Line], of: &[usize]) -> Option<Vec<Slab>> {
    let mut heights: Vec<f32> = of
        .iter()
        .flat_map(|i| lines[*i].ends)
        .map(|n| nodes[n][1])
        .collect();
    heights.sort_by(f32::total_cmp);
    heights.dedup_by(|a, b| *a - *b < 1e-5);
    let mut out: Vec<Slab> = Vec::new();
    let mut last: Vec<usize> = Vec::new();
    for pair in heights.windows(2) {
        let [low, high] = [pair[0], pair[1]];
        let middle = 0.5 * (low + high);
        let mut over: Vec<(f32, usize, [f32; 2], bool)> = Vec::new();
        for i in of {
            let [a, b] = lines[*i].ends.map(|n| nodes[n]);
            if a[1].min(b[1]) >= middle || a[1].max(b[1]) <= middle {
                continue;
            }
            let at = |v: f32| {
                let t = ((v - a[1]) / (b[1] - a[1])).clamp(0.0, 1.0);
                a[0] + t * (b[0] - a[0])
            };
            over.push((at(middle), *i, [at(low), at(high)], b[1] < a[1]));
        }
        // Of two in one place, the one that something solid follows first.
        let place = |x: f32| (x / THIN).round() as i64;
        over.sort_by_key(|(x, _, _, enters)| (place(*x), !enters));
        let mut deep = 0;
        let mut from: Option<(f32, usize, [f32; 2])> = None;
        let mut now = Vec::new();
        for (x, line, at, enters) in over {
            deep += if enters { 1 } else { -1 };
            if deep < 0 {
                return None;
            }
            if enters && deep == 1 {
                from = Some((x, line, at));
            }
            if deep == 0
                && let Some((x0, first, left)) = from.take()
                && x - x0 > THIN
            {
                let slab = Slab {
                    v: [low, high],
                    left,
                    right: at,
                    lines: [first, line],
                };
                let same = last.iter().copied().find(|i| out[*i].lines == slab.lines);
                now.push(match same {
                    Some(i) => {
                        out[i].v[1] = high;
                        out[i].left[1] = left[1];
                        out[i].right[1] = at[1];
                        i
                    }
                    None => {
                        out.push(slab);
                        out.len() - 1
                    }
                });
            }
        }
        if deep != 0 {
            return None;
        }
        last = now;
    }
    Some(out)
}

/// Which lines go round one solid part, by a number for each lot.
fn lots(nodes: usize, lines: &[Line], slabs: &[Slab]) -> Vec<usize> {
    let mut group = Groups::new(nodes);
    lines.iter().for_each(|l| group.join(l.ends[0], l.ends[1]));
    for s in slabs {
        let [a, b] = s.lines.map(|l| lines[l].ends[0]);
        group.join(a, b);
    }
    lines.iter().map(|l| group.root(l.ends[0])).collect()
}

/// A rectangle of the level's own faces, all in one plane.
struct Sheet {
    faces: Vec<u32>,
    corner: Vec3,
    u: Vec3,
    v: Vec3,
    size: [f32; 2],
}

impl Sheet {
    fn flat(&self, p: Vec3) -> Vec2 {
        let p = sub(p, self.corner);
        [dot(self.u, p), dot(self.v, p)]
    }

    /// How often it is laid each way to cover `size`.
    fn times(&self, size: [f32; 2]) -> [usize; 2] {
        std::array::from_fn(|k| (((size[k] - 1e-3) / self.size[k]).ceil() as usize).max(1))
    }
}

struct Sheets<'a> {
    level: &'a Level,
    matters: &'a [Matter],
}

impl Sheets<'_> {
    /// The material most of the edges have.
    fn most(&self, taken: &Taken, edges: &[OpenEdge], round: &[u32]) -> Option<u16> {
        let mut by: BTreeMap<u16, f32> = BTreeMap::new();
        for e in round.iter().map(|e| &edges[*e as usize]) {
            let material = taken.faces[e.face as usize].face.material;
            if self.matters.get(usize::from(material)) == Some(&Matter::Built) {
                *by.entry(material).or_default() += e.length();
            }
        }
        by.into_iter()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(m, _)| m)
    }

    /// The flat side to cover `size` of `plane` with.
    fn find(
        &self,
        plane: &Plane,
        size: [f32; 2],
        material: Option<u16>,
        with: Option<Vec3>,
    ) -> Option<Sheet> {
        if let Some(at) = with {
            let faces = flat_sides(self.level, &[at]);
            return self.best(plane, size, |i, _| faces.contains(&i));
        }
        let built = |f: &Face| self.matters.get(usize::from(f.material)) == Some(&Matter::Built);
        material
            .and_then(|m| self.best(plane, size, |_, f| f.material == m))
            .or_else(|| self.best(plane, size, |_, f| built(f)))
    }

    /// The rectangle that is laid the fewest times, the larger of two.
    fn best(
        &self,
        plane: &Plane,
        size: [f32; 2],
        takes: impl Fn(u32, &Face) -> bool,
    ) -> Option<Sheet> {
        // The faces of one plane and one material.
        let mut lots: BTreeMap<(u16, [i32; 4]), Vec<u32>> = BTreeMap::new();
        for (i, f) in self.level.structure.faces.iter().enumerate() {
            if !takes(i as u32, f) {
                continue;
            }
            let p = points(f);
            let shows = f.corners.iter().fold([0.0; 3], |n, c| add(n, c.normal));
            let round = normalize(cross(sub(p[1], p[0]), sub(p[2], p[0])));
            let n = if dot(round, shows) < 0.0 {
                scale(round, -1.0)
            } else {
                round
            };
            let turned = if plane.upright() {
                n[2].abs() < 0.01
            } else {
                n[2] * plane.n[2] > 0.999
            };
            if length(n) < 0.5 || !turned {
                continue;
            }
            let near = |x: f32, by: f32| (x * by).round() as i32;
            let key = [
                near(n[0], 100.0),
                near(n[1], 100.0),
                near(n[2], 100.0),
                near(dot(n, p[0]), 50.0),
            ];
            lots.entry((f.material, key)).or_default().push(i as u32);
        }
        let mut best: Option<(usize, Sheet)> = None;
        for ((_, key), lot) in lots {
            let n = normalize([key[0] as f32, key[1] as f32, key[2] as f32]);
            for sheet in self.rectangles(n, &lot) {
                let times = sheet.times(size);
                let times = times[0] * times[1];
                let wide = |s: &Sheet| s.size[0] * s.size[1];
                let better = best.as_ref().is_none_or(|(had, s)| {
                    times < *had || (times == *had && wide(&sheet) > wide(s) + 1e-3)
                });
                if times <= LAID && better {
                    best = Some((times, sheet));
                }
            }
        }
        best.map(|(_, sheet)| sheet)
    }

    /// The largest rectangles that the faces of one plane fill, each with a
    /// square corner of a face as its own.
    fn rectangles(&self, n: Vec3, lot: &[u32]) -> Vec<Sheet> {
        let faces = &self.level.structure.faces;
        let mut found: Vec<Sheet> = Vec::new();
        for i in lot {
            let p = points(&faces[*i as usize]);
            for k in 0..3 {
                let legs = [sub(p[(k + 1) % 3], p[k]), sub(p[(k + 2) % 3], p[k])];
                let [a, b] = legs.map(length);
                if a.min(b) < LEAST || dot(legs[0], legs[1]).abs() > 0.005 * a * b {
                    continue;
                }
                // The first axis turns to the second as seen from its front.
                let (mut u, mut v) = (normalize(legs[0]), normalize(legs[1]));
                let mut size = [a, b];
                let upright = n[2].abs() < 0.5;
                if upright && u[2].abs() > v[2].abs() {
                    (u, v, size) = (v, u, [b, a]);
                }
                if upright && v[2].abs() < 0.999 {
                    continue;
                }
                let mut corner = p[k];
                if upright && v[2] < 0.0 {
                    corner = add(corner, scale(v, size[1]));
                    v = scale(v, -1.0);
                }
                if dot(cross(u, v), n) < 0.0 {
                    corner = add(corner, scale(u, size[0]));
                    u = scale(u, -1.0);
                }
                found.push(Sheet {
                    faces: Vec::new(),
                    corner,
                    u,
                    v,
                    size,
                });
            }
        }
        found.sort_by(|a, b| (b.size[0] * b.size[1]).total_cmp(&(a.size[0] * a.size[1])));
        found.truncate(TRIED);
        found.retain_mut(|sheet| {
            let plane = Section::bare(Plane {
                n,
                far: dot(n, sheet.corner),
                u: sheet.u,
                v: sheet.v,
            });
            let [x, y] = plane.plane.flat(sheet.corner);
            let [w, h] = sheet.size;
            let shape = plane.outline(&[[x, y], [x + w, y], [x + w, y + h], [x, y + h]]);
            let mut filled = 0.0;
            for i in lot {
                let part = shape
                    .split(whole(points(&faces[*i as usize])), |_| NOWHERE)
                    .0;
                let size = part.map_or(0.0, |p| area(&p));
                if size > 1e-6 {
                    filled += size;
                    sheet.faces.push(*i);
                }
            }
            // Two faces in one place are as wrong as none.
            (filled / (w * h) - 1.0).abs() <= 1.0 - FULL
        });
        found
    }
}

#[cfg(test)]
#[path = "cap_tests.rs"]
mod tests;
