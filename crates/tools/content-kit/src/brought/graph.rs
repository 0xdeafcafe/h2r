//! The animation graph (`jmad`) of a model that brings its own bones.
//!
//! The game makes a vehicle only when its model has a graph with as many
//! bones as the model (`0x1cb0d0` compares `jmad +0xc` with `hlmt +0x78`;
//! `unit_new` `0xc4410` fails without the record that call fills). A model
//! with no graph gets one with no clips. A model that adds bones to a
//! donor's gets one that inherits the donor's, clip for clip.

use anyhow::{Result, ensure};
use h1_assets::models::h1::Node;
use map::TagId;
use map::build::{Block, FixupKind};

/// `jmad`'s size, and the lists this writes: `(offset, row size)`.
const SIZE: usize = 0xbc;
const NODES: (u32, usize) = (0xc, 0x20);
const SUSPENSION: (u32, usize) = (0x3c, 0x28);
const OVERLAYS: (u32, usize) = (0x44, 0x14);
const INHERITANCE: (u32, usize) = (0x4c, 0x20);
const WEAPONS: (u32, usize) = (0x54, 8);
/// Where a suspension or overlay row names the graph its clip is in.
const ROW_GRAPH: usize = 4;
/// An inheritance row's bone map and the mask of the bones it reaches.
const BONE_MAP: u32 = 8;
const BONE_MASK: u32 = 0x10;

/// The graph a model's clips come from.
#[derive(Clone, Copy)]
pub struct Motion<'a> {
    pub id: TagId,
    /// Its tag, when the model may have more bones than it. The model's
    /// first bones are then the graph's, in the graph's order.
    pub graph: Option<&'a Block>,
}

impl Motion<'_> {
    /// The graph has every bone of a model with `bones`.
    pub(super) fn fits(&self, bones: usize) -> bool {
        self.graph.is_none_or(|g| count(g, NODES.0) == bones)
    }
}

fn list(block: &Block, at: u32) -> Option<(usize, &Block)> {
    block.fixups.iter().find_map(|f| match &f.kind {
        FixupKind::Block { count, child } if f.offset == at => Some((*count as usize, child)),
        _ => None,
    })
}

fn count(block: &Block, at: u32) -> usize {
    list(block, at).map_or(0, |(n, _)| n)
}

/// A list of `from` whose rows' clips are in graphs one further along the
/// inheritance list than `from` has them: its own are in the first.
fn carried(from: &Block, (at, size): (u32, usize)) -> Option<(u32, Block)> {
    let (n, rows) = list(from, at)?;
    let mut rows = rows.clone();
    for row in 0..n {
        let graph = row * size + ROW_GRAPH;
        let was = i16::from_le_bytes([rows.bytes[graph], rows.bytes[graph + 1]]);
        rows.put_u16(graph, (was + 1) as u16);
    }
    Some((n as u32, rows))
}

/// The mask of a model's first `reached` bones, a word for each 32 of `all`.
fn mask(reached: usize, all: usize) -> Block {
    let mut words = Block::zeroed(all.div_ceil(32) * 4);
    for bone in 0..reached {
        words.bytes[bone / 8] |= 1 << (bone % 8);
    }
    words
}

/// The graph of `nodes`, with every clip of `donor`.
pub(super) fn graph(nodes: &[Node], donor: Option<(TagId, &Block)>) -> Result<Block> {
    ensure!(!nodes.is_empty(), "the model has no bones");
    let mut out = Block::zeroed(SIZE);
    let mut rows = Block::zeroed(nodes.len() * NODES.1);
    for (i, node) in nodes.iter().enumerate() {
        let at = i * NODES.1;
        rows.string_id(at as u32, &node.name);
        rows.put_u16(at + 4, node.next_sibling as u16).put_u16(at + 6, node.first_child as u16).put_u16(at + 8, node.parent as u16);
    }
    out.block(NODES.0, nodes.len() as u32, rows);
    let Some((id, donor)) = donor else { return Ok(out) };

    let bones = count(donor, NODES.0);
    ensure!(
        bones > 0 && bones < nodes.len(),
        "the graph its clips come from has {bones} bones and the model {}: a model adds bones to its donor's, and leaves none out",
        nodes.len()
    );
    let mut inherited = Block::zeroed(INHERITANCE.1);
    let mut map = Block::zeroed(bones * 2);
    for bone in 0..bones {
        map.put_u16(bone * 2, bone as u16);
    }
    let words = mask(bones, nodes.len());
    inherited.tag_ref(0, id).block(BONE_MAP, bones as u32, map).block(BONE_MASK, (words.bytes.len() / 4) as u32, words);
    let mut graphs = 1;
    if let Some((n, further)) = list(donor, INHERITANCE.0) {
        inherited.bytes.extend_from_slice(&further.bytes);
        inherited.fixups.extend(further.fixups.iter().cloned().map(|mut f| {
            f.offset += INHERITANCE.1 as u32;
            f
        }));
        graphs += n;
    }
    out.block(INHERITANCE.0, graphs as u32, inherited);
    for of in [SUSPENSION, OVERLAYS] {
        if let Some((n, rows)) = carried(donor, of) {
            out.block(of.0, n, rows);
        }
    }
    if let Some((n, rows)) = list(donor, WEAPONS.0) {
        out.block(WEAPONS.0, n as u32, rows.clone());
    }
    Ok(out)
}

#[cfg(test)]
#[path = "graph_tests.rs"]
mod tests;
