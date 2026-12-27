//! The Model tab's animation player and animation porting
//! (docs/apps/studio/model-tab.md).
//!
//! **The list.** A model's graph and every graph it inherits from (the
//! graph's parent at `+0`, then its inheritance list, breadth first), read
//! once through [`super::read_graph`]. A parent's animation whose name a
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
//! **Porting.** [`App::anim_port`] runs the existing transfer path for each
//! clip: the source clip opened as a document (`anim.duplicate`),
//! retargeted onto the target graph's skeleton with its rest pose
//! (`anim.retarget`, [`anim_edit::retarget`]), then saved as an animation
//! item of a package (`anim.save`), replacing the target's clip of the
//! same name or adding one at the mode, class, weapon type and action its
//! name spells.

use std::collections::{HashSet, VecDeque};

use anim_edit::NodeMapping;
use map::TagId;
use tags::anim::AnimationType;
use tags::anim_sample::{NodeTransform, Pose};
use tags::object::Context;

use super::{AnimError, AnimationPlacement, App, Loaded, Raw, RetargetOptions, face, read_graph};
use crate::app::assets::CopyRefusal;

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
        let mut map = app
            .open_shown_map()
            .map_err(|e| AnimError::Failed(format!("the map: {e}")))?;
        let ctx = Context::read(&mut map)
            .map_err(|e| AnimError::Failed(format!("the map's tags: {e}")))?;
        let space = app.anim_space(&map, &ctx);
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
            let loaded = match read_graph(&map, &space, app.anim_graph_key(id)) {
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
        // The session's documents on the model's graph, after the clips.
        for doc in app.anim_docs(graph) {
            let Ok(info) = app.anim_doc_info(doc) else { continue };
            animations.push(Entry {
                name: info.name.clone(),
                clip: Clip::Doc(doc),
                graph,
                graph_name: graphs[0].name.clone(),
                kind: info.kind,
                frames: info.frames,
                inherited: false,
            });
        }
        Ok(Self {
            graphs,
            animations,
            notes,
        })
    }

    /// Whether a graph it read has been edited since, or a document's
    /// length has.
    pub(crate) fn stale(&self, app: &App) -> bool {
        let longer = |e: &Entry| match e.clip {
            Clip::Doc(doc) => app.anim_doc(doc).is_ok_and(|clip| clip.frames() != e.frames),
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

    /// Whether the model's own graph inherits (the package builder writes
    /// no clip into such a graph).
    pub fn inherits(&self) -> bool {
        let own = &self.graphs[0].graph;
        own.parent.id != TagId::NULL || !own.inheritance.is_empty()
    }

    /// The entry named `name`.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.animations.iter().position(|a| a.name == name)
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
                let clip = app.anim_doc(doc)?;
                let last = clip.frames().saturating_sub(1) as f32;
                let pose = clip.sample(if frame.is_nan() { 0.0 } else { frame.clamp(0.0, last) });
                let names: Vec<Option<String>> = clip.nodes().iter().map(|n| n.name.clone()).collect();
                Ok(remap(pose, &names, model))
            }
        }
    }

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
        let mut pose = self.sample_of(app, files, clip, frame as f32, model)?;
        let over = frame - (count - 1.0);
        if looped && over > 0.0 {
            pose.mix(&self.sample_of(app, files, clip, back as f32, model)?, over as f32);
        }
        Ok(pose)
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

/// `anim.port`'s request (docs/apps/studio/model-tab.md, "Porting").
pub struct PortRequest<'a> {
    /// The source and target graphs (jmad tags of the shown map).
    pub from: TagId,
    pub to: TagId,
    /// The source animations, by name.
    pub animations: &'a [String],
    /// Node pairs that win over names (`anim.retarget`'s `map`).
    pub mapping: &'a [NodeMapping],
    /// Renames: a source name to the name the port gets on the target.
    pub labels: &'a [(String, String)],
    pub from_model: Option<&'a str>,
    pub to_model: Option<&'a str>,
    /// Report the node table only: no document, nothing written.
    pub preview: bool,
    /// The package the clips are saved to; `None` keeps them as session
    /// documents (played on the Model screen, not built).
    pub package: Option<&'a str>,
}

/// One clip a port made.
#[derive(Clone, Debug, PartialEq)]
pub struct Ported {
    pub source: String,
    pub name: String,
    pub doc: Option<u64>,
    /// The target already had a clip of the name: the save replaces it.
    pub replaces: bool,
    /// The saved item's source path in the package, when saved.
    pub saved: Option<String>,
    pub item: Option<usize>,
}

pub struct Port {
    /// The node table of the first clip (every clip of one source graph
    /// maps alike).
    pub transfer: super::Transfer,
    pub clips: Vec<Ported>,
    pub notes: Vec<String>,
}

/// The placement an added clip takes from its name:
/// `mode:class:weapon_type:action`, `mode:class:action` (type `any`),
/// `mode:action` (class and type `any`), or `action` alone (all `any`).
pub fn placement_of(name: &str) -> (String, String, String, String) {
    let parts: Vec<&str> = name.split(':').collect();
    let s = |x: &str| x.to_owned();
    match parts.as_slice() {
        [mode, class, kind, action] => (s(mode), s(class), s(kind), s(action)),
        [mode, class, action] => (s(mode), s(class), s("any"), s(action)),
        [mode, action] => (s(mode), s("any"), s("any"), s(action)),
        _ => (s("any"), s("any"), s("any"), s(name)),
    }
}

fn refusal(e: CopyRefusal) -> AnimError {
    match e {
        CopyRefusal::Params(m) | CopyRefusal::Refused(m) => AnimError::Refused(m),
        CopyRefusal::Failed(m) => AnimError::Failed(m),
    }
}

impl App {
    /// Ports `req.animations` from one graph onto another
    /// (`anim.port`; the Model screen's Bring clips). Every clip goes through
    /// [`App::anim_duplicate`], [`App::anim_retarget`] and, with a
    /// package, [`App::anim_save`]. A clip that fails stops the port with
    /// its name; the clips before it stay made.
    pub fn anim_port(&mut self, req: PortRequest<'_>) -> Result<Port, AnimError> {
        if req.animations.is_empty() {
            return Err(AnimError::Refused("name at least one animation to port".to_owned()));
        }
        let source = self.anim_info(req.from)?;
        let target = self.anim_info(req.to)?;
        let pick = |users: &[super::ModelUser], named: Option<&str>| -> Option<String> {
            named.map(str::to_owned).or_else(|| users.first().map(|u| u.name.clone()))
        };
        let from_model = pick(&source.users, req.from_model);
        let to_model = pick(&target.users, req.to_model);
        let mut notes = Vec::new();
        if source.users.len() > 1 && req.from_model.is_none() {
            notes.push(format!("{} models use the source graph: its rest pose is {}'s", source.users.len(), from_model.as_deref().unwrap_or("?")));
        }
        if target.users.len() > 1 && req.to_model.is_none() {
            notes.push(format!("{} models use the target graph: its rest pose is {}'s", target.users.len(), to_model.as_deref().unwrap_or("?")));
        }
        if req.package.is_some() && !req.preview {
            let chain = Chain::read(self, req.to)?;
            if chain.inherits() {
                return Err(AnimError::Refused(
                    "the target graph inherits from a parent graph: the package builder writes no clip into it".to_owned(),
                ));
            }
        }
        let mut first: Option<super::Transfer> = None;
        let mut clips = Vec::new();
        for want in req.animations {
            let index = source
                .animations
                .iter()
                .position(|a| &a.name == want)
                .ok_or_else(|| AnimError::Refused(format!("the source graph has no animation {want:?}")))?;
            let name = req
                .labels
                .iter()
                .find(|(from, _)| from == want)
                .map_or_else(|| want.clone(), |(_, to)| to.clone());
            if name.trim().is_empty() {
                return Err(AnimError::Refused(format!("{want}: the new name is empty")));
            }
            let options = RetargetOptions {
                mapping: req.mapping,
                name: Some(&name),
                from_model: from_model.as_deref(),
                to_model: to_model.as_deref(),
                preview: req.preview,
            };
            // The source clip's own document (the Clip screen's, with
            // any session edits) is what is retargeted; opening it adds no
            // row to the source graph's documents.
            let source_doc = self.anim_open(req.from, index)?;
            let transfer = self.anim_retarget(source_doc, req.to, options)?;
            if req.preview {
                first.get_or_insert(transfer);
                clips.push(Ported {
                    source: want.clone(),
                    replaces: target.animations.iter().any(|a| a.name == name),
                    name,
                    doc: None,
                    saved: None,
                    item: None,
                });
                break;
            }
            let doc = transfer.doc.expect("a retarget that is not a preview opens a document");
            let replaced = target.animations.iter().position(|a| a.name == name);
            let (saved, item) = match req.package {
                None => {
                    if replaced.is_some() {
                        notes.push(format!(
                            "the target has {name:?}: a port saved to a package replaces it"
                        ));
                    }
                    (None, None)
                }
                Some(package) => {
                    // Only a saved port stands for the target's clip: an
                    // unsaved one stays a document the player lists.
                    if let Some(at) = replaced {
                        self.anim_doc_replaces(doc, at)?;
                    }
                    let (mode, class, weapon_type, action) = placement_of(&name);
                    let placement = if replaced.is_some() {
                        AnimationPlacement::default()
                    } else {
                        AnimationPlacement {
                            mode: Some(&mode),
                            class: Some(&class),
                            weapon_type: Some(&weapon_type),
                            action: Some(&action),
                        }
                    };
                    let saved = self.anim_save(doc, package, placement).map_err(refusal)?;
                    (Some(saved.source), Some(saved.item))
                }
            };
            notes.extend(transfer.notes.iter().cloned());
            first.get_or_insert(transfer);
            clips.push(Ported {
                source: want.clone(),
                name,
                doc: Some(doc),
                replaces: replaced.is_some(),
                saved,
                item,
            });
        }
        let transfer = first.expect("at least one animation");
        if req.preview && req.animations.len() > 1 {
            notes.push(format!(
                "the node table is the first clip's; {} more would map alike",
                req.animations.len() - 1
            ));
        }
        notes.dedup();
        Ok(Port {
            transfer,
            clips,
            notes,
        })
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

    #[test]
    fn a_name_spells_its_placement() {
        let s = |a: &str, b: &str, c: &str, d: &str| (a.to_owned(), b.to_owned(), c.to_owned(), d.to_owned());
        assert_eq!(placement_of("combat:rifle:any:idle"), s("combat", "rifle", "any", "idle"));
        assert_eq!(placement_of("turret_g:any:acc_front_back"), s("turret_g", "any", "any", "acc_front_back"));
        assert_eq!(placement_of("combat:idle"), s("combat", "any", "any", "idle"));
        assert_eq!(placement_of("wave"), s("any", "any", "any", "wave"));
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
