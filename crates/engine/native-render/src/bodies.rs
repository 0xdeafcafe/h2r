//! The Forge monitors' bodies in the world (docs/game/
//! forge-monitor-appearance.md, ML4): each other seat's presentation model
//! at its pose, drawn into every game view over the world's colour and
//! depth by the frame graph (`frame_graph::bodies`).
//!
//! The game publishes the frame's [`Set`] ([`publish`]): the models it
//! holds (read from a campaign map at run time, [`BodyModel`]) and the
//! bodies to place. Nothing here reads guest memory: a body is its model
//! at a pose, in the model's rest pose, so a machine that draws none runs
//! the same game.

use crate::model::{Model, NodeMatrix};

/// One seat's body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    /// The model's index in [`Set::models`].
    pub model: usize,
    pub position: [f32; 3],
    /// Radians about z, then the pitch about the body's left axis
    /// (positive looks up): the pose's yaw and pitch.
    pub yaw: f32,
    pub pitch: f32,
    /// The colour the lit colour is mixed towards, by its alpha
    /// (`instances::ObjectInput::highlight`); `[0; 4]` draws it as lit.
    pub highlight: [u8; 4],
    /// A sphere around the body, for culling.
    pub sphere: ([f32; 3], f32),
}

/// The node matrix that puts a model at `body`'s pose: its basis is the
/// pose's forward, left and up, its scale one.
pub fn placement(body: &Body) -> NodeMatrix {
    let (sy, cy) = body.yaw.sin_cos();
    let (sp, cp) = body.pitch.sin_cos();
    let forward = [cy * cp, sy * cp, sp];
    let left = [-sy, cy, 0.0];
    // up = forward x left, so a level body's up is +z.
    let up = [
        forward[1] * left[2] - forward[2] * left[1],
        forward[2] * left[0] - forward[0] * left[2],
        forward[0] * left[1] - forward[1] * left[0],
    ];
    NodeMatrix {
        scale: 1.0,
        forward,
        left,
        up,
        position: body.position,
    }
}

/// The inverse of a node matrix (uniform scale, orthonormal axes).
pub fn inverse(m: &NodeMatrix) -> Option<NodeMatrix> {
    if !m.is_finite() || m.scale.abs() < 1e-9 {
        return None;
    }
    let s = 1.0 / m.scale;
    let forward = [m.forward[0], m.left[0], m.up[0]];
    let left = [m.forward[1], m.left[1], m.up[1]];
    let up = [m.forward[2], m.left[2], m.up[2]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let t = m.position;
    Some(NodeMatrix {
        scale: s,
        forward,
        left,
        up,
        position: [
            -s * dot(m.forward, t),
            -s * dot(m.left, t),
            -s * dot(m.up, t),
        ],
    })
}

/// The model's nodes with the body at `body`'s pose, every node in its rest
/// frame: the rest frame is the inverse of the model's inverse bind, so a
/// skinned vertex lands at the pose of the model's rest space. `None` when
/// an inverse bind has no inverse.
pub fn nodes(model: &Model, body: &Body) -> Option<Vec<NodeMatrix>> {
    let at = placement(body);
    model
        .inverse_binds
        .iter()
        .map(|bind| inverse(bind).map(|rest| at.compose(&rest)))
        .collect()
}

#[cfg(feature = "gpu")]
pub use published::*;

#[cfg(feature = "gpu")]
mod published {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    use super::Body;
    use crate::gpu::Image;
    use crate::model::Model;

    /// A model the game holds for the bodies: the render model and each
    /// opaque material's base map (a material missing draws white).
    #[derive(Clone)]
    pub struct BodyModel {
        pub model: Model,
        pub bases: Vec<(u16, Image)>,
        /// Optional detail image by model-local material for textured solids.
        pub details: Vec<(u16, Image)>,
        /// Heightfield material IDs in vertex weight order, including
        /// missing pictures. Ordinary models leave this empty.
        pub terrain_layers: Vec<u16>,
        /// Boxes a world-space model's draws are culled by, each beside
        /// the body's sphere (`instances::part_boxes`); empty culls by the
        /// sphere alone.
        pub parts: Vec<crate::instances::PartBox>,
    }

    /// What the game published for the frame.
    #[derive(Clone, Default)]
    pub struct Set {
        pub models: Vec<Arc<BodyModel>>,
        pub bodies: Vec<Body>,
    }

    static PUBLISHED: Mutex<Option<Arc<Set>>> = Mutex::new(None);
    static HAS_PUBLISHED: AtomicBool = AtomicBool::new(false);

    /// The frame's bodies, or none. An empty set is none.
    pub fn publish(set: Option<Set>) {
        let set = set.filter(|s| !s.bodies.is_empty()).map(Arc::new);
        if set.is_none() && !HAS_PUBLISHED.swap(false, Ordering::AcqRel) {
            return;
        }
        HAS_PUBLISHED.store(set.is_some(), Ordering::Release);
        *PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()) = set;
    }

    pub fn published() -> Option<Arc<Set>> {
        if !HAS_PUBLISHED.load(Ordering::Acquire) {
            return None;
        }
        PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Surface tags are fixed for the group's mesh revision. Only the
    /// gate uses the jamb X and remaining lifetime; only a paint-in uses
    /// `keys`, `reveal` and the first three components of `shape`.
    #[derive(Clone, Default)]
    pub struct Formation {
        /// Model index, vertex range, channel (1..=4 for jambs, 5..=8
        /// for their removable faces, 9 for canvas, 10 for shade mesh,
        /// 11 for natural ground and cliff hulls, 12 for a recessed lamp,
        /// 13 for a bridge projection, 14 for a relic projection).
        pub spans: Arc<[(usize, std::ops::Range<usize>, u8)]>,
        /// The pieces a paint-in draws, a run of vertices each.
        pub keys: Arc<[RevealKeys]>,
        pub front: [f32; 4],
        pub strength: [f32; 4],
        /// The paint-in: its front's distance from where it starts, the
        /// distance its keys span, its speed (units a second) and its
        /// noise seed, in world units. All zero draws every piece whole.
        pub reveal: [f32; 4],
        /// The paint-in's shape, in world units: how far its wire leads
        /// the fill, the width of the light panels behind the fill, the
        /// noise on its front and the projection clock in seconds.
        pub shape: [f32; 4],
    }

    /// One piece's vertices in a paint-in (`models.wgsl`, `reveal`): from
    /// `first` in model `model`, a pair a vertex: the vertex's corner class
    /// in its face (0 the fan's first corner, 1 its second, 2 its last,
    /// 3 any other; the shader draws a face's outline from them) and its
    /// arrival key, 0..=127, the square root of the arrival's share of the
    /// span.
    #[derive(Clone, Debug, PartialEq)]
    pub struct RevealKeys {
        pub model: usize,
        pub first: usize,
        pub keys: Arc<[[u8; 2]]>,
    }

    /// The blue byte's bit that marks a vertex of a paint-in. The low four
    /// bits keep the surface channel; bits 5 and 6 hold the corner class.
    pub const REVEAL_TAG: u8 = 16;

    impl Formation {
        /// Tag the upload only. Several models can share the same open sky bake.
        /// A paint-in's vertex keeps its sky and sun shares; its alpha
        /// keeps the high bit (it has a light) and holds the key below it.
        /// A vertex with no light of its own is left alone.
        pub(crate) fn tagged(&self, light: &ModelLight) -> Arc<Vec<[u8; 4]>> {
            let mut data = Arc::clone(&light.light);
            for (model, range, channel) in self.spans.iter() {
                if *model == light.model && range.end <= data.len() && !range.is_empty() {
                    for pixel in &mut Arc::make_mut(&mut data)[range.clone()] {
                        pixel[2] = *channel;
                    }
                }
            }
            for run in self.keys.iter() {
                let end = run.first + run.keys.len();
                if run.model != light.model || run.keys.is_empty() || end > data.len() {
                    continue;
                }
                let pixels = &mut Arc::make_mut(&mut data)[run.first..end];
                for (pixel, [class, key]) in pixels.iter_mut().zip(run.keys.iter()) {
                    if pixel[3] > 127 {
                        pixel[2] = (pixel[2] & 15) | REVEAL_TAG | (class & 3) << 5;
                        pixel[3] = 128 | (key & 127);
                    }
                }
            }
            data
        }
    }

    /// One light model's live instances (`instance_models`): one model of
    /// every instance of the light model, its one body at the origin,
    /// lit as `lighting` says. `rev` is the instances' change count; a
    /// device holds the group's model until it changes.
    #[derive(Clone)]
    pub struct InstanceGroup {
        pub rev: u64,
        /// The model-local materials' names, by index
        /// ([`crate::instance_models::Built::materials`]).
        pub materials: Vec<String>,
        /// A live glazing material drawn over the scene after opaque objects.
        pub glazing: Option<u16>,
        pub set: Set,
        pub lighting: crate::model_gpu::Lighting,
        /// Live heightfields supply XY texture coordinates and the number
        /// of repeats per world unit for the cliff projections.
        pub terrain_frequency: Option<f32>,
        /// A generated section per model, in set order. Each tests its
        /// spatial tree against the view at its current reveal offset.
        pub sections: Vec<SectionVisibility>,
        /// The light the group's vertices with a light of their own draw
        /// with (`lights`); `None` lights every vertex by `lighting`.
        pub built: Option<crate::model_gpu::BuiltLight>,
        /// A light a vertex for models of `set`, apart from `rev`: a
        /// device uploads a model's light again when its count moves, and
        /// nothing else.
        pub lights: Vec<ModelLight>,
        pub formation: Formation,
        /// Local lighting on built surfaces outside the BSP light lists.
        pub lamp: Option<crate::model_gpu::Lamp>,
        /// World-space centres of downward-facing inset lights.
        pub fixtures: std::sync::Arc<[[f32; 3]]>,
        /// The polygon offset the group's draws take, so a face coplanar
        /// with the structure wins its depth test
        /// ([`crate::instance_models::DEPTH_OFFSET`]).
        pub depth_offset: Option<crate::pass_state::DepthOffset>,
    }

    pub type SectionVisibility = Arc<dyn Fn(&crate::cull::Frustum, [f32; 3]) -> bool + Send + Sync>;

    /// The light a vertex of one model of an [`InstanceGroup`]
    /// (`model_gpu::vertex_light`, in the model's vertex order).
    #[derive(Clone)]
    pub struct ModelLight {
        /// The model's index in the group's `set.models`.
        pub model: usize,
        /// Counts the light's changes.
        pub rev: u64,
        pub light: Arc<Vec<[u8; 4]>>,
    }

    static INSTANCES: Mutex<Vec<Arc<InstanceGroup>>> = Mutex::new(Vec::new());
    static HAS_INSTANCES: AtomicBool = AtomicBool::new(false);
    static INSTANCE_CONSUMER: AtomicBool = AtomicBool::new(false);

    /// The frame's live instances. The frame graph draws them from the
    /// first publish on ([`instances_registered`]).
    pub fn publish_instances(groups: Vec<InstanceGroup>) {
        INSTANCE_CONSUMER.store(true, Ordering::Release);
        let groups: Vec<_> = groups.into_iter().filter(|g| !g.set.bodies.is_empty()).map(Arc::new).collect();
        if groups.is_empty() && !HAS_INSTANCES.swap(false, Ordering::AcqRel) {
            return;
        }
        if !groups.iter().any(|g| !g.sections.is_empty()) {
            crate::frame_graph::bodies::release_sections();
        }
        HAS_INSTANCES.store(!groups.is_empty(), Ordering::Release);
        *INSTANCES.lock().unwrap_or_else(|e| e.into_inner()) = groups;
    }

    pub fn published_instances() -> Vec<Arc<InstanceGroup>> {
        if !HAS_INSTANCES.load(Ordering::Acquire) {
            return Vec::new();
        }
        INSTANCES.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Whether the game has published instances at all: the renderer's
    /// stage exists and reads them.
    pub fn instances_registered() -> bool {
        INSTANCE_CONSUMER.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ModelInput, ModelPartInput, ModelSectionInput};

    #[cfg(feature = "gpu")]
    #[test]
    fn formation_marks_only_its_vertices_and_never_mutates_a_shared_bake() {
        use std::sync::Arc;
        let open = Arc::new(vec![[172, 208, 0, 255]; 4]);
        let mut light = ModelLight { model: 0, rev: 1, light: Arc::clone(&open) };
        let formation = Formation {
            spans: Arc::from([(0, 1..3, 5), (1, 0..4, 1)]),
            ..Default::default()
        };
        let tagged = formation.tagged(&light);
        assert_eq!(tagged[0], open[0]);
        assert_eq!(tagged[1..3], [[172, 208, 5, 255]; 2]);
        assert_eq!(tagged[3], open[3]);
        light.model = 1;
        assert_eq!(formation.tagged(&light)[..], [[172, 208, 1, 255]; 4]);
        light.model = 2;
        assert!(Arc::ptr_eq(&formation.tagged(&light), &open));
        assert_eq!(open[..], [[172, 208, 0, 255]; 4]);
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn a_paint_in_keeps_the_light_and_the_channel_and_skips_unlit_vertices() {
        use std::sync::Arc;
        let mut stream = vec![[172, 208, 0, 255]; 4];
        stream[3] = [0, 0, 0, 0];
        let light = ModelLight { model: 0, rev: 1, light: Arc::new(stream) };
        let formation = Formation {
            spans: Arc::from([(0, 0..2, 9)]),
            keys: Arc::from([RevealKeys { model: 0, first: 1, keys: Arc::from([[3, 127], [1, 0], [2, 64]]) }]),
            ..Default::default()
        };
        let tagged = formation.tagged(&light);
        assert_eq!(tagged[0], [172, 208, 9, 255], "outside the run");
        assert_eq!(tagged[1], [172, 208, 9 | REVEAL_TAG | 3 << 5, 255]);
        assert_eq!(tagged[2], [172, 208, REVEAL_TAG | 1 << 5, 128]);
        assert_eq!(tagged[3], [0; 4], "no light of its own: drawn whole");
        // A run past the stream's end tags nothing.
        let long = Formation {
            keys: Arc::from([RevealKeys { model: 0, first: 2, keys: Arc::from([[0, 1]; 3]) }]),
            ..Default::default()
        };
        assert!(Arc::ptr_eq(&long.tagged(&light), &light.light));
    }

    fn body(yaw: f32, pitch: f32, position: [f32; 3]) -> Body {
        Body {
            model: 0,
            position,
            yaw,
            pitch,
            highlight: [0; 4],
            sphere: (position, 1.0),
        }
    }

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5)
    }

    #[test]
    fn a_level_body_at_zero_yaw_is_the_identity_moved_to_its_position() {
        let m = placement(&body(0.0, 0.0, [1.0, 2.0, 3.0]));
        assert!(near(m.forward, [1.0, 0.0, 0.0]));
        assert!(near(m.left, [0.0, 1.0, 0.0]));
        assert!(near(m.up, [0.0, 0.0, 1.0]));
        assert_eq!((m.scale, m.position), (1.0, [1.0, 2.0, 3.0]));
    }

    #[test]
    fn yaw_turns_it_about_z_and_pitch_lifts_its_nose() {
        let quarter = std::f32::consts::FRAC_PI_2;
        let m = placement(&body(quarter, 0.0, [0.0; 3]));
        assert!(near(m.forward, [0.0, 1.0, 0.0]));
        assert!(near(m.left, [-1.0, 0.0, 0.0]));
        assert!(near(m.up, [0.0, 0.0, 1.0]));
        let up = placement(&body(0.0, quarter, [0.0; 3]));
        assert!(near(up.forward, [0.0, 0.0, 1.0]), "looks up");
        assert!(near(up.up, [-1.0, 0.0, 0.0]), "its top turns back");
        // Orthonormal at any pose.
        let any = placement(&body(0.7, -0.4, [0.0; 3]));
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        assert!(dot(any.forward, any.left).abs() < 1e-5);
        assert!(dot(any.forward, any.up).abs() < 1e-5);
        assert!((dot(any.up, any.up) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn the_inverse_undoes_the_node() {
        let m = placement(&body(0.9, 0.3, [4.0, -2.0, 1.5]));
        let back = inverse(&m).expect("a rigid node inverts");
        let p = [0.3, -1.2, 2.5];
        assert!(near(back.point(m.point(p)), p));
        assert!(near(m.point(back.point(p)), p));
        let mut flat = m;
        flat.scale = 0.0;
        assert_eq!(inverse(&flat), None);
    }

    fn model_with_binds(binds: Vec<NodeMatrix>) -> Model {
        Model::build(&ModelInput {
            inverse_binds: binds,
            sections: vec![ModelSectionInput {
                positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                uvs: vec![[0.0; 2]; 3],
                normals: vec![[0.0, 0.0, 1.0]; 3],
                parts: vec![ModelPartInput {
                    material: 0,
                    transparent: false,
                    triangles: vec![[0, 1, 2]],
                }],
                ..Default::default()
            }],
        })
    }

    #[test]
    fn a_nodes_rest_frame_under_the_pose_skins_the_rest_model_to_the_pose() {
        // A second node whose rest frame is 2 units up the model's z: its
        // inverse bind moves the other way.
        let rest = NodeMatrix {
            position: [0.0, 0.0, 2.0],
            ..NodeMatrix::IDENTITY
        };
        let model = model_with_binds(vec![NodeMatrix::IDENTITY, inverse(&rest).unwrap()]);
        let b = body(0.5, 0.0, [10.0, 0.0, 0.0]);
        let world = nodes(&model, &b).expect("both invert");
        assert_eq!(world.len(), 2);
        // Skinning is node * inverse bind: a rest point lands where the
        // pose puts the model's rest space, for every node.
        let at = placement(&b);
        for (node, bind) in world.iter().zip(&model.inverse_binds) {
            let p = [0.4, 0.2, 2.1];
            assert!(near(node.point(bind.point(p)), at.point(p)));
        }
    }

    #[test]
    fn a_model_whose_bind_has_no_inverse_places_no_nodes() {
        let flat = NodeMatrix {
            scale: 0.0,
            ..NodeMatrix::IDENTITY
        };
        let model = model_with_binds(vec![flat]);
        assert_eq!(nodes(&model, &body(0.0, 0.0, [0.0; 3])), None);
    }
}
