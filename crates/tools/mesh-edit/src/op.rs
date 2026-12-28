//! `MeshOp`: the operations as values, and `Mesh::apply`.
//!
//! An op is what the op log stores, what `doc.diff` prints and what an
//! agent sends. Ops act on the selection (set it with the `Select*` ops
//! first), and leave the result selected. Applying the same ops to the same
//! mesh gives the same mesh, ids included.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::error::MeshError;
use crate::ids::{EdgeId, FaceId, VertId};
use crate::math::{self, Vec3};
use crate::mesh::{Mesh, Poly};
use crate::ops::{Affine, PlaneStart, Stroke};
use crate::select::{SelectHow, SelectMode};

/// Which elements `MeshOp::Delete` removes.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeleteWhat {
    /// The selected faces, then edges left with no face and verts left
    /// with no edge.
    Faces,
    /// The selected edges and their faces.
    Edges,
    /// The selected verts, their edges and faces.
    Verts,
    /// The selected faces only; their edges stay as wire.
    OnlyFaces,
}

/// Where `MeshOp::Merge` puts the merged vertex.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeAt {
    /// The average position; skins blended equally. The lowest id stays.
    Center,
    /// The lowest selected id, where it is.
    First,
    /// The highest selected id, where it is.
    Last,
    /// The lowest id, moved to this point.
    Cursor([f32; 3]),
}

fn one() -> u32 {
    1
}

fn half() -> f32 {
    0.5
}

fn one_degree() -> f32 {
    1.0
}

fn sharp_angle() -> f32 {
    30.0
}

fn remesh_iterations() -> u32 {
    5
}

fn chart_angle() -> f32 {
    66.0
}

fn chart_margin() -> f32 {
    0.01
}

/// An attributed polygon in a replacement mesh.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PolygonFace {
    pub points: Vec<[f32; 3]>,
    pub material: u16,
    pub group: u16,
}

/// A mesh operation as a value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum MeshOp {
    /// Changes the selection mode, converting the selection.
    Mode { mode: SelectMode },
    /// Ids of the mode's kind.
    Select {
        ids: Vec<u32>,
        #[serde(default)]
        how: SelectHow,
    },
    SelectAll,
    SelectNone,
    SelectInvert,
    SelectMore,
    SelectLess,
    /// Everything connected over edges to the selection.
    SelectLinked,
    /// Adds the faces of a material.
    SelectMaterial { material: u16 },
    /// Adds the faces of a group.
    SelectGroup { group: u16 },
    /// The loop (or with `ring`, the ring) through an edge, in edge mode.
    SelectLoop {
        edge: EdgeId,
        #[serde(default)]
        ring: bool,
    },
    /// The selection's verts by a 4x3 matrix about `pivot` (default: the
    /// selection's centre).
    Transform {
        matrix: [[f32; 4]; 3],
        #[serde(default)]
        pivot: Option<[f32; 3]>,
    },
    /// Verts set to absolute positions, by id. What a whole-BSP edit that
    /// reads many meshes (soft falloff, smoothing, a brush) hands each
    /// cluster; a vert already at its point is left alone, the rest are
    /// marked moved (positions, smooth fans, lightmap) as a transform does.
    MoveVerts { moves: Vec<(u32, [f32; 3])> },
    /// The selected faces as a region; the extruded faces then move by
    /// `offset`.
    ExtrudeFaces {
        #[serde(default)]
        offset: [f32; 3],
    },
    /// `ExtrudeFaces` of a region that goes on in another mesh past its
    /// `seam` edges: no side is made there. What a whole-BSP extrude hands
    /// each cluster, so no wall is left inside along a cluster seam.
    ExtrudeAcross {
        #[serde(default)]
        offset: [f32; 3],
        #[serde(default)]
        seam: Vec<EdgeId>,
    },
    /// The selected boundary or wire edges; the copies move by `offset`.
    ExtrudeEdges {
        #[serde(default)]
        offset: [f32; 3],
    },
    /// A disconnected copy of the selection, moved by `offset`.
    Duplicate {
        #[serde(default)]
        offset: [f32; 3],
    },
    Delete { what: DeleteWhat },
    /// By mode: verts with two edges join them; edges with two faces join
    /// the faces; in face mode, the edges between selected faces.
    Dissolve,
    Merge { at: MergeAt },
    /// Selected verts within `distance`, clustered, merged at each
    /// cluster's lowest id.
    Weld { distance: f32 },
    /// A new loop across the ring through `edge`: `cuts` loops, at
    /// `factor` along the ring edges when `cuts` is 1, else evenly. Where
    /// the faces beside the edge are not four-sided, a plane across the edge
    /// there instead, through each face it meets (`CutAcross`).
    LoopCut {
        edge: EdgeId,
        #[serde(default = "one")]
        cuts: u32,
        #[serde(default = "half")]
        factor: f32,
    },
    /// The faces each of `cuts` meets, walked from the edges its points
    /// are on, split in two by the plane across `normal` through the first
    /// of them (`ops/across.rs`). It ignores the selection and selects the
    /// cut.
    CutAcross {
        normal: [f32; 3],
        cuts: Vec<PlaneStart>,
    },
    /// The selected edges, each cut into `cuts + 1` equal parts.
    Subdivide {
        #[serde(default = "one")]
        cuts: u32,
    },
    /// The selected faces cut in two by the plane through `point` across
    /// `normal` (`ops/slice.rs`): both halves kept with the front one
    /// selected, or one half, its cut capped with `fill`.
    Slice {
        point: [f32; 3],
        normal: [f32; 3],
        #[serde(default)]
        keep: crate::ops::SliceKeep,
        #[serde(default)]
        fill: bool,
    },
    /// Corners put on an edge at these points, exactly there: what closes a
    /// seam whose copy in the mesh next door was cut.
    SplitEdge {
        edge: EdgeId,
        points: Vec<[f32; 3]>,
    },
    /// The selection turned over the plane, or with `copy` a mirrored copy
    /// of the selected faces, joined to them along the plane.
    Mirror {
        point: [f32; 3],
        normal: [f32; 3],
        #[serde(default)]
        copy: bool,
    },
    /// One face from an ordered vert cycle, or (`verts` absent) from the
    /// closed chain of selected edges, else one for each opening whose every
    /// edge is selected.
    Fill {
        #[serde(default)]
        verts: Option<Vec<VertId>>,
    },
    /// A band joining the boundary loops through two edges: quads, or
    /// triangles where the loops have not as many corners each.
    Bridge { a: EdgeId, b: EdgeId },
    /// Reverses the selected faces.
    Flip,
    /// Orients the selected faces' components alike and outward, then
    /// recomputes every smooth fan.
    RecalcNormals,
    /// The selected faces shaded round where two of them meet at no more
    /// than `angle` degrees, and sharp at every other edge
    /// (`ops/shade.rs`). Moves nothing.
    SmoothNormals {
        #[serde(default = "sharp_angle")]
        angle: f32,
    },
    /// The selected faces into triangles.
    Triangulate,
    /// Pairs of selected triangles that are flat to within `angle` degrees
    /// (and continuous in their coordinates) into quads.
    TrisToQuads {
        #[serde(default = "one_degree")]
        angle: f32,
    },
    /// The selected faces (or with `individual`, each alone) shrunk by
    /// `thickness` inside a ring of new faces, and moved along their
    /// normal by `depth`.
    Inset {
        thickness: f32,
        #[serde(default)]
        depth: f32,
        #[serde(default)]
        individual: bool,
    },
    /// Each selected edge replaced by a strip face, its ends cut `width`
    /// along the neighbouring edges.
    Bevel { width: f32 },
    UvSelectIsland,
    UvPin { pinned: bool },
    /// The same for corners that are named, each by its face and its number
    /// round that. It ignores the selection and keeps it.
    UvPinCorners { corners: Vec<(u32, u32)>, pinned: bool },
    UvTransform { matrix: [[f32; 3]; 2] },
    UvProject { projection: crate::Projection },
    /// Each corner, by its face and its number round that, laid where it
    /// says. It ignores the selection and keeps it; pinned corners stay.
    UvPlace { corners: Vec<(u32, u32, [f32; 2])> },
    /// Each side, by its face and the corner of that it starts from, is a
    /// seam or none any more: `UvUnwrap` cuts there. It ignores the
    /// selection and keeps it.
    UvSeam { sides: Vec<(u32, u32)>, seam: bool },
    SetMaterial { material: u16 },
    /// Retopology (`ops/remesh.rs`, the agent API's `mesh.retopo`): the
    /// selected faces remeshed into near-equilateral triangles of
    /// `edge_length`, or about `faces` of them (one of the two), keeping
    /// the boundary, edges flagged sharp or seam, material and texture
    /// seams and edges whose faces meet at more than `sharp` degrees.
    /// Corners and skins are resampled from the old faces; the new faces
    /// are selected.
    Remesh {
        #[serde(default)]
        edge_length: Option<f32>,
        #[serde(default)]
        faces: Option<u32>,
        #[serde(default = "sharp_angle")]
        sharp: f32,
        #[serde(default = "remesh_iterations")]
        iterations: u32,
    },
    /// Quadric edge-collapse simplification (`ops/simplify.rs`): the
    /// selected faces as triangles collapsed to `ratio` of their count,
    /// or to `faces` (one of the two). Corners and skins are resampled;
    /// the new faces are selected.
    Simplify {
        #[serde(default)]
        ratio: Option<f32>,
        #[serde(default)]
        faces: Option<u32>,
    },
    /// Texture coordinates for the selected faces (`ops/unwrap.rs`, the
    /// agent API's `mesh.uv.unwrap`): seams at sharp and flagged edges,
    /// charts within `angle` degrees, each flattened by least squares
    /// conformal maps and packed into 0 to 1 with `margin` round each.
    /// Edges between charts are flagged seams.
    UvUnwrap {
        #[serde(default = "chart_angle")]
        angle: f32,
        #[serde(default = "chart_margin")]
        margin: f32,
    },
    /// One sculpt brush stroke (`ops/sculpt.rs`): refines the faces it
    /// reaches, then raises, lowers, smooths, flattens or cuts. It ignores
    /// the selection and keeps it, less what a cut removes.
    Sculpt(Stroke),
    /// Replace the mesh with unskinned polygons, restarting its element
    /// ids and clearing its selection. GeometrySession uses this on collision BSPs.
    ReplacePolygons { faces: Vec<PolygonFace> },
    /// BSP surgery (`ops/snip.rs`, docs/apps/studio/bsp-surgery.md): the
    /// selected faces as a piece, removed with the hole capped, or moved
    /// or copied by `matrix` about `pivot` (default the foot's centre)
    /// with its foot capped or stitched into the face it lands on. A rim
    /// that is not closed loops is refused.
    Snip {
        #[serde(default)]
        to: crate::ops::SnipTo,
        #[serde(default = "identity")]
        matrix: [[f32; 4]; 3],
        #[serde(default)]
        pivot: Option<[f32; 3]>,
    },
    /// Faces of another mesh added, sharing no corner with what is there
    /// (`ops/add.rs`, `Mesh::as_piece`): a placed piece set into its room.
    AddPiece { points: Vec<[f32; 3]>, faces: Vec<crate::ops::PieceFace> },
    /// Skin weights measured from bones along the surface
    /// (`ops/weights.rs`). Weight ops keep the selection and move nothing.
    BindWeights(crate::ops::Bind),
    /// One weight brush stroke for one node.
    PaintWeights(crate::ops::WeightStroke),
    /// These weights, as `[node, weight]` pairs, for each vertex; they are
    /// scaled to sum to one.
    SetWeights {
        weights: Vec<(u8, f32)>,
        #[serde(default)]
        on: crate::ops::WeightsOn,
    },
}

impl MeshOp {
    /// Whether the op writes skin weights itself.
    pub fn writes_weights(&self) -> bool {
        matches!(self, MeshOp::BindWeights(_) | MeshOp::PaintWeights(_) | MeshOp::SetWeights { .. })
    }

    /// Whether the op changes what is selected, how it is selected or what is
    /// pinned, and nothing else.
    pub fn only_selects(&self) -> bool {
        matches!(
            self,
            MeshOp::Mode { .. }
                | MeshOp::Select { .. }
                | MeshOp::SelectAll
                | MeshOp::SelectNone
                | MeshOp::SelectInvert
                | MeshOp::SelectMore
                | MeshOp::SelectLess
                | MeshOp::SelectLinked
                | MeshOp::SelectMaterial { .. }
                | MeshOp::SelectGroup { .. }
                | MeshOp::SelectLoop { .. }
                | MeshOp::UvSelectIsland
                | MeshOp::UvPin { .. }
        )
    }

    /// What it does, for the name of an undo step.
    pub fn does(&self) -> &'static str {
        match self {
            MeshOp::Transform { .. } | MeshOp::MoveVerts { .. } => "move part of the mesh",
            MeshOp::ExtrudeFaces { .. } | MeshOp::ExtrudeAcross { .. } | MeshOp::ExtrudeEdges { .. } => "extrude",
            MeshOp::Duplicate { .. } => "duplicate part of the mesh",
            MeshOp::Delete { .. } => "delete part of the mesh",
            MeshOp::Dissolve => "dissolve",
            MeshOp::Merge { .. } | MeshOp::Weld { .. } => "merge vertices",
            MeshOp::LoopCut { .. } | MeshOp::CutAcross { .. } => "cut",
            MeshOp::Subdivide { .. } => "subdivide",
            MeshOp::Slice { .. } => "slice",
            MeshOp::SplitEdge { .. } => "split an edge",
            MeshOp::Mirror { .. } => "mirror",
            MeshOp::Fill { .. } | MeshOp::Bridge { .. } => "fill a hole",
            MeshOp::Flip | MeshOp::RecalcNormals | MeshOp::SmoothNormals { .. } => "change the normals",
            MeshOp::Triangulate => "make triangles",
            MeshOp::TrisToQuads { .. } => "make quads",
            MeshOp::Inset { .. } => "inset",
            MeshOp::Bevel { .. } => "bevel",
            MeshOp::UvTransform { .. } | MeshOp::UvProject { .. } | MeshOp::UvPlace { .. } | MeshOp::UvUnwrap { .. } => {
                "change how a texture lies"
            }
            MeshOp::SetMaterial { .. } => "set the material",
            MeshOp::Remesh { .. } => "remesh",
            MeshOp::Simplify { .. } => "simplify",
            MeshOp::Sculpt(_) => "sculpt",
            MeshOp::ReplacePolygons { .. } => "replace the polygons",
            MeshOp::Snip { .. } => "snip a piece",
            MeshOp::AddPiece { .. } => "add a piece",
            MeshOp::BindWeights(_) | MeshOp::PaintWeights(_) | MeshOp::SetWeights { .. } => "change the weights",
            _ => "select",
        }
    }
}

fn identity() -> [[f32; 4]; 3] {
    Affine::IDENTITY.rows
}

/// What an op did: element counts after it, the ids it made, and the
/// selection's size.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct OpResult {
    pub verts: usize,
    pub edges: usize,
    pub faces: usize,
    pub new_verts: Vec<VertId>,
    pub new_edges: Vec<EdgeId>,
    pub new_faces: Vec<FaceId>,
    pub selected: usize,
}

impl Mesh {
    /// Applies `op`. It works on a copy, validates it, and swaps it in, so
    /// an op that fails, or would break an invariant, changes nothing.
    pub fn apply(&mut self, op: &MeshOp) -> Result<OpResult, MeshError> {
        let mut next = self.clone();
        let (v0, e0, f0) = match op {
            MeshOp::ReplacePolygons { .. } => (0, 0, 0),
            _ => next.id_marks(),
        };
        next.apply_in(op)?;
        next.flush_selection();
        if let Err(errors) = next.validate() {
            return Err(MeshError::Invalid(errors.join("; ")));
        }
        let (verts, edges, faces) = next.counts();
        let result = OpResult {
            verts,
            edges,
            faces,
            new_verts: next.vert_ids().filter(|v| v.0 >= v0).collect(),
            new_edges: next.edge_ids().filter(|e| e.0 >= e0).collect(),
            new_faces: next.face_ids().filter(|f| f.0 >= f0).collect(),
            selected: next.select.len(),
        };
        *self = next;
        Ok(result)
    }

    /// Applies each op in turn; stops at the first failure, keeping what
    /// the earlier ops did.
    pub fn apply_all(&mut self, ops: &[MeshOp]) -> Result<(), (usize, MeshError)> {
        for (i, op) in ops.iter().enumerate() {
            self.apply(op).map_err(|e| (i, e))?;
        }
        Ok(())
    }

    fn apply_in(&mut self, op: &MeshOp) -> Result<(), MeshError> {
        match op {
            MeshOp::Mode { mode } => self.set_mode(*mode),
            MeshOp::Select { ids, how } => self.select_ids(ids, *how),
            MeshOp::SelectAll => self.select_all(),
            MeshOp::SelectNone => self.select.clear(),
            MeshOp::SelectInvert => self.select_invert(),
            MeshOp::SelectMore => self.select_grow(true),
            MeshOp::SelectLess => self.select_grow(false),
            MeshOp::SelectLinked => self.select_linked(),
            MeshOp::SelectMaterial { material } => {
                let m = *material;
                self.select_faces_where(move |mesh, f| mesh.face_material(f) == m);
            }
            MeshOp::SelectGroup { group } => {
                let g = *group;
                self.select_faces_where(move |mesh, f| mesh.face_group(f) == g);
            }
            MeshOp::SelectLoop { edge, ring } => {
                if !self.is_edge(*edge) {
                    return Err(MeshError::Dead);
                }
                let edges = if *ring { self.edge_ring(*edge) } else { self.edge_loop(*edge) };
                self.select_only(SelectMode::Edge, &[], &edges, &[]);
            }
            MeshOp::Transform { matrix, pivot } => {
                let verts: BTreeSet<VertId> = self.selected_verts().into_iter().collect();
                if verts.is_empty() {
                    return Err(MeshError::NothingSelected);
                }
                let centre = pivot.unwrap_or_else(|| {
                    let points: Vec<Vec3> = verts.iter().map(|&v| self.position(v)).collect();
                    math::centroid(&points)
                });
                let xf = Affine { rows: *matrix }.about(centre);
                self.move_verts(&verts, &xf);
            }
            MeshOp::MoveVerts { moves } => self.set_vert_positions(moves)?,
            MeshOp::ExtrudeFaces { offset } => self.extrude_faces(*offset, &[])?,
            MeshOp::ExtrudeAcross { offset, seam } => self.extrude_faces(*offset, seam)?,
            MeshOp::Slice { point, normal, keep, fill } => self.slice(*point, *normal, *keep, *fill)?,
            MeshOp::SplitEdge { edge, points } => self.split_edge_at(*edge, points)?,
            MeshOp::Mirror { point, normal, copy } => self.mirror(*point, *normal, *copy)?,
            MeshOp::ExtrudeEdges { offset } => self.extrude_edges(*offset)?,
            MeshOp::Duplicate { offset } => self.duplicate(*offset)?,
            MeshOp::Delete { what } => self.delete(*what)?,
            MeshOp::Dissolve => self.dissolve()?,
            MeshOp::Merge { at } => self.merge(*at)?,
            MeshOp::Weld { distance } => self.weld(*distance)?,
            MeshOp::LoopCut { edge, cuts, factor } => self.loop_cut(*edge, *cuts, *factor)?,
            MeshOp::CutAcross { normal, cuts } => self.cut_across(*normal, cuts)?,
            MeshOp::Subdivide { cuts } => self.subdivide(*cuts)?,
            MeshOp::Fill { verts } => self.fill(verts.as_deref())?,
            MeshOp::Bridge { a, b } => self.bridge(*a, *b)?,
            MeshOp::Flip => self.flip()?,
            MeshOp::RecalcNormals => self.recalc_normals()?,
            MeshOp::SmoothNormals { angle } => self.smooth_normals(*angle)?,
            MeshOp::Triangulate => self.triangulate_faces()?,
            MeshOp::TrisToQuads { angle } => self.tris_to_quads(*angle)?,
            MeshOp::Inset { thickness, depth, individual } => self.inset(*thickness, *depth, *individual)?,
            MeshOp::Bevel { width } => self.bevel(*width)?,
            MeshOp::Sculpt(stroke) => self.sculpt(stroke)?,
            MeshOp::BindWeights(bind) => self.bind_weights(bind)?,
            MeshOp::PaintWeights(stroke) => self.paint_weights(stroke)?,
            MeshOp::SetWeights { weights, on } => self.set_weights(weights, on)?,
            MeshOp::ReplacePolygons { faces } => {
                let mut mesh = Mesh::new();
                let mut vertices = HashMap::new();
                for face in faces {
                    let mut ids = Vec::with_capacity(face.points.len());
                    for &point in &face.points {
                        if !point.iter().all(|v| v.is_finite()) {
                            return Err(MeshError::BadInput("polygon vertex is not finite".into()));
                        }
                        let id = vertices
                            .entry(point.map(f32::to_bits))
                            .or_insert_with(|| mesh.add_vert(point, None));
                        ids.push(*id);
                    }
                    let mut poly = Poly::new(ids);
                    poly.material = face.material;
                    poly.group = face.group;
                    mesh.add_face(&poly)?;
                }
                *self = mesh;
            }
            MeshOp::UvSelectIsland => self.select_uv_island()?,
            MeshOp::UvPin { pinned } => self.pin_uv(*pinned)?,
            MeshOp::UvPinCorners { corners, pinned } => self.pin_corners(corners, *pinned)?,
            MeshOp::UvTransform { matrix } => self.transform_uv(*matrix)?,
            MeshOp::UvProject { projection } => self.project_uv(*projection)?,
            MeshOp::UvPlace { corners } => self.place_uv(corners)?,
            MeshOp::UvSeam { sides, seam } => self.seam_uv(sides, *seam)?,
            MeshOp::UvUnwrap { angle, margin } => self.uv_unwrap(*angle, *margin)?,
            MeshOp::Remesh { edge_length, faces, sharp, iterations } => {
                self.remesh(*edge_length, *faces, *sharp, *iterations)?
            }
            MeshOp::Simplify { ratio, faces } => self.simplify(*ratio, *faces)?,
            MeshOp::Snip { to, matrix, pivot } => self.snip(*to, *matrix, *pivot)?,
            MeshOp::AddPiece { points, faces } => self.add_piece(points, faces)?,
            MeshOp::SetMaterial { material } => {
                let faces = self.selected_faces();
                if faces.is_empty() {
                    return Err(MeshError::NothingSelected);
                }
                for f in faces {
                    self.f_mut(f).material = *material;
                }
            }
        }
        Ok(())
    }
}
