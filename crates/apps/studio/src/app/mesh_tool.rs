//! Modeling's edit-mode tools as plain values (docs/tools/mesh-edit/modeling.md,
//! "The tools in the window"): the keymap, what each key and panel button
//! applies, picking a vertex, edge or face under a ray, box and loop
//! selection, the component gizmo's matrix, and the overlay's geometry.
//! Nothing here draws or reads input; `viewport::mesh_tool` and
//! `ui::modeling` do, and every edit they make is the [`MeshOp`]s built
//! here, applied through [`super::modeling::ModelAction::Apply`], so undo,
//! the op log and the live raw sync (`play::raw_sync`) carry it.

use std::collections::{BTreeMap, BTreeSet};

use geometry_edit::Target;
use geometry_edit::mesh_edit::math::{self, Vec3};
use geometry_edit::mesh_edit::{DeleteWhat, EdgeId, FaceId, MergeAt, Mesh, MeshOp, SelectHow, SelectMode};
use scenario_edit::geometry::{Camera, Ray};

/// The parameters the tool panel shows; a key applies its op with them.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolParams {
    /// `Extrude`: how far the new faces move along the selection's normal.
    pub extrude: f32,
    pub inset_thickness: f32,
    pub inset_depth: f32,
    /// `Inset`: each face alone.
    pub inset_individual: bool,
    pub bevel_width: f32,
    /// `LoopCut`: the loops, and where one loop sits along the ring.
    pub cuts: u32,
    pub cut_factor: f32,
    pub subdivide_cuts: u32,
    pub merge_at: MergeAt,
    pub weld_distance: f32,
    /// `Delete`: what goes; `None` is the mode's own kind.
    pub delete: Option<DeleteWhat>,
    /// `TrisToQuads`' flatness, degrees.
    pub quad_angle: f32,
    /// `Remesh` (Retopo): the face budget and the sharp angle, degrees.
    pub retopo_faces: u32,
    pub retopo_sharp: f32,
    /// `Simplify`: the fraction of the triangles kept.
    pub simplify_ratio: f32,
    /// `UvUnwrap`: the chart angle, degrees, and the margin round each
    /// chart (a fraction of the atlas side).
    pub unwrap_angle: f32,
    pub unwrap_margin: f32,
}

impl Default for ToolParams {
    fn default() -> Self {
        ToolParams {
            extrude: 0.5,
            inset_thickness: 0.1,
            inset_depth: 0.0,
            inset_individual: false,
            bevel_width: 0.1,
            cuts: 1,
            cut_factor: 0.5,
            subdivide_cuts: 1,
            merge_at: MergeAt::Center,
            weld_distance: 0.01,
            delete: None,
            quad_angle: 1.0,
            retopo_faces: 2000,
            retopo_sharp: 30.0,
            simplify_ratio: 0.5,
            unwrap_angle: 66.0,
            unwrap_margin: 0.01,
        }
    }
}

/// What the overlay draws over the edit mesh.
#[derive(Clone, Debug, PartialEq)]
pub struct Overlays {
    /// The mesh's edges, and by mode its verts or face centres.
    pub wire: bool,
    /// A line from each face's centre along its normal.
    pub normals: bool,
    pub normal_length: f32,
}

impl Default for Overlays {
    fn default() -> Self {
        Overlays {
            wire: true,
            normals: false,
            normal_length: 0.25,
        }
    }
}

/// The last op the redo panel can apply again with other parameters: it
/// stands while the session is at `rev`, the state the op left.
#[derive(Clone, Debug, PartialEq)]
pub struct LastOp {
    pub target: Target,
    pub ops: Vec<MeshOp>,
    pub rev: u64,
}

/// Edit mode's tool state on the app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshTool {
    pub params: ToolParams,
    pub overlays: Overlays,
    pub last: Option<LastOp>,
}

/// Whether the redo panel offers `ops` again: its last op has parameters
/// to change.
pub fn redoable(ops: &[MeshOp]) -> bool {
    matches!(
        ops.last(),
        Some(
            MeshOp::ExtrudeFaces { .. }
                | MeshOp::ExtrudeEdges { .. }
                | MeshOp::Duplicate { .. }
                | MeshOp::Inset { .. }
                | MeshOp::Bevel { .. }
                | MeshOp::LoopCut { .. }
                | MeshOp::Subdivide { .. }
                | MeshOp::Merge { .. }
                | MeshOp::Weld { .. }
                | MeshOp::Delete { .. }
                | MeshOp::TrisToQuads { .. }
                | MeshOp::Remesh { .. }
                | MeshOp::Simplify { .. }
                | MeshOp::UvUnwrap { .. }
        )
    )
}

/// One command of edit mode: a key of the keymap or a button of the tool
/// panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKey {
    Vert,
    Edge,
    Face,
    Move,
    Rotate,
    Scale,
    Extrude,
    Inset,
    Bevel,
    LoopCut,
    Subdivide,
    Delete,
    Dissolve,
    Merge,
    Weld,
    Fill,
    Duplicate,
    Triangulate,
    TrisToQuads,
    Flip,
    RecalcNormals,
    All,
    Deselect,
    Invert,
    Linked,
    More,
    Less,
}

/// A key with its modifiers; Ctrl is Cmd on a Mac.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    /// The key's name: a letter, a digit, `Delete`, `=` or `-`.
    pub key: &'static str,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

const fn plain(key: &'static str) -> Chord {
    Chord {
        key,
        ctrl: false,
        shift: false,
        alt: false,
    }
}

const fn ctrl(key: &'static str) -> Chord {
    Chord {
        key,
        ctrl: true,
        shift: false,
        alt: false,
    }
}

const fn alt(key: &'static str) -> Chord {
    Chord {
        key,
        ctrl: false,
        shift: false,
        alt: true,
    }
}

const fn shift(key: &'static str) -> Chord {
    Chord {
        key,
        ctrl: false,
        shift: true,
        alt: false,
    }
}

/// The Blender preset (docs/tools/mesh-edit/modeling.md, "Keys"). A chord matches
/// only with exactly its modifiers held.
pub const KEYMAP: [(Chord, ToolKey); 27] = [
    (plain("1"), ToolKey::Vert),
    (plain("2"), ToolKey::Edge),
    (plain("3"), ToolKey::Face),
    (plain("G"), ToolKey::Move),
    (plain("R"), ToolKey::Rotate),
    (plain("S"), ToolKey::Scale),
    (plain("E"), ToolKey::Extrude),
    (plain("I"), ToolKey::Inset),
    (ctrl("B"), ToolKey::Bevel),
    (ctrl("R"), ToolKey::LoopCut),
    (plain("X"), ToolKey::Delete),
    (plain("Delete"), ToolKey::Delete),
    (ctrl("X"), ToolKey::Dissolve),
    (plain("M"), ToolKey::Merge),
    (plain("F"), ToolKey::Fill),
    (shift("D"), ToolKey::Duplicate),
    (ctrl("T"), ToolKey::Triangulate),
    (alt("J"), ToolKey::TrisToQuads),
    (plain("A"), ToolKey::All),
    (alt("A"), ToolKey::Deselect),
    (ctrl("I"), ToolKey::Invert),
    (ctrl("L"), ToolKey::Linked),
    (ctrl("="), ToolKey::More),
    (ctrl("-"), ToolKey::Less),
    (plain("L"), ToolKey::Linked),
    (shift("N"), ToolKey::RecalcNormals),
    (alt("N"), ToolKey::Flip),
];

impl Chord {
    /// As a hint beside a button: `Ctrl+B`.
    pub fn label(&self) -> String {
        let mut s = String::new();
        for (on, name) in [(self.ctrl, "Ctrl+"), (self.shift, "Shift+"), (self.alt, "Alt+")] {
            if on {
                s.push_str(name);
            }
        }
        s.push_str(self.key);
        s
    }
}

/// The command a chord is bound to.
pub fn bound(chord: Chord) -> Option<ToolKey> {
    KEYMAP.iter().find(|(c, _)| *c == chord).map(|(_, k)| *k)
}

/// The first chord bound to a command, for its button's hint.
pub fn chord_of(key: ToolKey) -> Option<Chord> {
    KEYMAP.iter().find(|(_, k)| *k == key).map(|(c, _)| *c)
}

/// The component gizmo's operation G, R and S choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grab {
    Move,
    Rotate,
    Scale,
}

/// What a command does.
#[derive(Clone, Debug, PartialEq)]
pub enum Dispatch {
    /// Apply these to the target, one undo step.
    Ops(Vec<MeshOp>),
    /// Give the component gizmo this operation; its drag is the edit.
    Gizmo(Grab),
}

fn selected_edges(mesh: &Mesh) -> Vec<EdgeId> {
    mesh.selection().edges().filter(|&e| mesh.is_edge(e)).collect()
}

fn selected_faces(mesh: &Mesh) -> Vec<FaceId> {
    mesh.selection().faces().filter(|&f| mesh.is_face(f)).collect()
}

/// The unit mean normal of `faces`, +z when they cancel or there is none.
fn mean_normal(mesh: &Mesh, faces: impl IntoIterator<Item = FaceId>) -> Vec3 {
    let sum = faces.into_iter().fold([0.0; 3], |n, f| math::add(n, mesh.face_normal(f)));
    let n = math::normalize(sum);
    if n == [0.0; 3] { [0.0, 0.0, 1.0] } else { n }
}

/// Where `Extrude` moves what it makes: the panel's distance along the
/// selected faces' normal, or in edge and vertex mode the normal of the
/// faces beside the selected edges.
pub fn extrude_offset(mesh: &Mesh, distance: f32) -> Vec3 {
    let n = if mesh.selection().mode() == SelectMode::Face {
        mean_normal(mesh, selected_faces(mesh))
    } else {
        let faces: BTreeSet<FaceId> = selected_edges(mesh).into_iter().flat_map(|e| mesh.edge_faces(e)).collect();
        mean_normal(mesh, faces)
    };
    math::scale(n, distance)
}

/// The two edges F bridges: the selected edges are all boundary edges and
/// fall into exactly two chains that share no vertex; the lowest edge of
/// each. Anything else is a fill.
pub fn bridge_pair(mesh: &Mesh) -> Option<(EdgeId, EdgeId)> {
    let edges = selected_edges(mesh);
    if edges.len() < 2 || edges.iter().any(|&e| mesh.edge_face_count(e) != 1) {
        return None;
    }
    // Chains by shared vertex: each edge joins the chain of its ends.
    let mut chain_of: BTreeMap<u32, usize> = BTreeMap::new();
    let mut chains: Vec<Vec<EdgeId>> = Vec::new();
    for &e in &edges {
        let ends = mesh.edge_verts(e);
        let found: BTreeSet<usize> = ends.iter().filter_map(|v| chain_of.get(&v.0).copied()).collect();
        let into = match found.iter().next() {
            Some(&first) => first,
            None => {
                chains.push(Vec::new());
                chains.len() - 1
            }
        };
        for &other in found.iter().skip(1) {
            let moved = std::mem::take(&mut chains[other]);
            for m in &moved {
                for v in mesh.edge_verts(*m) {
                    chain_of.insert(v.0, into);
                }
            }
            chains[into].extend(moved);
        }
        chains[into].push(e);
        for v in ends {
            chain_of.insert(v.0, into);
        }
    }
    let mut lowest: Vec<EdgeId> = chains.iter().filter_map(|c| c.iter().copied().min()).collect();
    lowest.sort();
    match lowest.as_slice() {
        [a, b] => Some((*a, *b)),
        _ => None,
    }
}

/// What `key` does to `mesh` with the panel's `params`. `hover` is the
/// edge under the cursor, which a loop cut goes through; without one it
/// goes through the lowest selected edge.
pub fn key_ops(key: ToolKey, params: &ToolParams, mesh: &Mesh, hover: Option<EdgeId>) -> Result<Dispatch, String> {
    let mode = mesh.selection().mode();
    let op = match key {
        ToolKey::Move => return Ok(Dispatch::Gizmo(Grab::Move)),
        ToolKey::Rotate => return Ok(Dispatch::Gizmo(Grab::Rotate)),
        ToolKey::Scale => return Ok(Dispatch::Gizmo(Grab::Scale)),
        ToolKey::Vert => MeshOp::Mode { mode: SelectMode::Vert },
        ToolKey::Edge => MeshOp::Mode { mode: SelectMode::Edge },
        ToolKey::Face => MeshOp::Mode { mode: SelectMode::Face },
        ToolKey::Extrude => {
            let offset = extrude_offset(mesh, params.extrude);
            if mode == SelectMode::Face {
                MeshOp::ExtrudeFaces { offset }
            } else {
                MeshOp::ExtrudeEdges { offset }
            }
        }
        ToolKey::Inset => MeshOp::Inset {
            thickness: params.inset_thickness,
            depth: params.inset_depth,
            individual: params.inset_individual,
        },
        ToolKey::Bevel => MeshOp::Bevel {
            width: params.bevel_width,
        },
        ToolKey::LoopCut => {
            let edge = hover
                .filter(|&e| mesh.is_edge(e))
                .or_else(|| selected_edges(mesh).into_iter().min())
                .ok_or("loop cut: point at an edge of the mesh, or select one")?;
            MeshOp::LoopCut {
                edge,
                cuts: params.cuts.max(1),
                factor: params.cut_factor,
            }
        }
        ToolKey::Subdivide => MeshOp::Subdivide {
            cuts: params.subdivide_cuts.max(1),
        },
        ToolKey::Delete => MeshOp::Delete {
            what: params.delete.unwrap_or(match mode {
                SelectMode::Vert => DeleteWhat::Verts,
                SelectMode::Edge => DeleteWhat::Edges,
                SelectMode::Face => DeleteWhat::Faces,
            }),
        },
        ToolKey::Dissolve => MeshOp::Dissolve,
        ToolKey::Merge => MeshOp::Merge { at: params.merge_at },
        ToolKey::Weld => MeshOp::Weld {
            distance: params.weld_distance,
        },
        ToolKey::Fill => match bridge_pair(mesh) {
            Some((a, b)) => MeshOp::Bridge { a, b },
            None => MeshOp::Fill { verts: None },
        },
        ToolKey::Duplicate => MeshOp::Duplicate { offset: [0.0; 3] },
        ToolKey::Triangulate => MeshOp::Triangulate,
        ToolKey::TrisToQuads => MeshOp::TrisToQuads {
            angle: params.quad_angle,
        },
        ToolKey::Flip => MeshOp::Flip,
        ToolKey::RecalcNormals => MeshOp::RecalcNormals,
        ToolKey::All => MeshOp::SelectAll,
        ToolKey::Deselect => MeshOp::SelectNone,
        ToolKey::Invert => MeshOp::SelectInvert,
        ToolKey::Linked => MeshOp::SelectLinked,
        ToolKey::More => MeshOp::SelectMore,
        ToolKey::Less => MeshOp::SelectLess,
    };
    Ok(Dispatch::Ops(vec![op]))
}

fn point_segment_dist2(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = math::sub(b, a);
    let len2 = math::dot(ab, ab);
    let t = if len2 > 0.0 {
        (math::dot(math::sub(p, a), ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    math::dist2(p, math::add(a, math::scale(ab, t)))
}

/// The element of `mode`'s kind under `ray`: the nearest face the ray
/// meets, or that face's vertex or edge nearest the point it is met at.
pub fn pick(mesh: &Mesh, mode: SelectMode, ray: &Ray) -> Option<u32> {
    let (t, face) = mesh.raycast(ray.origin, ray.dir)?;
    let at = math::add(ray.origin, math::scale(ray.dir, t));
    match mode {
        SelectMode::Face => Some(face.0),
        SelectMode::Vert => mesh
            .face_verts(face)
            .into_iter()
            .map(|v| (math::dist2(at, mesh.position(v)), v.0))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, v)| v),
        SelectMode::Edge => mesh
            .face_edges(face)
            .into_iter()
            .map(|e| {
                let [a, b] = mesh.edge_verts(e);
                (point_segment_dist2(at, mesh.position(a), mesh.position(b)), e.0)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, e)| e),
    }
}

/// A click at `ray`: the element under it becomes the selection, or with
/// `extend` is added to it or taken from it. A click on nothing clears
/// the selection; with `extend` it does nothing.
pub fn click_ops(mesh: &Mesh, ray: &Ray, extend: bool) -> Vec<MeshOp> {
    match (pick(mesh, mesh.selection().mode(), ray), extend) {
        (Some(id), _) => vec![MeshOp::Select {
            ids: vec![id],
            how: if extend { SelectHow::Toggle } else { SelectHow::Set },
        }],
        (None, false) => vec![MeshOp::SelectNone],
        (None, true) => Vec::new(),
    }
}

/// The elements of `mode`'s kind inside the rectangle between `a` and
/// `b` of a picture `project` draws (0..1, x right, y down): a vertex by
/// where it is drawn, an edge with both ends inside, a face with every
/// corner inside. A vertex behind the camera is outside.
pub fn box_ids(
    mesh: &Mesh,
    mode: SelectMode,
    project: impl Fn(Vec3) -> Option<[f32; 2]>,
    a: [f32; 2],
    b: [f32; 2],
) -> Vec<u32> {
    let lo = [a[0].min(b[0]), a[1].min(b[1])];
    let hi = [a[0].max(b[0]), a[1].max(b[1])];
    let inside: BTreeSet<u32> = mesh
        .vert_ids()
        .filter(|&v| {
            project(mesh.position(v)).is_some_and(|p| (0..2).all(|k| p[k] >= lo[k] && p[k] <= hi[k]))
        })
        .map(|v| v.0)
        .collect();
    match mode {
        SelectMode::Vert => inside.into_iter().collect(),
        SelectMode::Edge => mesh
            .edge_ids()
            .filter(|&e| mesh.edge_verts(e).iter().all(|v| inside.contains(&v.0)))
            .map(|e| e.0)
            .collect(),
        SelectMode::Face => mesh
            .face_ids()
            .filter(|&f| mesh.face_verts(f).iter().all(|v| inside.contains(&v.0)))
            .map(|f| f.0)
            .collect(),
    }
}

/// A box drag from `a` to `b` on a picture `camera` drew at `aspect`:
/// what is inside becomes the selection, or with `extend` joins it.
pub fn box_ops(mesh: &Mesh, camera: &Camera, aspect: f32, a: [f32; 2], b: [f32; 2], extend: bool) -> Vec<MeshOp> {
    let ids = box_ids(mesh, mesh.selection().mode(), |p| camera.project(p, aspect), a, b);
    vec![MeshOp::Select {
        ids,
        how: if extend { SelectHow::Add } else { SelectHow::Set },
    }]
}

/// The loop through `edge` in the mesh's mode: in edge mode the edge
/// loop (or with `ring` the ring), in vertex mode its vertices, in face
/// mode the faces the ring through the edge crosses. With `extend` it
/// joins the selection.
pub fn loop_ops(mesh: &Mesh, edge: EdgeId, ring: bool, extend: bool) -> Vec<MeshOp> {
    if !mesh.is_edge(edge) {
        return Vec::new();
    }
    let how = if extend { SelectHow::Add } else { SelectHow::Set };
    let ids: Vec<u32> = match mesh.selection().mode() {
        SelectMode::Edge if !extend => return vec![MeshOp::SelectLoop { edge, ring }],
        SelectMode::Edge => {
            let edges = if ring { mesh.edge_ring(edge) } else { mesh.edge_loop(edge) };
            edges.into_iter().map(|e| e.0).collect()
        }
        SelectMode::Vert => {
            let edges = if ring { mesh.edge_ring(edge) } else { mesh.edge_loop(edge) };
            let verts: BTreeSet<u32> = edges.into_iter().flat_map(|e| mesh.edge_verts(e)).map(|v| v.0).collect();
            verts.into_iter().collect()
        }
        SelectMode::Face => {
            let mut crossed: BTreeMap<u32, usize> = BTreeMap::new();
            for e in mesh.edge_ring(edge) {
                for f in mesh.edge_faces(e) {
                    *crossed.entry(f.0).or_default() += 1;
                }
            }
            crossed.into_iter().filter(|(_, n)| *n >= 2).map(|(f, _)| f).collect()
        }
    };
    vec![MeshOp::Select { ids, how }]
}

/// The component gizmo's place: the centre of the selection's vertices.
pub fn selection_centre(mesh: &Mesh) -> Option<Vec3> {
    let points: Vec<Vec3> = mesh
        .selection()
        .verts()
        .filter(|&v| mesh.is_vert(v))
        .map(|v| mesh.position(v))
        .collect();
    (!points.is_empty()).then(|| math::centroid(&points))
}

/// The gizmo's matrix at rest: no turn or scale, at `centre`
/// (column-major, as ImGuizmo takes it).
pub fn gizmo_model(centre: Vec3) -> [f32; 16] {
    let mut m = [0.0; 16];
    m[0] = 1.0;
    m[5] = 1.0;
    m[10] = 1.0;
    m[15] = 1.0;
    m[12..15].copy_from_slice(&centre);
    m
}

/// The map that takes the gizmo's matrix `before` to `after`, as
/// `MeshOp::Transform`'s rows about the origin: one frame of a drag.
/// `None` when nothing moved or `before` cannot be inverted.
pub fn gizmo_delta(before: &[f32; 16], after: &[f32; 16]) -> Option<[[f32; 4]; 3]> {
    if before == after {
        return None;
    }
    // Linear parts by row: a[i][k] is column k's component i.
    let lin = |m: &[f32; 16]| [0, 1, 2].map(|i| [0, 1, 2].map(|k| m[k * 4 + i]));
    let (a, b) = (lin(before), lin(after));
    let cof = |i: usize, j: usize| {
        let (i1, i2) = ((i + 1) % 3, (i + 2) % 3);
        let (j1, j2) = ((j + 1) % 3, (j + 2) % 3);
        a[i1][j1] * a[i2][j2] - a[i1][j2] * a[i2][j1]
    };
    let det = a[0][0] * cof(0, 0) + a[0][1] * cof(0, 1) + a[0][2] * cof(0, 2);
    if !det.is_finite() || det.abs() < 1e-12 {
        return None;
    }
    // inverse[i][j] = cofactor(j, i) / det.
    let inv = [0, 1, 2].map(|i| [0, 1, 2].map(|j| cof(j, i) / det));
    let mut rows = [[0.0f32; 4]; 3];
    for i in 0..3 {
        for j in 0..3 {
            rows[i][j] = (0..3).map(|k| b[i][k] * inv[k][j]).sum();
        }
    }
    for i in 0..3 {
        let moved: f32 = (0..3).map(|j| rows[i][j] * before[12 + j]).sum();
        rows[i][3] = after[12 + i] - moved;
    }
    rows.iter().flatten().all(|v| v.is_finite()).then_some(rows)
}

/// One frame of a gizmo drag as an op.
pub fn transform_op(delta: [[f32; 4]; 3]) -> MeshOp {
    MeshOp::Transform {
        matrix: delta,
        pivot: Some([0.0; 3]),
    }
}

/// The most edges, verts or faces the overlay draws of the whole mesh;
/// past it only the selection is drawn.
pub const OVERLAY_LIMIT: usize = 6000;

/// What the overlay draws, in the mesh's space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlay {
    /// Every edge of the mesh.
    pub wire: Vec<[Vec3; 2]>,
    /// By mode: every vertex, or every face's centre.
    pub dots: Vec<Vec3>,
    /// The selected vertices (vertex mode).
    pub verts: Vec<Vec3>,
    /// The selected edges.
    pub edges: Vec<[Vec3; 2]>,
    /// The selected faces' corners (face mode).
    pub faces: Vec<Vec<Vec3>>,
    /// Each face's centre and the end of its normal.
    pub normals: Vec<[Vec3; 2]>,
}

/// The overlay for `mesh`: the selection by mode, the wire and dots while
/// the mesh is under [`OVERLAY_LIMIT`], and the faces' normals.
pub fn overlay(mesh: &Mesh, o: &Overlays) -> Overlay {
    let mode = mesh.selection().mode();
    let segment = |e: EdgeId| {
        let [a, b] = mesh.edge_verts(e);
        [mesh.position(a), mesh.position(b)]
    };
    let mut out = Overlay::default();
    if o.wire && mesh.edge_count() <= OVERLAY_LIMIT {
        out.wire = mesh.edge_ids().map(segment).collect();
        out.dots = match mode {
            SelectMode::Vert => mesh.vert_ids().map(|v| mesh.position(v)).collect(),
            SelectMode::Edge => Vec::new(),
            SelectMode::Face => mesh.face_ids().map(|f| mesh.face_center(f)).collect(),
        };
    }
    out.edges = selected_edges(mesh).into_iter().map(segment).collect();
    match mode {
        SelectMode::Vert => {
            out.verts = mesh
                .selection()
                .verts()
                .filter(|&v| mesh.is_vert(v))
                .map(|v| mesh.position(v))
                .collect();
        }
        SelectMode::Edge => {}
        SelectMode::Face => {
            out.faces = selected_faces(mesh).into_iter().map(|f| mesh.face_positions(f)).collect();
        }
    }
    if o.normals {
        let normal = |f: FaceId| {
            let c = mesh.face_center(f);
            [c, math::add(c, math::scale(mesh.face_normal(f), o.normal_length))]
        };
        out.normals = if mesh.face_count() <= OVERLAY_LIMIT {
            mesh.face_ids().map(normal).collect()
        } else {
            selected_faces(mesh).into_iter().map(normal).collect()
        };
    }
    out
}

#[cfg(test)]
#[path = "mesh_tool_tests.rs"]
mod tests;
