//! How deep the trees over invented ground are, and that a walk of them
//! finds what brute force over the triangles does
//! (docs/tools/mesh-edit/modeling.md, "The depth of a tree").

use std::collections::HashMap;
use std::time::Instant;

use tags::collision::{Bsp, Child, Leaf, Node3d, Plane};

use crate::fixtures::{Brute, Rng, brute, cave, cliff, dome, grid, hills, ruin};
use crate::query::{locate, surface_at, vector};
use crate::{Compiled, Error, Limits, MAX_DEPTH, Options, Polygon, WALKED_DEPTH, build_with, too_deep, verify};

/// No tree here may be deeper. The deepest of the disc's levels has 79.
const DEEP: usize = 64;
/// The side of a square of [`Near`], world units.
const SQUARE: f32 = 4.0;
/// How far from a triangle a point still counts as beside it.
const BESIDE: f32 = 0.01;

/// The polygons by the squares of the ground they lie over.
struct Near<'a> {
    polys: &'a [Polygon],
    /// The same, each met from either side.
    both: Vec<Polygon>,
    boxes: Vec<[[f32; 3]; 2]>,
    squares: HashMap<[i32; 2], Vec<usize>>,
}

fn span(points: &[[f32; 3]]) -> [[f32; 3]; 2] {
    let end = |pick: fn(f32, f32) -> f32| std::array::from_fn(|k| points.iter().map(|p| p[k]).reduce(pick).unwrap());
    [end(f32::min), end(f32::max)]
}

impl<'a> Near<'a> {
    fn new(polys: &'a [Polygon]) -> Self {
        let boxes: Vec<_> = polys.iter().map(|p| span(&p.points)).collect();
        let mut squares: HashMap<[i32; 2], Vec<usize>> = HashMap::new();
        for (i, b) in boxes.iter().enumerate() {
            for at in Self::over(b) {
                squares.entry(at).or_default().push(i);
            }
        }
        let both = polys.iter().map(|p| p.clone().two_sided()).collect();
        Self { polys, both, boxes, squares }
    }

    fn over(b: &[[f32; 3]; 2]) -> impl Iterator<Item = [i32; 2]> + use<> {
        let square = |v: f32| (v / SQUARE).floor() as i32;
        let [lo, hi] = b.map(|c| [square(c[0]), square(c[1])]);
        (lo[0]..=hi[0]).flat_map(move |x| (lo[1]..=hi[1]).map(move |y| [x, y]))
    }

    /// What brute force finds between `a` and `b`.
    fn first(&self, a: [f32; 3], b: [f32; 3]) -> Brute {
        self.crossed(self.polys, a, b)
    }

    /// Brute force over those of `polys` whose box the segment's reaches.
    fn crossed(&self, polys: &[Polygon], a: [f32; 3], b: [f32; 3]) -> Brute {
        let [lo, hi] = span(&[a, b]);
        let reach = [lo.map(|c| c - BESIDE), hi.map(|c| c + BESIDE)];
        let mut found: Vec<usize> = Self::over(&reach)
            .filter_map(|at| self.squares.get(&at))
            .flatten()
            .copied()
            .filter(|&i| (0..3).all(|k| self.boxes[i][0][k] <= reach[1][k] && self.boxes[i][1][k] >= reach[0][k]))
            .collect();
        found.sort_unstable();
        found.dedup();
        let reached: Vec<Polygon> = found.iter().map(|&i| polys[i].clone()).collect();
        match brute(&reached, a, b) {
            Brute::Hit(t, i) => Brute::Hit(t, found[i]),
            other => other,
        }
    }

    /// Whether `p` is in the open: the first polygon over it faces down to
    /// it. With none over it, `under_sky`. `None` when it is too near one to
    /// call.
    fn open(&self, p: [f32; 3], under_sky: bool) -> Option<bool> {
        match self.crossed(&self.both, p, [p[0], p[1], p[2] + 200.0]) {
            Brute::Unsure => None,
            Brute::Clear => Some(under_sky),
            Brute::Hit(_, i) => {
                let [a, b, c] = [0, 1, 2].map(|k| self.polys[i].points[k]);
                Some((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) < 0.0)
            }
        }
    }
}

/// How far `at` is from the plane of a polygon.
fn off_plane(poly: &Polygon, at: [f32; 3]) -> f64 {
    let p = |i: usize| poly.points[i].map(f64::from);
    let edge = |i: usize| -> [f64; 3] { std::array::from_fn(|k| p(i)[k] - p(0)[k]) };
    let (u, v) = (edge(1), edge(2));
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let long = n.iter().map(|c| c * c).sum::<f64>().sqrt();
    (0..3).map(|k| n[k] * (f64::from(at[k]) - p(0)[k])).sum::<f64>().abs() / long
}

fn along(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
}

/// Builds `polys`, holds the depth of its trees and prints what they are.
fn built(name: &str, polys: &[Polygon]) -> Compiled {
    let opts = Options { limits: Limits::STRUCTURE, ..Options::default() };
    let start = Instant::now();
    let c = build_with(polys, &opts).unwrap_or_else(|e| panic!("{name}: {e}"));
    let took = start.elapsed();
    let (depth, flat) = (c.bsp.depth().unwrap(), c.bsp.depth_2d().unwrap());
    println!(
        "{name}: {} surfaces, {} nodes, {} leaves, {} references, depth {depth}, 2D depth {flat}, built in {took:.2?}",
        c.bsp.surfaces.len(),
        c.bsp.nodes.len(),
        c.bsp.leaves.len(),
        c.bsp.refs.len(),
    );
    assert!(depth <= DEEP, "{name}: {depth} levels");
    assert!(flat <= DEEP, "{name}: {flat} levels in a 2D tree");
    let problems = verify::check(&c.bsp, 4);
    assert!(problems.is_empty(), "{name}: {:#?}", &problems[..problems.len().min(8)]);
    c
}

/// Holds point, segment and leaf queries of `c` to brute force, inside
/// `[lo, hi]`.
fn walks_match(name: &str, polys: &[Polygon], c: &Compiled, [lo, hi]: [[f32; 3]; 2], under_sky: bool) {
    let near = Near::new(polys);
    let mut rng = Rng(0x0dee_9b5b);
    let (mut points, mut hits, mut clear) = (0, 0, 0);
    for i in 0..2_500 {
        let a = rng.point(lo, hi);
        // Most as long as a step or a jump, some across the field.
        let reach = if i % 10 == 0 { 60.0 } else { 9.0 };
        let b: [f32; 3] = std::array::from_fn(|k| (a[k] + rng.range(-reach, reach)).clamp(lo[k], hi[k]));
        let Some(open) = near.open(a, under_sky) else { continue };
        points += 1;
        assert_eq!(locate(&c.bsp, a).is_some(), open, "{name}: point {i} {a:?} is open");
        if !open {
            continue;
        }
        let trace = vector(&c.bsp, a, b);
        match (near.first(a, b), trace.hit) {
            (Brute::Unsure, _) => continue,
            (Brute::Clear, None) => clear += 1,
            (Brute::Hit(_, poly), Some(h)) => {
                hits += 1;
                assert_eq!(c.surface_source[h.surface], poly, "{name}: segment {i} {a:?} -> {b:?}");
                let off = off_plane(&polys[poly], along(a, b, h.t));
                assert!(off < 1e-3, "{name}: segment {i} hits {off} off its triangle");
            }
            (want, got) => panic!("{name}: segment {i} {a:?} -> {b:?}: brute force {want:?}, walk {got:?}"),
        }
        assert!(trace.missed.is_empty(), "{name}: segment {i} {a:?} -> {b:?} is into solid unreported: {:?}", trace.missed);
    }
    println!("{name}: {points} points, {hits} segments that hit and {clear} that are clear");
    assert!(points > 1_500 && hits > 150, "{name}: {points} points, {hits} hits");

    // Every triangle is found where it lies, in the leaf in front of it.
    let mut found = 0;
    for (s, &source) in c.surface_source.iter().enumerate() {
        let ring = crate::query::ring(&c.bsp, s);
        let middle: [f32; 3] = std::array::from_fn(|k| ring.iter().map(|p| p[k]).sum::<f32>() / ring.len() as f32);
        let (plane, flip) = crate::query::surface_plane(&c.bsp, s).unwrap();
        let out = if flip { -BESIDE } else { BESIDE };
        let (a, b) = (
            std::array::from_fn(|k| middle[k] + plane[k] * out),
            std::array::from_fn(|k| middle[k] - plane[k] * out),
        );
        if !matches!(near.first(a, b), Brute::Hit(_, poly) if poly == source) {
            continue;
        }
        found += 1;
        let hit = vector(&c.bsp, a, b).hit.unwrap_or_else(|| panic!("{name}: surface {s} is not hit at {middle:?}"));
        assert_eq!(hit.surface, s, "{name}: at the middle of surface {s}, {middle:?}");
        assert_eq!(surface_at(&c.bsp, hit.leaf, hit.plane, middle), Some(s), "{name}: leaf {} of surface {s}", hit.leaf);
    }
    println!("{name}: {found} of {} surfaces found from their leaves", c.bsp.surfaces.len());
    assert!(found * 10 > c.bsp.surfaces.len() * 9, "{name}: {found}");
}

#[test]
fn a_field_of_hills_128_by_128_is_shallow_and_walks_as_its_triangles() {
    let polys = hills(128);
    let c = built("hills", &polys);
    walks_match("hills", &polys, &c, [[-62.0, -62.0, -6.0], [61.0, 61.0, 8.0]], true);
}

#[test]
fn a_cliff_over_its_own_foot_is_shallow_and_walks_as_its_triangles() {
    let polys = cliff(48);
    let c = built("cliff", &polys);
    walks_match("cliff", &polys, &c, [[-22.0, -22.0, -6.0], [18.0, 21.0, 20.0]], true);
}

#[test]
fn a_cave_is_shallow_and_walks_as_its_triangles() {
    let polys = cave(60);
    let c = built("cave", &polys);
    walks_match("cave", &polys, &c, [[-29.5, -11.0, -7.0], [28.5, 11.0, 7.0]], false);
}

#[test]
fn a_ruin_on_hills_is_shallow_and_walks_as_its_triangles() {
    let polys = ruin();
    let c = built("ruin", &polys);
    walks_match("ruin", &polys, &c, [[-22.0, -22.0, -12.0], [21.0, 21.0, 8.0]], true);
}

/// A floor in one plane: one node keeps it all, and what divides it is the
/// 2D tree of that node's one reference.
#[test]
fn a_flat_floor_of_uneven_triangles_has_a_shallow_2d_tree() {
    let side = 41;
    let mut rng = Rng(0x0f1a_7000);
    let moved: Vec<[f32; 2]> = (0..side * side).map(|_| [rng.range(-0.3, 0.3), rng.range(-0.3, 0.3)]).collect();
    let polys = grid(side, side, |i, j| {
        let [x, y] = moved[i * side + j];
        [i as f32 + x, j as f32 + y, 0.0]
    });
    let c = built("floor", &polys);
    assert!(c.bsp.depth_2d().unwrap() > 8, "the floor is one tree");
    walks_match("floor", &polys, &c, [[1.0, 1.0, -2.0], [39.0, 39.0, 2.0]], true);
}

/// Why balance counts: all of a round hill is behind each of its planes, so
/// with the fewest splits alone it is a chain of a node for each.
#[test]
fn a_round_hill_is_a_chain_by_fewest_splits_alone() {
    for (name, polys) in [("round hill", dome(25)), ("33 by 33 hills", hills(33))] {
        let p = crate::prep::prepare(&polys, &[], Options::default().weld).unwrap();
        let chain = crate::tree::reference::fewest_splits_depth(&p);
        let depth = built(name, &polys).bsp.depth().unwrap();
        println!("{name}: {chain} levels by fewest splits alone, {depth} as built");
        assert!(depth * 4 < chain, "{name}: {depth} against {chain}");
        assert!(name != "round hill" || chain > WALKED_DEPTH, "{chain}");
    }
}

/// `depth` nodes, each with a leaf behind it and the next in front.
fn chain(depth: usize) -> Bsp {
    let open = Leaf { flags: 0, ref_count: 0, first_ref: 0xffff };
    Bsp {
        planes: vec![Plane([0.0, 0.0, 1.0, 0.0])],
        nodes: (1..=depth as u32)
            .map(|k| Node3d {
                plane: 0,
                back: Child::Leaf(0),
                front: if (k as usize) < depth { Child::Node(k) } else { Child::Leaf(0) },
            })
            .collect(),
        leaves: vec![open],
        ..Bsp::default()
    }
}

#[test]
fn a_tree_deeper_than_the_game_walks_is_refused_by_its_depth() {
    assert_eq!(too_deep(&chain(MAX_DEPTH)), None);
    let deep = too_deep(&chain(869)).expect("refused");
    assert!(matches!(deep, Error::Deep { depth: 869, .. }), "{deep:?}");
    let words = deep.to_string();
    for part in ["869", "192", "256"] {
        assert!(words.contains(part), "{words}");
    }
    let problems = verify::check(&chain(869), 1);
    assert!(problems.contains(&words), "{problems:?}");

    // One that comes back on itself has no depth.
    let mut round = chain(4);
    round.nodes[3].front = Child::Node(0);
    let words = too_deep(&round).expect("refused").to_string();
    assert!(words.contains("loops"), "{words}");
}
