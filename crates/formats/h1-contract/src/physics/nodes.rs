//! The `nodes` part: the names of the model's (`mod2`) nodes, 32 bytes
//! each, in Halo 1's order. A mass point names its node by index
//! ([`super::phys::point::NODE`]); the converted model may order its nodes
//! differently, so the step pairs them by name.

use super::{BLOCK_LEN, BlockField, Error, Resolve, Result, Words};

/// The part's name in errors.
pub const PART: &str = "nodes";
/// `mod2 +0xb8`, the nodes block.
pub const MODEL_NODES: usize = 0xb8;
/// Bytes of one `mod2` node; its name is the first 32.
pub const MODEL_NODE_LEN: usize = 0x9c;
/// Bytes of one name in the part.
pub const NAME_LEN: usize = 32;

/// The names, read.
pub fn read(d: &[u8]) -> Result<Vec<String>> {
    if d.len() % NAME_LEN != 0 {
        return Err(Error::TooLong { part: PART, len: d.len(), need: d.len() / NAME_LEN * NAME_LEN });
    }
    Ok(d.chunks(NAME_LEN).map(|c| Words(c).name(0)).collect())
}

/// The part from a `mod2` tag's data.
pub fn part(model: &[u8], resolve: &Resolve<'_>) -> Result<Vec<u8>> {
    let field = BlockField::read(model, MODEL_NODES).ok_or(Error::TooShort {
        part: PART,
        len: model.len(),
        need: MODEL_NODES + BLOCK_LEN,
    })?;
    if field.count == 0 {
        return Ok(Vec::new());
    }
    let nodes = resolve(field, MODEL_NODE_LEN).ok_or(Error::Block {
        part: PART,
        at: MODEL_NODES,
        why: "the model's nodes do not resolve",
    })?;
    Ok(nodes.chunks(MODEL_NODE_LEN).flat_map(|n| n[..NAME_LEN].iter().copied()).collect())
}
