//! Edit mode's tools on invented meshes (`mesh_edit::fixtures`): what
//! each key applies with the panel's parameters, picking, box and loop
//! selection, the mode switch, the gizmo's matrix and the overlay.

use geometry_edit::mesh_edit::fixtures::{self, Caps};
use geometry_edit::mesh_edit::{DeleteWhat, EdgeId, MergeAt, Mesh, MeshOp, SelectHow, SelectMode, VertId};
use scenario_edit::geometry::Ray;

use super::*;

/// grid(3, 3): vert `(i, j)` is `j * 4 + i` at `(i, j, 0)`; face `(i, j)`
/// is `j * 3 + i`.
fn grid() -> Mesh {
    fixtures::grid(3, 3, 1.0)
}

fn edge(m: &Mesh, a: u32, b: u32) -> EdgeId {
    m.find_edge(VertId(a), VertId(b)).expect("an edge of the fixture")
}

fn ok(m: &mut Mesh, ops: &[MeshOp]) {
    for op in ops {
        m.apply(op).unwrap_or_else(|e| panic!("{op:?}: {e:?}"));
    }
}

fn select(m: &mut Mesh, mode: SelectMode, ids: &[u32]) {
    ok(
        m,
        &[
            MeshOp::Mode { mode },
            MeshOp::Select {
                ids: ids.to_vec(),
                how: SelectHow::Set,
            },
        ],
    );
}

fn verts(m: &Mesh) -> Vec<u32> {
    m.selection().verts().map(|v| v.0).collect()
}

fn edges(m: &Mesh) -> Vec<u32> {
    m.selection().edges().map(|e| e.0).collect()
}

fn faces(m: &Mesh) -> Vec<u32> {
    m.selection().faces().map(|f| f.0).collect()
}

/// The one op `key` applies.
fn op(key: ToolKey, p: &ToolParams, m: &Mesh, hover: Option<EdgeId>) -> MeshOp {
    match key_ops(key, p, m, hover) {
        Ok(Dispatch::Ops(ops)) => {
            assert_eq!(ops.len(), 1, "{key:?}: {ops:?}");
            ops.into_iter().next().unwrap()
        }
        other => panic!("{key:?} applies no op: {other:?}"),
    }
}

/// A click at `ray`, applied.
fn click(m: &mut Mesh, ray: &Ray, extend: bool) {
    let ops = click_ops(m, ray, extend);
    ok(m, &ops);
}

fn down(x: f32, y: f32) -> Ray {
    Ray {
        origin: [x, y, 5.0],
        dir: [0.0, 0.0, -1.0],
    }
}

fn params() -> ToolParams {
    ToolParams {
        extrude: 0.75,
        inset_thickness: 0.2,
        inset_depth: -0.05,
        inset_individual: true,
        bevel_width: 0.15,
        cuts: 3,
        cut_factor: 0.25,
        subdivide_cuts: 2,
        merge_at: MergeAt::Last,
        weld_distance: 0.03,
        delete: None,
        quad_angle: 7.0,
        retopo_faces: 300,
        retopo_sharp: 40.0,
        simplify_ratio: 0.25,
        unwrap_angle: 50.0,
        unwrap_margin: 0.02,
    }
}

#[test]
fn each_key_dispatches_its_op_with_the_panels_params() {
    let p = params();
    let mut m = grid();
    select(&mut m, SelectMode::Face, &[4]);
    let hover = edge(&m, 5, 6);

    // The transforms are the gizmo's.
    for (key, grab) in [
        (ToolKey::Move, Grab::Move),
        (ToolKey::Rotate, Grab::Rotate),
        (ToolKey::Scale, Grab::Scale),
    ] {
        assert_eq!(key_ops(key, &p, &m, None), Ok(Dispatch::Gizmo(grab)));
    }
    // E: the faces, along their normal by the panel's distance.
    assert_eq!(
        op(ToolKey::Extrude, &p, &m, None),
        MeshOp::ExtrudeFaces {
            offset: [0.0, 0.0, 0.75]
        }
    );
    assert_eq!(
        op(ToolKey::Inset, &p, &m, None),
        MeshOp::Inset {
            thickness: 0.2,
            depth: -0.05,
            individual: true
        }
    );
    assert_eq!(op(ToolKey::Bevel, &p, &m, None), MeshOp::Bevel { width: 0.15 });
    // Ctrl+R: through the edge under the cursor.
    assert_eq!(
        op(ToolKey::LoopCut, &p, &m, Some(hover)),
        MeshOp::LoopCut {
            edge: hover,
            cuts: 3,
            factor: 0.25
        }
    );
    assert_eq!(op(ToolKey::Subdivide, &p, &m, None), MeshOp::Subdivide { cuts: 2 });
    assert_eq!(op(ToolKey::Merge, &p, &m, None), MeshOp::Merge { at: MergeAt::Last });
    assert_eq!(op(ToolKey::Weld, &p, &m, None), MeshOp::Weld { distance: 0.03 });
    assert_eq!(op(ToolKey::TrisToQuads, &p, &m, None), MeshOp::TrisToQuads { angle: 7.0 });
    assert_eq!(op(ToolKey::Fill, &p, &m, None), MeshOp::Fill { verts: None });
    assert_eq!(op(ToolKey::Duplicate, &p, &m, None), MeshOp::Duplicate { offset: [0.0; 3] });
    for (key, plain) in [
        (ToolKey::Dissolve, MeshOp::Dissolve),
        (ToolKey::Triangulate, MeshOp::Triangulate),
        (ToolKey::Flip, MeshOp::Flip),
        (ToolKey::RecalcNormals, MeshOp::RecalcNormals),
        (ToolKey::All, MeshOp::SelectAll),
        (ToolKey::Deselect, MeshOp::SelectNone),
        (ToolKey::Invert, MeshOp::SelectInvert),
        (ToolKey::Linked, MeshOp::SelectLinked),
        (ToolKey::More, MeshOp::SelectMore),
        (ToolKey::Less, MeshOp::SelectLess),
        (ToolKey::Vert, MeshOp::Mode { mode: SelectMode::Vert }),
        (ToolKey::Edge, MeshOp::Mode { mode: SelectMode::Edge }),
        (ToolKey::Face, MeshOp::Mode { mode: SelectMode::Face }),
    ] {
        assert_eq!(op(key, &p, &m, None), plain);
    }
}

#[test]
fn delete_takes_the_modes_kind_unless_the_panel_names_one() {
    let mut p = params();
    let mut m = grid();
    for (mode, what) in [
        (SelectMode::Vert, DeleteWhat::Verts),
        (SelectMode::Edge, DeleteWhat::Edges),
        (SelectMode::Face, DeleteWhat::Faces),
    ] {
        ok(&mut m, &[MeshOp::Mode { mode }]);
        assert_eq!(op(ToolKey::Delete, &p, &m, None), MeshOp::Delete { what });
    }
    p.delete = Some(DeleteWhat::OnlyFaces);
    assert_eq!(
        op(ToolKey::Delete, &p, &m, None),
        MeshOp::Delete {
            what: DeleteWhat::OnlyFaces
        }
    );
}

#[test]
fn extrude_in_edge_mode_extrudes_the_edges_along_their_faces_normal() {
    let p = params();
    let mut m = grid();
    let rim = edge(&m, 0, 1);
    select(&mut m, SelectMode::Edge, &[rim.0]);
    let extrude = op(ToolKey::Extrude, &p, &m, None);
    assert_eq!(
        extrude,
        MeshOp::ExtrudeEdges {
            offset: [0.0, 0.0, 0.75]
        }
    );
    let before = m.counts();
    ok(&mut m, &[extrude]);
    let after = m.counts();
    assert_eq!((after.0, after.2), (before.0 + 2, before.2 + 1), "a wall on the rim edge");
}

#[test]
fn a_loop_cut_without_a_hovered_edge_takes_the_selected_one_or_says_why() {
    let p = params();
    let mut m = grid();
    assert!(key_ops(ToolKey::LoopCut, &p, &m, None).is_err(), "nothing to cut through");
    let (a, b) = (edge(&m, 5, 6), edge(&m, 9, 10));
    select(&mut m, SelectMode::Edge, &[b.0, a.0]);
    let cut = op(ToolKey::LoopCut, &p, &m, None);
    assert_eq!(
        cut,
        MeshOp::LoopCut {
            edge: a.min(b),
            cuts: 3,
            factor: 0.25
        }
    );
    // The kernel takes it: three loops across the ring of three quads.
    let before = m.counts();
    ok(&mut m, &[cut]);
    assert_eq!(m.counts().2, before.2 + 9);
}

#[test]
fn f_bridges_two_selected_boundary_chains_and_fills_anything_else() {
    // cylinder(4, 3) without its middle row: two tubes across a gap, as
    // `mesh-edit`'s own bridge test.
    let p = params();
    let mut m = fixtures::cylinder(4, 3, 1.0, 3.0, Caps::Open);
    select(&mut m, SelectMode::Face, &[4, 5, 6, 7]);
    ok(&mut m, &[MeshOp::Delete { what: DeleteWhat::Faces }]);
    let (lower, upper) = (m.edge_loop(edge(&m, 4, 5)), m.edge_loop(edge(&m, 8, 9)));
    assert_eq!((lower.len(), upper.len()), (4, 4));
    // An edge beside them has two faces, and is passed over.
    let beside = edge(&m, 0, 4);
    let ids: Vec<u32> = lower.iter().chain(&upper).chain([&beside]).map(|e| e.0).collect();
    select(&mut m, SelectMode::Edge, &ids);
    let (a, b) = (*lower.iter().min().unwrap(), *upper.iter().min().unwrap());
    let fill = op(ToolKey::Fill, &p, &m, None);
    assert_eq!(
        fill,
        MeshOp::Bridge {
            a: a.min(b),
            b: a.max(b)
        }
    );
    ok(&mut m, &[fill]);
    assert_eq!(m.counts(), (16, 28, 12));

    // One chain is a hole to fill; an edge with two faces is no boundary.
    let mut m = fixtures::cylinder(4, 3, 1.0, 3.0, Caps::Open);
    let rim: Vec<u32> = m.edge_loop(edge(&m, 0, 1)).iter().map(|e| e.0).collect();
    select(&mut m, SelectMode::Edge, &rim);
    assert_eq!(op(ToolKey::Fill, &p, &m, None), MeshOp::Fill { verts: None });
    let mut m = grid();
    let inner = [edge(&m, 5, 6).0, edge(&m, 9, 10).0];
    select(&mut m, SelectMode::Edge, &inner);
    assert_eq!(bridge_pair(&m), None);
}

#[test]
fn the_keymap_binds_each_chord_once_and_names_the_modeling_keys() {
    for (i, (chord, _)) in KEYMAP.iter().enumerate() {
        assert!(
            KEYMAP[..i].iter().all(|(c, _)| c != chord),
            "{} is bound twice",
            chord.label()
        );
    }
    let chord = |key: &'static str, ctrl: bool| Chord {
        key,
        ctrl,
        shift: false,
        alt: false,
    };
    for (key, ctrl, command) in [
        ("G", false, ToolKey::Move),
        ("R", false, ToolKey::Rotate),
        ("S", false, ToolKey::Scale),
        ("E", false, ToolKey::Extrude),
        ("I", false, ToolKey::Inset),
        ("B", true, ToolKey::Bevel),
        ("R", true, ToolKey::LoopCut),
        ("X", false, ToolKey::Delete),
        ("M", false, ToolKey::Merge),
        ("F", false, ToolKey::Fill),
        ("1", false, ToolKey::Vert),
        ("2", false, ToolKey::Edge),
        ("3", false, ToolKey::Face),
    ] {
        assert_eq!(bound(chord(key, ctrl)), Some(command), "{key}");
    }
    // A chord needs exactly its modifiers: Ctrl+E is not extrude.
    assert_eq!(bound(chord("E", true)), None);
    assert_eq!(chord_of(ToolKey::Bevel).map(|c| c.label()), Some("Ctrl+B".to_owned()));
    assert_eq!(chord_of(ToolKey::Subdivide), None);
}

#[test]
fn a_mode_switch_keeps_the_selection_mapping() {
    let p = params();
    let mut m = grid();
    select(&mut m, SelectMode::Face, &[4]);
    // Face 4 is the middle quad: verts 5, 6, 9 and 10.
    let ring = [edge(&m, 5, 6).0, edge(&m, 6, 10).0, edge(&m, 9, 10).0, edge(&m, 5, 9).0];
    let mut ring_sorted = ring.to_vec();
    ring_sorted.sort();

    let to_vert = op(ToolKey::Vert, &p, &m, None);
    ok(&mut m, &[to_vert]);
    assert_eq!(m.selection().mode(), SelectMode::Vert);
    assert_eq!(verts(&m), vec![5, 6, 9, 10]);
    assert_eq!(faces(&m), vec![4], "its corners still select the face");

    let to_edge = op(ToolKey::Edge, &p, &m, None);
    ok(&mut m, &[to_edge]);
    assert_eq!(m.selection().mode(), SelectMode::Edge);
    assert_eq!(edges(&m), ring_sorted);

    let to_face = op(ToolKey::Face, &p, &m, None);
    ok(&mut m, &[to_face]);
    assert_eq!(m.selection().mode(), SelectMode::Face);
    assert_eq!(faces(&m), vec![4]);
    assert_eq!(verts(&m), vec![5, 6, 9, 10]);
}

#[test]
fn a_click_picks_the_element_under_the_ray_by_mode() {
    let mut m = grid();
    // Over the middle quad, nearest its (1, 1) corner and its lower edge.
    let ray = down(1.4, 1.1);
    assert_eq!(pick(&m, SelectMode::Face, &ray), Some(4));
    assert_eq!(pick(&m, SelectMode::Vert, &ray), Some(5));
    assert_eq!(pick(&m, SelectMode::Edge, &ray), Some(edge(&m, 5, 6).0));
    assert_eq!(pick(&m, SelectMode::Face, &down(9.0, 9.0)), None);

    // Vertex mode: a click sets, Ctrl toggles, a click on nothing clears.
    assert_eq!(
        click_ops(&m, &ray, false),
        vec![MeshOp::Select {
            ids: vec![5],
            how: SelectHow::Set
        }]
    );
    click(&mut m, &ray, false);
    click(&mut m, &down(2.2, 2.1), true);
    assert_eq!(verts(&m), vec![5, 10]);
    click(&mut m, &ray, true);
    assert_eq!(verts(&m), vec![10], "Ctrl on a selected vertex takes it out");
    assert_eq!(click_ops(&m, &down(9.0, 9.0), true), Vec::new());
    assert_eq!(click_ops(&m, &down(9.0, 9.0), false), vec![MeshOp::SelectNone]);

    // Face mode: the click is the face.
    ok(&mut m, &[MeshOp::Mode { mode: SelectMode::Face }]);
    click(&mut m, &ray, false);
    assert_eq!(faces(&m), vec![4]);
}

#[test]
fn a_box_selects_by_where_the_verts_are_drawn() {
    let m = grid();
    // A picture that draws the grid edge to edge: (x, y) at (x / 3, y / 3),
    // and nothing of the far column, as if it were behind the camera.
    let flat = |p: [f32; 3]| Some([p[0] / 3.0, p[1] / 3.0]);
    let (a, b) = ([0.7, 0.75], [0.3, 0.25]);
    assert_eq!(box_ids(&m, SelectMode::Vert, flat, a, b), vec![5, 6, 9, 10], "either corner first");
    let mut ring = vec![edge(&m, 5, 6).0, edge(&m, 6, 10).0, edge(&m, 9, 10).0, edge(&m, 5, 9).0];
    ring.sort();
    assert_eq!(box_ids(&m, SelectMode::Edge, flat, a, b), ring, "an edge needs both ends inside");
    assert_eq!(box_ids(&m, SelectMode::Face, flat, a, b), vec![4], "a face needs every corner");
    // A box over one vertex holds no edge or face.
    assert_eq!(box_ids(&m, SelectMode::Vert, flat, [0.3, 0.3], [0.4, 0.4]), vec![5]);
    assert_eq!(box_ids(&m, SelectMode::Face, flat, [0.3, 0.3], [0.4, 0.4]), Vec::<u32>::new());

    let hidden = |p: [f32; 3]| (p[0] < 2.5).then(|| [p[0] / 3.0, p[1] / 3.0]);
    assert_eq!(
        box_ids(&m, SelectMode::Vert, hidden, [0.0, 0.0], [1.0, 0.1]),
        vec![0, 1, 2],
        "a vertex that is not drawn is not in the box"
    );
}

#[test]
fn a_lasso_selects_by_where_the_verts_are_drawn() {
    let m = grid();
    let flat = |p: [f32; 3]| Some([p[0] / 3.0, p[1] / 3.0]);
    // An L round the lower row and the left column: the notch is outside.
    let l = [[-0.1, -0.1], [1.1, -0.1], [1.1, 0.4], [0.4, 0.4], [0.4, 1.1], [-0.1, 1.1]];
    assert_eq!(shape_ids(&m, SelectMode::Face, flat, &l), vec![0, 1, 2, 3, 6]);
    assert_eq!(shape_ids(&m, SelectMode::Vert, flat, &l).len(), 12);
    // Two points are a box, one is nothing.
    assert_eq!(shape_ids(&m, SelectMode::Vert, flat, &[[0.7, 0.75], [0.3, 0.25]]), vec![5, 6, 9, 10]);
    assert!(shape_ids(&m, SelectMode::Vert, flat, &l[..1]).is_empty());
}

#[test]
fn a_loop_select_on_a_quad_grid_follows_the_mode() {
    let mut m = grid();
    let e = edge(&m, 5, 6);
    let row = vec![edge(&m, 4, 5).0, e.0, edge(&m, 6, 7).0];

    // Vertex mode: the verts of the row of edges through it.
    let ops = loop_ops(&m, e, false, false);
    assert_eq!(
        ops,
        vec![MeshOp::Select {
            ids: vec![4, 5, 6, 7],
            how: SelectHow::Set
        }]
    );
    ok(&mut m, &ops);
    assert_eq!(verts(&m), vec![4, 5, 6, 7]);

    // Edge mode: the kernel's own loop op; with Ctrl the loop joins.
    ok(&mut m, &[MeshOp::Mode { mode: SelectMode::Edge }, MeshOp::SelectNone]);
    assert_eq!(loop_ops(&m, e, false, false), vec![MeshOp::SelectLoop { edge: e, ring: false }]);
    let ops = loop_ops(&m, e, false, false);
    ok(&mut m, &ops);
    let mut sorted = row.clone();
    sorted.sort();
    assert_eq!(edges(&m), sorted);
    let up = edge(&m, 1, 5);
    let ops = loop_ops(&m, up, false, true);
    ok(&mut m, &ops);
    assert_eq!(edges(&m).len(), 6, "the column of three edges joins the row");
    assert_eq!(loop_ops(&m, e, true, true).len(), 1);

    // Face mode: the faces the ring through the edge crosses, a column.
    ok(&mut m, &[MeshOp::Mode { mode: SelectMode::Face }, MeshOp::SelectNone]);
    let ops = loop_ops(&m, e, false, false);
    assert_eq!(
        ops,
        vec![MeshOp::Select {
            ids: vec![1, 4, 7],
            how: SelectHow::Set
        }]
    );
    ok(&mut m, &ops);
    assert_eq!(faces(&m), vec![1, 4, 7]);

    assert_eq!(loop_ops(&m, EdgeId(9999), false, false), Vec::new(), "no such edge");
}

#[test]
fn a_gizmo_frame_is_the_transform_between_its_matrices() {
    let at = [1.0, 2.0, 3.0];
    let rest = gizmo_model(at);
    assert_eq!(gizmo_delta(&rest, &rest), None, "nothing moved");

    // A move: the identity and the step.
    let moved = gizmo_model([1.5, 2.0, 2.0]);
    assert_eq!(
        gizmo_delta(&rest, &moved),
        Some([[1.0, 0.0, 0.0, 0.5], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, -1.0]])
    );

    // A quarter turn about z at the gizmo: a point one along x from it
    // goes to one along y, and the gizmo's own place stays.
    let mut turned = rest;
    turned[..12].copy_from_slice(&[0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let d = gizmo_delta(&rest, &turned).unwrap();
    let apply = |p: [f32; 3]| [0, 1, 2].map(|i| d[i][0] * p[0] + d[i][1] * p[1] + d[i][2] * p[2] + d[i][3]);
    let close = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-5);
    assert!(close(apply(at), at), "{:?}", apply(at));
    assert!(close(apply([2.0, 2.0, 3.0]), [1.0, 3.0, 3.0]), "{:?}", apply([2.0, 2.0, 3.0]));
    // The next frame from the turned matrix, scaled by two along its own
    // x: the frame's change only.
    let mut scaled = turned;
    for v in &mut scaled[..3] {
        *v *= 2.0;
    }
    let d = gizmo_delta(&turned, &scaled).unwrap();
    let apply = |p: [f32; 3]| [0, 1, 2].map(|i| d[i][0] * p[0] + d[i][1] * p[1] + d[i][2] * p[2] + d[i][3]);
    assert!(close(apply([1.0, 3.0, 3.0]), [1.0, 4.0, 3.0]), "{:?}", apply([1.0, 3.0, 3.0]));
    assert!(close(apply([0.0, 2.0, 3.0]), [0.0, 2.0, 3.0]), "across the turned x nothing scales");

    // A matrix with no inverse gives no step.
    let mut flat = rest;
    flat[10] = 0.0;
    assert_eq!(gizmo_delta(&flat, &rest), None);

    // The op moves the selection's verts by the frame, about the origin.
    let mut m = grid();
    select(&mut m, SelectMode::Vert, &[5]);
    assert_eq!(selection_centre(&m), Some([1.0, 1.0, 0.0]));
    let frame = gizmo_delta(&gizmo_model([1.0, 1.0, 0.0]), &gizmo_model([1.0, 1.0, 0.5])).unwrap();
    ok(&mut m, &[transform_op(frame)]);
    assert_eq!(m.position(VertId(5)), [1.0, 1.0, 0.5]);
    assert_eq!(m.position(VertId(6)), [2.0, 1.0, 0.0]);
    ok(&mut m, &[MeshOp::SelectNone]);
    assert_eq!(selection_centre(&m), None, "no selection, no gizmo");
}

#[test]
fn the_overlay_draws_the_selection_by_mode_and_the_normals_when_on() {
    let mut m = grid();
    let mut o = Overlays::default();
    select(&mut m, SelectMode::Face, &[4]);
    let drawn = overlay(&m, &o);
    assert_eq!(drawn.wire.len(), 24, "every edge of the grid");
    assert_eq!(drawn.dots.len(), 9, "a dot at each face's centre");
    assert_eq!(drawn.faces, vec![m.face_positions(geometry_edit::mesh_edit::FaceId(4))]);
    assert_eq!(drawn.edges.len(), 4);
    assert!(drawn.verts.is_empty() && drawn.normals.is_empty());

    ok(&mut m, &[MeshOp::Mode { mode: SelectMode::Vert }]);
    o.normals = true;
    o.normal_length = 0.5;
    let drawn = overlay(&m, &o);
    assert_eq!(drawn.dots.len(), 16, "a dot at each vertex");
    assert_eq!(drawn.verts.len(), 4);
    assert!(drawn.faces.is_empty());
    assert_eq!(drawn.normals.len(), 9);
    assert!(drawn.normals.iter().all(|[from, to]| from[2] == 0.0 && (to[2] - 0.5).abs() < 1e-6));

    o.wire = false;
    let drawn = overlay(&m, &o);
    assert!(drawn.wire.is_empty() && drawn.dots.is_empty());
    assert_eq!(drawn.verts.len(), 4, "the selection is always drawn");
}

#[test]
fn the_redo_panel_offers_ops_with_parameters_only() {
    assert!(redoable(&[MeshOp::Bevel { width: 0.1 }]));
    assert!(redoable(&[MeshOp::SelectAll, MeshOp::ExtrudeFaces { offset: [0.0; 3] }]));
    assert!(!redoable(&[MeshOp::SelectAll]));
    assert!(!redoable(&[MeshOp::Flip]));
    assert!(!redoable(&[]));
}
