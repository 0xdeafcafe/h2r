//! A tag's raw resources between the Xbox and PC forms: bitmap pixels
//! (`tags::pc_bitmap`) and geometry blocks (`tags::pc_geometry`). The tree
//! conversion of [`crate::convert`] moves fields and leaves resource bytes
//! alone; this is the step after it.
//!
//! See `docs/formats/tags/pc-layouts.md`, "Converting raw resources".
use map::FourCC;
use map_pc::PcKind;
use tags::repo::{Error, LooseTag, RawRes, Result};

/// A tag whose raw resources are in the target form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resources {
    /// The tag: its tree's raws name the converted bytes (hash and
    /// length), and the fields that describe them are the target's.
    pub tag: LooseTag,
    /// Each resource the conversion made, by the `RawRes` the tree names.
    pub made: Vec<(RawRes, Vec<u8>)>,
}

/// Groups whose resources differ between Xbox and PC.
pub const CONVERTED: [&[u8; 4]; 6] = [b"bitm", b"mode", b"sbsp", b"ltmp", b"PRTM", b"DECR"];

/// Whether `group`'s resources differ between Xbox and PC.
pub fn converts(group: FourCC) -> bool {
    CONVERTED.iter().any(|g| group == FourCC(**g))
}

/// `tag`, already in the Xbox layout, with its `kind` resources in the
/// Xbox form. `raw` reads a resource the tree names.
pub fn to_xbox(
    tag: &LooseTag,
    kind: PcKind,
    raw: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>>,
) -> Result<Resources> {
    convert(tag, kind, raw)
}

/// `tag`, already in the `kind` layout, with its Xbox resources in the
/// `kind` form. `raw` reads a resource the tree names.
pub fn to_pc(
    tag: &LooseTag,
    kind: PcKind,
    raw: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>>,
) -> Result<Resources> {
    convert(tag, kind, raw)
}

fn convert(
    tag: &LooseTag,
    _kind: PcKind,
    _raw: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>>,
) -> Result<Resources> {
    let has_raws = tag.tree().is_some_and(|t| !t.raws.is_empty());
    if has_raws && converts(tag.key.group) {
        return Err(Error::Invalid(format!(
            "{}: the raw resources of `{}` have no conversion yet",
            tag.key, tag.key.group
        )));
    }
    Ok(Resources {
        tag: tag.clone(),
        made: Vec::new(),
    })
}
