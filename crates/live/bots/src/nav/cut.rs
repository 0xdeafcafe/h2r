//! Cuts a mesh's floors round what stands on them.
//!
//! A floor is one polygon for each collision surface, and a link is judged
//! at the middle of a side. Halo 2's own levels end a floor at the foot of
//! a rock. An imported level runs it on underneath, so a pipe or a boulder
//! on a wide floor is in no link's way and a path goes straight into it.

use rustc_hash::{FxHashMap, FxHashSet};

use super::{
    Build, CROSSING_HEIGHTS, CROSSING_REACH, Edge, Key, Kind, NavMesh, Poly, Threads, V3, Walls,
    add, crossing_clear, dist, dot, key, mid, ordered_build_chunks, pair, scale, standing_clear,
    stands_on, sub,
};

/// How far apart the rays over a floor are, in world units: nothing wider
/// stands between them.
const RAYS: f32 = 0.3;
/// A piece no wider than this that something stands on is left out.
const LEAST: f32 = 0.25;
/// Two corners nearer than this are one.
const WELD: f32 = 0.002;
/// Floors are judged this many at a time.
const CHUNK: usize = 64;

impl NavMesh {
    /// Cuts every floor that something in `standing` stands on into pieces,
    /// leaves out the covered ones and links the mesh again. `walls` is all
    /// a body stops at. Returns how many floors it cut.
    pub(crate) fn cut_round(
        &mut self,
        standing: &Walls,
        walls: &Walls,
        b: &Build,
        threads: Threads,
    ) -> usize {
        let cuts: Vec<(usize, Vec<Vec<V3>>)> =
            ordered_build_chunks(self.polys.len(), CHUNK, threads, |range| {
                range
                    .filter_map(|i| Some((i, pieces(standing, &self.polys[i].verts)?)))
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

/// The pieces of the floor `ring` nothing stands on, or `None` when nothing
/// stands on any of it.
fn pieces(standing: &Walls, ring: &[V3]) -> Option<Vec<Vec<V3>>> {
    if ring.len() < 3 || is_open(standing, ring) {
        return None;
    }
    let (mut open, mut covered) = (Vec::new(), false);
    let mut left = vec![ring.to_vec()];
    while let Some(piece) = left.pop() {
        if is_open(standing, &piece) {
            open.push(piece);
            continue;
        }
        let Some((axis, at)) = halfway(&piece) else {
            covered = true;
            continue;
        };
        left.extend(
            [1.0, -1.0]
                .map(|side| clip(&piece, axis, at, side))
                .into_iter()
                .filter(|p| p.len() >= 3),
        );
    }
    covered.then_some(open)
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

/// Whether nothing stands on `ring` or a body's reach past it: rays along
/// the floor both ways at the heights a crossing is probed at.
fn is_open(standing: &Walls, ring: &[V3]) -> bool {
    (0..2).all(|axis| {
        let (lo, hi) = extent(ring, axis);
        let rays = ((hi - lo) / RAYS).ceil().max(1.0) as usize;
        (0..rays).all(|i| {
            let at = lo + (hi - lo) * (i as f32 + 0.5) / rays as f32;
            let Some((p, q)) = across(ring, axis, at) else {
                return true;
            };
            let along = sub(q, p);
            let reach = scale(along, CROSSING_REACH / dist(p, q).max(1e-6));
            CROSSING_HEIGHTS.iter().all(|&h| {
                let up = [0.0, 0.0, h];
                standing.clear(add(sub(p, reach), up), add(add(q, reach), up))
            })
        })
    })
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
    let cell = |v: f32| v.floor() as i32;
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

    /// The four sides of a block on the floor.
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
        let sides: Vec<_> = (0..4).map(|i| side(at[i], at[(i + 1) % 4])).collect();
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
        let covered = mesh.polys.iter().filter(|p| p.contains_xy([1.6, 2.0, 0.0]));
        assert_eq!(covered.count(), 0);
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
