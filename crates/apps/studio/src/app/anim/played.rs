//! What the player ([`super::player`]) takes of the session's documents.
//! The browser, which opens none, has its own: `app/browser/played.rs`.

use map::TagId;
use tags::anim_sample::Pose;

use super::{AnimError, AnimSummary, App};

impl App {
    /// The documents of `graph`, in creation order.
    pub(crate) fn played_docs(&self, graph: TagId) -> Vec<(u64, AnimSummary)> {
        let info = |doc| Some((doc, self.anim_doc_info(doc).ok()?.clone()));
        self.anim_docs(graph).into_iter().filter_map(info).collect()
    }

    pub(crate) fn played_frames(&self, doc: u64) -> Option<usize> {
        self.anim_doc(doc).ok().map(|clip| clip.frames())
    }

    /// The count of `doc`'s edits.
    pub(crate) fn played_revision(&self, doc: u64) -> Option<u64> {
        self.anim_doc(doc).ok().map(|clip| clip.revision())
    }

    /// `doc` sampled at `frame` as the Clip screen does, and its nodes'
    /// names.
    pub(crate) fn played_pose(&self, doc: u64, frame: f32) -> Result<(Pose, Vec<Option<String>>), AnimError> {
        let clip = self.anim_doc(doc)?;
        let last = clip.frames().saturating_sub(1) as f32;
        let pose = clip.sample(if frame.is_nan() { 0.0 } else { frame.clamp(0.0, last) });
        Ok((pose, clip.nodes().iter().map(|n| n.name.clone()).collect()))
    }
}
