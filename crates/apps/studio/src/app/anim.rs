//! model that uses it (docs/apps/studio/agent-api/agent-api.md, "Model poses"; slice M1
//! of docs/apps/studio/rich-editors.md). The Clip screen ([`crate::ui`]) and the agent API
//! (`anim.list`, `anim.pose`, [`crate::api::anim`]) both go through the
//! `App` methods here, so they are one path.
//!
//! **How a pose is built.** [`tags::anim_sample::AnimationClip::sample`]
//! gives the animation's own channels per node, in the node's local
//! space; a channel it supplies none for is the render model node's own
//! default (`mode` node `+0xc` translation, `+0x18` orientation), as the
//! game composes a model. The graph's nodes and the render model's are
//! the same list, indexed alike (the engine writes an animation's
//! channels by node index into the object's nodes), which is what the
//! graph is refused over when the counts disagree. The merged locals
//! compose up the render model's parent links, Halo 2's rotation rule,
//! which the Halo 1 converter writes in and its disc round-trip checks
//! (`h1-assets/src/models/skin_tests.rs`); the world matrices take the
//! place of the rest pose the native view draws
//! ([`scenario_edit::native_view::posed_nodes`]). An overlay animation
//! applies over the base with the engine's scaled-add rule
//! ([`tags::anim_sample::Pose::add_overlay`]).
//!
//! **The timeline.** [`App::anim_read`] decodes a clip to dense frames and
//! reduces them to keys within a tolerance ([`tags::anim_keys`]), listed
//! per node and channel for `anim.read` and the initial editing document.
//! [`Transport`] is the timeline's scrub head,
//! play, loop and speed, one type for the window and its tests.
//!
//! The graph, its clips and the models are read once per (map, tag) and
//! kept: sampling a frame needs no map access, so scrubbing stays cheap.
//! The window and the API read the map the Tags tool shows
//! ([`App::open_shown_map`]), never writing it.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use map::TagId;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::{SkeletonNode, posed_nodes};
use scenario_edit::native_view::preview::{self, Matrix, Piece};
use tags::anim_keys::{self, Keys, Tolerance};
use tags::anim_move::{self, Step};
use tags::anim_sample::{Mat4, NodeDefault, NodeTransform, Pose};
use tags::object::Context;

use super::App;

mod aside;
pub mod bench;
mod document;
pub(crate) mod face;
pub mod find;
pub(crate) mod grab;
mod loaded;
mod played;
pub mod player;
pub mod port;
pub mod sheet;
mod transport;
pub(crate) mod tree;
pub mod view;
pub use document::save::{AnimationPlacement, SavedAnimation};
pub use face::{Drive, FacePose, FaceWeight, mouth_weight};
pub use document::transfer::{RetargetOptions, Transfer};
pub use document::mouth::{MouthShapes, ShapeFrom, ShapeRow, shape_action};

/// The longest clip the page saves: ten minutes.
pub const MAX_FRAMES: usize = 18_000;
pub(crate) use loaded::{BACKGROUND, GraphKey, sphere_of};
pub use loaded::{AnimError, AnimSummary, ModelUser};
use loaded::{Loaded, Posed, Raw, check_graph, graph_in, id_text, read_graph};
pub use transport::{HZ, Transport};
pub use document::rig::{
    DocStatus, KeyedPose, NodeFilter, branch, RangeEdit, SavedMark, SkeletonRow, ValueFrom, channel_value,
    copy_pose, edit_range, key_values, node_label, parent_of, pose_values, skeleton_rows, tracks, tree_order,
};
pub(crate) use document::rig::{rest_value, skeleton_rows_for};

/// The most the pictures of a graph's models take of a page, which the
/// models past it do without.
const MODELS: u64 = if cfg!(feature = "native") { 1 << 40 } else { 96 << 20 };

const NO_ROOM: &str = "the page keeps 96 MiB of a graph's models, and the ones before it take that. h2studio shows it";

/// The orbit a posed model is framed at: the ground view's angles.
const YAW: f32 = 0.8;
const PITCH: f32 = 0.35;

/// A graph read: its animations, and the models that use it.
#[derive(Clone, Debug)]
pub struct AnimInfo {
    pub nodes: usize,
    pub animations: Vec<AnimSummary>,
    pub users: Vec<ModelUser>,
}

/// One node of the pose: the local transform that composes (the
/// animation's channel where it has one, the node's default where it does
/// not), which channels the animation supplied, and the posed world
/// matrix when a model was posed.
#[derive(Clone, Debug)]
pub struct PoseNode {
    /// The graph node's name, resolved through the map's strings.
    pub name: Option<String>,
    pub parent: i16,
    pub rotation: [f32; 4],
    pub translation: [f32; 3],
    pub scale: f32,
    /// `[rotation, translation, scale]`: whether the animation (base or
    /// overlay) supplied the channel; where false, the value is the
    /// node's default.
    pub has: [bool; 3],
    /// The posed model-space matrix, column-major `T·R·S`; `None` when no
    /// model was posed (the graph alone gives no skeleton to compose on).
    pub world: Option<tags::anim_sample::Mat4>,
}

/// A posed model, ready to draw.
#[derive(Clone, Debug)]
pub struct PoseModel {
    /// The object whose model was posed.
    pub object: TagId,
    pub name: String,
    pub piece: Arc<Piece>,
    /// It is in a look picked for it, which `piece` has, and not in its own.
    pub dressed: bool,
    /// One node matrix per model node, in place of the rest pose.
    pub nodes: Vec<Matrix>,
    /// The sphere the posed vertices lie in, for culling.
    pub sphere: ([f32; 3], f32),
    /// The posed vertices' bounds, reused to fit the interactive canvas.
    pub bounds: Option<([f32; 3], [f32; 3])>,
    /// The camera that frames the posed model.
    pub camera: Camera,
}

/// One animation, one frame, answered.
#[derive(Clone, Debug)]
pub struct PoseAnswer {
    pub animation: AnimSummary,
    /// The frame sampled (fractional frames blend the neighbours).
    pub frame: f32,
    pub nodes: Vec<PoseNode>,
    /// Local transforms under the overlay, including model defaults.
    /// The gizmo uses them to turn composed transforms back into delta keys.
    pub base_nodes: Option<Vec<PoseNode>>,
    /// The model posed, when the map has one that uses the graph.
    pub model: Option<PoseModel>,
    pub notes: Vec<String>,
}

/// One channel of a node on the timeline: a rotation, translation or scale
/// as keys.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadChannel {
    pub kind: anim_keys::Kind,
    pub keys: Vec<anim_keys::Key>,
    /// More than one key: the channel changes over the clip.
    pub moves: bool,
}

/// One row of the timeline: a node with the channels the clip drives.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadNode {
    pub index: usize,
    /// The graph node's name, resolved through the map's strings.
    pub name: Option<String>,
    pub parent: i16,
    pub channels: Vec<ReadChannel>,
}

/// One animation read as the timeline shows it.
#[derive(Clone, Debug)]
pub struct AnimRead {
    pub animation: AnimSummary,
    pub frames: usize,
    /// One row per node of the clip, in node order.
    pub nodes: Vec<ReadNode>,
    /// The keys the rows list, within [`Keys::tolerance`] of the dense
    /// frames at every frame.
    pub keys: Keys,
    /// How many dense channel values the clip decodes to (channels times
    /// frames): what the keys replace.
    pub dense_values: usize,
    /// The largest error of the keys against the dense frames, per kind
    /// `[rotation (radians), translation, scale]`.
    pub max_error: [f32; 3],
    /// Events the animation declares: frame, sound and effect blocks,
    /// counted but not decoded.
    pub events: [usize; 3],
    pub notes: Vec<String>,
}

impl Loaded {
    fn pose(
        &self,
        summary: AnimSummary,
        frame: f32,
        pose: Pose,
        overlay: Option<(&Pose, f32)>,
        model: Option<&str>,
    ) -> Result<PoseAnswer, AnimError> {
        self.pose_on(&self.models, summary, frame, pose, overlay, model)
    }

    /// The model `object` at rest on the bones it has by now. Where a bone
    /// rests moves no vertex, so the picture is the file's.
    fn at_rest(&self, summary: AnimSummary, object: TagId) -> Result<PoseAnswer, AnimError> {
        let who = id_text(object);
        let on = |models: &[Posed]| {
            let piece = models.iter().find(|(user, _)| user.object == object).and_then(|(_, p)| p.as_ref().ok());
            let bones = piece.map_or(self.graph.nodes.len(), |p| p.skeleton.len());
            let still = Pose { nodes: vec![NodeTransform::default(); bones] };
            self.pose_on(models, summary.clone(), 0.0, still, None, Some(&who))
        };
        let mut now = on(&self.models)?;
        if self.rebuilt {
            now.model = on(&self.filed)?.model;
        }
        Ok(now)
    }

    fn pose_on(
        &self,
        models: &[Posed],
        summary: AnimSummary,
        frame: f32,
        mut pose: Pose,
        overlay: Option<(&Pose, f32)>,
        model: Option<&str>,
    ) -> Result<PoseAnswer, AnimError> {
        let nodes_of = |pose: &Pose, parents: &[i16], worlds: Option<&[Mat4]>| {
            pose.nodes
                .iter()
                .enumerate()
                .map(|(i, n)| PoseNode {
                    name: self.node_names.get(i).cloned().flatten(),
                    parent: parents.get(i).copied().unwrap_or(-1),
                    rotation: n.rotation,
                    translation: n.translation,
                    scale: n.scale,
                    has: [n.has_rotation, n.has_translation, n.has_scale],
                    world: worlds.map(|w| w[i]),
                })
                .collect::<Vec<_>>()
        };
        let apply_overlay = |pose: &mut Pose, parents: &[i16]| -> Result<_, AnimError> {
            let Some((sample, weight)) = overlay else {
                return Ok(None);
            };
            let base_nodes = nodes_of(pose, parents, None);
            pose.add_overlay(sample, weight)
                .map_err(|e| AnimError::Failed(format!("the overlay: {e}")))?;
            Ok(Some(base_nodes))
        };

        let Some(picked) = pick_model(models, model)? else {
            let parents: Vec<_> = self.graph.nodes.iter().map(|n| n.parent).collect();
            let base_nodes = apply_overlay(&mut pose, &parents)?;
            return Ok(PoseAnswer {
                animation: summary,
                frame,
                nodes: nodes_of(&pose, &parents, None),
                base_nodes,
                model: None,
                notes: vec![
                    "no model of this scenario uses this graph: the transforms are the animation's own channels"
                        .to_owned(),
                ],
            });
        };
        let (user, piece) = &models[picked];
        let piece = piece
            .clone()
            .map_err(|e| AnimError::Refused(format!("{}: {e}", user.name)))?;
        if pose.nodes.len() != piece.skeleton.len() {
            return Err(AnimError::Refused(format!(
                "{}: the animation has {} nodes, the render model {}",
                summary.name,
                pose.nodes.len(),
                piece.skeleton.len()
            )));
        }
        // Merge the base's channels with the model's defaults, then add
        // the overlay before composing the local transforms up the tree.
        let defaults = model_defaults(&piece);
        let parents: Vec<_> = defaults.iter().map(|n| n.parent).collect();
        let mut composed = pose
            .merged(&defaults)
            .map_err(|e| AnimError::Failed(e.to_string()))?;
        let base_nodes = apply_overlay(&mut composed, &parents)?;
        let worlds = composed
            .world_matrices(&parents)
            .map_err(|e| AnimError::Failed(e.to_string()))?;
        let nodes = posed_nodes(&piece.skeleton, &composed, &Matrix::IDENTITY)
            .map_err(AnimError::Failed)?;
        let mut points = Vec::new();
        super::model_view::framing::visible(&piece, &nodes, &mut points);
        let bounds = super::model_view::framing::bounds(&points).or_else(|| preview::posed_bounds(&piece, &nodes));
        let camera = preview::framing(bounds.unwrap_or(([-0.5; 3], [0.5; 3])), YAW, PITCH);
        Ok(PoseAnswer {
            animation: summary,
            frame,
            nodes: nodes_of(&composed, &parents, Some(&worlds)),
            base_nodes,
            model: Some(PoseModel {
                object: user.object,
                name: user.name.clone(),
                dressed: self.worn.contains_key(&user.object),
                piece,
                nodes,
                bounds,
                sphere: sphere_of(bounds),
                camera,
            }),
            notes: Vec::new(),
        })
    }

    fn pick_model(&self, model: Option<&str>) -> Result<Option<usize>, AnimError> {
        pick_model(&self.models, model)
    }
}

/// Which model to use: the named one, the only one when none is named,
/// or no selection if the graph has no model. Poses and retargeting
/// interpret names and tag IDs the same way.
fn pick_model<T>(
    models: &[(ModelUser, T)],
    model: Option<&str>,
) -> Result<Option<usize>, AnimError> {
    let names = || {
        models
            .iter()
            .map(|(user, _)| user.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    match model {
        None => match models.len() {
            0 => Ok(None),
            1 => Ok(Some(0)),
            n => Err(AnimError::Refused(format!(
                "{n} models use this graph: {}", names()
            ))),
        },
        Some(want) => models
            .iter()
            .position(|(user, _)| {
                user.name.eq_ignore_ascii_case(want)
                    || id_text(user.object).eq_ignore_ascii_case(want)
            })
            .map(Some)
            .ok_or_else(|| AnimError::Refused(format!(
                "{want:?} is not one of the models using this graph ({})", names()
            ))),
    }
}

/// Retain the rest transforms even after a different graph takes the
/// model preview cache. Open documents can then serve as retarget sources
/// from a different map without reopening it or retaining its mesh.
struct GraphRest {
    name: String,
    models: Vec<(ModelUser, Result<Vec<NodeDefault>, String>)>,
}

impl GraphRest {
    fn of(loaded: &Loaded) -> Self {
        let rest = |piece: &Result<Arc<Piece>, String>| {
            piece.as_ref().map(|piece| model_defaults(piece)).map_err(Clone::clone)
        };
        Self {
            name: loaded.name.clone(),
            models: loaded.models.iter().map(|(user, piece)| (user.clone(), rest(piece))).collect(),
        }
    }

    fn model(&self, model: Option<&str>) -> Result<&[NodeDefault], AnimError> {
        let index = pick_model(&self.models, model)?.ok_or_else(|| {
            AnimError::Refused(format!("{} has no model with a rest skeleton", self.name))
        })?;
        let (user, rest) = &self.models[index];
        rest.as_deref().map_err(|why| AnimError::Refused(format!("{}: {why}", user.name)))
    }
}

/// The editable action placement for a draft animation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftPlacement {
    pub mode: String,
    pub class: String,
    pub weapon_type: String,
    pub action: String,
}

impl Default for DraftPlacement {
    fn default() -> Self {
        Self {
            mode: "any".into(),
            class: "any".into(),
            weapon_type: "any".into(),
            action: String::new(),
        }
    }
}

impl DraftPlacement {
    pub(super) fn as_placement(&self) -> AnimationPlacement<'_> {
        AnimationPlacement {
            mode: Some(&self.mode),
            class: Some(&self.class),
            weapon_type: Some(&self.weapon_type),
            action: Some(&self.action),
        }
    }
}

/// The app's animation documents and the graph currently loaded for posing.
#[derive(Default)]
pub struct Anim {
    pub(crate) save_selection: Option<(TagId, u64, Option<DraftPlacement>)>,
    /// The document Review in the unsaved-edits list asked the editor to
    /// show, until its graph's editor takes it ([`App::anim_take_review`]).
    pub(crate) review: Option<u64>,
    loaded: Option<Loaded>,
    docs: Vec<document::AnimationDocument>,
    graph_rests: HashMap<GraphKey, GraphRest>,
    /// The graph each object posed by the face preview uses, by object.
    face_graphs: HashMap<GraphKey, Result<TagId, AnimError>>,
    /// The actor the lipsync face shows for a sound, by sound, where one
    /// was chosen (`app::lipsync_face`).
    pub(crate) face_actors: HashMap<TagId, TagId>,
    /// Each document's last save, by document ([`App::anim_doc_status`]).
    saved: HashMap<u64, SavedMark>,
    /// Settings of authored clips share the key and tag undo clock.
    draft_steps: HashMap<u64, super::step_order::Steps<document::DraftEdit>>,
    /// The Pose page's one-frame documents ([`App::anim_new_pose`]): kept
    /// out of the graph's drafts and the unsaved-edits list, since the
    /// page, not the Clip screen, owns them.
    posing: std::collections::HashSet<u64>,
    /// What the Clip screen shows ([`bench`]).
    pub(crate) bench: bench::Bench,
    /// What the editor has read of the clips in its packages.
    kept: document::kept::Kept,
    /// What a scene and the Rig screen have on its way.
    #[cfg(feature = "native")]
    aside: aside::Aside,
}

fn model_defaults(piece: &Piece) -> Vec<NodeDefault> {
    piece
        .skeleton
        .iter()
        .map(|n| NodeDefault {
            parent: n.parent,
            rotation: n.rotation,
            translation: n.translation,
            scale: n.scale,
        })
        .collect()
}

fn pictures_of(piece: &Piece) -> u64 {
    piece.model.base_materials().filter_map(|m| piece.model.base_map(m)).map(|image| image.rgba.len() as u64).sum()
}

/// The map's objects whose `hlmt` names `graph`, by name then datum.
fn users_of(ctx: &Context, graph: TagId) -> Vec<ModelUser> {
    let mut out: Vec<ModelUser> = ctx
        .catalog
        .tags
        .values()
        .filter(|t| tags::object::is_object_group(t.group))
        .filter_map(|t| {
            let (_, resolved) = scenario_edit::object_collision::resolve(ctx, t.id).ok()?;
            let uses = resolved
                .as_ref()
                .and_then(|r| r.animation.as_ref())
                .is_some_and(|a| a.id == graph);
            uses.then(|| ModelUser {
                object: t.id,
                name: t.name.clone().unwrap_or_else(|| id_text(t.id)),
            })
        })
        .collect();
    out.sort_by(|a, b| (&a.name, a.object.0).cmp(&(&b.name, b.object.0)));
    out
}

/// The pose's picture as RGBA bytes, for `anim.pose` to write to a PNG.
#[cfg(feature = "native")]
pub(crate) fn draw(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    model: &PoseModel,
    size: [u32; 2],
    lit: bool,
) -> Result<(Vec<u8>, u32, u32), String> {
    let texture = preview::render_posed(
        device,
        queue,
        &[preview::Posed {
            piece: &model.piece,
            nodes: &model.nodes,
            sphere: model.sphere,
        }],
        &model.camera,
        size,
        BACKGROUND,
        lit,
    );
    let rgba =
        crate::headless::read_texture(device, queue, &texture).map_err(|e| format!("{e:#}"))?;
    Ok((rgba, texture.width(), texture.height()))
}

impl App {
    /// The loaded graph as its unsaved edits have it by now, its models
    /// kept. Whether it is the one `key` asks for.
    fn anim_reread(&mut self, key: &GraphKey) -> Result<bool, AnimError> {
        let ours = |l: &Loaded| l.portrait.is_none() && l.key.clone().place() == key.clone().place();
        if !self.anim.loaded.as_ref().is_some_and(ours) {
            return Ok(false);
        }
        let tags = self.shown_tags();
        let Some((address, space)) = tags.tag(key.tag).map(|t| t.address).zip(tags.draft_space()) else {
            return Ok(false);
        };
        let Some(old) = self.anim.loaded.take() else {
            return Ok(false);
        };
        let fresh = graph_in(&space, key.clone(), old.name, address)?;
        self.anim.loaded = Some(Loaded {
            models: old.models,
            filed: old.filed,
            bones: old.bones,
            rebuilt: old.rebuilt,
            worn: old.worn,
            ..fresh
        });
        Ok(true)
    }

    /// Which draft of its models' bones graph `graph` is drawn with: 0
    /// while the file's.
    pub(crate) fn bones_mark(&self, graph: TagId) -> u64 {
        let loaded = self.anim.loaded.as_ref().filter(|l| l.key.tag == graph);
        let tags = self.shown_tags();
        loaded.map_or(0, |l| l.modes().iter().fold(0, |mark: u64, &m| mark.rotate_left(7) ^ tags.draft_mark(m)))
    }

    /// The render model `object` is drawn with, once its graph was read.
    pub(crate) fn body_of(&self, graph: TagId, object: TagId) -> Option<TagId> {
        let loaded = self.anim.loaded.as_ref().filter(|l| l.key.tag == graph)?;
        let (_, piece) = loaded.models.iter().find(|(user, _)| user.object == object)?;
        piece.as_ref().ok().map(|p| p.mode)
    }

    /// Whether graph `graph`'s models have other bones than their files.
    pub(crate) fn bones_rebuilt(&self, graph: TagId) -> bool {
        self.anim.loaded.as_ref().is_some_and(|l| l.key.tag == graph && l.rebuilt)
    }

    /// What was read of the graph has the skeleton its tags have by now: its
    /// documents when it was read (`read`), and the models it poses with the
    /// character on the Rig screen.
    fn follow_bones(&mut self, read: bool) {
        let Some(loaded) = self.anim.loaded.as_ref() else {
            return;
        };
        let place = loaded.key.clone().place();
        let mark = self.bones_mark(place.tag);
        if !read && mark == loaded.bones {
            return;
        }
        if read {
            let nodes = loaded.skeleton();
            for doc in self.anim.docs.iter_mut().filter(|d| d.graph == place) {
                doc.clip.follow(nodes.clone());
            }
        }
        let modes = self.anim.loaded.as_ref().map(Loaded::modes).unwrap_or_default();
        let redo = self.anim.loaded.as_ref().is_some_and(|l| l.bones != mark);
        if redo {
            let rests: HashMap<_, _> =
                modes.iter().filter_map(|&m| Some((m, self.bones_undone(m).ok()?))).collect();
            let loaded = self.anim.loaded.as_mut().expect("read");
            loaded.rebuilt = false;
            for ((_, piece), (_, filed)) in loaded.models.iter_mut().zip(&loaded.filed) {
                let (Ok(piece), Ok(filed)) = (piece, filed) else { continue };
                let Some((rest, back)) = rests.get(&filed.mode) else { continue };
                let skeleton: Vec<_> = rest
                    .iter()
                    .map(|b| SkeletonNode { parent: b.parent, translation: b.at, rotation: b.turn, scale: 1.0 })
                    .collect();
                let names = || rest.iter().map(|b| b.name.clone());
                if skeleton == filed.skeleton && names().eq(filed.node_names.iter().cloned()) {
                    piece.clone_from(filed);
                    continue;
                }
                loaded.rebuilt |= skeleton != filed.skeleton;
                let mut now = Piece::clone(filed);
                now.node_names = names().collect();
                now.skeleton = skeleton;
                now.model.model.inverse_binds.clone_from(back);
                *piece = Arc::new(now);
            }
            loaded.bones = mark;
        }
        let loaded = self.anim.loaded.as_ref().expect("read");
        // A single portrait is not the full set of graph users.
        if loaded.portrait.is_none() {
            self.anim.graph_rests.insert(place.clone(), GraphRest::of(loaded));
        }
        self.pose_follow(&place);
    }

    /// The character on the Rig screen has the bones of the model just read.
    fn pose_follow(&mut self, place: &GraphKey) {
        let Some(loaded) = self.anim.loaded.as_ref() else { return };
        let Some(c) = self.pose.character.as_mut().filter(|c| c.graph == place.tag && c.map == place.map) else {
            return;
        };
        if let Some((_, Ok(piece))) = loaded.models.iter().find(|(user, _)| user.object == c.object) {
            c.rest = model_defaults(piece);
            let bones = c.rest.len();
            self.pose.selected = self.pose.selected.filter(|&n| n < bones);
            self.pose.pins.retain(|p| p.end < bones);
            self.pose.poles.retain(|&end, _| end < bones);
        }
    }

    /// The clips of graph `id` that move bone `node`, the map's and the open
    /// ones, by name.
    pub(crate) fn anim_moving(&mut self, id: TagId, node: usize) -> Result<Vec<String>, AnimError> {
        self.anim_info(id)?;
        let loaded = self.anim.loaded.as_ref().expect("loaded");
        let mut out: Vec<String> = Vec::new();
        for (i, name) in loaded.animation_names.iter().enumerate() {
            let Some(Ok(clip)) = loaded.clips.get(&i) else { continue };
            let moves = |p: &Pose| {
                p.nodes.get(node).is_some_and(|n| n.has_rotation || n.has_translation || n.has_scale)
            };
            if clip.sample(0.0).is_ok_and(|p| moves(&p)) {
                out.push(name.clone());
            }
        }
        let place = self.anim_graph_place(id);
        for (i, doc) in self.anim.docs.iter().enumerate().filter(|(_, d)| d.graph == place) {
            let posing = self.anim.posing.contains(&(i as u64 + 1));
            if !posing && anim_keys::Kind::ALL.iter().any(|&k| !doc.clip.keys(node, k).is_empty()) {
                out.push(doc.clip.name().to_owned());
            }
        }
        out.sort();
        out.dedup();
        Ok(out)
    }

    /// Reads the graph of `id` from the map the Tags tool shows, unless it
    /// is the one loaded: its animations and the models that use it.
    pub fn anim_info(&mut self, id: TagId) -> Result<AnimInfo, AnimError> {
        self.ensure_anim(id)?;
        let of = self.anim.loaded.as_ref().map_or(0, |l| l.graph.animations.len());
        self.clips_here(0..of)?;
        let mut files = self
            .shown_raw_files()
            .map_err(|e| AnimError::Failed(format!("the map's resource files: {e}")))?;
        let mut reader = Raw(&mut files);
        let loaded = self.anim.loaded.as_mut().expect("loaded");
        // Build every clip once: the list names each animation's codecs,
        // and why any does not build.
        for index in 0..loaded.graph.animations.len() {
            let _ = loaded.clip(index, &mut reader);
        }
        let animations = (0..loaded.graph.animations.len())
            .map(|i| loaded.summary(i))
            .collect();
        let users = loaded.models.iter().map(|(u, _)| u.clone()).collect();
        let nodes = loaded.graph.nodes.len();
        #[cfg(not(feature = "native"))]
        self.clips_come_back(id);
        Ok(AnimInfo { nodes, animations, users })
    }

    /// Animation `animation` of the graph `id` as the timeline shows it:
    /// the clip decoded to dense frames and reduced to keys within
    /// `tolerance` ([`tags::anim_keys::reduce`]), listed per node. An aim
    /// grid (codec 8) is not a time series: its nodes list without keys,
    /// and a note says so.
    pub fn anim_read(
        &mut self,
        id: TagId,
        animation: usize,
        tolerance: Tolerance,
    ) -> Result<AnimRead, AnimError> {
        self.ensure_anim(id)?;
        self.clips_here([animation])?;
        let mut files = self
            .shown_raw_files()
            .map_err(|e| AnimError::Failed(format!("the map's resource files: {e}")))?;
        let mut reader = Raw(&mut files);
        let loaded = self.anim.loaded.as_mut().expect("loaded");
        let clip = loaded
            .clip(animation, &mut reader)
            .map_err(AnimError::Refused)?;
        let summary = loaded.summary(animation);
        let record = &loaded.graph.animations[animation];
        let events = [
            record.frame_events.len(),
            record.sound_events.len(),
            record.effect_events.len(),
        ];
        let mut notes = Vec::new();
        if events.iter().any(|&n| n > 0) {
            notes.push(
                "events are counted, not decoded (docs/formats/tags/animation.md, \"Open items\")"
                    .to_owned(),
            );
        }
        let frames = clip.frame_count();
        let poses = if clip.is_aim_grid() {
            notes.push(
                "an aim grid: its frames are cells selected by aim, not points in time, so no keys are listed"
                    .to_owned(),
            );
            Vec::new()
        } else {
            (0..frames)
                .map(|f| clip.sample_frame(f))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| AnimError::Failed(format!("sampling: {e}")))?
        };
        let keys = anim_keys::reduce(&poses, tolerance);
        let max_error = keys.max_error(&poses);
        let nodes = (0..clip.node_count())
            .map(|index| ReadNode {
                index,
                name: loaded.node_names.get(index).cloned().flatten(),
                parent: loaded.graph.nodes.get(index).map_or(-1, |n| n.parent),
                channels: keys
                    .channels
                    .iter()
                    .filter(|c| c.node == index)
                    .map(|c| ReadChannel {
                        kind: c.kind,
                        keys: c.keys.clone(),
                        moves: c.moves(),
                    })
                    .collect(),
            })
            .collect();
        Ok(AnimRead {
            animation: summary,
            frames,
            nodes,
            dense_values: keys.channels.len() * poses.len(),
            keys,
            max_error,
            events,
            notes,
        })
    }

    /// How far animation `animation` of the graph `id` moves the object that
    /// plays it, a frame at a time; empty when it stays in place.
    pub fn anim_movement(&mut self, id: TagId, animation: usize) -> Result<Vec<Step>, AnimError> {
        self.ensure_anim(id)?;
        self.clips_here([animation])?;
        let mut files = self
            .shown_raw_files()
            .map_err(|e| AnimError::Failed(format!("the map's resource files: {e}")))?;
        let loaded = self.anim.loaded.as_mut().expect("loaded");
        let of = loaded.graph.animations.len();
        let anim = loaded
            .graph
            .animations
            .get(animation)
            .ok_or_else(|| AnimError::Refused(format!("no animation {animation} of {of}")))?
            .clone();
        if anim.frame_info_type == 0 {
            return Ok(Vec::new());
        }
        let resource = loaded
            .resource(anim.resource_index, &mut Raw(&mut files))
            .map_err(AnimError::Failed)?;
        anim_move::steps(&anim, &resource).map_err(|e| AnimError::Refused(e.to_string()))
    }

    /// Samples animation `animation` of the graph `id` at `frame`
    /// (fractional frames blend the neighbours), with `overlay`'s sample
    /// applied at `weight` over it, on the model that uses the graph.
    /// `model` names which, when several do (a user's tag name or
    /// `0x...` id); without it the only user is posed, or none when the
    /// map has none. The answer carries the node transforms and the posed
    /// model ready to draw.
    pub fn anim_pose(
        &mut self,
        id: TagId,
        animation: usize,
        frame: f32,
        overlay: Option<(usize, f32)>,
        model: Option<&str>,
    ) -> Result<PoseAnswer, AnimError> {
        self.ensure_anim(id)?;
        self.clips_here([animation].into_iter().chain(overlay.map(|(index, _)| index)))?;
        let mut files = self
            .shown_raw_files()
            .map_err(|e| AnimError::Failed(format!("the map's resource files: {e}")))?;
        let mut reader = Raw(&mut files);
        let loaded = self.anim.loaded.as_mut().expect("loaded");
        let pose = loaded.sample_clip(animation, frame, &mut reader)?;
        let overlay = overlay
            .map(|(index, weight)| {
                let pose = loaded.sample_clip(index, frame, &mut reader)?;
                Ok::<_, AnimError>((pose, weight))
            })
            .transpose()?;
        loaded.pose(
            loaded.summary(animation),
            frame,
            pose,
            overlay.as_ref().map(|(pose, weight)| (pose, *weight)),
            model,
        )
    }

    /// The resources of the loaded graph's clips `wanted`, in from the disc.
    /// A page has only what it asked for, and [`AnimError`] says so while
    /// they are on their way. One that does not read is said when its clip
    /// is built.
    fn clips_here(&mut self, wanted: impl IntoIterator<Item = usize>) -> Result<(), AnimError> {
        let Some(loaded) = self.anim.loaded.as_ref() else { return Ok(()) };
        let lacks: BTreeSet<u32> = wanted
            .into_iter()
            .filter(|i| !matches!(loaded.clips.get(i), Some(Err(_))))
            .filter_map(|i| loaded.graph.animations.get(i))
            .filter(|a| a.in_resource() && !loaded.resources.contains_key(&a.resource_index))
            .map(|a| a.resource_index)
            .collect();
        let Some(first) = lacks.first() else { return Ok(()) };
        let what = (u64::from(loaded.key.tag.0) << 32) | (u64::from(*first) << 12) | lacks.len() as u64;
        let read = self.disc().read(("clips", what), || {
            let mut files = self.shown_raw_files().map_err(|e| format!("the map's resource files: {e}"))?;
            let mut reader = Raw(&mut files);
            let one = |&index: &u32| Some((index, loaded.graph.read_resource(index as usize, &mut reader).ok()?));
            Ok(lacks.iter().filter_map(one).collect::<Vec<_>>())
        });
        let read = read.map_err(AnimError::Failed)?;
        if let Some(loaded) = self.anim.loaded.as_mut() {
            loaded.resources.extend(read);
        }
        Ok(())
    }

    fn ensure_anim(&mut self, id: TagId) -> Result<(), AnimError> {
        self.ensure_anim_view(id, None)
    }

    fn ensure_anim_view(&mut self, id: TagId, portrait: Option<TagId>) -> Result<(), AnimError> {
        let read = self.read_anim(id, portrait)?;
        self.follow_bones(read);
        Ok(())
    }

    /// Reads the graph `id` unless it is the one loaded: whether it did.
    fn read_anim(&mut self, id: TagId, portrait: Option<TagId>) -> Result<bool, AnimError> {
        let key = self.anim_graph_key(id);
        let worn = self.pose_worn();
        let same = self.anim.loaded.as_ref().is_some_and(|l| l.worn == worn);
        if same && self.anim.loaded.as_ref().is_some_and(|l| l.key == key && l.portrait == portrait) {
            return Ok(false);
        }
        if same && portrait.is_none() && self.anim_reread(&key)? {
            return Ok(true);
        }
        // One read in other looks is another read.
        let looks = if worn.is_empty() { 0 } else {
            let mut hash = DefaultHasher::new();
            worn.hash(&mut hash);
            hash.finish() >> 33 << 33
        };
        let what = u64::from(id.0) | (u64::from(portrait.is_some()) << 32) | looks;
        let read = self.disc().read(("graph", what), || Ok(self.read_loaded(id, &key, portrait, worn.clone())));
        self.anim.loaded = Some(read.map_err(AnimError::Failed)??);
        Ok(true)
    }

    fn read_loaded(&self, id: TagId, key: &GraphKey, portrait: Option<TagId>, worn: crate::app::pose_worn::Worn) -> Result<Loaded, AnimError> {
        crate::perf::reads_files("a graph and the models that use it");
        let mut map = self
            .open_shown_map()
            .map_err(|e| AnimError::Failed(format!("the map: {e}")))?;
        // A non-graph tag is refused before the map's tags are read.
        check_graph(&map, id)?;
        let ctx = Context::read(&mut map)
            .map_err(|e| AnimError::Failed(format!("the map's tags: {e}")))?;
        let space = self.anim_space(&map, &ctx);
        let mut loaded = read_graph(&map, &space, key.clone())?;
        let users = users_of(&ctx, id);
        let mut files = self
            .shown_raw_files()
            .map_err(|e| AnimError::Failed(format!("the map's resource files: {e}")))?;
        if portrait.is_some()
            && let Some(talk) = face::find(&loaded.tree, face::LOOKUP, face::TALK, true)
            && talk.graph_index >= 0
        {
            // Read just the graph and clip the tree points at. Keep a failure
            // specific to this clip so an explicitly chosen local overlay works.
            loaded.inherited_talk = Some((|| {
                let parent = loaded.graph.inheritance.get(talk.graph_index as usize)
                    .ok_or_else(|| AnimError::Refused(format!("{} has no inherited graph {}", loaded.name, talk.graph_index)))?;
                let mut source = read_graph(&map, &space, self.anim_graph_key(parent.graph.id))?;
                let index = usize::try_from(talk.animation)
                    .map_err(|_| AnimError::Refused(format!("{} has no animation", talk.path())))?;
                let pose = source.sample_clip(index, 0.0, &mut Raw(&mut files))?;
                let sample = player::remap(pose, &source.node_names, &loaded.node_names);
                Ok((sample, source.summary(index)))
            })());
        }
        let mut held = 0;
        let models: Vec<_> = users
            .iter()
            .filter(|u| portrait.is_none_or(|actor| actor == u.object))
            .map(|u| {
                let piece = if held > MODELS {
                    Err(NO_ROOM.to_owned())
                } else if portrait.is_some() {
                    preview::portrait(&mut map, &ctx, &mut files, u.object)
                } else {
                    preview::object(&mut map, &ctx, &mut files, u.object, worn.get(&u.object).map(String::as_str))
                }.map(Arc::new);
                held += piece.as_ref().map_or(0, |p| pictures_of(p));
                (u.clone(), piece)
            })
            .collect();
        loaded.portrait = portrait;
        loaded.worn = worn;
        loaded.filed.clone_from(&models);
        loaded.models = models;
        Ok(loaded)
    }
}
