//! The sky strip's extraction (docs/graphics/retire-d3d.md, "By caller"):
//! a strip draws from the item extracted at its issue (`SkyItem`: the
//! view's node rows, the section's decompression, the material pass). A
//! strip the extraction refuses is the caller's to name: it is an
//! `unimplemented!` at the call site, with the [`Refusal`] in its message.

pub use scene_extract::layout::sky::{Refusal, SkyItem};
