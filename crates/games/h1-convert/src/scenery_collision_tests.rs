//! Invented BSPs only: a box-shaped piece and a floor-and-wall level.

use super::*;
use crate::surface_query::{Hit, Outcome, locate, vector};
use tags::collision::{Edge, Surface, Vertex};

/// Builds polygons into `b`: each surface its own vertices and edges, the
/// ring in the order given.
fn add_surface(b: &mut Bsp, plane: u16, ring: &[[f32; 3]]) -> u16 {
    let s = b.surfaces.len() as u16;
    let (e0, v0) = (b.edges.len(), b.vertices.len());
    let n = ring.len();
    for (i, p) in ring.iter().enumerate() {
        b.vertices.push(Vertex {
            point: *p,
            edge: (e0 + i) as u32,
        });
        b.edges.push(Edge {
            start_vertex: (v0 + i) as u16,
            end_vertex: (v0 + (i + 1) % n) as u16,
            forward_edge: (e0 + (i + 1) % n) as u16,
            reverse_edge: (e0 + (i + 1) % n) as u16,
            left_surface: s,
            right_surface: u16::MAX,
        });
    }
    b.surfaces.push(Surface {
        plane,
        first_edge: e0 as u16,
        flags: 0,
        breakable_surface: 0xff,
        material: 0,
    });
    s
}

/// A box, solid inside `[lo, hi]`: node `k` tests face `k` (`+x, -x, +y,
/// -y, +z, -z`), its front an open leaf holding one reference to the
/// face. With `split_top` the top is two surfaces either side of the
/// middle in x, behind a 2D node.
fn cube(lo: [f32; 3], hi: [f32; 3], split_top: bool) -> Bsp {
    let mut b = Bsp::default();
    for k in 0..6usize {
        let a = k / 2;
        let positive = k % 2 == 0;
        let mut n = [0.0; 3];
        n[a] = if positive { 1.0 } else { -1.0 };
        let d = if positive { hi[a] } else { -lo[a] };
        b.planes.push(Plane([n[0], n[1], n[2], d]));
        b.nodes.push(Node3d {
            plane: k as u16,
            back: if k == 5 {
                Child::None
            } else {
                Child::Node(k as u32 + 1)
            },
            front: Child::Leaf(k as u32),
        });
        let at = if positive { hi[a] } else { lo[a] };
        let (ba, ca) = ((a + 1) % 3, (a + 2) % 3);
        let corner = |u: f32, v: f32| {
            let mut p = [0.0; 3];
            p[a] = at;
            p[ba] = u;
            p[ca] = v;
            p
        };
        let quad = |u0: f32, u1: f32, v0: f32, v1: f32| {
            [
                corner(u0, v0),
                corner(u1, v0),
                corner(u1, v1),
                corner(u0, v1),
            ]
        };
        let node = if k == 4 && split_top {
            // +z: (u, v) = (x, y), and x is the first axis after z.
            let mid = (lo[0] + hi[0]) / 2.0;
            let left = add_surface(&mut b, 4, &quad(lo[0], mid, lo[1], hi[1]));
            let right = add_surface(&mut b, 4, &quad(mid, hi[0], lo[1], hi[1]));
            b.nodes_2d.push(Node2d {
                plane: [1.0, 0.0, mid],
                back: Child2d::Surface(left),
                front: Child2d::Surface(right),
            });
            Child2d::Node(b.nodes_2d.len() as u16 - 1)
        } else {
            let s = add_surface(&mut b, k as u16, &quad(lo[ba], hi[ba], lo[ca], hi[ca]));
            Child2d::Surface(s)
        };
        b.leaves.push(Leaf {
            flags: 0,
            ref_count: 1,
            first_ref: b.refs.len() as u32,
        });
        b.refs.push(Bsp2dRef {
            plane: k as u16,
            node: node.raw(),
        });
    }
    b
}

/// A level: solid below `z = 0` and beyond the wall `x = 3`; one open
/// leaf holding the floor's and the wall's references (the wall's
/// flipped: the leaf is on its back).
fn level() -> Bsp {
    let mut b = Bsp {
        nodes: vec![
            Node3d {
                plane: 0,
                back: Child::None,
                front: Child::Node(1),
            },
            Node3d {
                plane: 1,
                back: Child::Leaf(0),
                front: Child::None,
            },
        ],
        planes: vec![Plane([0.0, 0.0, 1.0, 0.0]), Plane([1.0, 0.0, 0.0, 3.0])],
        leaves: vec![Leaf {
            flags: 0,
            ref_count: 2,
            first_ref: 0,
        }],
        ..Bsp::default()
    };
    let floor = add_surface(
        &mut b,
        0,
        &[
            [-50.0, -50.0, 0.0],
            [3.0, -50.0, 0.0],
            [3.0, 50.0, 0.0],
            [-50.0, 50.0, 0.0],
        ],
    );
    let wall = add_surface(
        &mut b,
        0x8001,
        &[
            [3.0, -50.0, 0.0],
            [3.0, -50.0, 20.0],
            [3.0, 50.0, 20.0],
            [3.0, 50.0, 0.0],
        ],
    );
    b.refs = vec![
        Bsp2dRef {
            plane: 0,
            node: Child2d::Surface(floor).raw(),
        },
        Bsp2dRef {
            plane: 0x8001,
            node: Child2d::Surface(wall).raw(),
        },
    ];
    b
}

fn hit(b: &Bsp, from: [f32; 3], to: [f32; 3]) -> Hit {
    match vector(b, from, to).outcome {
        Outcome::Hit(h) => h,
        o => panic!("{from:?} to {to:?}: {o:?}"),
    }
}

fn near(a: [f64; 3], b: [f32; 3]) -> bool {
    (0..3).all(|k| (a[k] - f64::from(b[k])).abs() < 1e-5)
}

#[test]
fn a_placement_turns_yaw_then_pitch_then_roll() {
    use std::f32::consts::FRAC_PI_2;
    let x = [1.0, 0.0, 0.0];
    let y = [0.0, 1.0, 0.0];
    assert!(near(
        Pose::placement([0.0; 3], [FRAC_PI_2, 0.0, 0.0]).point(x),
        y
    ));
    // Pitch tips forward up.
    assert!(near(
        Pose::placement([0.0; 3], [0.0, FRAC_PI_2, 0.0]).point(x),
        [0.0, 0.0, 1.0]
    ));
    // Roll turns left up.
    assert!(near(
        Pose::placement([0.0; 3], [0.0, 0.0, FRAC_PI_2]).point(y),
        [0.0, 0.0, 1.0]
    ));
    // Yaw first turns forward onto the pitch axis.
    let p = Pose::placement([1.0, 2.0, 3.0], [FRAC_PI_2, FRAC_PI_2, 0.0]);
    assert!(near(p.point(x), [1.0, 3.0, 3.0]));
    assert!(near(p.point(y), [1.0, 2.0, 2.0]));
    // `then` is composition.
    let a = Pose::placement([5.0, 0.0, 0.0], [0.3, 0.2, 0.1]);
    let b = Pose::placement([0.0, 1.0, 0.0], [0.7, -0.4, 1.2]);
    let q = [0.25, -1.5, 2.0];
    let c = a.then(&b).point(q);
    let ab = a.point(b.point(q).map(|v| v as f32));
    assert!((0..3).all(|k| (c[k] - ab[k]).abs() < 1e-4), "{c:?} {ab:?}");
}

#[test]
fn the_test_cube_is_a_valid_bsp_whose_faces_are_hit() {
    let c = cube([-1.0; 3], [1.0; 3], true);
    assert_eq!(c.validate(1), Vec::<String>::new());
    let h = hit(&c, [0.5, 0.2, 3.0], [0.5, 0.2, -3.0]);
    assert_eq!((h.t, h.surface), (1.0 / 3.0, 5));
    let h = hit(&c, [-0.5, 0.2, 3.0], [-0.5, 0.2, -3.0]);
    assert_eq!(h.surface, 4);
    assert_eq!(locate(&c, [0.0; 3]), None);
}

/// Every surface of `b` is hit where it is from just in front of it,
/// coming in along its plane's normal.
fn every_surface_is_hit_in_place(b: &Bsp) {
    for s in 0..b.surfaces.len() {
        let ring = b.surface_ring(s);
        let c: [f32; 3] = std::array::from_fn(|k| {
            ring.iter().map(|&v| b.vertices[v].point[k]).sum::<f32>() / ring.len() as f32
        });
        let sf = b.surfaces[s];
        let p = b.planes[usize::from(sf.plane & 0x7fff)].0;
        let sign = if sf.plane & 0x8000 != 0 { -1.0 } else { 1.0 };
        let n = [p[0] * sign, p[1] * sign, p[2] * sign];
        let from = std::array::from_fn(|k| c[k] + n[k]);
        let to = std::array::from_fn(|k| c[k] - 0.5 * n[k]);
        let h = hit(b, from, to);
        assert_eq!(h.surface, s, "surface {s} at {c:?}");
        assert!((h.t - 2.0 / 3.0).abs() < 1e-4, "surface {s}: t {}", h.t);
    }
}

#[test]
fn a_moved_bsp_finds_every_surface_where_it_went() {
    let c = cube([-1.0, -0.5, -0.25], [1.0, 0.5, 0.75], true);
    every_surface_is_hit_in_place(&c);
    for rotation in [
        [0.7, 0.4, 1.1],
        [std::f32::consts::FRAC_PI_2, 0.0, 0.0],
        [2.5, -1.2, 0.3],
    ] {
        let pose = Pose::placement([10.0, -5.0, 3.0], rotation);
        let m = transformed(&c, &pose).unwrap();
        assert_eq!(m.validate(1), Vec::<String>::new(), "{rotation:?}");
        assert_eq!(m.nodes_2d.len(), 1, "one reference, one 2D node");
        every_surface_is_hit_in_place(&m);
        // Solid where the box went.
        let inside = pose.point([0.5, 0.2, 0.1]).map(|v| v as f32);
        assert_eq!(locate(&m, inside), None, "{rotation:?}");
        let outside = pose.point([0.5, 0.2, 1.0]).map(|v| v as f32);
        assert!(locate(&m, outside).is_some(), "{rotation:?}");
    }
}

/// A rock: a box turned 45 degrees about z, its centre at
/// `(2.5, 0, 0.5)`, reaching past the wall at `x = 3` and below the floor.
fn rock() -> (Bsp, Pose) {
    let pose = Pose::placement([2.5, 0.0, 0.5], [std::f32::consts::FRAC_PI_4, 0.0, 0.0]);
    (
        transformed(&cube([-1.0; 3], [1.0; 3], true), &pose).unwrap(),
        pose,
    )
}

#[test]
fn a_merged_rock_is_solid_and_hit_and_the_level_is_unchanged_around_it() {
    let before = level();
    let mut b = before.clone();
    let (rock, pose) = rock();
    let n = b.surfaces.len();
    let merged = merge(&mut b, &rock, 0).unwrap();
    assert_eq!(b.validate(1), Vec::<String>::new());
    // The box reaches the level's one open leaf.
    assert_eq!(merged.slots, 1);
    assert_eq!(merged.stand_ins.len(), b.leaves.len() - before.leaves.len());
    assert!(merged.stand_ins.iter().all(|&l| l == 0));
    // The level's own blocks come first, unchanged.
    assert_eq!(b.surfaces[..n], before.surfaces[..]);
    assert_eq!(b.planes[..2], before.planes[..]);
    assert!(b.surfaces[n..].iter().all(|s| s.material == 0));

    // Inside the rock: solid. Beside it, above the floor: open.
    assert!(locate(&before, [2.5, 0.0, 1.0]).is_some());
    assert_eq!(locate(&b, [2.5, 0.0, 1.0]), None);
    assert!(locate(&b, [1.3, 1.0, 1.0]).is_some());
    assert!(locate(&b, [-5.0, 0.0, 1.0]).is_some());

    // From above, the rock's top, not the floor under it.
    let top = pose.point([0.3, 0.2, 1.0]).map(|v| v as f32);
    let h = hit(&b, [top[0], top[1], 5.0], [top[0], top[1], -5.0]);
    assert!(h.surface >= n, "{h:?}");
    assert!((h.t - 0.35).abs() < 1e-4, "{h:?}");
    assert_eq!(
        hit(&before, [top[0], top[1], 5.0], [top[0], top[1], -5.0]).surface,
        0
    );
    // Inside the rock's box but off the rock: the floor (the level leaf's
    // reference carried into the piece's open leaf).
    let h = hit(&b, [1.3, 1.0, 5.0], [1.3, 1.0, -5.0]);
    assert_eq!((h.surface, h.t), (0, 0.5));
    // ... and the wall, from between the rock and the wall.
    let h = hit(&b, [2.7, 1.3, 1.0], [5.0, 1.3, 1.0]);
    assert_eq!(h.surface, 1, "{h:?}");
    assert!((h.t - 0.3 / 2.3).abs() < 1e-5);
    // A side of the rock, from the open side.
    let h = hit(&b, [-2.0, 0.3, 1.0], [5.0, 0.3, 1.0]);
    assert!(h.surface >= n, "{h:?}");
    // Away from the rock, every hit as before.
    for (from, to) in [
        ([-5.0, 3.0, 5.0], [-5.0, 3.0, -5.0]),
        ([0.0, -10.0, 1.0], [10.0, -10.0, 1.0]),
        ([-20.0, 20.0, 2.0], [1.0, -1.0, -1.0]),
    ] {
        assert_eq!(vector(&b, from, to), vector(&before, from, to), "{from:?}");
    }
}

#[test]
fn the_structure_mopp_returns_the_rock_where_it_stands() {
    let mut b = level();
    let n = b.surfaces.len();
    let (rock, pose) = rock();
    merge(&mut b, &rock, 0).unwrap();
    let code = mopp::Code::parse(&mopp::build_structure(&b)).unwrap();
    let top = pose.point([0.3, 0.2, 1.0]).map(|v| v as f32);
    let keys = mopp::query_aabb(
        &code,
        &mopp::Aabb {
            min: [top[0] - 0.1, top[1] - 0.1, top[2] - 0.1],
            max: [top[0] + 0.1, top[1] + 0.1, top[2] + 0.1],
        },
    )
    .unwrap();
    let rock_keys: Vec<_> = (n..b.surfaces.len())
        .map(mopp::geom::structure_key)
        .filter(|k| keys.contains(k))
        .collect();
    assert!(!rock_keys.is_empty(), "{keys:x?}");
}

#[test]
fn merged_surfaces_keep_their_source_material_assignment() {
    let mut level = level();
    let count = level.surfaces.len();
    let (mut rock, _) = rock();
    for (i, surface) in rock.surfaces.iter_mut().enumerate() {
        surface.material = (i % 2 + 2) as u16;
    }
    super::merge_materials(&mut level, &rock, |i| i, None).unwrap();
    let expected: Vec<_> = rock.surfaces.iter().map(|s| s.material).collect();
    let actual: Vec<_> = level.surfaces[count..].iter().map(|s| s.material).collect();
    assert_eq!(actual, expected);
}

#[test]
fn two_overlapping_rocks_are_both_solid() {
    let mut b = level();
    let (first, _) = rock();
    let second = transformed(
        &cube([-1.0; 3], [1.0; 3], false),
        &Pose::placement([1.0, 0.5, 0.8], [0.3, 0.2, -0.4]),
    )
    .unwrap();
    merge(&mut b, &first, 0).unwrap();
    let leaves = b.leaves.len();
    let again = merge(&mut b, &second, 0).unwrap();
    assert!(again.slots > 1, "the second rock meets the first's leaves");
    assert!(again.stand_ins.iter().all(|&l| l < leaves));
    assert_eq!(b.validate(1), Vec::<String>::new());
    assert_eq!(locate(&b, [2.5, 0.0, 1.0]), None);
    assert_eq!(locate(&b, [1.0, 0.5, 0.8]), None);
    assert!(locate(&b, [-3.0, 0.0, 1.0]).is_some());
    // The floor between and beyond them still found.
    let h = hit(&b, [-3.0, -3.0, 5.0], [-3.0, -3.0, -5.0]);
    assert_eq!(h.surface, 0);
}

#[test]
fn a_rock_in_solid_ground_adds_nothing() {
    let mut b = level();
    let before = b.clone();
    let deep = transformed(
        &cube([-1.0; 3], [1.0; 3], false),
        &Pose::placement([0.0, 0.0, -10.0], [0.0; 3]),
    )
    .unwrap();
    assert_eq!(merge(&mut b, &deep, 0).unwrap(), Merged::default());
    assert_eq!(b, before);
}

#[test]
fn a_merge_that_does_not_fit_changes_nothing() {
    let mut b = level();
    b.planes
        .resize(MAX_FLAGGED - 4, Plane([0.0, 0.0, 1.0, -100.0]));
    let before = b.clone();
    let (rock, _) = rock();
    assert!(matches!(
        merge(&mut b, &rock, 0),
        Err(Error::TooBig { what: "plane", .. })
    ));
    assert_eq!(b, before);
}

fn r(plane: u16, node: u16) -> Bsp2dRef {
    Bsp2dRef { plane, node }
}

#[test]
fn a_run_already_in_the_block_is_shared_and_a_new_one_overlaps_its_tail() {
    let (a, b, c, d, e) = (r(0, 1), r(1, 2), r(2, 3), r(3, 4), r(4, 5));
    let mut refs = vec![a, b, c];
    let mut runs = Runs::new(&refs);
    // Already there: nothing written.
    assert_eq!(runs.place(&mut refs, &[vec![b, c]]).unwrap(), 1);
    assert_eq!(refs.len(), 3);
    // Starts with the block's tail: only the rest written.
    assert_eq!(runs.place(&mut refs, &[vec![c, d]]).unwrap(), 2);
    assert_eq!(refs, [a, b, c, d]);
    // The order that overlaps more is taken.
    assert_eq!(runs.place(&mut refs, &[vec![e, d], vec![d, e]]).unwrap(), 3);
    assert_eq!(refs, [a, b, c, d, e]);
    // Either order already in the block is found.
    assert_eq!(runs.place(&mut refs, &[vec![b, a], vec![a, b]]).unwrap(), 0);
    assert_eq!(refs.len(), 5);
}

#[test]
fn a_run_past_65535_starts_wide_and_one_past_the_leafs_23_bits_is_refused() {
    let mut refs = vec![r(0, 1); 0x10000];
    let mut runs = Runs::new(&refs);
    // A leaf's flags byte carries the start's bits 16 to 22.
    assert_eq!(runs.place(&mut refs, &[vec![r(1, 1)]]).unwrap(), 0x10000);
    assert_eq!(runs.place(&mut refs, &[vec![r(2, 1), r(3, 1)]]).unwrap(), 0x10001);
    assert_eq!(refs.len(), 0x10003);

    let mut refs = vec![r(0, 1); LEAF_FIRST_LIMIT as usize];
    let mut runs = Runs { at: HashMap::new() };
    assert!(matches!(
        runs.place(&mut refs, &[vec![r(1, 1)]]),
        Err(Error::TooBig { what: "2D reference", value: LEAF_FIRST_LIMIT, max }) if max == LEAF_FIRST_LIMIT - 1
    ));
    assert_eq!(refs.len(), LEAF_FIRST_LIMIT as usize);
}

/// `level()` with `pad` copies of its floor reference before its own: the
/// block's tail, and so every run a merge writes, as without them.
fn padded_level(pad: usize) -> Bsp {
    let mut b = level();
    let mut refs = vec![b.refs[0]; pad];
    refs.extend_from_slice(&b.refs);
    b.refs = refs;
    b.leaves[0].first_ref = pad as u32;
    b
}

#[test]
fn a_merge_writes_each_leafs_run_once_not_the_pieces_block_and_copies() {
    let before = level();
    let mut b = before.clone();
    let (rock, _) = rock();
    merge(&mut b, &rock, 0).unwrap();
    assert_eq!(b.validate(1), Vec::<String>::new());
    let new = &b.leaves[before.leaves.len()..];
    let held: usize = new.iter().map(|l| usize::from(l.ref_count)).sum();
    // A leaf of the rock holds one reference of its own; more is carried.
    let carrying: usize = new
        .iter()
        .filter(|l| l.ref_count > 1)
        .map(|l| usize::from(l.ref_count))
        .sum();
    assert!(carrying > 0);
    let grew = b.refs.len() - before.refs.len();
    assert!(grew <= held, "{grew} of {held}");
    // Appending the piece's block and then a copy for each carrying leaf
    // would have grown it by more.
    assert!(grew < rock.refs.len() + carrying, "{grew}");
    // Each copied leaf still holds a reference of the rock's own.
    for (j, l) in new.iter().enumerate() {
        let run = &b.refs[l.first_ref as usize..][..usize::from(l.ref_count)];
        assert!(
            run.iter()
                .any(|x| usize::from(x.plane & 0x7fff) >= before.planes.len()),
            "leaf {j}: {run:?}"
        );
    }
}

#[test]
fn a_merge_past_65535_references_writes_wide_leaves_read_back_whole() {
    let (rock, pose) = rock();
    let mut b = padded_level(MAX_INDEX + 2);
    let start = b.refs.len();
    merge(&mut b, &rock, 0).unwrap();
    assert!(b.refs.len() > start);
    assert_eq!(b.validate(1), Vec::<String>::new());
    let new = &b.leaves[1..];
    assert!(new.iter().any(|l| l.ref_count > 0 && l.first_ref > 0xffff));
    // Halo 2's encoding: bits 16 to 22 in the flags byte, read back whole.
    let back = Bsp::decode_blocks(&b.encode_blocks(0x8010_0000), 0x8010_0000, 0).unwrap();
    assert_eq!(back.leaves, b.leaves);
    let top = pose.point([0.3, 0.2, 1.0]).map(|v| v as f32);
    let h = hit(&back, [top[0], top[1], 5.0], [top[0], top[1], -5.0]);
    assert!((h.t - 0.35).abs() < 1e-4, "{h:?}");
}

/// `level()` with its open leaf cut in four by `x = 2` and `y = 0`, each
/// quarter holding the floor's and the wall's references.
fn quartered_level() -> Bsp {
    let mut b = level();
    b.planes.push(Plane([1.0, 0.0, 0.0, 2.0]));
    b.planes.push(Plane([0.0, 1.0, 0.0, 0.0]));
    b.nodes[1].back = Child::Node(2);
    b.nodes.push(Node3d { plane: 2, back: Child::Node(3), front: Child::Node(4) });
    for k in 0..2u32 {
        b.nodes.push(Node3d { plane: 3, back: Child::Leaf(2 * k), front: Child::Leaf(2 * k + 1) });
    }
    b.leaves = vec![b.leaves[0]; 4];
    b
}

/// The leaves the engine's sphere walk (`0x001ddea0`) arrives at, in
/// order, once per path: both children of every node the sphere straddles.
fn sphere_leaves(b: &Bsp, c: [f32; 3], r: f32) -> Vec<u32> {
    fn walk(b: &Bsp, ch: Child, c: [f32; 3], r: f32, out: &mut Vec<u32>) {
        match ch {
            Child::None => {}
            Child::Leaf(l) => out.push(l),
            Child::Node(n) => {
                let node = b.nodes[n as usize];
                let [x, y, z, d] = b.planes[usize::from(node.plane)].0;
                let s = x * c[0] + y * c[1] + z * c[2] - d;
                if s < r {
                    walk(b, node.back, c, r, out);
                }
                if s > -r {
                    walk(b, node.front, c, r, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(b, Child::Node(0), c, r, &mut out);
    out
}

#[test]
fn a_piece_across_many_level_leaves_gets_a_copy_cut_to_each_and_the_level_stays_a_tree() {
    let before = quartered_level();
    assert_eq!(before.validate(1), Vec::<String>::new());
    let mut b = before.clone();
    let (rock, pose) = rock();
    let merged = merge(&mut b, &rock, 0).unwrap();
    assert_eq!(b.validate(1), Vec::<String>::new());
    // The rock's box (centre (2.5, 0)) reaches all four quarters.
    assert_eq!(merged.slots, 4);
    // A tree: no node has two parents.
    assert_eq!(crate::collision::shape(&b).2, 1);
    crate::collision::check_bounds(&b).unwrap();
    // Each copy is cut to its quarter, behind only the box planes its
    // quarter crosses: fewer nodes than four whole trees and their gates.
    let added = b.nodes.len() - before.nodes.len();
    assert!(added < 4 * (rock.nodes.len() + 6), "{added}");
    // The quarters with x < 2 reach past the box on -x, +z and one y side
    // (three gates each), those with x >= 2 on +z and one y side (two);
    // the rock's bottom face (z = -0.5) cuts no quarter above the floor.
    assert!(added <= 3 + 3 + 2 + 2 + 4 * (rock.nodes.len() - 1), "{added}");
    // Each new leaf stands in its own quarter.
    let quarter = |p: [f32; 3]| usize::from(p[0] >= 2.0) * 2 + usize::from(p[1] >= 0.0);
    assert_eq!(merged.stand_ins.len(), b.leaves.len() - before.leaves.len());

    // A sphere over the whole rock arrives at each copied leaf once, as
    // in a BSP built whole: none is walked again through another quarter.
    let visits = sphere_leaves(&b, [2.5, 0.0, 0.5], 3.0);
    let copied: Vec<u32> = visits.iter().copied().filter(|&l| l as usize >= before.leaves.len()).collect();
    let mut once = copied.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(copied.len(), once.len(), "{copied:?}");
    assert!(!once.is_empty());

    // Solid inside the rock in every quarter, open beside it, and the
    // floor found off it.
    for (x, y) in [(1.8, -0.3), (1.8, 0.3), (2.2, -0.3), (2.2, 0.3)] {
        assert_eq!(locate(&b, [x, y, 0.5]), None, "({x}, {y})");
    }
    for (x, y) in [(1.3, -1.0), (1.3, 1.0), (2.9, -1.3), (2.9, 1.3)] {
        let at = locate(&b, [x, y, 0.5]).expect("open beside the rock");
        let leaf = at;
        let host = if leaf < before.leaves.len() { leaf } else { merged.stand_ins[leaf - before.leaves.len()] };
        assert_eq!(host, quarter([x, y, 0.5]), "({x}, {y})");
        let h = hit(&b, [x, y, 5.0], [x, y, -5.0]);
        assert_eq!((h.surface, h.t), (0, 0.5), "({x}, {y})");
    }
    let top = pose.point([0.3, 0.2, 1.0]).map(|v| v as f32);
    let h = hit(&b, [top[0], top[1], 5.0], [top[0], top[1], -5.0]);
    assert!((h.t - 0.35).abs() < 1e-4, "{h:?}");
}

#[test]
fn a_rock_over_another_rock_keeps_the_level_a_tree() {
    let mut b = quartered_level();
    let (first, _) = rock();
    let second = transformed(
        &cube([-1.0; 3], [1.0; 3], false),
        &Pose::placement([1.8, 0.4, 0.8], [0.3, 0.2, -0.4]),
    )
    .unwrap();
    merge(&mut b, &first, 0).unwrap();
    let first_leaves = b.leaves.len() as u32;
    let again = merge(&mut b, &second, 0).unwrap();
    assert!(again.slots > 4, "the second rock meets the first's leaves");
    assert_eq!(b.validate(1), Vec::<String>::new());
    assert_eq!(crate::collision::shape(&b).2, 1);
    let visits = sphere_leaves(&b, [2.0, 0.2, 0.6], 3.0);
    let mut seen = std::collections::HashSet::new();
    // The first rock's leaves now host the second's gates and are reached
    // through them too; the second's own leaves once each.
    for l in visits.iter().filter(|&&l| l >= first_leaves) {
        assert!(seen.insert(*l), "leaf {l} walked twice");
    }
    assert_eq!(locate(&b, [2.5, 0.0, 1.0]), None);
    assert_eq!(locate(&b, [1.8, 0.4, 0.8]), None);
}

/// [`level`] with its floor three tiles (`x` from -50 to -25, -25 to 0,
/// 0 to 3) behind a 2D tree, as a compiled floor is: the level and the
/// tiles' surfaces.
fn tiled_level() -> (Bsp, [u16; 3]) {
    let mut b = level();
    b.surfaces.clear();
    b.edges.clear();
    b.vertices.clear();
    let tile = |b: &mut Bsp, x0: f32, x1: f32| {
        add_surface(b, 0, &[[x0, -50.0, 0.0], [x1, -50.0, 0.0], [x1, 50.0, 0.0], [x0, 50.0, 0.0]])
    };
    let t = [tile(&mut b, -50.0, -25.0), tile(&mut b, -25.0, 0.0), tile(&mut b, 0.0, 3.0)];
    let wall = add_surface(
        &mut b,
        0x8001,
        &[[3.0, -50.0, 0.0], [3.0, -50.0, 20.0], [3.0, 50.0, 20.0], [3.0, 50.0, 0.0]],
    );
    // The floor's 2D space is (x, y); the front (`+0xe`) at `x - d >= 0`.
    b.nodes_2d = vec![
        Node2d { plane: [1.0, 0.0, 0.0], back: Child2d::Node(1), front: Child2d::Surface(t[2]) },
        Node2d { plane: [1.0, 0.0, -25.0], back: Child2d::Surface(t[0]), front: Child2d::Surface(t[1]) },
    ];
    b.refs = vec![r(0, Child2d::Node(0).raw()), r(0x8001, Child2d::Surface(wall).raw())];
    (b, t)
}

/// The references of `b`'s leaves from leaf `from` on.
fn runs_from(b: &Bsp, from: usize) -> Vec<Bsp2dRef> {
    b.leaves[from..]
        .iter()
        .filter(|l| l.ref_count > 0)
        .flat_map(|l| b.refs[l.first_ref as usize..][..usize::from(l.ref_count)].iter().copied())
        .collect()
}

#[test]
fn a_carried_floor_names_only_the_tiles_its_cell_reaches() {
    let (before, t) = tiled_level();
    assert_eq!(before.validate(1), Vec::<String>::new());
    let mut b = before.clone();
    let (rock, _) = rock();
    merge(&mut b, &rock, 0).unwrap();
    assert_eq!(b.validate(1), Vec::<String>::new());
    let carried: Vec<_> = runs_from(&b, before.leaves.len())
        .into_iter()
        .filter(|x| x.plane & 0x7fff == 0)
        .collect();
    // The rock's box spans x 1.0 to 4.0: only the tile from 0 to 3, each
    // time straight to it, never the floor's whole 2D tree.
    assert!(!carried.is_empty());
    assert!(carried.iter().all(|x| x.node == Child2d::Surface(t[2]).raw()), "{carried:?}");
    // Rays still find it beside the rock, and the far tiles as before.
    let h = hit(&b, [1.3, 1.0, 5.0], [1.3, 1.0, -5.0]);
    assert_eq!((h.surface, h.t), (usize::from(t[2]), 0.5));
    for x in [-30.0, -5.0] {
        let (from, to) = ([x, 3.0, 5.0], [x, 3.0, -5.0]);
        assert_eq!(vector(&b, from, to), vector(&before, from, to), "{x}");
    }
    // A sphere over the rock tests the far tiles only from the level's
    // own leaf, not from each of the rock's leaves on the floor.
    let far: usize = runs_from(&b, before.leaves.len())
        .iter()
        .filter(|x| x.node == Child2d::Node(0).raw())
        .count();
    assert_eq!(far, 0);
}

#[test]
fn a_pocket_keeps_the_objects_centre_open_and_nothing_else() {
    let before = level();
    let mut b = before.clone();
    let (rock, pose) = rock();
    let centre = pose.point([0.0, 0.0, 0.0]).map(|v| v as f32);
    let merged = merge_materials(&mut b, &rock, |i| i, Some(centre)).unwrap();
    assert_eq!(b.validate(1), Vec::<String>::new());
    assert_eq!(crate::collision::shape(&b).2, 1);
    // The centre is open, in the level leaf's cluster, with no
    // references; the rock round it solid.
    let l = locate(&b, centre).expect("the centre is open");
    assert_eq!(merged.stand_ins[l - before.leaves.len()], 0);
    assert_eq!(b.leaves[l].ref_count, 0);
    for d in [[0.1, 0.0, 0.0], [0.0, -0.1, 0.0], [0.0, 0.0, 0.5]] {
        let p = std::array::from_fn(|k| centre[k] + d[k]);
        assert_eq!(locate(&b, p), None, "{p:?}");
    }
    // A ray from above still stops on the rock's top, through the centre
    // too.
    let top = pose.point([0.3, 0.2, 1.0]).map(|v| v as f32);
    let h = hit(&b, [top[0], top[1], 5.0], [top[0], top[1], -5.0]);
    assert!(h.surface >= before.surfaces.len() && (h.t - 0.35).abs() < 1e-4, "{h:?}");
    let h = hit(&b, [centre[0], centre[1], 5.0], [centre[0], centre[1], -5.0]);
    assert!(h.surface >= before.surfaces.len(), "{h:?}");
}

#[test]
fn the_location_searches_of_solid_centres_are_refused_by_name_over_the_budget() {
    use crate::convert::halo1::check_placement_searches;
    let (rock, pose) = rock();
    let centre = pose.point([0.0, 0.0, 0.0]).map(|v| v as f32);
    let spheres = vec![
        ("tree".to_string(), [9.0, 9.0, 1.0], [-5.0, 0.0, 1.0], 2.0),
        ("rock".to_string(), [2.5, 0.0, 0.5], centre, 2.0),
    ];
    // Merged without a pocket, the rock's centre is solid: its search
    // counts; the tree's centre is open and does not.
    let mut solid = level();
    merge(&mut solid, &rock, 0).unwrap();
    let tests = crate::collision::sphere_walk(&solid, centre, 2.0).surface_tests;
    assert!(tests > 0);
    let (name, why) = check_placement_searches(&solid, &spheres, tests - 1).unwrap_err();
    assert_eq!(name, "rock");
    assert!(why.contains("1 placed objects") && why.contains(&format!("make {tests} ")), "{why}");
    check_placement_searches(&solid, &spheres, tests).unwrap();
    // With the pocket nothing is searched.
    let mut open = level();
    merge_materials(&mut open, &rock, |i| i, Some(centre)).unwrap();
    check_placement_searches(&open, &spheres, 0).unwrap();
}

/// The merge runs over the wide form; on a retail level it is narrowed
/// back, and the two agree.
#[test]
fn the_wide_merge_narrowed_back_is_the_retail_merge() {
    let (rock, _) = rock();
    let mut b = level();
    let mut w = level_geo::wide_bsp::from_tags(&b);
    let retail = merge(&mut b, &rock, 0).unwrap();
    let wide = merge_wide(&mut w, &rock, |_| 0, None).unwrap();
    assert!(retail.slots > 0);
    assert_eq!(wide, retail);
    assert_eq!(narrow(&w, b.unknown_00).unwrap(), b);
}

/// A level past a `u16` field merges in the wide form; narrowing it back
/// refuses the field by name.
#[test]
fn a_level_past_a_u16_field_merges_wide_and_does_not_narrow() {
    let mut b = level();
    b.planes.resize(MAX_FLAGGED - 4, Plane([0.0, 0.0, 1.0, -100.0]));
    let (rock, _) = rock();
    let mut w = level_geo::wide_bsp::from_tags(&b);
    let m = merge_wide(&mut w, &rock, |_| 0, None).unwrap();
    assert!(m.slots > 0);
    assert!(w.nodes.iter().any(|n| n.plane > MAX_FLAGGED as u32), "a gate past the flagged u16");
    assert!(matches!(narrow(&w, 0), Err(Error::TooBig { what: "plane", .. })));
}
