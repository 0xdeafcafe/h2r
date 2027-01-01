//! Cuts a mesh's floors round what stands on them.
//!
//! A floor is one polygon for each collision surface, and a link is judged
//! at the middle of a side. Halo 2's own levels end a floor at the foot of
//! a rock. An imported level runs it on underneath, so a pipe or a boulder
//! on a wide floor is in no link's way and a path goes straight into it.
//!
//! Ground that is covered is raised onto what covers it: a flat rock or a
//! slab is walked over. Where that is too steep to walk there is no floor.

use rustc_hash::{FxHashMap, FxHashSet};

use super::{
    Build, CROSSING_REACH, CROUCHED, Edge, Key, Kind, NavMesh, Poly, Threads, V3, Walls, add,
    crossing_clear, dist, dot, key, mid, ordered_build_chunks, pair, scale, standing_clear,
    stands_on, sub,
};

/// How far apart the rays over a floor are, in world units: nothing wider
/// stands between them.
const RAYS: f32 = 0.3;
/// The heights over a floor of those rays.
const HEIGHTS: [f32; 3] = [0.1, 0.25, 0.5];
/// A piece no wider than this is cut no more.
const LEAST: f32 = 0.25;
/// Ground is raised no further than this onto what covers it. What is higher
/// is a rock to go round, or a roof.
const RISE: f32 = 1.2;
/// How far from flat a raised piece may be before it is cut again.
const FLAT: f32 = 0.05;
/// A raised floor is this far over the surface it is raised onto, as its
/// corners are on a surface that bulges between them.
const OVER: f32 = 0.02;
/// The most a raised floor rises along its way: 40 degrees. A body slows to
/// nothing up a slope of 45, and slides off one a little steeper.
const STEEP: f32 = 0.84;
/// Two corners nearer than this are one.
const WELD: f32 = 0.002;
/// Floors are judged this many at a time.
const CHUNK: usize = 64;

impl NavMesh {
    /// Cuts every floor that something in `standing` stands on into pieces,
    /// raises the covered ones and links the mesh again. `walls` is all a
    /// body stops at. Returns how many floors it cut.
    pub(crate) fn cut_round(
        &mut self,
        standing: &Walls,
        walls: &Walls,
        b: &Build,
        threads: Threads,
    ) -> usize {
        let cover = Cover::new(standing);
        let cuts: Vec<(usize, Vec<Vec<V3>>)> =
            ordered_build_chunks(self.polys.len(), CHUNK, threads, |range| {
                range
                    .filter_map(|i| Some((i, cover.pieces(&self.polys[i])?)))
                    .collect::<Vec<_>>()
            })
            .into_iter()
            .flatten()
            .collect();
        if cuts.is_empty() {
            return 0;
        }
        let count = cuts.len();
        let mut rings: Vec<Vec<V3>> = self.polys.iter().map(|p| p.verts.clone()).collect();
        for (i, pieces) in cuts {
            let mut pieces = pieces.into_iter();
            // A floor wholly covered stays, and nothing links it.
            let Some(first) = pieces.next() else { continue };
            rings[i] = first;
            rings.extend(pieces);
        }
        share_corners(&mut rings);
        let mut mesh = Self::with_polys(rings.into_iter().map(Poly::new).collect());
        mesh.link(b, walls, threads);
        *self = mesh;
        count
    }

    /// The walks over the sides two floors share, then the steps, drops and
    /// jumps over the rest, by the rules of [`NavMesh::from_collision`].
    fn link(&mut self, b: &Build, walls: &Walls, threads: Threads) {
        let polys = &self.polys;
        let stands: Vec<bool> = ordered_build_chunks(polys.len(), CHUNK, threads, |range| {
            range
                .map(|i| stands_on(walls, &polys[i]))
                .collect::<Vec<_>>()
        })
        .into_iter()
        .flatten()
        .collect();
        let mut sides: FxHashMap<(Key, Key), Vec<u32>> = FxHashMap::default();
        for (i, poly) in polys.iter().enumerate() {
            for (u, v) in ring_sides(&poly.verts) {
                sides
                    .entry(pair(key(u), key(v)))
                    .or_default()
                    .push(i as u32);
            }
        }
        let found = ordered_build_chunks(polys.len(), CHUNK, threads, |range| {
            let mut found = Vec::new();
            for from in range.filter(|&i| stands[i]) {
                for (u, v) in ring_sides(&polys[from].verts) {
                    let on = &sides[&pair(key(u), key(v))];
                    if on.len() < 2 {
                        found.extend(
                            self.cross_link(from as u32, u, v, b, walls)
                                .filter(|e| stands[e.to as usize]),
                        );
                        continue;
                    }
                    if !standing_clear(walls, mid(u, v))
                        || !crossing_clear(walls, u, v, u[2].max(v[2]))
                    {
                        continue;
                    }
                    let others = on
                        .iter()
                        .filter(|&&to| to as usize != from && stands[to as usize]);
                    found.extend(others.map(|&to| Edge {
                        from: from as u32,
                        to,
                        a: u,
                        b: v,
                        kind: Kind::Walk,
                    }));
                }
            }
            found
        });
        let mut edges: Vec<Edge> = found.into_iter().flatten().collect();
        let known: FxHashSet<_> = edges.iter().map(|e| (e.from, e.to)).collect();
        let back: Vec<_> = edges
            .iter()
            .filter(|e| e.kind == Kind::Walk && !known.contains(&(e.to, e.from)))
            .map(|e| Edge {
                from: e.to,
                to: e.from,
                ..*e
            })
            .collect();
        edges.extend(back);
        self.set_edges(edges);
    }
}

fn ring_sides(ring: &[V3]) -> impl Iterator<Item = (V3, V3)> + '_ {
    ring.iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(&a, &b)| (a, b))
}

/// What stands on the floors, and its triangles by where they are.
struct Cover<'w> {
    walls: &'w Walls,
    cells: FxHashMap<(i32, i32), Vec<u32>>,
}

impl<'w> Cover<'w> {
    fn new(walls: &'w Walls) -> Self {
        let mut cells: FxHashMap<(i32, i32), Vec<u32>> = FxHashMap::default();
        for (i, t) in walls.tris.iter().enumerate() {
            let ((x0, x1), (y0, y1)) = (extent(t, 0), extent(t, 1));
            for x in cell(x0)..=cell(x1) {
                for y in cell(y0)..=cell(y1) {
                    cells.entry((x, y)).or_default().push(i as u32);
                }
            }
        }
        Self { walls, cells }
    }

    /// The floor at `p`, raised onto what covers it. The underside of
    /// something a body fits below covers nothing.
    fn raised(&self, p: V3) -> V3 {
        let Some(tris) = self.cells.get(&(cell(p[0]), cell(p[1]))) else {
            return p;
        };
        let mut over: Vec<(f32, bool)> = tris
            .iter()
            .filter_map(|&i| crossing(&self.walls.tris[i as usize], p))
            .filter(|&(z, _)| z > p[2] - OVER)
            .collect();
        over.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut top = p[2];
        for (z, is_top) in over {
            let room = if is_top { RISE } else { CROUCHED };
            if z - top >= room {
                break;
            }
            top = top.max(z);
        }
        if top - p[2] < OVER / 2.0 {
            return p;
        }
        [p[0], p[1], top + OVER]
    }

    /// The pieces of `floor` a body walks on, or `None` when nothing stands
    /// on any of it.
    fn pieces(&self, floor: &Poly) -> Option<Vec<Vec<V3>>> {
        if floor.verts.len() < 3 {
            return None;
        }
        let (mut out, mut is_cut) = (Vec::new(), false);
        let mut left = vec![floor.verts.clone()];
        while let Some(piece) = left.pop() {
            let top: Vec<V3> = piece.iter().map(|&v| self.raised(v)).collect();
            let is_raised = top != piece;
            let walked = Poly::new(top);
            if self.is_open(floor, &piece, &walked) {
                is_cut |= is_raised;
                out.push(walked.verts);
                continue;
            }
            if let Some((axis, at)) = halfway(&piece) {
                let halves = [1.0, -1.0].map(|side| clip(&piece, axis, at, side));
                left.extend(halves.into_iter().filter(|p| p.len() >= 3));
                continue;
            }
            is_cut = true;
            if !is_raised || is_level(&walked) {
                out.push(walked.verts);
            }
        }
        is_cut.then_some(out)
    }

    /// Whether `walked`, the piece `ring` of `floor` raised, is one floor:
    /// as high all over as what covers `ring` is, and with nothing standing
    /// on it or a body's reach past it.
    fn is_open(&self, floor: &Poly, ring: &[V3], walked: &Poly) -> bool {
        (walked.verts == ring || is_level(walked))
            && (0..2).all(|axis| {
                let (lo, hi) = extent(ring, axis);
                let rays = ((hi - lo) / RAYS).ceil().max(1.0) as usize;
                (0..rays).all(|i| {
                    let at = lo + (hi - lo) * (i as f32 + 0.5) / rays as f32;
                    let Some(ends) = across(ring, axis, at) else {
                        return true;
                    };
                    self.is_flat(floor, ends, walked) && self.is_free(ends, walked)
                })
            })
    }

    fn is_flat(&self, floor: &Poly, (p, q): (V3, V3), walked: &Poly) -> bool {
        let steps = (dist(p, q) / RAYS).ceil().max(1.0) as usize;
        (0..steps).all(|i| {
            let mut at = add(p, scale(sub(q, p), (i as f32 + 0.5) / steps as f32));
            at[2] = floor.z_at(at);
            (self.raised(at)[2] - walked.z_at(at)).abs() < FLAT
        })
    }

    fn is_free(&self, (mut p, mut q): (V3, V3), walked: &Poly) -> bool {
        (p[2], q[2]) = (walked.z_at(p), walked.z_at(q));
        let reach = scale(sub(q, p), CROSSING_REACH / dist(p, q).max(1e-6));
        HEIGHTS.iter().all(|&h| {
            let up = [0.0, 0.0, h];
            self.walls
                .clear(add(sub(p, reach), up), add(add(q, reach), up))
        })
    }
}

fn cell(v: f32) -> i32 {
    v.floor() as i32
}

/// Where the upright line at `p` goes through the triangle `t`, and whether
/// `t` faces up there.
fn crossing(t: &[V3; 3], p: V3) -> Option<(f32, bool)> {
    let side = |a: V3, b: V3| super::cross_xy(a, b, p);
    let (u, v, w) = (side(t[1], t[2]), side(t[2], t[0]), side(t[0], t[1]));
    let all = u + v + w;
    let inside = (u >= 0.0 && v >= 0.0 && w >= 0.0) || (u <= 0.0 && v <= 0.0 && w <= 0.0);
    if !inside || all.abs() < 1e-9 {
        return None;
    }
    Some(((u * t[0][2] + v * t[1][2] + w * t[2][2]) / all, all > 0.0))
}

/// Whether a floor is no steeper anywhere than a body walks.
fn is_level(floor: &Poly) -> bool {
    let [x, y, z] = floor.normal;
    (x * x + y * y).sqrt() <= STEEP * z
        && ring_sides(&floor.verts)
            .all(|(a, b)| (a[2] - b[2]).abs() <= super::dist_xy(a, b) * STEEP + OVER)
}

/// The extent of `ring` along `axis`.
fn extent(ring: &[V3], axis: usize) -> (f32, f32) {
    ring.iter().fold((f32::MAX, f32::MIN), |(lo, hi), v| {
        (lo.min(v[axis]), hi.max(v[axis]))
    })
}

/// Where a piece is cut in two: across its longer way, on the coarsest line
/// of the world near its middle, so two floors side by side are cut at the
/// same places. `None` when it is as small as a piece gets.
fn halfway(ring: &[V3]) -> Option<(usize, f32)> {
    let long = |axis| {
        let (lo, hi) = extent(ring, axis);
        hi - lo
    };
    let axis = usize::from(long(1) > long(0));
    let (lo, hi) = extent(ring, axis);
    let size = hi - lo;
    if size <= LEAST + WELD {
        return None;
    }
    let middle = (lo + hi) / 2.0;
    let mut step = 1024.0;
    loop {
        let at = (middle / step).round() * step;
        if at - lo > size / 4.0 && hi - at > size / 4.0 {
            return Some((axis, at));
        }
        step /= 2.0;
    }
}

/// The part of the convex `ring` on one side of the line `axis` = `at`.
fn clip(ring: &[V3], axis: usize, at: f32, side: f32) -> Vec<V3> {
    let off = |v: V3| (v[axis] - at) * side;
    let mut out = Vec::with_capacity(ring.len() + 1);
    for (a, b) in ring_sides(ring) {
        let (da, db) = (off(a), off(b));
        if da >= 0.0 {
            out.push(a);
        }
        if da * db < 0.0 {
            let mut p = add(a, scale(sub(b, a), da / (da - db)));
            p[axis] = at;
            out.push(p);
        }
    }
    out.dedup_by(|a, b| dist(*a, *b) < WELD);
    if out.len() > 1 && dist(out[0], out[out.len() - 1]) < WELD {
        out.pop();
    }
    out
}

/// Where the line `axis` = `at` enters and leaves the convex `ring`.
fn across(ring: &[V3], axis: usize, at: f32) -> Option<(V3, V3)> {
    let mut found = ring_sides(ring).filter_map(|(a, b)| {
        let (da, db) = (a[axis] - at, b[axis] - at);
        ((da < 0.0) != (db < 0.0)).then(|| add(a, scale(sub(b, a), da / (da - db))))
    });
    let (p, q) = (found.next()?, found.next()?);
    (dist(p, q) > WELD).then_some((p, q))
}

/// Gives two floors side by side the same corners: one for corners at one
/// place, and in every side the corners that lie on it.
fn share_corners(rings: &mut [Vec<V3>]) {
    let mut corners: FxHashMap<(i32, i32), Vec<V3>> = FxHashMap::default();
    let near = |v: f32| cell(v - WELD)..=cell(v + WELD);
    for v in rings.iter_mut().flatten() {
        let there = near(v[0])
            .flat_map(|x| near(v[1]).map(move |y| (x, y)))
            .filter_map(|c| corners.get(&c))
            .flatten()
            .find(|c| dist(**c, *v) < WELD)
            .copied();
        match there {
            Some(c) => *v = c,
            None => corners
                .entry((cell(v[0]), cell(v[1])))
                .or_default()
                .push(*v),
        }
    }
    for ring in rings.iter_mut() {
        let mut whole = Vec::with_capacity(ring.len());
        for (a, b) in ring_sides(ring) {
            whole.push(a);
            let side = sub(b, a);
            let length = dist(a, b);
            if length < WELD {
                continue;
            }
            let cells = |k: usize| cell(a[k].min(b[k]) - WELD)..=cell(a[k].max(b[k]) + WELD);
            let mut on: Vec<(f32, V3)> = cells(0)
                .flat_map(|x| cells(1).map(move |y| (x, y)))
                .filter_map(|c| corners.get(&c))
                .flatten()
                .filter_map(|&c| {
                    let t = dot(sub(c, a), side) / (length * length);
                    let inside = t * length > WELD && (1.0 - t) * length > WELD;
                    (inside && dist(add(a, scale(side, t)), c) < WELD).then_some((t, c))
                })
                .collect();
            on.sort_by(|a, b| a.0.total_cmp(&b.0));
            whole.extend(on.into_iter().map(|(_, c)| c));
        }
        *ring = whole;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor(x: f32, y: f32, w: f32, h: f32) -> Vec<V3> {
        vec![
            [x, y, 0.0],
            [x + w, y, 0.0],
            [x + w, y + h, 0.0],
            [x, y + h, 0.0],
        ]
    }

    /// The four sides and the top of a block on the floor.
    fn block(x: [f32; 2], y: [f32; 2]) -> Walls {
        let side = |a: [f32; 2], b: [f32; 2]| {
            [
                [a[0], a[1], 0.0],
                [b[0], b[1], 0.0],
                [b[0], b[1], 2.0],
                [a[0], a[1], 2.0],
            ]
        };
        let at = [[x[0], y[0]], [x[1], y[0]], [x[1], y[1]], [x[0], y[1]]];
        let mut sides: Vec<_> = (0..4).map(|i| side(at[i], at[(i + 1) % 4])).collect();
        sides.push(at.map(|[x, y]| [x, y, 2.0]));
        Walls::from_polygons(sides.iter().map(|s| &s[..]))
    }

    fn cut(rings: Vec<Vec<V3>>, walls: &Walls) -> (usize, NavMesh) {
        let mut mesh = NavMesh::with_polys(rings.into_iter().map(Poly::new).collect());
        let b = Build::default();
        mesh.link(&b, walls, Threads::foreground());
        let count = mesh.cut_round(walls, walls, &b, Threads::foreground());
        (count, mesh)
    }

    #[test]
    fn a_path_goes_round_what_stands_on_a_floor() {
        let walls = block([4.3, 7.1], [-1.0, 8.9]);
        let (count, mesh) = cut(vec![floor(0.0, -5.0, 12.0, 16.0)], &walls);
        assert_eq!(count, 1);
        let (from, to) = ([1.0, 3.0, 0.0], [11.0, 3.0, 0.0]);
        let path = mesh.path(from, to).unwrap();
        let mut at = from;
        for w in &path {
            assert_eq!(w.kind, Kind::Walk);
            let up = [0.0, 0.0, 0.3];
            assert!(
                walls.clear(add(at, up), add(w.at, up)),
                "{at:?} to {:?}",
                w.at
            );
            at = w.at;
        }
        assert!(
            path.iter().any(|w| w.at[1] > 8.9 || w.at[1] < -1.0),
            "{path:?}"
        );
    }

    #[test]
    fn a_floor_beside_a_cut_one_is_still_walked_onto() {
        let walls = block([1.5, 2.2], [1.1, 2.9]);
        let (count, mesh) = cut(
            vec![floor(0.0, 0.0, 4.0, 4.0), floor(4.0, 0.0, 4.0, 4.0)],
            &walls,
        );
        assert_eq!(count, 1);
        let beside = &mesh.polys[1];
        assert!(
            [[4.1, 0.1, 0.0], [7.9, 3.9, 0.0]]
                .iter()
                .all(|&p| beside.contains_xy(p)),
            "the floor beside it is whole"
        );
        for (from, to) in [
            ([0.5, 2.0, 0.0], [7.5, 2.0, 0.0]),
            ([7.5, 3.5, 0.0], [0.5, 0.5, 0.0]),
        ] {
            assert!(
                mesh.path(from, to)
                    .is_some_and(|p| p.iter().all(|w| w.kind == Kind::Walk))
            );
        }
        let inside = (0..mesh.polys.len() as u32)
            .filter(|&i| mesh.polys[i as usize].contains_xy([1.9, 2.0, 0.0]));
        for i in inside {
            assert_eq!(mesh.corridor(1, i), None, "no way into the block");
        }
    }

    #[test]
    fn a_low_rock_is_walked_over_and_a_thin_slab_too() {
        // A ridge right across the floor, 0.6 high at its middle.
        let up = [
            [4.0, -1.0, 0.0],
            [5.5, -1.0, 0.6],
            [5.5, 5.0, 0.6],
            [4.0, 5.0, 0.0],
        ];
        let down = [
            [5.5, -1.0, 0.6],
            [7.0, -1.0, 0.0],
            [7.0, 5.0, 0.0],
            [5.5, 5.0, 0.6],
        ];
        let walls = Walls::from_polygons([&up[..], &down[..]]);
        let (count, mesh) = cut(vec![floor(0.0, 0.0, 12.0, 4.0)], &walls);
        assert_eq!(count, 1);
        let path = mesh.path([1.0, 2.0, 0.0], [11.0, 2.0, 0.0]).unwrap();
        assert!(path.iter().all(|w| w.kind == Kind::Walk), "{path:?}");
        let ridge = mesh.polys.iter().filter(|p| p.contains_xy([5.4, 2.1, 0.0]));
        assert!(
            ridge
                .map(|p| p.z_at([5.4, 2.1, 0.0]))
                .all(|z| (0.5..0.66).contains(&z))
        );
        // A slab a hand over the floor: its top is the floor there.
        let cover = Walls::from_polygons([
            &[
                [1.0, 1.0, 0.05],
                [1.0, 3.0, 0.05],
                [3.0, 3.0, 0.05],
                [3.0, 1.0, 0.05],
            ][..],
            &[
                [1.0, 1.0, 0.1],
                [3.0, 1.0, 0.1],
                [3.0, 3.0, 0.1],
                [1.0, 3.0, 0.1],
            ][..],
        ]);
        assert!((Cover::new(&cover).raised([2.0, 1.5, 0.0])[2] - 0.12).abs() < 1e-4);
        // What a body fits under covers nothing.
        let roof = Walls::from_polygons([&[
            [1.0, 1.0, 1.0],
            [1.0, 3.0, 1.0],
            [3.0, 3.0, 1.0],
            [3.0, 1.0, 1.0],
        ][..]]);
        assert_eq!(Cover::new(&roof).raised([2.0, 1.5, 0.0]), [2.0, 1.5, 0.0]);
    }

    #[test]
    fn a_floor_with_nothing_on_it_is_left_alone() {
        let walls = block([20.0, 21.0], [0.0, 1.0]);
        let (count, mesh) = cut(
            vec![floor(0.0, 0.0, 4.0, 4.0), floor(4.0, 0.0, 4.0, 4.0)],
            &walls,
        );
        assert_eq!((count, mesh.polys.len(), mesh.edges.len()), (0, 2, 2));
    }
}
