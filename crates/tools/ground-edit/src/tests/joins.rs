use std::collections::HashMap;

use super::{checked, hills, level, middle};
use crate::{Brush, Budget, Error, Ground, Join, Op, Stroke};

/// A cave's mouth: a leaning, uneven ring of seven corners round `at`.
pub(super) fn mouth(id: &str, [x, y]: [f32; 2], z: f32) -> Join {
    let ring = [[5.3, 0.4], [3.1, 4.2], [-1.0, 5.05], [-4.7, 3.3], [-5.2, -1.9], [-0.6, -4.4], [3.9, -3.15]];
    let outline = ring.iter().enumerate().map(|(k, p)| [x + p[0], y + p[1], z + 0.3 * k as f32]).collect();
    Join { id: id.into(), outline, blend: 3.0 }
}

type Key = [u32; 3];

fn key(p: [f32; 3]) -> Key {
    p.map(f32::to_bits)
}

/// Checks that ground, strips and the pieces' rims meet edge for edge: every
/// edge with nothing on its other side is on the sheet's edge or is one of
/// the outlines' own, whole.
fn assert_closed(g: &Ground) {
    let b = g.triangles(&Budget::default()).expect("triangles");
    let mut edges: HashMap<(Key, Key), usize> = HashMap::new();
    for f in b.faces() {
        for k in 0..3 {
            *edges.entry((key(f[k]), key(f[(k + 1) % 3]))).or_default() += 1;
        }
    }
    let mut rims = Vec::new();
    for j in g.joins() {
        for (k, &p) in j.outline.iter().enumerate() {
            let q = j.outline[(k + 1) % j.outline.len()];
            assert!(
                edges.contains_key(&(key(p), key(q))) != edges.contains_key(&(key(q), key(p))),
                "the strip has edge {k} of \"{}\" once",
                j.id
            );
            rims.extend([(key(p), key(q)), (key(q), key(p))]);
        }
    }
    let (lo, size) = (g.place(0, 0), g.size());
    let bounds = [0, 1].map(|a| [lo[a] as f32, lo[a] as f32 + size[a]]);
    for (&(p, q), &n) in &edges {
        assert_eq!(n, 1);
        if edges.contains_key(&(q, p)) || rims.contains(&(p, q)) {
            continue;
        }
        let border = (0..2).any(|a| p[a] == q[a] && bounds[a].contains(&f32::from_bits(p[a])));
        assert!(border, "a crack from {:?} to {:?}", p.map(f32::from_bits), q.map(f32::from_bits));
    }
}

/// Checks each strip covers exactly what the join took less the piece.
fn assert_filled(g: &Ground) {
    let flat = |t: [[f32; 3]; 3]| {
        let v = t.map(|p| p.map(f64::from));
        ((v[1][0] - v[0][0]) * (v[2][1] - v[0][1]) - (v[1][1] - v[0][1]) * (v[2][0] - v[0][0])) / 2.0
    };
    let mut strips = 0.0;
    for s in g.strips().expect("strips") {
        for t in &s.triangles {
            let area = flat(t.map(|i| s.positions[usize::from(i)]));
            assert!(area > 0.0, "a triangle of \"{}\" faces down", s.id);
            strips += area;
        }
    }
    let pieces: f64 = g
        .joins()
        .iter()
        .map(|j| {
            let p: Vec<[f64; 2]> = j.outline.iter().map(|p| [f64::from(p[0]), f64::from(p[1])]).collect();
            crate::outline::area(&p).abs()
        })
        .sum();
    let cells = (0..g.rows() - 1).flat_map(|r| (0..g.columns() - 1).map(move |c| (c, r)));
    let taken = cells.filter(|&(c, r)| g.bare(c, r)).count() as f64 * 0.25;
    assert!((strips + pieces - taken).abs() < 1e-3, "strips {strips} and pieces {pieces} in {taken}");
}

#[test]
fn a_join_meets_the_piece_corner_for_corner() {
    let mut g = hills(3);
    let at = middle(&g);
    let join = mouth("cave", at, 2.0);
    let change = checked(&mut g, &Op::Join(join.clone()));
    assert!(change.blocks.contains(&[1, 1]));
    assert!(g.bare(96, 96) && !g.hole(96, 96));
    assert_closed(&g);
    assert_filled(&g);
    let strips = g.strips().expect("strips");
    assert!(join.outline.iter().all(|p| strips[0].positions.contains(p)));
    // The same ring the other way round is the same join.
    let mut turned = hills(3);
    let mut back = join;
    back.outline.reverse();
    checked(&mut turned, &Op::Join(back));
    assert_closed(&turned);
    assert_filled(&turned);
}

#[test]
fn the_ground_eases_to_the_height_of_the_rim() {
    let mut g = level(3);
    let mut join = mouth("cave", [48.0, 48.0], 0.0);
    join.outline.iter_mut().for_each(|p| p[2] = 4.0);
    checked(&mut g, &Op::Join(join));
    // Just outside the east corner, then past the blend.
    assert!(g.z(96 + 12, 96) > 3.0, "{}", g.z(108, 96));
    assert_eq!(g.z(96 + 18, 96), 0.0);
}

#[test]
fn a_join_stays_closed_under_later_strokes() {
    let mut g = hills(3);
    let at = middle(&g);
    checked(&mut g, &Op::Join(mouth("cave", at, 2.0)));
    checked(&mut g, &Op::Stroke(Stroke::new(Brush::Raise { by: 3.0 }, vec![[at[0] + 5.0, at[1]]], 6.0)));
    checked(&mut g, &Op::Stroke(Stroke::new(Brush::Hole { fill: false }, vec![[at[0] - 20.0, at[1]]], 3.0)));
    checked(&mut g, &Op::Stroke(Stroke::new(Brush::Hole { fill: true }, vec![[at[0] - 20.0, at[1]]], 4.0)));
    assert_closed(&g);
    assert_filled(&g);
}

#[test]
fn a_rim_that_bends_round_on_itself_still_fills() {
    let mut g = level(3);
    // A thick C, its two ends a cell apart, which walls in ground.
    let c = [
        [-6.0, -6.0], [6.0, -6.0], [6.0, -0.4], [2.2, -0.4], [2.2, -2.5], [-2.5, -2.5],
        [-2.5, 2.5], [2.2, 2.5], [2.2, 0.4], [6.0, 0.4], [6.0, 6.0], [-6.0, 6.0],
    ];
    let outline = c.iter().map(|p| [48.1 + p[0], 48.1 + p[1], 0.5]).collect();
    checked(&mut g, &Op::Join(Join { id: "ring".into(), outline, blend: 0.0 }));
    assert_filled(&g);
    assert_closed(&g);
}

#[test]
fn joining_again_moves_it_and_unjoining_gives_the_ground_back() {
    let mut g = level(3);
    let mut join = mouth("cave", [40.0, 40.0], 0.0);
    join.blend = 0.0;
    let before = g.clone();
    checked(&mut g, &Op::Join(join.clone()));
    join.outline.iter_mut().for_each(|p| p[0] += 12.0);
    checked(&mut g, &Op::Join(join.clone()));
    assert_eq!(g.joins(), [join]);
    assert!(g.bare(104, 80) && !g.bare(76, 80));
    checked(&mut g, &Op::Join(mouth("house", [75.0, 75.0], 1.0)));
    assert_closed(&g);
    checked(&mut g, &Op::Unjoin { id: "house".into() });
    checked(&mut g, &Op::Unjoin { id: "cave".into() });
    assert!(g.joins().is_empty() && !g.bare(104, 80));
    // The cave had no blend, so its block is as it was; the house moved some.
    assert_eq!(g.patch([1, 1]), before.patch([1, 1]));
    assert_ne!(g.patch([2, 2]), before.patch([2, 2]));
}

#[test]
fn a_join_that_cannot_be_made_is_refused_and_changes_nothing() {
    let mut g = level(3);
    checked(&mut g, &Op::Join(mouth("cave", [48.0, 48.0], 0.0)));
    let before = g.clone();
    let named = |outline: &[[f32; 2]]| Join {
        id: "new".into(),
        outline: outline.iter().map(|p| [p[0], p[1], 0.0]).collect(),
        blend: 0.0,
    };
    for (join, why) in [
        (mouth("near", [57.0, 48.0], 0.0), "overlaps"),
        (mouth("out", [3.0, 48.0], 0.0), "leaves the ground"),
        (mouth("", [20.0, 20.0], 0.0), "name"),
        (named(&[[10.0, 10.0], [20.0, 20.0], [20.0, 10.0], [10.0, 20.0]]), "crosses itself"),
        (named(&[[10.0, 10.0], [20.0, 10.0]]), "corners"),
        (named(&[[10.0, 10.0], [20.0, 10.0], [15.0, 10.0]]), "doubles back"),
    ] {
        match g.apply(&Op::Join(join)) {
            Err(Error::Bad { why: said, .. }) => assert!(said.contains(why), "{said}"),
            other => panic!("{why}: {other:?}"),
        }
        assert_eq!(g, before);
    }
    assert!(g.apply(&Op::Unjoin { id: "nobody".into() }).is_err());
}
