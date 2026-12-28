//! A document's clip edits and layers
//! (docs/tools/anim-edit/animation-documents.md, "Clips"): `anim_edit`
//! does them, and what they need of the model comes from here.

use anim_edit::graph::{Edit, EventList, Pick};
use anim_edit::{Body, ClipEdit, Layer, Outcome};

use super::super::{AnimError, App};
use super::{doc_index, unknown_doc};

/// What a clip edit leaves to do in the graph, for the caller to run with
/// `anim.graph.edit`: the events and the repeat frame are the graph's.
#[derive(Default)]
pub struct Followers {
    pub edits: Vec<Edit>,
    /// What there is no edit for.
    pub notes: Vec<String>,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Run `edits` on document `doc` as one undo step, all or none. A
    /// mirror and a foot lock need `model`'s rest.
    pub fn anim_edit_clip(
        &mut self,
        doc: u64,
        edits: &[ClipEdit],
        model: Option<&str>,
    ) -> Result<Outcome, AnimError> {
        let overlay = self.anim_doc_overlay(doc)?;
        let rest = if edits.iter().any(ClipEdit::needs_body) {
            Some(self.rest_of(doc, model)?)
        } else {
            None
        };
        let body = rest.as_ref().map(|rest| Body { rest, overlay });
        let entry = self
            .anim
            .docs
            .get_mut(doc_index(doc)?)
            .ok_or_else(|| unknown_doc(doc))?;
        let done = entry
            .clip
            .edit(edits, body.as_ref())
            .map_err(AnimError::Refused)?;
        entry.summary.frames = entry.clip.frames();
        Ok(done)
    }

    pub(super) fn rest_of(
        &mut self,
        doc: u64,
        model: Option<&str>,
    ) -> Result<Vec<tags::anim_sample::NodeDefault>, AnimError> {
        let none = || {
            AnimError::Refused(
                "no model of this map uses the graph, so there is no rest pose to work from".into(),
            )
        };
        self.anim_rest(doc, model)?
            .map(|(_, rest)| rest)
            .ok_or_else(none)
    }

    /// The edits that bring the events and the repeat frame of the clip
    /// `doc` stands for to where `done` moved its poses. A clip of its own
    /// has none in the graph yet.
    pub fn anim_clip_followers(&self, doc: u64, done: &Outcome) -> Result<Followers, AnimError> {
        let entry = self.anim_document(doc)?;
        let mut out = Followers::default();
        let Some(index) = entry.retail_index else {
            return Ok(out);
        };
        let graph = self
            .anim_graph(entry.graph.tag)
            .map_err(AnimError::Refused)?;
        let Some(clip) = graph.clips.get(index) else {
            return Ok(out);
        };
        let pick = || Pick::Index(i16::try_from(index).unwrap_or(-1));
        let last = clip.frames;
        let fits = |frame: usize| i16::try_from(frame).ok().filter(|f| *f < last);
        let mut removed = Vec::new();
        for event in &clip.events {
            let (list, index) = (event.what.list(), event.index);
            let Ok(was) = usize::try_from(event.frame) else {
                continue;
            };
            match done.frame_of(was) {
                Some(frame) if frame == was => {}
                None => removed.push((list, index)),
                Some(to) => match fits(to) {
                    Some(frame) => out.edits.push(Edit::MoveEvent { clip: pick(), list, index, frame }),
                    None => out.notes.push(format!(
                        "{} goes to frame {to}, past the {last} frames the graph gives the clip until a build",
                        event.what.words()
                    )),
                },
            }
        }
        // Last first, so a place stays what it was until its turn.
        let place = |(list, index): &(EventList, usize)| (*list as u8, *index);
        removed.sort_by_key(|r| std::cmp::Reverse(place(r)));
        let gone = removed.into_iter().map(|(list, index)| Edit::RemoveEvent {
            clip: pick(),
            list,
            index,
        });
        out.edits.extend(gone);
        if let Ok(was) = usize::try_from(clip.loop_from) {
            let to = done.frame_of(was).unwrap_or(0);
            match fits(to) {
                Some(frame) if to != was => out.edits.push(Edit::LoopFrom { clip: pick(), frame }),
                None => out.notes.push(format!(
                    "it repeats from frame {to}, past the {last} frames the graph gives the clip until a build"
                )),
                Some(_) => {}
            }
        }
        Ok(out)
    }

    /// `clip` as a layer for document `doc`: `add` puts its changes on top
    /// and otherwise it takes the place of what is there. A clip of the
    /// other kind can only be added.
    pub fn anim_layer_of(
        &self,
        doc: u64,
        clip: u64,
        add: Option<bool>,
    ) -> Result<Layer, AnimError> {
        let (into, over) = (self.anim_document(doc)?, self.anim_document(clip)?);
        if into.clip.nodes() != over.clip.nodes() {
            return Err(AnimError::Refused(format!(
                "document {clip} is on another skeleton: retarget it first"
            )));
        }
        let (overlay, base) = (
            over.summary.kind == "overlay",
            into.summary.kind != "overlay",
        );
        let same = overlay != base;
        let add = add.unwrap_or(overlay || !same);
        if !add && !same {
            return Err(AnimError::Refused(
                "an overlay holds changes and a base clip whole poses, so one can only be added to the other".into(),
            ));
        }
        let how = if add {
            anim_edit::How::Add
        } else {
            anim_edit::How::Replace
        };
        Ok(Layer::of(&over.clip, how, overlay))
    }

    /// Change the layers of document `doc` as one undo step named `label`.
    /// Whether they changed. A layer on a bone a base clip has no keys for
    /// needs `model`'s rest under it.
    pub fn anim_edit_layers(
        &mut self,
        doc: u64,
        label: &str,
        model: Option<&str>,
        edit: impl FnOnce(&mut Vec<Layer>) -> Result<(), String>,
    ) -> Result<bool, AnimError> {
        let clip = self.anim_doc(doc)?;
        let mut layers = clip.layers().to_vec();
        edit(&mut layers).map_err(AnimError::Refused)?;
        let bare = layers.iter().flat_map(Layer::channels).any(|(node, kind)| clip.keys(node, kind).is_empty());
        let rest = if bare && !self.anim_doc_overlay(doc)? {
            Some(self.rest_of(doc, model)?)
        } else {
            None
        };
        self.anim_doc_mut(doc)?
            .edit_layers(label, rest.as_deref(), |l| {
                *l = layers;
                Ok(())
            })
            .map_err(AnimError::Refused)
    }
}
