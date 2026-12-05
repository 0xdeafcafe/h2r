//! Render models as GPU-ready arrays (stage 2,
//! docs/rewrites/native-render/objects/native-objects.md, "Stage 2: objects and skinning"): one
//! vertex and index buffer per model, in the model's rest space, every
//! vertex carrying up to four model-node indices and weights; one draw per
//! opaque part; the nodes' inverse rest frames. Built once per model tag;
//! pure data (`crate::model_load` fills it from a map).

use bytemuck::{Pod, Zeroable};

use crate::world::Aabb;

/// The game's node matrix is the scene's ([`frame_scene::NodeMatrix`]).
pub use frame_scene::{NODE_MATRIX_SIZE, NodeMatrix};

/// One model vertex (52 bytes), in the model's rest space.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct ModelVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub normal: [f32; 3],
    /// Model node indices (after the section's node map).
    pub nodes: [u8; 4],
    pub weights: [f32; 4],
}

/// One opaque part of a section: its model-local material and triangles.
#[derive(Clone, Debug, Default)]
pub struct ModelPartInput {
    pub material: u16,
    pub transparent: bool,
    pub triangles: Vec<[u16; 3]>,
}

/// A section's drawable input.
#[derive(Clone, Debug, Default)]
pub struct ModelSectionInput {
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub normals: Vec<[f32; 3]>,
    /// Section-local node indices per vertex; empty for a section without
    /// vertex nodes (bound whole to its first mapped node).
    pub node_indices: Vec<[u8; 4]>,
    pub node_weights: Vec<[f32; 4]>,
    /// Section-local node -> model node (empty: identity).
    pub node_map: Vec<u8>,
    pub parts: Vec<ModelPartInput>,
}

/// A render model's input: its nodes' inverse rest frames (model node
/// order, the object's node order) and the sections to draw (one
/// permutation per region, one LOD).
#[derive(Clone, Debug, Default)]
pub struct ModelInput {
    pub inverse_binds: Vec<NodeMatrix>,
    pub sections: Vec<ModelSectionInput>,
}

/// One blend row of the model's blend group (`mode +0x34`): a weighted sum
/// of the rows before it. `indices` end at `0xff`; the fourth slot's weight
/// is one less the sum of the ones before it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BlendInput {
    pub indices: [u8; 4],
    pub weights: [f32; 3],
}

/// What [`Model::build_skinned`] knows beyond [`ModelInput`]: the rows that
/// follow the nodes in a section's node map space, and each section's own
/// node. Retail's palette is the nodes' rows, then the blend group's rows
/// (`render-bridge` `setup/palette.rs`, `fill`).
#[derive(Clone, Debug, Default)]
pub struct SkinInput {
    /// The model's name, for what the build reports.
    pub name: String,
    /// The blend group of the detail level drawn, in order: a blend row
    /// reads node rows and earlier blend rows.
    pub blends: Vec<BlendInput>,
    /// Per section (as `ModelInput::sections`): the model node a section
    /// without vertex nodes is rigid on (`section +0x2c`); `None` is -1.
    pub rigid_nodes: Vec<Option<u8>>,
}

/// One draw: a part's index range and its model-local material.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelDraw {
    pub material: u16,
    pub first_index: u32,
    pub index_count: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModelStats {
    pub sections: u32,
    pub transparent_parts: u32,
    /// Triangles with an index past the vertices or a repeated corner.
    pub dropped_triangles: u32,
    /// Vertex node indices past the node map or the model's node and blend
    /// rows (bound to node 0 instead), and blend rows or rigid nodes that
    /// name a row that does not exist.
    pub bad_nodes: u32,
    /// Sections with fewer uvs or normals than vertices (not drawn).
    pub missing_attributes: u32,
}

/// A vertex's weights as the skin applies them: the positive, finite ones
/// scaled to sum to one, the rest zero; all of it on the first slot when
/// none is positive.
///
/// The decoded weights are bytes over 255 (`tags::geometry`,
/// `Vertices::node_weights`) and need not sum to one. The skin is a sum
/// of whole node matrices in world space (`Σ wₖ · N · I · p`), so a sum
/// short of one by `e` pulls the vertex `e` of its distance from the
/// world origin towards it: a weighted vertex of a body tens of units
/// from the origin lands well outside the body, and the shadow caster
/// skinned from it drew a stripe across its tile (docs/rewrites/native-render/lighting/native-shadows.md,
/// "The object shadows in the one frame"). Weights that sum to one leave
/// it at the body's skin.
pub fn affine_weights(w: [f32; 4]) -> [f32; 4] {
    let kept = w.map(|x| if x > 0.0 && x.is_finite() { x } else { 0.0 });
    let total: f32 = kept.iter().sum();
    if total > 0.0 && total.is_finite() {
        kept.map(|x| x / total)
    } else {
        [1.0, 0.0, 0.0, 0.0]
    }
}

/// A built model.
#[derive(Clone, Debug, Default)]
pub struct Model {
    pub vertices: Vec<ModelVertex>,
    pub indices: Vec<u32>,
    /// Sorted by material.
    pub draws: Vec<ModelDraw>,
    /// The transparent parts (drawn by the sorted transparents, stage 3),
    /// sorted by material.
    pub transparents: Vec<ModelDraw>,
    pub inverse_binds: Vec<NodeMatrix>,
    /// The blend rows after the nodes (row `inverse_binds.len() + i`), each
    /// flattened to the nodes it weights: a vertex's `nodes` index at or
    /// past the node count names one.
    pub blends: Vec<Vec<(u8, f32)>>,
    /// Rest-space bounds.
    pub bounds: Option<Aabb>,
    pub stats: ModelStats,
}

impl Model {
    pub fn build(input: &ModelInput) -> Self {
        Self::build_skinned(input, &SkinInput::default())
    }

    /// [`Model::build`] with the blend rows and rigid nodes of `skin`.
    /// A vertex's weights are scaled to sum to one ([`affine_weights`]).
    /// Vertex node indices past the nodes name blend rows; a section with
    /// no vertex nodes is rigid on its own node, else on its node map's
    /// first entry. Node indices that name no row are bound to node 0 and
    /// reported once for the model.
    pub fn build_skinned(input: &ModelInput, skin: &SkinInput) -> Self {
        let mut m = Model {
            inverse_binds: input.inverse_binds.clone(),
            ..Default::default()
        };
        let base = input.inverse_binds.len();
        let node_count = base.max(1);
        for (i, b) in skin.blends.iter().enumerate() {
            let mut rows = Vec::new();
            let mut sum = 0.0;
            for k in 0..4 {
                if b.indices[k] == u8::MAX {
                    break;
                }
                let index = usize::from(b.indices[k]);
                let scale = if k == 3 { 1.0 - sum } else { b.weights[k] };
                sum += scale;
                if index < node_count {
                    rows.push((index as u8, scale));
                } else if index >= base && index - base < i {
                    let earlier: Vec<(u8, f32)> = m.blends[index - base].iter().map(|&(n, w)| (n, w * scale)).collect();
                    rows.extend(earlier);
                } else {
                    m.stats.bad_nodes += 1;
                }
            }
            m.blends.push(rows);
        }
        let rows = node_count.max(base + m.blends.len());
        let mut bounds = Aabb::EMPTY;
        for (section_index, s) in input.sections.iter().enumerate() {
            m.stats.sections += 1;
            let n = s.positions.len();
            if s.uvs.len() < n || s.normals.len() < n {
                // Retail's vertex streams hold a texcoord and a normal for
                // every vertex; the decode that fed this section did not
                // yield them, so there is no value to draw with.
                m.stats.missing_attributes += 1;
                logging::gap!(
                    (),
                    "model section {}: {} uvs and {} normals for {n} vertices; the section is not drawn",
                    m.stats.sections - 1,
                    s.uvs.len(),
                    s.normals.len()
                );
                continue;
            }
            let map = |local: u8, bad: &mut u32| -> u8 {
                let model = if s.node_map.is_empty() {
                    Some(usize::from(local))
                } else {
                    s.node_map.get(usize::from(local)).map(|&g| usize::from(g))
                };
                match model {
                    Some(g) if g < rows && g <= usize::from(u8::MAX) => g as u8,
                    _ => {
                        *bad += 1;
                        0
                    }
                }
            };
            let skinned = s.node_indices.len() == n && s.node_weights.len() == n;
            let base = m.vertices.len() as u32;
            for i in 0..n {
                let (nodes, weights) = if skinned {
                    let (indices, w) = (s.node_indices[i], affine_weights(s.node_weights[i]));
                    let mut nodes = [0u8; 4];
                    for k in 0..4 {
                        // A zero weight's index is padding: do not count it.
                        nodes[k] = if w[k] > 0.0 { map(indices[k], &mut m.stats.bad_nodes) } else { 0 };
                    }
                    (nodes, w)
                } else {
                    let row = match skin.rigid_nodes.get(section_index).copied().flatten() {
                        Some(node) if usize::from(node) < rows => node,
                        Some(_) => {
                            m.stats.bad_nodes += 1;
                            0
                        }
                        None => map(0, &mut m.stats.bad_nodes),
                    };
                    ([row, 0, 0, 0], [1.0, 0.0, 0.0, 0.0])
                };
                bounds.add(s.positions[i]);
                m.vertices.push(ModelVertex {
                    position: s.positions[i],
                    uv: s.uvs[i],
                    normal: s.normals[i],
                    nodes,
                    weights,
                });
            }
            for part in &s.parts {
                if part.transparent {
                    m.stats.transparent_parts += 1;
                }
                let first_index = m.indices.len() as u32;
                for t in &part.triangles {
                    let bad = t.iter().any(|&i| usize::from(i) >= n) || t[0] == t[1] || t[1] == t[2] || t[0] == t[2];
                    if bad {
                        m.stats.dropped_triangles += 1;
                        continue;
                    }
                    m.indices.extend(t.iter().map(|&i| base + u32::from(i)));
                }
                let index_count = m.indices.len() as u32 - first_index;
                if index_count > 0 {
                    let draw = ModelDraw {
                        material: part.material,
                        first_index,
                        index_count,
                    };
                    if part.transparent {
                        m.transparents.push(draw);
                    } else {
                        m.draws.push(draw);
                    }
                }
            }
        }
        if m.stats.bad_nodes != 0 {
            logging::gap!(
                (),
                "model {}: {} node indices name no node or blend row ({} nodes, {} blend rows); bound to node 0",
                if skin.name.is_empty() { "?" } else { &skin.name },
                m.stats.bad_nodes,
                base,
                m.blends.len()
            );
        }
        m.draws.sort_by_key(|d| (d.material, d.first_index));
        m.transparents.sort_by_key(|d| (d.material, d.first_index));
        m.bounds = (!bounds.is_empty()).then_some(bounds);
        m
    }

    /// The model-local materials its draws use, ascending.
    pub fn materials(&self) -> Vec<u16> {
        let mut v: Vec<u16> = self.draws.iter().map(|d| d.material).collect();
        v.dedup();
        v
    }

    /// The model-local materials its transparent parts use, ascending.
    pub fn transparent_materials(&self) -> Vec<u16> {
        let mut v: Vec<u16> = self.transparents.iter().map(|d| d.material).collect();
        v.dedup();
        v
    }

    /// Calls `f(node, weight)` for each node `v` is weighted on: a node
    /// row as is, a blend row as the nodes it weights. A row that is
    /// neither is passed as the index it has, for the caller to find
    /// unplaced.
    pub fn influences(&self, v: &ModelVertex, mut f: impl FnMut(usize, f32)) {
        let nodes = self.inverse_binds.len();
        for k in 0..4 {
            let w = v.weights[k];
            if w <= 0.0 {
                continue;
            }
            let row = usize::from(v.nodes[k]);
            match row.checked_sub(nodes).and_then(|b| self.blends.get(b)) {
                Some(blend) => blend.iter().for_each(|&(n, bw)| f(usize::from(n), w * bw)),
                None => f(row, w),
            }
        }
    }

    /// The vertices as the node-palette draw reads them: a row past the
    /// nodes (a blend row) is node 0, as it was bound before blend rows
    /// were read.
    pub fn palette_vertices(&self) -> Vec<ModelVertex> {
        let nodes = self.inverse_binds.len().max(1);
        let mut vertices = self.vertices.clone();
        for v in &mut vertices {
            for n in &mut v.nodes {
                if usize::from(*n) >= nodes {
                    *n = 0;
                }
            }
        }
        vertices
    }

    /// Where vertex `v` lands for the object's node matrices `nodes` (the
    /// vertex shader's arithmetic, on the CPU: for tests and checks).
    pub fn skin(&self, v: &ModelVertex, nodes: &[NodeMatrix]) -> [f32; 3] {
        let mut out = [0.0; 3];
        self.influences(v, |i, w| {
            let (Some(n), Some(inv)) = (nodes.get(i), self.inverse_binds.get(i)) else {
                return;
            };
            let p = n.point(inv.point(v.position));
            for c in 0..3 {
                out[c] += w * p[c];
            }
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn_z(position: [f32; 3]) -> NodeMatrix {
        // A quarter turn about z: x goes to y.
        NodeMatrix {
            scale: 1.0,
            forward: [0.0, 1.0, 0.0],
            left: [-1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            position,
        }
    }

    #[test]
    fn the_layout_is_the_games_and_compose_applies_inner_first() {
        let m = NodeMatrix::from_words(&[2.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 10.0, 20.0, 30.0]);
        assert_eq!(m, NodeMatrix { scale: 2.0, ..turn_z([10.0, 20.0, 30.0]) });
        assert_eq!(m.point([1.0, 0.0, 0.0]), [10.0, 22.0, 30.0]);
        let inner = NodeMatrix {
            position: [1.0, 0.0, 0.0],
            ..NodeMatrix::IDENTITY
        };
        let c = m.compose(&inner);
        let p = [0.5, 0.25, 1.0];
        let want = m.point(inner.point(p));
        let got = c.point(p);
        for k in 0..3 {
            assert!((want[k] - got[k]).abs() < 1e-5, "{want:?} {got:?}");
        }
        assert_eq!(std::mem::size_of::<NodeMatrix>(), 0x34);
    }

    /// Two nodes: the root at the origin and an arm whose rest frame is at
    /// x = 1. A vertex at x = 2 half on each.
    fn arm() -> ModelInput {
        ModelInput {
            inverse_binds: vec![
                NodeMatrix::IDENTITY,
                NodeMatrix {
                    position: [-1.0, 0.0, 0.0],
                    ..NodeMatrix::IDENTITY
                },
            ],
            sections: vec![ModelSectionInput {
                positions: vec![[0.0; 3], [2.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                uvs: vec![[0.0; 2]; 3],
                normals: vec![[0.0, 0.0, 1.0]; 3],
                // Local node 0 is model node 1 and local 1 is model node 0.
                node_indices: vec![[1, 0, 0, 0], [0, 1, 0, 0], [1, 0, 0, 0]],
                node_weights: vec![[1.0, 0.0, 0.0, 0.0], [0.5, 0.5, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0]],
                node_map: vec![1, 0],
                parts: vec![
                    ModelPartInput {
                        material: 3,
                        transparent: false,
                        triangles: vec![[0, 1, 2], [0, 0, 1]],
                    },
                    ModelPartInput {
                        material: 1,
                        transparent: true,
                        triangles: vec![[0, 1, 2]],
                    },
                ],
            }],
        }
    }

    /// A section with fewer texcoords than vertices has no value retail would
    /// draw with: a named gap (a panic under `H2_GAPS=panic`), not a zero uv.
    #[test]
    #[should_panic(expected = "1 uvs and 3 normals for 3 vertices")]
    fn a_section_short_of_texcoords_is_a_named_gap() {
        let mut input = arm();
        input.sections[0].uvs.truncate(1);
        Model::build(&input);
    }

    #[test]
    fn sections_map_their_nodes_and_parts_become_draws() {
        let m = Model::build(&arm());
        assert_eq!(m.vertices.len(), 3);
        assert_eq!(m.vertices[1].nodes, [1, 0, 0, 0], "local 0 -> model 1, local 1 -> model 0");
        assert_eq!(m.vertices[0].nodes, [0, 0, 0, 0], "local 1 -> model 0");
        assert_eq!(m.draws, vec![ModelDraw { material: 3, first_index: 0, index_count: 3 }]);
        assert_eq!((m.stats.transparent_parts, m.stats.dropped_triangles), (1, 1));
        assert_eq!(m.materials(), vec![3]);
        assert_eq!(m.transparents, vec![ModelDraw { material: 1, first_index: 3, index_count: 3 }], "after the opaque part");
        assert_eq!(m.transparent_materials(), vec![1]);
        assert_eq!(m.indices.len(), 6);
    }

    #[test]
    fn at_rest_the_model_is_where_it_was_built_and_a_turned_node_moves_its_share() {
        let m = Model::build(&arm());
        // Rest pose: each node's world matrix is its rest frame (the inverse's inverse).
        let rest = [
            NodeMatrix::IDENTITY,
            NodeMatrix {
                position: [1.0, 0.0, 0.0],
                ..NodeMatrix::IDENTITY
            },
        ];
        for v in &m.vertices {
            assert_eq!(m.skin(v, &rest), v.position);
        }
        // Turn the arm a quarter about z at its joint: the vertex at x = 2 is
        // half (2, 0, 0) and half (1, 1, 0).
        let posed = [rest[0], turn_z([1.0, 0.0, 0.0])];
        assert_eq!(m.skin(&m.vertices[1], &posed), [1.5, 0.5, 0.0]);
        // Vertex 2's local node 1 is model node 0 through the map: the root,
        // which did not move.
        assert_eq!(m.vertices[2].nodes, [0, 0, 0, 0]);
        assert_eq!(m.skin(&m.vertices[2], &posed), [0.0, 1.0, 0.0]);
        // A vertex wholly on the arm turns with it: (0, 1, 0) is (-1, 1, 0)
        // from the joint; turned, (-1, -1, 0) from it.
        let on_arm = ModelVertex {
            position: [0.0, 1.0, 0.0],
            nodes: [1, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
            ..ModelVertex::default()
        };
        assert_eq!(m.skin(&on_arm, &posed), [0.0, -1.0, 0.0]);
    }

    #[test]
    fn rigid_sections_bind_to_their_first_mapped_node() {
        let mut input = arm();
        let s = &mut input.sections[0];
        s.node_indices.clear();
        s.node_weights.clear();
        let m = Model::build(&input);
        assert!(m.vertices.iter().all(|v| v.nodes == [1, 0, 0, 0] && v.weights == [1.0, 0.0, 0.0, 0.0]));
    }

    /// A vertex index that names neither a node nor a blend row is bound to
    /// the root and named once for the model (a panic under `H2_GAPS=panic`).
    #[test]
    #[should_panic(expected = "model arm: 1 node indices name no node or blend row")]
    fn an_index_past_the_nodes_and_blends_is_a_named_gap() {
        let mut input = arm();
        input.sections[0].node_indices[0] = [7, 0, 0, 0];
        input.sections[0].node_map.clear();
        Model::build_skinned(&input, &SkinInput { name: "arm".into(), ..Default::default() });
    }

    fn rest_pose() -> [NodeMatrix; 2] {
        [NodeMatrix::IDENTITY, NodeMatrix { position: [1.0, 0.0, 0.0], ..NodeMatrix::IDENTITY }]
    }

    /// Two sections of one triangle each, neither with vertex nodes: the
    /// first rigid on node 1 (its own node), the second on node 0.
    fn two_rigid_sections() -> (ModelInput, SkinInput) {
        let section = |x: f32| ModelSectionInput {
            positions: vec![[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0], [x, 1.0, 0.0]],
            uvs: vec![[0.0; 2]; 3],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            parts: vec![ModelPartInput { material: 0, transparent: false, triangles: vec![[0, 1, 2]] }],
            ..Default::default()
        };
        let input = ModelInput { inverse_binds: arm().inverse_binds, sections: vec![section(1.0), section(-3.0)] };
        (input, SkinInput { name: "two".into(), rigid_nodes: vec![Some(1), Some(0)], ..Default::default() })
    }

    #[test]
    fn a_rigid_section_is_posed_by_its_own_node() {
        let (input, skin) = two_rigid_sections();
        let m = Model::build_skinned(&input, &skin);
        assert_eq!(m.vertices[0].nodes[0], 1, "the first section is on node 1, not node 0");
        assert_eq!(m.vertices[3].nodes[0], 0);
        let posed = [NodeMatrix::IDENTITY, turn_z([1.0, 0.0, 0.0])];
        // (1, 0, 0) is the arm's joint: it stays; (2, 0, 0) turns to (1, 1, 0).
        assert_eq!(m.skin(&m.vertices[0], &posed), [1.0, 0.0, 0.0]);
        assert_eq!(m.skin(&m.vertices[1], &posed), [1.0, 1.0, 0.0]);
        // The second section is on the root, which did not move.
        assert_eq!(m.skin(&m.vertices[3], &posed), [-3.0, 0.0, 0.0]);
        // Without the section's node it is on node 0 (the node map is
        // empty): the rest-pose T shape.
        let no_node = Model::build(&input);
        assert_eq!(no_node.vertices[1].nodes[0], 0);
    }

    #[test]
    fn an_index_past_the_nodes_reads_the_blend_row_not_node_0() {
        let mut input = arm();
        input.sections[0].node_map.clear();
        // Vertex 1 (at x = 2) is wholly on row 2, the first blend row.
        input.sections[0].node_indices[1] = [2, 0, 0, 0];
        input.sections[0].node_weights[1] = [1.0, 0.0, 0.0, 0.0];
        let blend = BlendInput { indices: [0, 1, u8::MAX, 0], weights: [0.5, 0.5, 0.0] };
        let m = Model::build_skinned(&input, &SkinInput { name: "arm".into(), blends: vec![blend], ..Default::default() });
        assert_eq!(m.stats.bad_nodes, 0);
        assert_eq!(m.vertices[1].nodes[0], 2);
        assert_eq!(m.blends, vec![vec![(0, 0.5), (1, 0.5)]]);
        let posed = [NodeMatrix::IDENTITY, turn_z([1.0, 0.0, 0.0])];
        // Half (2, 0, 0) on the root and half (1, 1, 0) on the arm; node 0
        // alone would leave it at (2, 0, 0).
        assert_eq!(m.skin(&m.vertices[1], &posed), [1.5, 0.5, 0.0]);
        assert_eq!(m.palette_vertices()[1].nodes[0], 0, "the node-palette draw has no blend rows");
    }

    #[test]
    fn a_blend_row_reads_earlier_blend_rows() {
        let mut input = arm();
        input.sections[0].node_map.clear();
        let blends = vec![
            BlendInput { indices: [0, 1, u8::MAX, 0], weights: [0.5, 0.5, 0.0] },
            // Row 3 is all of row 2.
            BlendInput { indices: [2, u8::MAX, 0, 0], weights: [1.0, 0.0, 0.0] },
        ];
        let m = Model::build_skinned(&input, &SkinInput { name: "arm".into(), blends, ..Default::default() });
        assert_eq!(m.stats.bad_nodes, 0);
        assert_eq!(m.blends[1], vec![(0, 0.5), (1, 0.5)]);
    }

    /// Weights of 128 and 126 over 255 sum short of one. The body stands a
    /// thousand units from the world origin, in its rest pose: the vertex
    /// on both nodes is where its rest position puts it, not 2/255 of the
    /// way to the origin (eight units off, far outside the caster's
    /// sphere, a stripe across its shadow tile).
    #[test]
    fn weights_short_of_one_skin_to_the_body_not_towards_the_origin() {
        let mut input = arm();
        input.sections[0].node_map.clear();
        input.sections[0].node_indices[1] = [0, 1, 0, 0];
        input.sections[0].node_weights[1] = [128.0 / 255.0, 126.0 / 255.0, 0.0, 0.0];
        let m = Model::build(&input);
        let w = m.vertices[1].weights;
        assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-6, "{w:?}");
        let at = |x: f32| NodeMatrix { position: [x, 0.0, 0.0], ..NodeMatrix::IDENTITY };
        // The rest frames (node 1's at x = 1) moved a thousand along x.
        let posed = [at(1000.0), at(1001.0)];
        let p = m.skin(&m.vertices[1], &posed);
        assert!((p[0] - 1002.0).abs() < 1e-3 && p[1].abs() < 1e-6 && p[2].abs() < 1e-6, "{p:?}");
        let skinned = crate::sun_casters::skin_within(&m, &posed, Some(([1001.0, 0.5, 0.0], 1.2)));
        assert_eq!((skinned.far, skinned.unplaced), (0, 0));
        assert_eq!(skinned.mesh.indices.len(), 3);
    }

    #[test]
    fn affine_weights_drop_what_weighs_nothing_and_fall_back_to_the_first_slot() {
        assert_eq!(affine_weights([0.5, 0.25, 0.25, 0.0]), [0.5, 0.25, 0.25, 0.0]);
        assert_eq!(affine_weights([0.5, 0.5, -1.0, f32::NAN]), [0.5, 0.5, 0.0, 0.0]);
        assert_eq!(affine_weights([0.0; 4]), [1.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn a_skinned_caster_under_a_pose_differs_from_the_rest_pose() {
        let (input, skin) = two_rigid_sections();
        let m = Model::build_skinned(&input, &skin);
        let at_rest = crate::sun_casters::skin(&m, &rest_pose());
        let posed = crate::sun_casters::skin(&m, &[NodeMatrix::IDENTITY, turn_z([1.0, 0.0, 0.0])]);
        assert_eq!(at_rest.positions.len(), posed.positions.len());
        assert_ne!(at_rest.positions, posed.positions);
        assert_eq!(at_rest.positions[1], [2.0, 0.0, 0.0]);
        assert_eq!(posed.positions[1], [1.0, 1.0, 0.0]);
    }
}
