//! The Model tab's animation player (docs/apps/studio/model-tab.md).
//!
//! **The list.** A model's graph and every graph it inherits from (the
//! graph's parent at `+0`, then its inheritance list, breadth first), read
//! once through `loaded::read_graph`. A parent's animation whose name a
//! nearer graph has is that graph's, as the engine looks a name up from
//! the model's own graph first. Session documents on the graph
//! (`anim.new`, `anim.port {save: false}`) are listed after the retail
//! clips, so a port can be played before it is built.
//!
//! **Sampling.** The engine's own sampler (`sim-anim`) runs on guest
//! memory: its codec functions are picked by the image's function
//! pointers and it needs the guest's MXCSR and constants, none of which
//! Studio has. The player samples with [`tags::anim_sample`], the decoder
//! `anim.pose` and the Clip screen use. A clip's channels go to the
//! model's nodes by index when the graph's skeleton is the model's (the
//! engine's rule), else by node name (an inherited graph with its own
//! skeleton); a node neither gives keeps its rest transform.
//!
//! **Porting** is `port.rs`, beside this.

use std::collections::{HashSet, VecDeque};

use map::TagId;
use tags::anim::AnimationType;
use tags::anim_sample::{NodeTransform, Pose};
use tags::object::Context;

use super::AnimError;
use super::face;
use super::loaded::{GraphKey, Loaded, Raw, read_graph, saved_space};
use crate::app::App;
use crate::app::art_reads::is_reading;
use crate::app::edited_map::AnyMap;
use crate::app::tag_doc::DraftSpace;

/// The most graphs an inheritance chain is followed through.
const MAX_GRAPHS: usize = 8;

/// Where a listed animation's keys come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clip {
    /// Animation `index` of the chain's graph `graph` (0 is the model's
    /// own).
    Retail { graph: usize, index: usize },
    /// A session document on the model's graph (not built yet).
    Doc(u64),
}

/// One animation the player can play.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub clip: Clip,
    /// The graph's tag and name.
    pub graph: TagId,
    pub graph_name: String,
    pub kind: &'static str,
    pub frames: usize,
    /// From a parent graph, not the model's own.
    pub inherited: bool,
}

impl Entry {
    /// `mode`, `class` and the label: the name's parts before its last
    /// colon, for grouping (`combat:rifle:any:idle` is in `combat`, then
    /// `rifle`, labelled `any:idle`). A name without colons is its own
    /// label in no group.
    pub fn groups(&self) -> (&str, &str, &str) {
        let mut parts = self.name.splitn(3, ':');
        match (parts.next(), parts.next(), parts.next()) {
            (Some(mode), Some(class), Some(rest)) => (mode, class, rest),
            (Some(mode), Some(label), None) => (mode, "", label),
            _ => ("", "", self.name.as_str()),
        }
    }
}

/// A model's graph and the graphs it inherits from, read for playing.
pub struct Chain {
    graphs: Vec<Loaded>,
    pub animations: Vec<Entry>,
    pub notes: Vec<String>,
}

fn map_error(why: String) -> AnimError {
    AnimError::Failed(format!("the map: {why}"))
}

fn kind_of(t: AnimationType) -> &'static str {
    match t {
        AnimationType::Base => "base",
        AnimationType::Overlay => "overlay",
        AnimationType::Replacement => "replacement",
        AnimationType::Unknown(_) => "unknown",
    }
}

/// `pose` laid on the model's nodes `to`: by index when the graph's nodes
/// `from` are the model's (the same count, no name differing), else by
/// name, case-insensitive; a node with no channel source keeps its rest.
pub fn remap(pose: Pose, from: &[Option<String>], to: &[Option<String>]) -> Pose {
    let same = |a: &Option<String>, b: &Option<String>| match (a, b) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => true,
    };
    if pose.nodes.len() == to.len() && from.iter().zip(to).all(|(a, b)| same(a, b)) {
        return pose;
    }
    let nodes = to
        .iter()
        .map(|name| {
            name.as_ref()
                .and_then(|name| {
                    from.iter()
                        .position(|n| n.as_ref().is_some_and(|n| n.eq_ignore_ascii_case(name)))
                })
                .and_then(|i| pose.nodes.get(i).copied())
                .unwrap_or_default()
        })
        .collect();
    Pose { nodes }
}

impl Chain {
    /// Reads graph `graph` of the map the Tags tool shows and the graphs it
    /// inherits from. A parent that does not read is a note, not an
    /// error; the model's own graph must read.
    pub fn read(app: &App, graph: TagId) -> Result<Self, AnimError> {
        let map = app.open_shown_map().map_err(map_error)?;
        let read = Self::of_map(map, app.shown_tags().draft_space(), app.anim_graph_key(graph))?;
        Ok(read.placed(app))
    }

    /// The graphs of `map` with the edits in `draft`, `key` the model's own:
    /// what can be read away from the app. [`Self::placed`] adds what only
    /// the app knows.
    pub(in crate::app) fn of_map(mut map: AnyMap, draft: Option<DraftSpace>, key: GraphKey) -> Result<Self, AnimError> {
        crate::perf::reads_files("the animations of a model");
        let ctx = Context::read(&mut map)
            .map_err(|e| AnimError::Failed(format!("the map's tags: {e}")))?;
        let space = draft.unwrap_or_else(|| saved_space(&map, &ctx));
        let graph = key.tag;
        let mut graphs: Vec<Loaded> = Vec::new();
        let mut notes = Vec::new();
        let mut seen = HashSet::new();
        let mut queue = VecDeque::from([graph]);
        while let Some(id) = queue.pop_front() {
            if id == TagId::NULL || !seen.insert(id) {
                continue;
            }
            if graphs.len() == MAX_GRAPHS {
                notes.push(format!("the inheritance goes past {MAX_GRAPHS} graphs; the rest are not listed"));
                break;
            }
            let loaded = match read_graph(&map, &space, GraphKey { tag: id, ..key.clone() }) {
                Ok(loaded) => loaded,
                Err(e) if !graphs.is_empty() => {
                    notes.push(format!("an inherited graph does not read: {e}"));
                    continue;
                }
                Err(e) => return Err(e),
            };
            queue.push_back(loaded.graph.parent.id);
            queue.extend(loaded.graph.inheritance.iter().map(|i| i.graph.id));
            graphs.push(loaded);
        }
        let mut names = HashSet::new();
        let mut animations = Vec::new();
        for (g, loaded) in graphs.iter().enumerate() {
            for (index, a) in loaded.graph.animations.iter().enumerate() {
                let name = loaded.animation_names[index].clone();
                if !names.insert(name.clone()) {
                    continue;
                }
                animations.push(Entry {
                    name,
                    clip: Clip::Retail { graph: g, index },
                    graph: loaded.key.tag,
                    graph_name: loaded.name.clone(),
                    kind: kind_of(a.anim_type),
                    frames: usize::try_from(a.frame_count.max(0)).unwrap_or(0),
                    inherited: g > 0,
                });
            }
        }
        Ok(Self {
            graphs,
            animations,
            notes,
        })
    }

    /// With each graph under the key it has in `app`, and the session's
    /// documents on the model's graph after the clips.
    pub(in crate::app) fn placed(mut self, app: &App) -> Self {
        for loaded in &mut self.graphs {
            loaded.key = app.anim_graph_key(loaded.key.tag);
        }
        let graph = self.graph();
        let graph_name = self.graphs[0].name.clone();
        for (doc, info) in app.played_docs(graph) {
            self.animations.push(Entry {
                name: info.name,
                clip: Clip::Doc(doc),
                graph,
                graph_name: graph_name.clone(),
                kind: info.kind,
                frames: info.frames,
                inherited: false,
            });
        }
        self
    }

    /// Whether a graph it read has been edited since, or a document's
    /// length has.
    pub(crate) fn stale(&self, app: &App) -> bool {
        let longer = |e: &Entry| match e.clip {
            Clip::Doc(doc) => app.played_frames(doc).is_some_and(|n| n != e.frames),
            Clip::Retail { .. } => false,
        };
        self.graphs.iter().any(|g| g.key != app.anim_graph_key(g.key.tag)) || self.animations.iter().any(longer)
    }

    /// The model's own graph's tag.
    pub fn graph(&self) -> TagId {
        self.graphs[0].key.tag
    }

    /// The graphs read, the model's first: `(tag, name, nodes, animations)`.
    pub fn graphs(&self) -> Vec<(TagId, String, usize, usize)> {
        self.graphs
            .iter()
            .map(|g| (g.key.tag, g.name.clone(), g.graph.nodes.len(), g.graph.animations.len()))
            .collect()
    }

    /// The names of the bones the model's own graph moves.
    pub(crate) fn bones(&self) -> &[Option<String>] {
        &self.graphs[0].node_names
    }

    /// The entry named `name`.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.animations.iter().position(|a| a.name == name)
    }

    /// Whether [`Self::sample`] of entry `entry` reads nothing of the disc.
    pub(crate) fn has(&self, entry: usize) -> bool {
        self.animations.get(entry).is_none_or(|a| match a.clip {
            Clip::Retail { graph, index } => self.graphs[graph].clips.contains_key(&index),
            Clip::Doc(_) => true,
        })
    }

    /// Entry `entry` is read again when it is next sampled: what it was read
    /// from was not all here.
    pub(crate) fn forget(&mut self, entry: usize) {
        if let Some(Clip::Retail { graph, index }) = self.animations.get(entry).map(|a| a.clip) {
            self.forget_clip(graph, index);
        }
    }

    fn forget_clip(&mut self, graph: usize, index: usize) {
        let loaded = &mut self.graphs[graph];
        loaded.clips.remove(&index);
        if let Some(a) = loaded.graph.animations.get(index) {
            loaded.resources.remove(&a.resource_index);
        }
    }

    /// Entry `entry` sampled at `frame` (fractional frames blend; past the
    /// end holds the last) and laid on the model's nodes `model` by
    /// [`remap`]. Documents sample their keys as the Clip screen
    /// does.
    pub fn sample(
        &mut self,
        app: &App,
        files: &mut assets::ResourceFiles,
        entry: usize,
        frame: f32,
        model: &[Option<String>],
    ) -> Result<Pose, AnimError> {
        let clip = self
            .animations
            .get(entry)
            .ok_or_else(|| AnimError::Refused(format!("no animation {entry} in the list")))?
            .clip;
        self.sample_of(app, files, clip, frame, model)
    }

    /// [`Self::sample`] of a clip.
    fn sample_of(
        &mut self,
        app: &App,
        files: &mut assets::ResourceFiles,
        clip: Clip,
        frame: f32,
        model: &[Option<String>],
    ) -> Result<Pose, AnimError> {
        match clip {
            Clip::Retail { graph, index } => {
                let loaded = &mut self.graphs[graph];
                let pose = loaded.sample_clip(index, frame, &mut Raw(&mut *files))?;
                Ok(remap(pose, &loaded.node_names, model))
            }
            Clip::Doc(doc) => {
                let (pose, names) = app.played_pose(doc, frame)?;
                Ok(remap(pose, &names, model))
            }
        }
    }

}

/// What a cinematic's people are posed by.
impl Chain {
    /// `clip` at `frame` as the game plays it. Past the end one that is
    /// `looped` goes on from the frame it loops to, and blends over to it,
    /// and another stays at its last.
    pub(crate) fn sample_round(
        &mut self,
        app: &App,
        files: &mut assets::ResourceFiles,
        clip: Clip,
        frame: f64,
        looped: bool,
        model: &[Option<String>],
    ) -> Result<Pose, AnimError> {
        let (count, back) = match clip {
            Clip::Retail { graph, index } => {
                let a = &self.graphs[graph].graph.animations[index];
                (f64::from(a.frame_count.max(1)), f64::from((a.unknown_2e as i16).max(0)))
            }
            Clip::Doc(doc) => (app.anim_doc(doc)?.frames().max(1) as f64, 0.0),
        };
        let back = back.min(count - 1.0);
        let frame = if looped && frame >= count { back + (frame - count) % (count - back) } else { frame };
        let mut pose = self.sample_read(app, files, clip, frame as f32, model)?;
        let over = frame - (count - 1.0);
        if looped && over > 0.0 {
            pose.mix(&self.sample_read(app, files, clip, back as f32, model)?, over as f32);
        }
        Ok(pose)
    }

    /// [`Self::sample_of`], or that its clip is on its way from the disc
    /// (`art_reads::READING`), which is not kept.
    fn sample_read(
        &mut self,
        app: &App,
        files: &mut assets::ResourceFiles,
        clip: Clip,
        frame: f32,
        model: &[Option<String>],
    ) -> Result<Pose, AnimError> {
        let Clip::Retail { graph, index } = clip else { return self.sample_of(app, files, clip, frame, model) };
        if self.graphs[graph].clips.contains_key(&index) {
            return self.sample_of(app, files, clip, frame, model);
        }
        let what = ("cast clip", u64::from(self.graphs[graph].key.tag.0) << 32 | index as u64);
        let read = app.disc().read(what, || self.sample_of(app, files, clip, frame, model).map_err(|e| e.to_string()));
        if read.as_ref().is_err_and(|why| is_reading(why)) {
            self.forget_clip(graph, index);
        }
        read.map_err(AnimError::Failed)
    }

    /// The mouth shapes the model's own graph has, as
    /// [`App::anim_mouth_shapes`] has them, or that a clip of them is on its
    /// way.
    pub(crate) fn mouth_shapes(&mut self, app: &App, files: &mut assets::ResourceFiles) -> Result<super::MouthShapes, AnimError> {
        let own = &mut self.graphs[0];
        let what = ("cast mouth", u64::from(own.key.tag.0));
        let read = app.disc().read(what, || app.mouth_shapes_of(own, files).map_err(|e| e.to_string()));
        if read.as_ref().is_err_and(|why| is_reading(why)) {
            // What was filled meanwhile is not the disc's.
            let own = &mut self.graphs[0];
            own.clips.clear();
            own.resources.clear();
        }
        read.map_err(AnimError::Failed)
    }

    /// What the game lays over a body whose mouth moves with a sound.
    pub(crate) fn talk(&self) -> Option<Clip> {
        self.action(face::TALK, true)
    }

    /// What a body does with nothing to do.
    pub(crate) fn idle(&self) -> Option<Clip> {
        self.action(face::IDLE, false)
    }

    /// The animation the game finds for `action`, or the overlay, as the
    /// face preview looks one up ([`face::LOOKUP`]), in the nearest graph
    /// that has it.
    fn action(&self, action: &str, overlay: bool) -> Option<Clip> {
        self.graphs.iter().enumerate().find_map(|(graph, loaded)| {
            let entry = face::find(&loaded.tree, face::LOOKUP, action, overlay)?;
            let index = usize::try_from(entry.animation).ok()?;
            (entry.graph_index == -1 && index < loaded.graph.animations.len()).then_some(Clip::Retail { graph, index })
        })
    }
}

/// A pose with every node at rest: what an overlay's deltas add to.
pub fn rest(nodes: usize) -> Pose {
    Pose {
        nodes: vec![NodeTransform::default(); nodes],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(n: &[&str]) -> Vec<Option<String>> {
        n.iter().map(|s| Some((*s).to_owned())).collect()
    }

    fn turned(z: f32) -> NodeTransform {
        NodeTransform {
            rotation: [0.0, 0.0, z, 1.0],
            has_rotation: true,
            ..NodeTransform::default()
        }
    }

    #[test]
    fn the_same_skeleton_keeps_its_indices() {
        let pose = Pose { nodes: vec![turned(0.1), turned(0.2)] };
        let out = remap(pose.clone(), &names(&["body", "arm"]), &names(&["Body", "arm"]));
        assert_eq!(out, pose);
    }

    #[test]
    fn another_skeleton_maps_by_name_and_rests_the_rest() {
        let pose = Pose { nodes: vec![turned(0.1), turned(0.2)] };
        let out = remap(pose, &names(&["arm", "body"]), &names(&["body", "leg", "arm"]));
        assert_eq!(out.nodes[0], turned(0.2));
        assert_eq!(out.nodes[1], NodeTransform::default());
        assert_eq!(out.nodes[2], turned(0.1));
    }

    fn entry(name: &str) -> Entry {
        Entry {
            name: name.to_owned(),
            clip: Clip::Doc(1),
            graph: TagId::NULL,
            graph_name: String::new(),
            kind: "base",
            frames: 1,
            inherited: false,
        }
    }

    #[test]
    fn names_group_by_mode_then_class() {
        assert_eq!(entry("combat:rifle:any:idle").groups(), ("combat", "rifle", "any:idle"));
        assert_eq!(entry("combat:idle").groups(), ("combat", "", "idle"));
        assert_eq!(entry("wave").groups(), ("", "", "wave"));
    }
}
