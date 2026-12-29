//! Session animation documents for the Tags tool's animation graphs.

use anim_edit::{AnimDoc, Check, Node};
use map::TagId;
use tags::anim_keys::Tolerance;
use tags::anim_sample::{NodeTransform, Pose};

#[path = "save.rs"]
pub(super) mod save;
#[path = "transfer.rs"]
pub(super) mod transfer;
#[path = "rig.rs"]
pub(super) mod rig;
#[path = "clip.rs"]
pub(super) mod clip;
#[path = "kept.rs"]
pub(super) mod kept;
#[path = "mouth.rs"]
pub(super) mod mouth;

use super::{
    Anim, AnimError, AnimRead, AnimSummary, App, GraphKey, Loaded, PoseAnswer, Raw, model_defaults,
};

/// A session document on a graph. Canonical documents replace their
/// source animation in the editor; new and duplicate documents have
/// their own picker rows.
pub(super) struct AnimationDocument {
    pub(super) graph: GraphKey,
    summary: AnimSummary,
    retail_index: Option<usize>,
    pub(super) clip: AnimDoc,
}

pub(super) enum DraftEdit {
    Kind(&'static str),
    Placement(super::DraftPlacement),
}

impl DraftEdit {
    fn label(&self) -> &str {
        match self {
            Self::Kind(_) => "How the clip plays",
            Self::Placement(_) => "When the clip plays",
        }
    }
}

impl Anim {
    fn insert(&mut self, doc: AnimationDocument) -> u64 {
        self.docs.push(doc);
        self.docs.len() as u64
    }

    fn retail_doc(&self, graph: &GraphKey, animation: usize) -> Option<u64> {
        self.docs
            .iter()
            .position(|doc| &doc.graph == graph && doc.retail_index == Some(animation))
            .map(|i| i as u64 + 1)
    }
}

fn doc_index(doc: u64) -> Result<usize, AnimError> {
    doc.checked_sub(1)
        .and_then(|index| usize::try_from(index).ok())
        .ok_or_else(|| unknown_doc(doc))
}

fn unknown_doc(doc: u64) -> AnimError {
    AnimError::Refused(format!("no animation document {doc}"))
}

impl Loaded {
    pub(super) fn skeleton(&self) -> Vec<Node> {
        self.graph
            .nodes
            .iter()
            .zip(&self.node_names)
            .map(|(node, name)| Node {
                name: name.clone(),
                parent: node.parent,
            })
            .collect()
    }
}

fn document_from_read(read: &AnimRead, name: String) -> Result<AnimDoc, AnimError> {
    if read.animation.aim_grid {
        return Err(AnimError::Refused(
            "an aim grid is not a time clip".to_owned(),
        ));
    }
    let nodes = read
        .nodes
        .iter()
        .map(|n| Node {
            name: n.name.clone(),
            parent: n.parent,
        })
        .collect();
    AnimDoc::from_reduced(name, nodes, read.keys.clone()).map_err(AnimError::Refused)
}

fn authored_summary(mut summary: AnimSummary, clip: &AnimDoc) -> AnimSummary {
    summary.name = clip.name().to_owned();
    summary.codecs = [None, None];
    summary
}

fn document_frame(clip: &AnimDoc, frame: f32) -> f32 {
    if frame.is_nan() {
        0.0
    } else {
        frame.clamp(0.0, clip.frames().saturating_sub(1) as f32)
    }
}

impl App {
    /// A new session document, its steps numbered on the tag document's
    /// clock (`TagDoc::next_step`): the steps of a graph's tab are its
    /// tag's writes and its documents' edits, undone in the order made
    /// (docs/apps/studio/studio-flow.md, "Shared patterns").
    fn anim_add(&mut self, doc: AnimationDocument) -> u64 {
        let mut doc = doc;
        doc.clip.share_steps(self.tags.step_clock());
        self.anim.insert(doc)
    }

    fn anim_document(&self, doc: u64) -> Result<&AnimationDocument, AnimError> {
        self.anim
            .docs
            .get(doc_index(doc)?)
            .ok_or_else(|| unknown_doc(doc))
    }

    pub fn anim_doc(&self, doc: u64) -> Result<&AnimDoc, AnimError> {
        Ok(&self.anim_document(doc)?.clip)
    }

    pub fn anim_doc_mut(&mut self, doc: u64) -> Result<&mut AnimDoc, AnimError> {
        self.anim
            .docs
            .get_mut(doc_index(doc)?)
            .map(|entry| &mut entry.clip)
            .ok_or_else(|| unknown_doc(doc))
    }

    /// The graph's clip `doc` is of, or none for a new one.
    pub fn anim_doc_clip(&self, doc: u64) -> Result<Option<usize>, AnimError> {
        Ok(self.anim_document(doc)?.retail_index)
    }

    pub fn anim_doc_info(&self, doc: u64) -> Result<&AnimSummary, AnimError> {
        Ok(&self.anim_document(doc)?.summary)
    }

    /// Resolve a document's graph against the map the Tags tool shows.
    /// Editing keys is independent of navigation; posing needs this map.
    pub fn anim_doc_tag(&self, doc: u64) -> Result<TagId, AnimError> {
        let graph = &self.anim_document(doc)?.graph;
        if self.anim_graph_place(graph.tag) != *graph {
            return Err(AnimError::Refused(format!(
                "animation document {doc} belongs to {}, which the Tags tool is not showing",
                graph.map.as_deref().unwrap_or("another map"),
            )));
        }
        Ok(graph.tag)
    }

    /// The documents with unsaved edits, for the unsaved-edits list: each
    /// one's id, its name, the map its graph is on, and the page its graph
    /// opens on (`tag:jmad:<path>`) while the Tags tool shows that map. A
    /// new or duplicated clip also needs saving before its first key edit.
    pub(crate) fn unsaved_animation_docs(&self) -> Vec<(u64, String, Option<String>, Option<String>)> {
        self.anim
            .docs
            .iter()
            .enumerate()
            .filter_map(|(i, doc)| {
                let id = i as u64 + 1;
                if self.anim.posing.contains(&id) {
                    return None;
                }
                let status = self.anim_doc_status(id).ok()?;
                if !(status.edited || (!status.source_clip && status.saved.is_none())) {
                    return None;
                }
                let page = (self.anim_graph_place(doc.graph.tag) == doc.graph)
                    .then(|| self.shown_tags().tag(doc.graph.tag))
                    .flatten()
                    .map(|t| format!("tag:{}:{}", ::tags::defs::fourcc_text(t.group), t.name));
                Some((id, doc.summary.name.clone(), doc.graph.map.clone(), page))
            })
            .collect()
    }

    /// The editor of its graph shows document `doc` when it draws next.
    pub(crate) fn anim_review(&mut self, doc: u64) {
        self.anim.review = Some(doc);
    }

    /// The clip Review in the unsaved-edits list asked the editor of graph
    /// `tag` to show ([`super::Anim::review`]), taken once that graph's
    /// editor draws: the document, and the retail clip it replaces when it
    /// is a canonical one.
    pub(crate) fn anim_take_review(&mut self, tag: TagId) -> Option<(u64, Option<usize>)> {
        let id = self.anim.review?;
        let doc = self.anim.docs.get(doc_index(id).ok()?)?;
        let retail = doc.retail_index;
        if doc.graph != self.anim_graph_place(tag) {
            return None;
        }
        self.anim.review = None;
        Some((id, retail))
    }

    /// Authored documents for this graph, in creation order.
    pub fn anim_docs(&self, id: TagId) -> Vec<u64> {
        let graph = self.anim_graph_place(id);
        self.anim
            .docs
            .iter()
            .enumerate()
            .filter(|(_, doc)| doc.graph == graph && doc.retail_index.is_none())
            .filter(|(i, _)| !self.anim.posing.contains(&(*i as u64 + 1)))
            .map(|(i, _)| i as u64 + 1)
            .collect()
    }

    /// The canonical document ID, if the animation has been opened.
    pub fn anim_opened(&self, id: TagId, animation: usize) -> Option<u64> {
        self.anim.retail_doc(&self.anim_graph_place(id), animation)
    }

    /// Open the canonical edit document for a retail animation.
    pub fn anim_open(&mut self, id: TagId, animation: usize) -> Result<u64, AnimError> {
        if let Some(doc) = self.anim_opened(id, animation) {
            return Ok(doc);
        }
        let read = self.anim_read(id, animation, Tolerance::DEFAULT)?;
        self.anim_open_read(id, &read)
    }

    /// Reuse the default-tolerance read when the caller already has it.
    pub fn anim_open_read(&mut self, id: TagId, read: &AnimRead) -> Result<u64, AnimError> {
        if read.keys.tolerance != Tolerance::DEFAULT {
            return self.anim_open(id, read.animation.index);
        }
        let graph = self.anim_graph_place(id);
        let index = read.animation.index;
        if let Some(doc) = self.anim.retail_doc(&graph, index) {
            return Ok(doc);
        }
        let mut summary = read.animation.clone();
        if summary.name.trim().is_empty() {
            summary.name = format!("animation {index}");
        }
        let clip = document_from_read(read, summary.name.clone())?;
        Ok(self.anim_add(AnimationDocument {
            graph,
            summary,
            retail_index: Some(index),
            clip,
        }))
    }

    /// Make authored document `doc` stand for animation `index` of its
    /// graph: its save replaces that clip by name (`anim.port` onto a
    /// graph that already has the name).
    pub(super) fn anim_doc_replaces(&mut self, doc: u64, index: usize) -> Result<(), AnimError> {
        let entry = self
            .anim
            .docs
            .get_mut(doc_index(doc)?)
            .ok_or_else(|| unknown_doc(doc))?;
        entry.retail_index = Some(index);
        Ok(())
    }

    /// Start an empty base clip on the graph's skeleton.
    pub fn anim_new(&mut self, id: TagId, name: &str, frames: usize) -> Result<u64, AnimError> {
        self.ensure_anim(id)?;
        let loaded = self.anim.loaded.as_ref().expect("loaded");
        let clip =
            AnimDoc::new(name.to_owned(), frames, loaded.skeleton()).map_err(AnimError::Refused)?;
        let graph = loaded.key.clone().place();
        Ok(self.anim_add(AnimationDocument {
            graph,
            summary: AnimSummary {
                index: 0,
                name: clip.name().to_owned(),
                kind: "base",
                frames,
                codecs: [None, None],
                aim_grid: false,
                error: None,
            },
            retail_index: None,
            clip,
        }))
    }

    /// Start the Pose page's one-frame base document on the graph's
    /// skeleton: the page keys its bones at frame 0, and undo is this
    /// document's. It is the page's alone, so it is not one of the graph's
    /// drafts nor an unsaved edit ([`super::Anim::posing`]).
    pub fn anim_new_pose(&mut self, id: TagId, name: &str) -> Result<u64, AnimError> {
        let doc = self.anim_new(id, name, 1)?;
        self.anim.posing.insert(doc);
        Ok(doc)
    }

    /// Start a separate document from the decoded retail animation.
    pub fn anim_duplicate(
        &mut self,
        id: TagId,
        animation: usize,
        name: &str,
    ) -> Result<u64, AnimError> {
        let read = self.anim_read(id, animation, Tolerance::DEFAULT)?;
        let clip = document_from_read(&read, name.to_owned())?;
        let graph = self.anim_graph_place(id);
        Ok(self.anim_add(AnimationDocument {
            graph,
            summary: authored_summary(read.animation, &clip),
            retail_index: None,
            clip,
        }))
    }

    /// Give a clip that is not the graph's own another name. Undo does not
    /// take it back.
    pub fn anim_rename(&mut self, doc: u64, name: &str) -> Result<(), String> {
        let entry = self.anim.docs.get_mut(doc_index(doc).map_err(|e| e.to_string())?).ok_or_else(|| unknown_doc(doc).to_string())?;
        if entry.retail_index.is_some() {
            return Err("a clip of the graph keeps its name".to_owned());
        }
        entry.clip.rename(name)?;
        entry.clip.name().clone_into(&mut entry.summary.name);
        Ok(())
    }

    /// Copy a document's current keys into a new document with its own history.
    pub fn anim_duplicate_doc(&mut self, doc: u64, name: &str) -> Result<u64, AnimError> {
        let source = self.anim_document(doc)?;
        let clip = source
            .clip
            .duplicate(name.to_owned())
            .map_err(AnimError::Refused)?;
        let doc = AnimationDocument {
            graph: source.graph.clone(),
            summary: authored_summary(source.summary.clone(), &clip),
            retail_index: None,
            clip,
        };
        Ok(self.anim_add(doc))
    }

    /// `clip`, made for `doc`'s graph, as a draft of it: in draft `into`
    /// when one is given (its history goes with the keys replaced), else in
    /// a new one. It makes no undo step, so `doc`'s undo is as it was.
    pub(crate) fn anim_put(&mut self, doc: u64, clip: AnimDoc, into: Option<u64>) -> Result<u64, AnimError> {
        let source = self.anim_document(doc)?;
        let graph = source.graph.clone();
        let frames = clip.frames();
        let mut summary = authored_summary(source.summary.clone(), &clip);
        summary.frames = frames;
        let Some(into) = into else {
            return Ok(self.anim_add(AnimationDocument { graph, summary, retail_index: None, clip }));
        };
        let draft = self.anim.docs.get_mut(doc_index(into)?).ok_or_else(|| unknown_doc(into))?;
        if draft.graph != graph {
            return Err(AnimError::Refused(format!("animation document {into} is on another graph")));
        }
        draft.clip.become_copy_of(&clip).map_err(AnimError::Refused)?;
        draft.summary.frames = frames;
        Ok(into)
    }

    /// Whether graph `id` of the shown map has a clip named `name`.
    pub(crate) fn anim_has_clip(&mut self, id: TagId, name: &str) -> Result<bool, AnimError> {
        self.ensure_anim(id)?;
        let loaded = self.anim.loaded.as_ref().expect("loaded");
        Ok(loaded.animation_names.iter().any(|have| have == name))
    }

    /// Clip `animation` of graph `id` as the disc has it, whatever is made of
    /// it in an open document.
    pub(crate) fn anim_on_disc(&mut self, id: TagId, animation: usize) -> Result<AnimDoc, AnimError> {
        let read = self.anim_read(id, animation, Tolerance::DEFAULT)?;
        let name = Some(read.animation.name.clone()).filter(|n| !n.trim().is_empty());
        document_from_read(&read, name.unwrap_or_else(|| format!("animation {animation}")))
    }

    /// `source` was taken out of `package`: the documents saved there are the
    /// clips of the disc again, and a new clip is in no list any more.
    pub(crate) fn anim_not_saved(&mut self, package: &str, source: &str) -> Result<(), AnimError> {
        let there = self.anim.saved.iter().filter(|(_, mark)| mark.package == package && mark.source == source);
        let docs: Vec<u64> = there.map(|(doc, _)| *doc).collect();
        for doc in docs {
            if let Some(index) = self.anim_document(doc)?.retail_index {
                let tag = self.anim_doc_tag(doc)?;
                let clip = self.anim_on_disc(tag, index)?;
                let entry = self.anim.docs.get_mut(doc_index(doc)?).ok_or_else(|| unknown_doc(doc))?;
                entry.clip.become_copy_of(&clip).map_err(AnimError::Refused)?;
                entry.summary.frames = clip.frames();
            } else {
                // Its number is its place, so it cannot go.
                self.anim.posing.insert(doc);
            }
            self.anim.saved.remove(&doc);
        }
        Ok(())
    }

    /// Take back draft `doc`, the newest document, whose save was refused
    /// ([`Self::anim_put`]). A document's number is its place, so an
    /// older one stays.
    pub(crate) fn anim_drop_newest(&mut self, doc: u64) {
        if doc == self.anim.docs.len() as u64 {
            self.anim.docs.pop();
            self.anim.saved.remove(&doc);
            self.anim.draft_steps.remove(&doc);
        }
    }

    pub(crate) fn clip_kind_off(&self, doc: u64) -> Option<&'static str> {
        let Ok(entry) = self.anim_document(doc) else { return Some("This clip could not be opened") };
        if entry.retail_index.is_some() {
            Some("Make a new clip to choose how it plays")
        } else if entry.clip.channels().next().is_some() || !entry.clip.layers().is_empty() {
            Some("Choose how the clip plays before adding keys or layers")
        } else {
            None
        }
    }

    pub(super) fn clip_change_kind(&mut self, doc: u64, kind: &'static str) -> Result<(), String> {
        if let Some(why) = self.clip_kind_off(doc) {
            return Err(why.to_owned());
        }
        self.clip_draft_change(doc, DraftEdit::Kind(kind))
    }

    pub(super) fn clip_change_placement(&mut self, doc: u64, placement: super::DraftPlacement) -> Result<(), String> {
        self.clip_draft_change(doc, DraftEdit::Placement(placement))
    }

    fn clip_draft_change(&mut self, doc: u64, edit: DraftEdit) -> Result<(), String> {
        let was = self.anim_document(doc).map_err(|why| why.to_string())?;
        let same = match &edit {
            DraftEdit::Kind(kind) => was.summary.kind == *kind,
            DraftEdit::Placement(placement) => self.clip_placement(doc) == *placement,
        };
        if !same {
            let before = self.clip_draft_swap(doc, edit);
            let number = self.tags.next_step();
            self.anim.draft_steps.entry(doc).or_default().push(before, number);
        }
        Ok(())
    }

    fn clip_draft_swap(&mut self, doc: u64, edit: DraftEdit) -> DraftEdit {
        match edit {
            DraftEdit::Kind(kind) => {
                let i = doc_index(doc).expect("a draft with history");
                let before = std::mem::replace(&mut self.anim.docs[i].summary.kind, kind);
                self.clip_kind_changed(doc, kind);
                DraftEdit::Kind(before)
            }
            DraftEdit::Placement(placement) => {
                let before = self.clip_placement(doc);
                self.clip_plays(doc, placement);
                DraftEdit::Placement(before)
            }
        }
    }

    fn animation_documents(&self, tag: TagId) -> impl Iterator<Item = (u64, &AnimationDocument)> {
        let graph = self.anim_graph_place(tag);
        self.anim.docs.iter().enumerate().filter(move |(_, doc)| doc.graph == graph)
            .map(|(i, doc)| (i as u64 + 1, doc))
    }

    fn animation_steps(&self, tag: TagId, undo: bool) -> impl Iterator<Item = (u64, u64, Option<&str>)> {
        self.animation_documents(tag).flat_map(move |(id, doc)| {
            let keys = doc.clip.steps(undo);
            let settings = self.anim.draft_steps.get(&id).into_iter()
                .flat_map(move |steps| steps.steps(undo))
                .map(|step| (step.number, Some(step.step.label())));
            keys.chain(settings).map(move |(serial, label)| (serial, id, label))
        })
    }

    /// The number of the newest step of `tag`'s documents not undone:
    /// the documents are those of the map the Tags tool shows, and the
    /// steps of a graph's tab are undone in the order of these numbers
    /// (`App::anim_add`).
    pub(crate) fn anim_step_serial(&self, tag: TagId) -> Option<u64> {
        self.anim_next_step(tag, true, 0).map(|(serial, _)| serial)
    }

    /// The number of the step a redo of `tag`'s documents takes next: the
    /// oldest undone step of a document (a document undoes newest first)
    /// that is newer than `floor`, the tab's newest step not undone. An
    /// undone step at or below it was made wrong by a later step.
    pub(crate) fn anim_redo_serial(&self, tag: TagId, floor: u64) -> Option<u64> {
        self.anim_next_step(tag, false, floor).map(|(serial, _)| serial)
    }

    /// The number of each step of `tag`'s documents an undo (`undo`), or a
    /// redo, can take, with its name where it has one, in no order.
    pub(crate) fn anim_steps(&self, tag: TagId, undo: bool) -> impl Iterator<Item = (u64, Option<&str>)> {
        self.animation_steps(tag, undo).map(|(serial, _, label)| (serial, label))
    }

    /// Undo the newest step of `tag`'s documents; whether one moved.
    pub(crate) fn anim_undo_in(&mut self, tag: TagId) -> bool {
        self.anim_take_step(tag, true, 0)
    }

    /// Redo the step [`Self::anim_redo_serial`] names; whether one moved.
    pub(crate) fn anim_redo_in(&mut self, tag: TagId, floor: u64) -> bool {
        self.anim_take_step(tag, false, floor)
    }

    /// Drops the undone steps of `tag`'s documents older than step `before`,
    /// which was made in the graph or in another of them after they were
    /// undone.
    pub(crate) fn anim_forget_undone(&mut self, tag: TagId, before: u64) {
        let docs: Vec<u64> = self.animation_documents(tag).map(|(id, _)| id).collect();
        for id in docs {
            if let Ok(i) = doc_index(id) {
                self.anim.docs[i].clip.forget_undone(before);
            }
            if let Some(steps) = self.anim.draft_steps.get_mut(&id) {
                steps.forget_undone(before);
            }
        }
    }

    fn anim_next_step(&self, tag: TagId, undo: bool, floor: u64) -> Option<(u64, u64)> {
        let steps = self.animation_documents(tag).flat_map(|(id, doc)| {
            let keys = if undo { doc.clip.step_serial() } else { doc.clip.redo_serial() };
            let settings = self.anim.draft_steps.get(&id).and_then(|steps| steps.steps(undo).next()).map(|step| step.number);
            keys.into_iter().chain(settings).map(move |serial| (serial, id))
        });
        if undo { steps.max() } else { steps.filter(|(serial, _)| *serial > floor).min() }
    }

    fn anim_take_step(&mut self, tag: TagId, undo: bool, floor: u64) -> bool {
        let Some((serial, id)) = self.anim_next_step(tag, undo, floor) else { return false };
        if let Some(steps) = self.anim.draft_steps.get_mut(&id)
            && steps.steps(undo).next().is_some_and(|step| step.number == serial)
        {
            let taken = steps.take(undo).expect("the next settings step");
            let counter = self.tags.step_clock();
            let before = self.clip_draft_swap(id, taken.step);
            self.anim.draft_steps.entry(id).or_default().took(before, serial, undo, &counter);
            return true;
        }
        let i = doc_index(id).expect("a clip with history");
        let entry = &mut self.anim.docs[i];
        let moved = if undo { entry.clip.undo() } else { entry.clip.redo() };
        entry.summary.frames = entry.clip.frames();
        moved
    }

    /// Every session document made from scratch, any map: its id, name,
    /// kind and the map it was made on (`None` for the open map's own).
    /// The sources a retarget can start from.
    pub fn anim_all_docs(&self) -> Vec<(u64, String, &'static str, Option<String>)> {
        self.anim
            .docs
            .iter()
            .enumerate()
            .filter(|(_, d)| d.retail_index.is_none())
            .filter(|(i, _)| !self.anim.posing.contains(&(*i as u64 + 1)))
            .map(|(i, d)| {
                (
                    i as u64 + 1,
                    d.summary.name.clone(),
                    d.summary.kind,
                    d.graph.map.clone(),
                )
            })
            .collect()
    }

    /// Pose a document on the graph's model. An overlay document applies
    /// its deltas over the rest pose when no base animation is selected.
    pub fn anim_doc_pose(
        &mut self,
        doc: u64,
        frame: f32,
        overlay: Option<(usize, f32)>,
        model: Option<&str>,
    ) -> Result<PoseAnswer, AnimError> {
        let id = self.anim_doc_tag(doc)?;
        self.ensure_anim(id)?;
        let entry = self.anim_document(doc)?;
        let frame = document_frame(&entry.clip, frame);
        let summary = entry.summary.clone();
        let sample = entry.clip.sample(frame);
        if summary.kind == "overlay" {
            if overlay.is_some() {
                return Err(AnimError::Refused(
                    "an overlay document needs a base animation for composition".to_owned(),
                ));
            }
            let rest = Pose {
                nodes: vec![NodeTransform::default(); sample.nodes.len()],
            };
            return self.anim.loaded.as_ref().expect("loaded").pose(
                summary,
                frame,
                rest,
                Some((&sample, 1.0)),
                model,
            );
        }
        let overlay = overlay
            .map(|(index, weight)| {
                let pose = self.anim_supporting_pose(id, index, frame)?;
                Ok::<_, AnimError>((pose, weight))
            })
            .transpose()?;
        self.anim.loaded.as_ref().expect("loaded").pose(
            summary,
            frame,
            sample,
            overlay.as_ref().map(|(pose, weight)| (pose, *weight)),
            model,
        )
    }

    /// Pose an overlay document over a selected base animation.
    pub fn anim_doc_pose_over(
        &mut self,
        doc: u64,
        frame: f32,
        base: usize,
        model: Option<&str>,
    ) -> Result<PoseAnswer, AnimError> {
        let id = self.anim_doc_tag(doc)?;
        self.ensure_anim(id)?;
        let entry = self.anim_document(doc)?;
        if entry.summary.kind != "overlay" {
            return Err(AnimError::Refused(
                "the document is not an overlay".to_owned(),
            ));
        }
        let frame = document_frame(&entry.clip, frame);
        let summary = entry.summary.clone();
        let overlay = entry.clip.sample(frame);
        let loaded = self.anim.loaded.as_ref().expect("loaded");
        if !loaded
            .graph
            .animations
            .get(base)
            .is_some_and(|a| a.anim_type == tags::anim::AnimationType::Base)
        {
            return Err(AnimError::Refused(format!(
                "animation {base} is not a base clip"
            )));
        }
        let pose = self.anim_supporting_pose(id, base, frame)?;
        self.anim.loaded.as_ref().expect("loaded").pose(
            summary,
            frame,
            pose,
            Some((&overlay, 1.0)),
            model,
        )
    }

    /// A supporting clip in a document preview, using its edit document
    /// if one is open.
    fn anim_supporting_pose(
        &mut self,
        id: TagId,
        index: usize,
        frame: f32,
    ) -> Result<Pose, AnimError> {
        if let Some(doc) = self.anim_opened(id, index) {
            return Ok(self.anim_doc(doc)?.sample(frame));
        }
        self.clips_here([index])?;
        let mut files = self
            .shown_raw_files()
            .map_err(|e| AnimError::Failed(format!("the map's resource files: {e}")))?;
        self.anim.loaded.as_mut().expect("loaded").sample_played(index, frame, &mut Raw(&mut files))
    }

    /// Check authored samples and use the selected model's rest skeleton
    /// for world-space checks when the graph has one.
    pub fn anim_check(&mut self, doc: u64, model: Option<&str>) -> Result<Check, AnimError> {
        let tag = self.anim_doc_tag(doc)?;
        self.ensure_anim(tag)?;
        let entry = self.anim_document(doc)?;
        let loaded = self.anim.loaded.as_ref().expect("loaded");
        let defaults = loaded
            .pick_model(model)?
            .map(|i| {
                let (user, piece) = &loaded.models[i];
                piece
                    .as_deref()
                    .map(model_defaults)
                    .map_err(|e| AnimError::Refused(format!("{}: {e}", user.name)))
            })
            .transpose()?;
        entry
            .clip
            .check(defaults.as_deref(), entry.summary.kind == "overlay")
            .map_err(AnimError::Refused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tags::anim_keys::Keys;

    #[test]
    fn document_ids_follow_their_graph_across_map_changes() {
        let mut app = App::new();
        app.loaded = Some("first".to_owned());
        let tag = TagId(1);
        let read = AnimRead {
            animation: AnimSummary {
                index: 0,
                name: "source".to_owned(),
                kind: "base",
                frames: 1,
                codecs: [None, None],
                aim_grid: false,
                error: None,
            },
            frames: 1,
            nodes: vec![],
            keys: Keys {
                frames: 1,
                nodes: 0,
                tolerance: Tolerance::DEFAULT,
                channels: vec![],
            },
            dense_values: 0,
            max_error: [0.0; 3],
            events: [0; 3],
            notes: vec![],
        };

        let first = app.anim_open_read(tag, &read).unwrap();
        let copy = app.anim_duplicate_doc(first, "copy").unwrap();
        assert_eq!(app.anim_open_read(tag, &read).unwrap(), first);
        assert_eq!(app.anim_docs(tag), [copy]);

        app.loaded = Some("second".to_owned());
        let second = app.anim_open_read(tag, &read).unwrap();
        assert_ne!(second, first);
        assert!(app.anim_docs(tag).is_empty());
        assert!(app.anim_doc_tag(first).is_err());
        assert_eq!(app.anim_doc(copy).unwrap().name(), "copy");

        app.loaded = Some("first".to_owned());
        assert_eq!(app.anim_open_read(tag, &read).unwrap(), first);
        assert_eq!(app.anim_doc_tag(copy).unwrap(), tag);
        assert_eq!(app.anim_docs(tag), [copy]);
    }
}
