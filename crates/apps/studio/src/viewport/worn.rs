//! What a level's own sky and water put over its picture, in both builds.

use std::sync::Arc;

use level_picture::dress::Dressing;

/// A dressing told from another by which one it is, not by its picture.
#[derive(Clone, Debug, Default)]
pub(crate) struct Worn(pub Option<Arc<Dressing>>);

impl PartialEq for Worn {
    fn eq(&self, other: &Self) -> bool {
        self.0.as_ref().map(Arc::as_ptr) == other.0.as_ref().map(Arc::as_ptr)
    }
}
