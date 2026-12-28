//! Whose bytes a change writes (docs/apps/studio/editor-tags.md, "The
//! document").
use map::TagId;

/// The storage owners of some bytes (docs/apps/studio/editor-tags.md, "The
/// document"; `TagDoc::owners`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Owners {
    /// The tags whose bytes they are: the tag whose payload holds them,
    /// and the tag that reaches them when that is another (shared data).
    pub tags: Vec<TagId>,
    /// The scenario's bytes: the World tool saves them.
    pub world: bool,
    /// Why nothing may write them, when nothing may.
    pub read_only: Option<&'static str>,
}

impl Owners {
    /// Several tags own the bytes.
    pub fn shared(&self) -> bool {
        self.tags.len() > 1
    }
}
