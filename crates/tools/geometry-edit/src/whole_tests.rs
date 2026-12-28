//! The whole-BSP edits on invented terrain: two grids side by side that
//! share the seam at x = 5 as separate copies, as two clusters do.
use map::TagId;
use mesh_edit::fixtures::grid;
use mesh_edit::{Falloff, Mesh, MeshOp, SelectHow, SelectMode, SliceKeep};

use super::*;
use crate::target::TargetKind;

fn cl(i: u32) -> Target {
    Target::new(TargetKind::Cluster, TagId(1), i)
}

/// Terrain z = 0 from x = 0 to 10 and y = 0 to 10, in two clusters split
/// at x = 5.
fn terrain() -> [Mesh; 2] {
    let a = grid(5, 10, 1.0);
    let mut b = grid(5, 10, 1.0);
    b.apply(&MeshOp::Mode { mode: SelectMode::Vert }).unwrap();
    b.apply(&MeshOp::SelectAll).unwrap();
    b.apply(&MeshOp::Transform {
        matrix: [[1.0, 0.0, 0.0, 5.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]],
        pivot: None,
    })
    .unwrap();
    [a, b]
}

fn refs(m: &[Mesh; 2]) -> Vec<(Target, &Mesh)> {
    vec![(cl(0), &m[0]), (cl(1), &m[1])]
}

fn run(m: &mut [Mesh; 2], steps: Steps) {
    for (t, ops) in steps {
        for op in ops {
            m[t.index as usize].apply(&op).unwrap();
        }
    }
}

/// Faces whose centre is within the box, in cluster `i`.
fn faces_in(m: &Mesh, lo: [f32; 2], hi: [f32; 2]) -> Vec<u32> {
    m.face_ids()
        .filter(|&f| {
            let c = m.face_center(f);
            (lo[0]..=hi[0]).contains(&c[0]) && (lo[1]..=hi[1]).contains(&c[1])
        })
        .map(|f| f.0)
        .collect()
}

/// A 2 by 2 block of faces round (5, 5), across the seam, selected.
fn select_plateau(m: &mut [Mesh; 2]) {
    for (i, ids) in [faces_in(&m[0], [4.0, 4.0], [5.0, 6.0]), faces_in(&m[1], [5.0, 4.0], [6.0, 6.0])]
        .into_iter()
        .enumerate()
    {
        m[i].apply(&MeshOp::Mode { mode: SelectMode::Face }).unwrap();
        m[i].apply(&MeshOp::Select { ids, how: SelectHow::Set }).unwrap();
    }
}

fn z_at(m: &[Mesh; 2], x: f32, y: f32) -> Vec<f32> {
    m.iter()
        .flat_map(|mesh| mesh.vert_ids().map(move |v| (mesh.position(v), ())))
        .filter(|(p, _)| (p[0] - x).abs() < 1e-4 && (p[1] - y).abs() < 1e-4)
        .map(|(p, _)| p[2])
        .collect()
}

#[test]
fn a_soft_raise_pulls_the_neighbours_by_the_falloff_curve_across_the_seam() {
    let mut m = terrain();
    select_plateau(&mut m);
    // The plateau is x 4..6 and y 4..6 (two cells wide, across the seam).
    let steps = Whole::new(&refs(&m)).raise(2.0, None, 3.0, Falloff::Smooth);
    run(&mut m, steps);
    // The selection rose by the whole distance, both copies of the seam.
    for (x, y) in [(4.0, 4.0), (5.0, 5.0), (6.0, 6.0), (5.0, 4.0)] {
        for z in z_at(&m, x, y) {
            assert!((z - 2.0).abs() < 1e-4, "({x},{y}) at {z}");
        }
    }
    // A vertex d from the selection rises by 2 * smooth(d / 3).
    for (x, y, d) in [(7.0f32, 5.0f32, 1.0f32), (8.0, 5.0, 2.0), (5.0, 8.0, 2.0), (1.0, 5.0, 3.0)] {
        let want = 2.0 * Falloff::Smooth.weight(d / 3.0);
        let got = z_at(&m, x, y);
        assert!(!got.is_empty());
        for z in got {
            assert!((z - want).abs() < 1e-4, "({x},{y}) {z} vs {want}");
        }
    }
    // Both copies of a seam vertex outside the selection agree: no crack.
    let seam = z_at(&m, 5.0, 8.0);
    assert_eq!(seam.len(), 2);
    assert!((seam[0] - seam[1]).abs() < 1e-6);
    // Beyond the radius nothing moved.
    assert_eq!(z_at(&m, 9.0, 9.0), vec![0.0]);
}

#[test]
fn no_radius_moves_the_selection_alone() {
    let mut m = terrain();
    select_plateau(&mut m);
    let steps = Whole::new(&refs(&m)).raise(1.0, None, 0.0, Falloff::Smooth);
    run(&mut m, steps);
    assert_eq!(z_at(&m, 5.0, 5.0), vec![1.0, 1.0]);
    assert_eq!(z_at(&m, 7.0, 5.0), vec![0.0]);
}

#[test]
fn a_soft_scale_and_rotate_use_one_pivot_for_every_cluster() {
    let mut m = terrain();
    select_plateau(&mut m);
    let scale = [[2.0, 0.0, 0.0, 0.0], [0.0, 2.0, 0.0, 0.0], [0.0, 0.0, 2.0, 0.0]];
    let steps = Whole::new(&refs(&m)).soft_transform(scale, None, 0.0, Falloff::Constant);
    run(&mut m, steps);
    // About the centre (5, 5): the seam vertex (5, 4) goes to (5, 3), both
    // copies, joining the two already there.
    assert_eq!(z_at(&m, 5.0, 4.0).len(), 0);
    assert_eq!(z_at(&m, 5.0, 3.0).len(), 4);
}

#[test]
fn the_top_of_a_mountain_is_selected_by_its_normal_and_grown_and_shrunk() {
    let mut m = terrain();
    select_plateau(&mut m);
    let steps = Whole::new(&refs(&m)).raise(2.0, None, 0.0, Falloff::Smooth);
    run(&mut m, steps);
    // One top face picked, then every linked face within 10 degrees of it.
    for (i, ids) in [faces_in(&m[0], [4.4, 4.4], [4.6, 4.6]), vec![]].into_iter().enumerate() {
        m[i].apply(&MeshOp::Mode { mode: SelectMode::Face }).unwrap();
        m[i].apply(&MeshOp::Select { ids, how: SelectHow::Set }).unwrap();
    }
    let steps = Whole::new(&refs(&m)).select_normal(None, 10.0, true);
    run(&mut m, steps);
    let n: usize = m.iter().map(|x| x.selection().faces().count()).sum();
    assert_eq!(n, 4, "the plateau's four cells, over both clusters");
    // The cliffs around it face sideways: not within 10 degrees of up.
    let all = Whole::new(&refs(&m)).select_normal(Some([0.0, 0.0, 1.0]), 10.0, false);
    run(&mut m, all);
    let n: usize = m.iter().map(|x| x.selection().faces().count()).sum();
    assert!(n > 4, "the flat ground around is up too: {n}");

    // Grow by one ring over the seam, then shrink back.
    let steps = Whole::new(&refs(&m)).select_normal(None, 10.0, true);
    run(&mut m, steps);
    let before: usize = m.iter().map(|x| x.selection().faces().count()).sum();
    let steps = Whole::new(&refs(&m)).shrink();
    run(&mut m, steps);
    let shrunk: usize = m.iter().map(|x| x.selection().faces().count()).sum();
    assert!(shrunk < before, "{shrunk} < {before}");
    let steps = Whole::new(&refs(&m)).grow();
    run(&mut m, steps);
    let grown: usize = m.iter().map(|x| x.selection().faces().count()).sum();
    assert!(grown > shrunk, "{grown} > {shrunk}");
}

#[test]
fn smoothing_rounds_off_a_plateau_edge_and_keeps_the_seam_closed() {
    let mut m = terrain();
    select_plateau(&mut m);
    let steps = Whole::new(&refs(&m)).raise(2.0, None, 0.0, Falloff::Smooth);
    run(&mut m, steps);
    let top = |m: &[Mesh; 2]| z_at(m, 5.0, 5.0)[0];
    let ring = |m: &[Mesh; 2]| z_at(m, 6.0, 5.0)[0];
    let (top0, ring0) = (top(&m), ring(&m));
    let steps = Whole::new(&refs(&m)).smooth(6, 0.5, 2.0, Falloff::Smooth);
    run(&mut m, steps);
    assert!(top(&m) < top0, "the dome is lower at its middle");
    assert!(ring(&m) != ring0);
    // Every position that exists twice still agrees.
    for (x, y) in [(5.0, 3.0), (5.0, 5.0), (5.0, 7.0), (5.0, 9.0)] {
        let z = z_at(&m, x, y);
        assert_eq!(z.len(), 2, "({x},{y})");
        assert!((z[0] - z[1]).abs() < 1e-6, "{z:?}");
    }
}

#[test]
fn a_brush_raises_flattens_and_pinches_under_its_radius_only() {
    let mut m = terrain();
    let steps = Whole::new(&refs(&m)).dab(Dab::Raise, [5.0, 5.0, 0.0], 2.0, 1.0, Falloff::Linear, [0.0, 0.0, 1.0]);
    run(&mut m, steps);
    assert_eq!(z_at(&m, 5.0, 5.0), vec![1.0, 1.0]);
    assert!((z_at(&m, 6.0, 5.0)[0] - 0.5).abs() < 1e-5);
    assert_eq!(z_at(&m, 8.0, 5.0), vec![0.0]);
    let steps = Whole::new(&refs(&m)).dab(Dab::Flatten, [5.0, 5.0, 0.0], 2.0, 1.0, Falloff::Constant, [0.0, 0.0, 1.0]);
    run(&mut m, steps);
    assert_eq!(z_at(&m, 5.0, 5.0), vec![0.0, 0.0]);
    let steps = Whole::new(&refs(&m)).dab(Dab::Pinch, [5.0, 5.0, 0.0], 3.0, 0.5, Falloff::Constant, [0.0, 0.0, 1.0]);
    run(&mut m, steps);
    // (7,5) moved halfway to the centre: to (6,5).
    assert!(m.iter().any(|x| x.vert_ids().any(|v| (x.position(v)[0] - 6.0).abs() < 1e-4 && (x.position(v)[1] - 5.0).abs() < 1e-4)));
}

#[test]
fn a_sphere_selection_paints_faces_across_the_seam() {
    let m = terrain();
    let steps = Whole::new(&refs(&m)).select_sphere([5.0, 5.0, 0.0], 1.0, SelectHow::Set);
    let mut m = m;
    run(&mut m, steps);
    let n: Vec<usize> = m.iter().map(|x| x.selection().faces().count()).collect();
    assert_eq!(n, vec![2, 2], "the four cells round (5,5)");
}

#[test]
fn a_sphere_dab_with_remove_takes_faces_off_the_selection() {
    let mut m = terrain();
    select_plateau(&mut m);
    let steps = Whole::new(&refs(&m)).select_sphere([4.5, 4.5, 0.0], 0.2, SelectHow::Remove);
    run(&mut m, steps);
    let n: Vec<usize> = m.iter().map(|x| x.selection().faces().count()).collect();
    assert_eq!(n, vec![1, 2], "the cell at (4.5, 4.5) let go");
}

/// The terrain seen from straight above: x and y over 10.
fn top_down(p: [f32; 3]) -> Option<[f32; 2]> {
    Some([p[0] / 10.0, p[1] / 10.0])
}

#[test]
fn a_box_on_the_picture_selects_across_the_seam_and_a_lasso_its_inside() {
    let mut m = terrain();
    // The box from (4, 4) to (6, 6): four cells, two each side.
    let steps = Whole::new(&refs(&m)).select_screen(top_down, &[[0.4, 0.4], [0.6, 0.6]], SelectMode::Face, SelectHow::Set, None);
    run(&mut m, steps);
    let n: Vec<usize> = m.iter().map(|x| x.selection().faces().count()).collect();
    assert_eq!(n, vec![2, 2]);
    // A lasso triangle round (1..3, 1..3) only: the box's faces go.
    let lasso = [[0.05, 0.05], [0.49, 0.05], [0.05, 0.49]];
    let steps = Whole::new(&refs(&m)).select_screen(top_down, &lasso, SelectMode::Face, SelectHow::Set, None);
    run(&mut m, steps);
    let n: Vec<usize> = m.iter().map(|x| x.selection().faces().count()).collect();
    // Cells with every corner inside x + y <= 5.4 (from x, y >= 0.5): (1,1), (1,2), (2,1).
    assert_eq!(n, vec![3, 0]);
}

#[test]
fn a_box_takes_only_what_faces_the_eye() {
    let mut m = terrain();
    let all = [[0.0, 0.0], [1.0, 1.0]];
    let below = Whole::new(&refs(&m)).select_screen(top_down, &all, SelectMode::Vert, SelectHow::Set, Some([5.0, 5.0, -10.0]));
    assert!(below.iter().all(|(_, ops)| !ops.iter().any(|op| matches!(op, MeshOp::Select { .. }))), "the floor faces up, away from an eye below");
    let above = Whole::new(&refs(&m)).select_screen(top_down, &all, SelectMode::Vert, SelectHow::Set, Some([5.0, 5.0, 10.0]));
    run(&mut m, above);
    assert_eq!(m.iter().map(|x| x.selection().verts().count()).sum::<usize>(), 2 * 66);
}

#[test]
fn a_ray_finds_the_cluster_face_and_texture_coordinate_under_it() {
    let m = terrain();
    let hit = Whole::new(&refs(&m)).hit([7.5, 2.5, 5.0], [0.0, 0.0, -1.0]).unwrap();
    assert_eq!(hit.target, cl(1));
    assert!((hit.t - 5.0).abs() < 1e-5);
    assert!((hit.uv[0] - 0.5).abs() < 1e-5 && (hit.uv[1] - 0.25).abs() < 1e-5, "{:?}", hit.uv);
    assert_eq!(hit.normal, [0.0, 0.0, 1.0]);
    assert!(Whole::new(&refs(&m)).hit([20.0, 2.5, 5.0], [0.0, 0.0, -1.0]).is_none());
}

#[test]
fn in_shape_reads_a_box_either_way_round_and_a_polygon() {
    assert!(in_shape([0.5, 0.5], &[[1.0, 1.0], [0.0, 0.0]]));
    assert!(!in_shape([1.5, 0.5], &[[0.0, 0.0], [1.0, 1.0]]));
    let l = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.5, 0.2], [0.0, 1.0]];
    assert!(in_shape([0.9, 0.5], &l));
    assert!(!in_shape([0.5, 0.5], &l), "the notch is outside");
}

#[test]
fn a_copy_just_duplicated_moves_without_the_faces_it_lies_on() {
    let mut m = terrain();
    select_plateau(&mut m);
    // A copy of cluster 0's two faces, in place; the copy is selected.
    m[0].apply(&MeshOp::Duplicate { offset: [0.0; 3] }).unwrap();
    m[1].apply(&MeshOp::SelectNone).unwrap();
    let before = m[0].face_count();
    let up = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 1.0]];
    let steps = Whole::new(&refs(&m)).soft_transform(up, None, 0.0, Falloff::Smooth);
    run(&mut m, steps);
    assert_eq!(m[0].face_count(), before);
    // (4.5, 5) is the copy's edge and the ground's: one of each, one moved.
    let mut zs = z_at(&m, 4.0, 5.0);
    zs.sort_by(f32::total_cmp);
    assert_eq!(zs.first(), Some(&0.0), "the ground under the copy stays: {zs:?}");
    assert_eq!(zs.last(), Some(&1.0), "the copy moved: {zs:?}");
}

fn select_ids(m: &mut Mesh, ids: Vec<u32>) {
    m.apply(&MeshOp::Mode { mode: SelectMode::Face }).unwrap();
    m.apply(&MeshOp::Select { ids, how: SelectHow::Set }).unwrap();
}

/// The open edges the terrain has more than its own border.
fn opened(m: &[Mesh; 2], before: &mesh_edit::seal::Seal) -> usize {
    let now = mesh_edit::seal::seal(&[&m[0], &m[1]]);
    let added = now.added_since(before, 0);
    added.open.len() + added.non_manifold.len()
}

#[test]
fn a_pull_over_a_seam_leaves_no_wall_inside() {
    let mut m = terrain();
    let before = mesh_edit::seal::seal(&[&m[0], &m[1]]);
    select_plateau(&mut m);
    let faces = m[0].face_count() + m[1].face_count();
    let pull = Pull { distance: 1.0, taper: 0.0, axis: None, alone: false };
    let steps = Whole::new(&refs(&m)).pull(pull);
    run(&mut m, steps);
    // Round a two by two block: eight sides, and none along the seam.
    assert_eq!(m[0].face_count() + m[1].face_count(), faces + 8);
    assert_eq!(opened(&m, &before), 0);
    assert_eq!(z_at(&m, 5.0, 5.0), vec![1.0, 1.0]);
}

#[test]
fn a_tapered_pull_narrows_the_far_end_about_the_middle_of_both_clusters() {
    let mut m = terrain();
    select_plateau(&mut m);
    let pull = Pull { distance: 2.0, taper: 0.5, axis: None, alone: false };
    let steps = Whole::new(&refs(&m)).pull(pull);
    run(&mut m, steps);
    for (x, y) in [(4.5, 4.5), (5.5, 5.5), (4.5, 5.5)] {
        assert_eq!(z_at(&m, x, y), vec![2.0], "({x}, {y})");
    }
    // The foot stays where it was.
    assert_eq!(z_at(&m, 4.0, 4.0), vec![0.0]);
}

#[test]
fn faces_pulled_alone_stand_apart() {
    let mut m = terrain();
    select_plateau(&mut m);
    let faces = m[0].face_count() + m[1].face_count();
    let pull = Pull { distance: 1.0, taper: 0.2, axis: None, alone: true };
    let steps = Whole::new(&refs(&m)).pull(pull);
    run(&mut m, steps);
    assert_eq!(m[0].face_count() + m[1].face_count(), faces + 16);
    // Each top is 0.8 wide about its own cell's middle.
    assert_eq!(z_at(&m, 4.9, 4.9), vec![1.0]);
    assert_eq!(z_at(&m, 5.1, 4.9), vec![1.0]);
    assert_eq!(m.iter().map(|x| x.selection().faces().count()).sum::<usize>(), 4);
}

#[test]
fn a_slice_cuts_the_edge_next_door_too() {
    let mut m = terrain();
    let before = mesh_edit::seal::seal(&[&m[0], &m[1]]);
    // One cell of the left cluster, on the seam.
    let ids = faces_in(&m[0], [4.0, 4.0], [5.0, 5.0]);
    select_ids(&mut m[0], ids);
    select_ids(&mut m[1], Vec::new());
    let cut = Cut { point: [0.0, 4.5, 0.0], normal: [0.0, 1.0, 0.0], keep: SliceKeep::Both, fill: false };
    let places = Whole::new(&refs(&m)).places();
    let steps = Whole::new(&refs(&m)).slice(cut).unwrap();
    run(&mut m, steps);
    assert!(opened(&m, &before) > 0, "the cluster next door still has its edge whole");
    let steps = Whole::new(&refs(&m)).stitch(&[cl(0)], &places);
    assert_eq!(steps.len(), 1);
    run(&mut m, steps);
    assert_eq!(opened(&m, &before), 0);
    // Stitched once, there is nothing left to do.
    assert!(Whole::new(&refs(&m)).stitch(&[cl(0)], &places).is_empty());
    assert_eq!(z_at(&m, 5.0, 4.5).len(), 2);
    // A plane that misses the selection says so.
    let miss = Cut { point: [0.0, 9.5, 0.0], ..cut };
    assert!(Whole::new(&refs(&m)).slice(miss).unwrap_err().contains("does not cross"));
}

#[test]
fn a_half_is_copied_over_the_other_across_the_seam() {
    let mut m = terrain();
    select_plateau(&mut m);
    // Raise the row in front of y = 5 alone, then copy it over the other.
    for v in m[0].vert_ids().collect::<Vec<_>>() {
        let p = m[0].position(v);
        if p == [4.0, 6.0, 0.0] {
            m[0].apply(&MeshOp::MoveVerts { moves: vec![(v.0, [4.0, 6.0, 3.0])] }).unwrap();
        }
    }
    let steps = Whole::new(&refs(&m)).copy_half([0.0, 5.0, 0.0], [0.0, 1.0, 0.0]).unwrap();
    run(&mut m, steps);
    assert!(z_at(&m, 4.0, 4.0).contains(&3.0), "the corner is mirrored");
}

#[test]
fn a_piece_goes_over_the_seam_and_stops_at_a_valley() {
    let mut m = terrain();
    select_plateau(&mut m);
    let steps = Whole::new(&refs(&m)).pull(Pull { distance: 1.0, taper: 0.0, axis: None, alone: false });
    run(&mut m, steps);
    let top = m[0].face_ids().find(|&f| m[0].face_center(f)[2] > 0.9).unwrap();
    let within = mesh_edit::connected::Connected::default();
    let steps = Whole::new(&refs(&m)).select_piece((cl(0), top), within, SelectHow::Set);
    run(&mut m, steps);
    let count = |m: &[Mesh; 2]| m.iter().map(|x| x.selection().faces().count()).sum::<usize>();
    assert_eq!(count(&m), 12, "four tops and eight sides, over both clusters");
    // Picked again it goes, and the ground is the rest of the level.
    let steps = Whole::new(&refs(&m)).select_piece((cl(0), top), within, SelectHow::Toggle);
    run(&mut m, steps);
    assert_eq!(count(&m), 0);
    let ground = m[1].face_ids().find(|&f| m[1].face_center(f)[2] == 0.0).unwrap();
    let steps = Whole::new(&refs(&m)).select_piece((cl(1), ground), within, SelectHow::Set);
    run(&mut m, steps);
    assert_eq!(count(&m), 96);
}

/// The same ground as triangles, which is how a disc has it.
fn triangle_terrain() -> [Mesh; 2] {
    let mut m = terrain();
    for mesh in &mut m {
        mesh.apply_all(&[MeshOp::Mode { mode: SelectMode::Face }, MeshOp::SelectAll, MeshOp::Triangulate, MeshOp::SelectNone]).unwrap();
    }
    m
}

/// The edge of `m` between two places.
fn edge_between(m: &Mesh, p: [f32; 2], q: [f32; 2]) -> mesh_edit::EdgeId {
    let is = |v, w: [f32; 2]| {
        let at = m.position(v);
        (at[0] - w[0]).abs() < 1e-4 && (at[1] - w[1]).abs() < 1e-4
    };
    m.edge_ids().find(|&e| {
        let [a, b] = m.edge_verts(e);
        (is(a, p) && is(b, q)) || (is(a, q) && is(b, p))
    }).expect("an edge there")
}

/// A cut leaves the pieces of the border edges it came to open, as those
/// edges were, and nothing on the seam or inside.
fn only_the_border_is_open(m: &[Mesh; 2], before: &mesh_edit::seal::Seal, pieces: usize) {
    let now = mesh_edit::seal::seal(&[&m[0], &m[1]]);
    let added = now.added_since(before, 0);
    assert!(added.is_sealed(), "{added:?}");
    let new: Vec<_> = now.open.iter().filter(|e| !before.open.contains(e)).collect();
    assert_eq!(new.len(), pieces, "{new:?}");
    let on_border = |x: f32| new.iter().filter(|e| e.iter().all(|p| (p[0] - x).abs() < 1e-5)).count();
    assert_eq!([on_border(0.0), on_border(10.0)], [pieces / 2; 2], "{new:?}");
}

#[test]
fn a_cut_through_triangles_goes_over_the_seam_and_keeps_it_closed() {
    let mut m = triangle_terrain();
    let before = mesh_edit::seal::seal(&[&m[0], &m[1]]);
    let faces = m[1].face_count();
    // Something else was picked next door: the cut is what is left.
    select_ids(&mut m[1], vec![0]);
    let edge = edge_between(&m[0], [2.0, 4.0], [2.0, 5.0]);
    let places = Whole::new(&refs(&m)).places();
    let steps = Whole::new(&refs(&m)).cut(cl(0), edge, 1, 0.5).unwrap();
    assert_eq!(steps.len(), 2, "it stopped at the seam");
    run(&mut m, steps);
    assert_eq!(z_at(&m, 5.0, 4.5).len(), 2, "both copies of the seam have the corner");
    assert_eq!(z_at(&m, 9.0, 4.5).len(), 1);
    only_the_border_is_open(&m, &before, 4);
    // Five cells of two triangles, each three now.
    assert_eq!(m[1].face_count(), faces + 5 * 4);
    for mesh in &m {
        assert_eq!(mesh.selection().edges().count(), 10);
        assert!(mesh.face_ids().all(|f| mesh.face_len(f) == 3));
    }
    assert!(Whole::new(&refs(&m)).stitch(&[cl(0), cl(1)], &places).is_empty(), "nothing is left to stitch");
}

#[test]
fn several_cuts_through_triangles_all_go_over_the_seam() {
    let mut m = triangle_terrain();
    let before = mesh_edit::seal::seal(&[&m[0], &m[1]]);
    let edge = edge_between(&m[1], [7.0, 4.0], [7.0, 5.0]);
    let steps = Whole::new(&refs(&m)).cut(cl(1), edge, 3, 0.5).unwrap();
    run(&mut m, steps);
    for y in [4.25, 4.5, 4.75] {
        assert_eq!(z_at(&m, 5.0, y).len(), 2, "at {y}");
        assert_eq!(z_at(&m, 0.0, y).len(), 1, "at {y}");
    }
    only_the_border_is_open(&m, &before, 8);
    assert!(m.iter().all(|mesh| mesh.selection().edges().count() == 30));
}

#[test]
fn a_cut_through_four_sided_faces_still_goes_round_their_ring() {
    let mut m = terrain();
    m[1].apply(&MeshOp::SelectNone).unwrap();
    let edge = edge_between(&m[0], [2.0, 4.0], [2.0, 5.0]);
    let steps = Whole::new(&refs(&m)).cut(cl(0), edge, 2, 0.5).unwrap();
    assert_eq!(steps, vec![(cl(0), vec![MeshOp::LoopCut { edge, cuts: 2, factor: 0.5 }])]);
}

#[test]
fn flatten_lays_the_selection_on_one_plane_and_leaves_the_rest() {
    let mut m = triangle_terrain();
    let before = mesh_edit::seal::seal(&[&m[0], &m[1]]);
    select_plateau(&mut m);
    assert!(Whole::new(&refs(&m)).flatten(0.0, Falloff::Smooth).is_empty(), "flat already");
    // A bump on the seam.
    let steps = Whole::new(&refs(&m)).dab(Dab::Raise, [5.0, 5.0, 0.0], 1.5, 1.0, Falloff::Smooth, [0.0, 0.0, 1.0]);
    run(&mut m, steps);
    assert!(z_at(&m, 5.0, 5.0)[0] > 0.5);
    let outside = z_at(&m, 5.0, 2.0);
    let steps = Whole::new(&refs(&m)).flatten(0.0, Falloff::Smooth);
    run(&mut m, steps);
    let whole = refs(&m);
    let whole = Whole::new(&whole);
    let (n, c) = (whole.mean_normal(), whole.centre().unwrap());
    let off = |p: &Vec3| math::dot(math::sub(*p, c), n).abs();
    assert!(whole.selected_points().iter().all(|p| off(p) < 1e-4));
    assert_eq!(z_at(&m, 5.0, 2.0), outside, "only what is selected is flattened");
    assert_eq!(opened(&m, &before), 0);
}

#[test]
fn smooth_and_flatten_work_on_triangles_over_a_seam() {
    let mut m = triangle_terrain();
    let before = mesh_edit::seal::seal(&[&m[0], &m[1]]);
    select_plateau(&mut m);
    let steps = Whole::new(&refs(&m)).raise(2.0, None, 0.0, Falloff::Smooth);
    run(&mut m, steps);
    assert_eq!(z_at(&m, 5.0, 5.0), vec![2.0, 2.0]);
    let steps = Whole::new(&refs(&m)).smooth(3, 0.5, 0.0, Falloff::Smooth);
    run(&mut m, steps);
    let z = z_at(&m, 5.0, 5.0);
    assert!(z[0] < 2.0 && (z[0] - z[1]).abs() < 1e-6, "{z:?}");
    assert_eq!(z_at(&m, 5.0, 2.0), vec![0.0, 0.0], "only what is selected is smoothed");
    let steps = Whole::new(&refs(&m)).dab(Dab::Flatten, [5.0, 5.0, 0.0], 3.0, 1.0, Falloff::Constant, [0.0, 0.0, 1.0]);
    run(&mut m, steps);
    for mesh in &m {
        assert!(mesh.vert_ids().all(|v| mesh.position(v)[2].abs() < 1e-5));
    }
    assert_eq!(opened(&m, &before), 0);
}
