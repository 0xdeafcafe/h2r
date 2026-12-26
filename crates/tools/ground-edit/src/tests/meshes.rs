use std::collections::{BTreeSet, HashMap};

use super::{checked, hills, level, middle};
use crate::{Brush, Budget, Built, Error, Falloff, Ground, MOST_TRIANGLES, Op, Stroke};

fn built(g: &Ground, triangles: usize, tolerance: f32) -> Built {
    g.triangles(&Budget { triangles, tolerance }).expect("the ground as triangles")
}

/// Twice the area of a triangle seen from above, in cells.
fn area2([a, b, c]: [[usize; 2]; 3]) -> i64 {
    let v = |p: [usize; 2], k: usize| p[k] as i64;
    (v(b, 0) - v(a, 0)) * (v(c, 1) - v(a, 1)) - (v(b, 1) - v(a, 1)) * (v(c, 0) - v(a, 0))
}

fn sample_faces(b: &Built) -> Vec<[[usize; 2]; 3]> {
    b.blocks.iter().flat_map(|m| m.triangles.iter().map(|t| t.map(|i| m.samples[usize::from(i)]))).collect()
}

/// Checks that no edge has a crack: each is shared by two triangles, or is
/// on the sheet's own edge, or is the side of one cell at a hole's edge.
fn assert_whole(g: &Ground, b: &Built) {
    let mut edges: HashMap<([usize; 2], [usize; 2]), usize> = HashMap::new();
    let mut covered = 0;
    for f in sample_faces(b) {
        assert!(area2(f) > 0, "{f:?} faces down");
        covered += area2(f);
        for k in 0..3 {
            *edges.entry((f[k], f[(k + 1) % 3])).or_default() += 1;
        }
    }
    let [w, h] = [g.columns() - 1, g.rows() - 1];
    for (&(p, q), &n) in &edges {
        assert_eq!(n, 1, "{p:?} to {q:?} is drawn twice");
        if edges.contains_key(&(q, p)) {
            continue;
        }
        let border = (0..2).any(|k| p[k] == q[k] && (p[k] == 0 || p[k] == [w, h][k]));
        let short = p[0].abs_diff(q[0]) + p[1].abs_diff(q[1]) == 1;
        // The cell on the open side: the right of the way from p to q.
        let open = match (q[0] as i64 - p[0] as i64, q[1] as i64 - p[1] as i64) {
            (1, 0) => p[1].checked_sub(1).map(|r| [p[0], r]),
            (-1, 0) => Some([q[0], p[1]]),
            (0, 1) => Some([p[0], p[1]]),
            (0, -1) => p[0].checked_sub(1).map(|c| [c, q[1]]),
            _ => None,
        };
        let rim = short && open.is_some_and(|[c, r]| c < w && r < h && g.bare(c, r));
        assert!(border || rim, "a crack from {p:?} to {q:?}");
    }
    let ground = (0..h).flat_map(|r| (0..w).map(move |c| (c, r))).filter(|&(c, r)| !g.bare(c, r)).count();
    assert_eq!(covered, 2 * ground as i64, "every cell with ground is covered once");
}

#[test]
fn level_ground_is_two_triangles_a_block() {
    let b = built(&level(5), 16_000, 0.03);
    assert_eq!((b.count(), b.worst, b.tolerance), (50, 0.0, 0.03));
    assert_whole(&level(5), &b);
}

#[test]
fn no_tolerance_leaves_every_sample_where_it_is() {
    let g = hills(1);
    let b = built(&g, MOST_TRIANGLES, 0.0);
    assert_eq!(b.worst, 0.0);
    assert_whole(&g, &b);
}

#[test]
fn blocks_meet_exactly_at_any_tolerance() {
    let g = hills(3);
    for tolerance in [0.02, 0.1, 0.5, 3.0] {
        let b = built(&g, MOST_TRIANGLES, tolerance);
        assert_whole(&g, &b);
        // A sample left out is at most the tolerance off the middle of a side
        // that may itself be off, twelve halvings deep.
        assert!(b.worst <= 12.0 * b.tolerance + 0.01, "{} off at {tolerance}", b.worst);
    }
}

#[test]
fn a_rough_corner_costs_triangles_there_and_not_everywhere() {
    let mut g = level(5);
    let rough = Brush::Noise { by: 2.0, scale: 5.0, octaves: 4, seed: 4, ridged: false };
    checked(&mut g, &Op::Stroke(Stroke::new(rough, vec![[16.0, 16.0]], 12.0)));
    let b = built(&g, 16_000, 0.03);
    assert_whole(&g, &b);
    assert!(b.blocks[0].triangles.len() > 500);
    assert_eq!(b.blocks[24].triangles.len(), 2);
}

#[test]
fn a_budget_is_met_by_leaving_out_what_matters_least() {
    let g = hills(5);
    let mut tolerance = 0.001;
    for budget in [16_000, 9_420, 3_000, 600] {
        let b = built(&g, budget, 0.001);
        assert!(b.count() <= budget, "{} over {budget}", b.count());
        assert!(b.count() * 10 >= budget * 8, "{} leaves too much of {budget}", b.count());
        assert!(b.tolerance > tolerance && b.worst >= b.tolerance / 2.0, "{} at {budget}", b.tolerance);
        tolerance = b.tolerance;
        assert_whole(&g, &b);
    }
}

#[test]
fn a_hole_is_cut_cell_for_cell_out_of_big_triangles() {
    let mut g = level(2);
    checked(&mut g, &Op::Stroke(Stroke::new(Brush::Hole { fill: false }, vec![[30.0, 33.0]], 4.3)));
    checked(&mut g, &Op::Stroke(Stroke::new(Brush::Hole { fill: false }, vec![[1.0, 63.0]], 3.0)));
    let b = built(&g, 16_000, 0.03);
    assert_whole(&g, &b);
    assert!(b.count() < 1_500, "{}", b.count());
}

#[test]
fn a_budget_too_small_for_what_is_exact_is_refused_naming_the_block() {
    let mut g = level(3);
    checked(&mut g, &Op::Stroke(Stroke::new(Brush::Hole { fill: false }, vec![[48.0, 48.0]], 6.0)));
    match g.triangles(&Budget { triangles: 60, tolerance: 0.03 }) {
        Err(Error::OverBudget { needs, budget: 60, costly }) => {
            assert!(needs > 60);
            assert_eq!(costly[0], [1, 1]);
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(g.triangles(&Budget { triangles: 17, tolerance: 0.03 }), Err(Error::OverBudget { .. })));
    assert!(matches!(g.triangles(&Budget { triangles: MOST_TRIANGLES + 1, tolerance: 0.03 }), Err(Error::Bad { .. })));
}

#[test]
fn collision_is_the_triangles_that_are_drawn() {
    let mut g = hills(2);
    let at = middle(&g);
    checked(&mut g, &Op::Stroke(Stroke::new(Brush::Raise { by: 4.0 }, vec![at], 6.0)));
    let b = built(&g, 2_000, 0.03);
    let polygons = b.polygons(|m| u16::from(m[2] > 1.0));
    assert_eq!(polygons.len(), b.count());
    for (p, f) in polygons.iter().zip(b.faces()) {
        assert_eq!(p.points, f);
    }
    let used: BTreeSet<u16> = polygons.iter().map(|p| p.material).collect();
    assert_eq!(used, BTreeSet::from([0, 1]));
}

#[test]
fn the_ground_compiles_to_the_games_collision() {
    let mut g = hills(1);
    let at = middle(&g);
    let mut mesa = Stroke::new(Brush::Raise { by: 5.0 }, vec![at], 6.0);
    mesa.falloff = Falloff::Constant;
    checked(&mut g, &Op::Stroke(mesa));
    let b = built(&g, 400, 0.05);
    let compiled = collision_build::build(&b.polygons(|_| 0)).expect("it compiles");
    assert_eq!(collision_build::verify::check(&compiled.bsp, 1), Vec::<String>::new());
    assert!(compiled.bsp.surfaces.len() >= b.count());
}

#[test]
fn light_runs_on_over_the_edge_of_a_block() {
    let g = hills(2);
    let b = built(&g, 4_000, 0.05);
    let mut normals: HashMap<[usize; 2], [f32; 3]> = HashMap::new();
    for m in &b.blocks {
        for (s, n) in m.samples.iter().zip(&m.normals) {
            assert_eq!(normals.entry(*s).or_insert(*n), n);
            assert!((n.iter().map(|v| v * v).sum::<f32>() - 1.0).abs() < 1e-5 && n[2] > 0.0);
        }
    }
}
