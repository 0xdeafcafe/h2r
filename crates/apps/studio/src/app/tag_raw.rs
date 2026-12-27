//! A tag's bytes read by offset: its data, a block's elements, the string or
//! the tag a field of it names. For what the game's object tags hold and no
//! reader of `tags` gives.

use map::TagId;
use tags::object::Context;

/// A tag's root bytes.
pub(crate) fn tag_data(ctx: &Context, id: TagId) -> Option<&[u8]> {
    let (address, size) = ctx.catalog.get(id)?.location?;
    ctx.meta.slice(address, u64::from(size)).ok()
}

pub(crate) fn word(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
}

/// The tag a reference at `b[at..]` names, `None` for a null one.
pub(crate) fn tag_ref(b: &[u8], at: usize) -> Option<TagId> {
    word(b, at + 4).map(TagId).filter(|id| *id != TagId::NULL && id.0 != 0)
}

/// The elements of the block at `b[at..]`, each `stride` bytes; none when
/// the block is empty or out of the metadata.
pub(crate) fn elements<'a>(ctx: &'a Context, b: &[u8], at: usize, stride: usize) -> Vec<&'a [u8]> {
    let (Some(count), Some(address)) = (word(b, at), word(b, at + 4)) else {
        return Vec::new();
    };
    if count == 0 || count > 0x10000 {
        return Vec::new();
    }
    match ctx.meta.slice(address, count as u64 * stride as u64) {
        Ok(bytes) => bytes.chunks_exact(stride).collect(),
        Err(_) => Vec::new(),
    }
}

/// The string a string ID at `b[at..]` names.
pub(crate) fn string_at(ctx: &Context, b: &[u8], at: usize) -> Option<String> {
    tags::StringId(word(b, at)?)
        .resolve(&ctx.catalog.strings)
        .ok()
        .flatten()
        .map(str::to_owned)
}

/// How a tag is named to be found again.
pub(crate) fn tag_id(id: TagId) -> String {
    format!("{:#010x}", id.0)
}
