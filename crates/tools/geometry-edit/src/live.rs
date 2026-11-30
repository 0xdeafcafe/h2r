//! The collision a geometry edit swaps into a running game
//! (docs/tools/mesh-edit/modeling.md, "In a running game"; docs/apps/live-mirror/live-mirror.md,
//! "How an edit applies").
//!
//! A [`LiveCollision`] is one BSP's blocks as the save compiles them and as
//! the file holds them, for `edit.collision.stage` and
//! `edit.collision.commit` (docs/extensions/agent/agent-api-edit.md, "Collision
//! edits"):
//!
//! - a sculpted structure's level collision ([`LiveCollision::structure`],
//!   from `level_rebuild::LevelChange`): the eight collision blocks, the
//!   per-leaf block and the MOPP;
//! - an edited `coll` BSP ([`crate::coll_target::CollSource::live`]): the
//!   eight collision blocks. Its physics slot (box and MOPP) is written by
//!   the save only, so a live body keeps its old shape until the object is
//!   made again.
//!
//! [`crate::GeometrySession::live_collision`] lists them;
//! [`crate::GeometrySession::changes_live`] is the save without them.

use collision_build::coll::stage_blocks;
use collision_build::level::{LEAF_SIZE, Level};
use map::TagId;
use tags::collision::Bsp;

use crate::level_collision::{BlockAt, LevelSource};

/// Which BSP of a tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Site {
    /// A structure's level collision (`sbsp+0x14`, its one element).
    Structure,
    /// A `coll` tag's BSP at region, permutation and BSP index.
    Coll { region: u32, permutation: u32, bsp: u32 },
}

/// One BSP's blocks: the eight collision blocks (count and bytes, in
/// `collision_build::coll::BLOCK_NAMES` order) and, for a structure, the
/// per-leaf block and the MOPP.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LiveBlocks {
    pub bsp: Vec<(u32, Vec<u8>)>,
    pub leaves: Option<(u32, Vec<u8>)>,
    pub mopp: Option<Vec<u8>>,
}

/// A BSP whose collision a geometry edit replaces.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveCollision {
    pub tag: TagId,
    pub site: Site,
    /// The target id the Pending row names (`structure_collision:<tag>:0`
    /// or `coll_bsp:<tag>:<n>`).
    pub id: String,
    /// What the save writes.
    pub blocks: LiveBlocks,
    /// What the file holds, staged again to undo.
    pub file: LiveBlocks,
    /// The file's pairs: the eight blocks, then for a structure the
    /// per-leaf block and the MOPP.
    pub file_pairs: Vec<BlockAt>,
    /// The save also writes the structure's pathfinding again, which the
    /// live swap leaves as the game holds it.
    pub pathfinding: bool,
}

fn bsp_blocks(bsp: &Bsp) -> Vec<(u32, Vec<u8>)> {
    stage_blocks(bsp).into_iter().map(|b| (b.count, b.bytes)).collect()
}

impl LiveCollision {
    /// Structure `src`'s level collision replaced by `new`. `pathfinding`:
    /// the save writes the structure's pathfinding again.
    pub fn structure(src: &LevelSource, new: &Level, pathfinding: bool) -> Self {
        let blocks = LiveBlocks {
            bsp: bsp_blocks(&new.bsp),
            leaves: Some(((new.leaves.len() / LEAF_SIZE) as u32, new.leaves.clone())),
            mopp: Some(new.mopp.clone()),
        };
        let file = LiveBlocks {
            bsp: src.blocks.iter().zip(&src.block_bytes).map(|(b, bytes)| (b.count, bytes.clone())).collect(),
            leaves: Some((src.leaves.count, src.level.leaves.clone())),
            mopp: Some(src.level.mopp.clone()),
        };
        let mut file_pairs = src.blocks.to_vec();
        file_pairs.extend([src.leaves, src.mopp]);
        LiveCollision {
            tag: src.tag,
            site: Site::Structure,
            id: format!("structure_collision:{:08x}:0", src.tag.0),
            blocks,
            file,
            file_pairs,
            pathfinding,
        }
    }

    /// A `coll` BSP at `site` replaced by `new`; `old` is the file's
    /// blocks and their places.
    pub(crate) fn coll(tag: TagId, site: Site, id: String, new: &Bsp, old: (&[BlockAt; 8], &[Vec<u8>; 8])) -> Self {
        LiveCollision {
            tag,
            site,
            id,
            blocks: LiveBlocks {
                bsp: bsp_blocks(new),
                leaves: None,
                mopp: None,
            },
            file: LiveBlocks {
                bsp: old.0.iter().zip(old.1).map(|(b, bytes)| (b.count, bytes.clone())).collect(),
                leaves: None,
                mopp: None,
            },
            file_pairs: old.0.to_vec(),
            pathfinding: false,
        }
    }
}
