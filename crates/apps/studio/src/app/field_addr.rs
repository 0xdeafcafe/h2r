//! One address for a field: the tag, its unique path, which part of it
//! (the descriptor or a data reference's payload) and its storage range
//! (docs/apps/studio/tag-editing.md, "One address").

use map::TagId;

/// A field's unique path from the tag's root (`object.flags`,
/// `animations[892].weight`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FieldPath(pub String);

impl FieldPath {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Which bytes of a field the address names: the field itself, or a data
/// reference's payload (`path#data`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Region {
    #[default]
    Descriptor,
    Data,
}

/// The one address of a field: the widget id, the search hit, the Changes
/// row, the Bytes selection and the Back location.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FieldAddr {
    pub tag: TagId,
    pub path: FieldPath,
    pub region: Region,
    pub at: u32,
    pub len: u32,
}
