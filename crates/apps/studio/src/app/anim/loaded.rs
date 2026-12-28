//! An animation graph read from the shown map, and its clips sampled: what
//! the Clip screen's poses ([`super`]) and the Model screen's player
//! ([`super::player`]) both stand on.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use map::{RawPointer, TagId};
use scenario_edit::native_view::preview::Piece;
use tags::anim::AnimationGraph;
use tags::anim_sample::{AnimationClip, Codec, Pose};
use tags::object::Context;
use tags::sound::ResourceReader;

use super::tree::{TreeEntry, tree};
use crate::app::App;
use crate::app::edited_map::AnyMap;
use crate::app::tag_doc::DraftSpace;

/// The renders' background, sRGB-encoded: `model.render`'s own.
pub(crate) const BACKGROUND: [f64; 3] = [0.10, 0.11, 0.13];

/// Why animations are not listed or a pose not built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnimError {
    /// The graph or model is checked and cannot be shown here: why.
    Refused(String),
    /// Something failed while reading or opening: why.
    Failed(String),
}

impl fmt::Display for AnimError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Refused(s) | Self::Failed(s) => f.write_str(s),
        }
    }
}

/// One animation of the graph, as the list and the picker show it.
#[derive(Clone, Debug)]
pub struct AnimSummary {
    pub index: usize,
    /// The animation's own name, resolved through the map's strings.
    pub name: String,
    /// `base`, `overlay`, `replacement` or `unknown`.
    pub kind: &'static str,
    pub frames: usize,
    /// The static and animated streams' codecs, where present.
    pub codecs: [Option<Codec>; 2],
    /// Codec 8 (blend screen): the "frames" are the cells of an aim grid,
    /// not points in time, and the clip is not one to play.
    pub aim_grid: bool,
    /// Why the clip does not build, when it does not.
    pub error: Option<String>,
}

/// A model of the map whose `hlmt` names the graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelUser {
    pub object: TagId,
    pub name: String,
}

/// A graph's identity even while the Tags tool shows another map, and
/// which draft of it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct GraphKey {
    pub(super) source: Option<PathBuf>,
    pub(super) map: Option<String>,
    pub(super) tag: TagId,
    /// What its unsaved edits make of it ([`crate::app::tag_doc::TagDoc::draft_mark`]):
    /// what was read of the graph is read again when it moves.
    pub(super) draft: u64,
}

impl GraphKey {
    /// The graph whatever its edits: what its documents belong to.
    pub(in crate::app) fn place(self) -> Self {
        Self { draft: 0, ..self }
    }
}

/// What was read for one graph, kept between calls.
pub(super) struct Loaded {
    pub(super) key: GraphKey,
    /// The graph's tag name, for messages.
    pub(super) name: String,
    pub(super) graph: AnimationGraph,
    /// The graph's mode tree, names resolved, for the face preview's
    /// lookups ([`super::face`]).
    pub(super) tree: Vec<TreeEntry>,
    /// The graph's node and animation names, resolved through the map's
    /// strings (a name that does not resolve is `animation <index>`).
    pub(super) node_names: Vec<Option<String>>,
    pub(super) animation_names: Vec<String>,
    /// Resource blobs by the graph's resource index, read on demand and
    /// shared by every clip built from one.
    pub(super) resources: HashMap<u32, Arc<[u8]>>,
    /// Clips by animation index: what built, or why it did not.
    pub(super) clips: HashMap<usize, Result<AnimationClip, String>>,
    /// A Sound close-up omits removable headgear on this model only.
    pub(super) portrait: Option<TagId>,
    /// The looks its models were read in.
    pub(super) worn: crate::app::pose_worn::Worn,
    /// Frame zero of the referenced parent overlay in this skeleton's order.
    pub(super) inherited_talk: Option<Result<(Pose, AnimSummary), AnimError>>,
    /// The models that use the graph, each with the piece to pose.
    pub(super) models: Vec<Posed>,
    /// The same with the bones their files have.
    pub(super) filed: Vec<Posed>,
    /// Which draft of those bones the pieces have ([`App::bones_mark`]),
    /// and whether it differs from the file.
    pub(super) bones: u64,
    pub(super) rebuilt: bool,
}

/// A model of a graph, with its piece or why it has none.
pub(super) type Posed = (ModelUser, Result<Arc<Piece>, String>);

impl Loaded {
    /// The render models its pieces draw.
    pub(super) fn modes(&self) -> BTreeSet<TagId> {
        self.models.iter().filter_map(|(_, p)| p.as_ref().ok()).map(|p| p.mode).collect()
    }

    /// The clip of animation `index`, building it (and reading its
    /// resource) the first time. The error is kept: a damaged animation
    /// is named every time it is asked for, not re-read.
    pub(super) fn clip(
        &mut self,
        index: usize,
        reader: &mut dyn ResourceReader,
    ) -> Result<AnimationClip, String> {
        if let Some(r) = self.clips.get(&index) {
            return r.clone();
        }
        let anim =
            self.graph.animations.get(index).ok_or_else(|| {
                format!("no animation {index} of {}", self.graph.animations.len())
            })?;
        let built = if !anim.in_resource() {
            Err("the animation's data is not in a resource (inline data is unsupported)".to_owned())
        } else {
            let resource = self.resource(anim.resource_index, reader)?;
            self.graph
                .clip_from_shared(index, &resource)
                .map_err(|e| e.to_string())
        };
        self.clips.insert(index, built.clone());
        built
    }

    pub(super) fn resource(
        &mut self,
        index: u32,
        reader: &mut dyn ResourceReader,
    ) -> Result<Arc<[u8]>, String> {
        if let Some(r) = self.resources.get(&index) {
            return Ok(Arc::clone(r));
        }
        let r = self
            .graph
            .read_resource(index as usize, reader)
            .map_err(|e| e.to_string())?;
        self.resources.insert(index, Arc::clone(&r));
        Ok(r)
    }

    /// The row the list shows for animation `index` (its clip built
    /// first).
    pub(super) fn summary(&self, index: usize) -> AnimSummary {
        let a = &self.graph.animations[index];
        let clip = self.clips.get(&index).and_then(|c| c.as_ref().ok());
        AnimSummary {
            index,
            name: self.animation_names[index].clone(),
            kind: match a.anim_type {
                tags::anim::AnimationType::Base => "base",
                tags::anim::AnimationType::Overlay => "overlay",
                tags::anim::AnimationType::Replacement => "replacement",
                tags::anim::AnimationType::Unknown(_) => "unknown",
            },
            frames: usize::try_from(a.frame_count.max(0)).unwrap_or(0),
            codecs: clip.map(|c| c.codecs()).unwrap_or([None, None]),
            aim_grid: clip.is_some_and(|c| c.is_aim_grid()),
            error: self
                .clips
                .get(&index)
                .and_then(|c| c.as_ref().err().cloned()),
        }
    }

    pub(super) fn sample_clip(
        &mut self,
        index: usize,
        frame: f32,
        reader: &mut dyn ResourceReader,
    ) -> Result<Pose, AnimError> {
        self.clip(index, reader)
            .map_err(AnimError::Refused)?
            .sample(frame)
            .map_err(|e| AnimError::Failed(format!("sampling: {e}")))
    }

    /// The same of a clip that is played: an aim grid is no pose.
    pub(super) fn sample_played(&mut self, index: usize, frame: f32, reader: &mut dyn ResourceReader) -> Result<Pose, AnimError> {
        let clip = self.clip(index, reader).map_err(AnimError::Refused)?;
        if clip.is_aim_grid() {
            return Err(AnimError::Refused(format!("animation {index} is an aim grid")));
        }
        clip.sample(frame).map_err(|e| AnimError::Failed(format!("sampling: {e}")))
    }
}

/// [`ResourceReader`] over the shown map's raw-resource files.
pub(super) struct Raw<'a>(pub(super) &'a mut assets::ResourceFiles);

impl ResourceReader for Raw<'_> {
    fn check(&self, p: RawPointer, size: u32) -> tags::Result<()> {
        let Some(length) = self.0.length(p.file) else {
            return Err(tags::Error::MissingResource(p.file));
        };
        if u64::from(p.offset) + u64::from(size) > length {
            return Err(tags::Error::ResourceBounds {
                file: p.file,
                offset: p.offset,
                size,
                length,
            });
        }
        Ok(())
    }

    fn read_raw(&mut self, p: RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        self.check(p, size)?;
        self.0
            .read(p.file, p.offset, size)
            .map_err(|_| tags::Error::Invalid("a raw resource file did not read"))
    }
}

pub(super) fn id_text(id: TagId) -> String {
    format!("{:#010x}", id.0)
}

/// The sphere covering `bounds`.
pub(crate) fn sphere_of(bounds: Option<([f32; 3], [f32; 3])>) -> ([f32; 3], f32) {
    bounds.map_or(([0.0; 3], 0.0), |(lo, hi)| {
        let c = std::array::from_fn(|k| (lo[k] + hi[k]) * 0.5);
        let r = (0..3).map(|k| (hi[k] - c[k]).powi(2)).sum::<f32>().sqrt();
        (c, r)
    })
}

impl App {
    pub(crate) fn anim_graph_key(&self, id: TagId) -> GraphKey {
        #[cfg(feature = "native")]
        let source = self
            .source
            .as_ref()
            .map(|s| s.path().to_path_buf())
            .or_else(|| self.session.source().map(|s| s.path.clone()));
        // A page keeps nothing of a graph past the map it is of.
        #[cfg(not(feature = "native"))]
        let source = None;
        GraphKey {
            source,
            map: self.shown_map_name().map(str::to_owned),
            tag: id,
            draft: self.shown_tags().draft_mark(id),
        }
    }

    pub(super) fn anim_graph_place(&self, id: TagId) -> GraphKey {
        self.anim_graph_key(id).place()
    }

    /// The shown map's metadata and strings with their unsaved edits: what
    /// a graph is read from.
    pub(super) fn anim_space(&self, map: &AnyMap, ctx: &Context) -> DraftSpace {
        self.shown_tags().draft_space().unwrap_or_else(|| saved_space(map, ctx))
    }
}

/// What the graphs of `map` are read of when no document has it open.
pub(super) fn saved_space(map: &AnyMap, ctx: &Context) -> DraftSpace {
    DraftSpace {
        bytes: ctx.meta.bytes.to_vec(),
        base: ctx.meta.base,
        strings: map.strings().to_vec(),
    }
}

/// Refuses a tag that is not an animation graph (jmad), by its group.
pub(super) fn check_graph(map: &AnyMap, id: TagId) -> Result<(), AnimError> {
    let entry = map.tag(id).map_err(|e| AnimError::Failed(e.to_string()))?;
    if entry.group.0 != *b"jmad" {
        return Err(AnimError::Refused(format!(
            "{} is not an animation graph (jmad)",
            tags::defs::fourcc_text(entry.group)
        )));
    }
    Ok(())
}

/// The graph `key.tag` of `map` read for posing with its unsaved edits
/// (`space`): its blocks, names and mode tree, with no clip built and no
/// model ([`Loaded::models`] empty). The Clip screen's graph
/// ([`App::ensure_anim`]) and the Model tab's graph chain ([`super::player`])
/// both read through here.
pub(super) fn read_graph(map: &AnyMap, space: &DraftSpace, key: GraphKey) -> Result<Loaded, AnimError> {
    let id = key.tag;
    check_graph(map, id)?;
    let entry = map.tag(id).map_err(|e| AnimError::Failed(e.to_string()))?;
    let graph_name = entry.name.clone().unwrap_or_else(|| id_text(id));
    let loc = entry
        .location
        .ok_or_else(|| AnimError::Failed(format!("{graph_name}: no graph metadata")))?;
    if (loc.size as usize) < tags::anim::HEADER_SIZE {
        return Err(AnimError::Failed(format!("{graph_name}: truncated graph header")));
    }
    graph_in(space, key, graph_name, loc.address)
}

/// The graph at `address` of `space`, for [`read_graph`].
pub(super) fn graph_in(space: &DraftSpace, key: GraphKey, graph_name: String, address: u32) -> Result<Loaded, AnimError> {
    // Repository-built maps can share graph blocks outside the tag's own range.
    let graph = AnimationGraph::decode_in(&space.bytes, space.base, address)
        .map_err(|e| AnimError::Failed(format!("{graph_name}: {e}")))?;
    let node_names = graph
        .nodes
        .iter()
        .map(|n| {
            n.name
                .resolve(&space.strings)
                .ok()
                .flatten()
                .map(str::to_owned)
        })
        .collect();
    let animation_names = graph
        .animations
        .iter()
        .enumerate()
        .map(|(i, a)| {
            a.name
                .resolve(&space.strings)
                .ok()
                .flatten()
                .map(str::to_owned)
                .unwrap_or_else(|| format!("animation {i}"))
        })
        .collect();
    let tree = tree(&graph, &space.strings);
    Ok(Loaded {
        key,
        name: graph_name,
        graph,
        tree,
        node_names,
        animation_names,
        resources: HashMap::new(),
        clips: HashMap::new(),
        portrait: None,
        worn: Default::default(),
        inherited_talk: None,
        models: Vec::new(),
        filed: Vec::new(),
        bones: 0,
        rebuilt: false,
    })
}
