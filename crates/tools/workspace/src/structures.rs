//! A map's structure BSPs as a build finds them, for the items that write
//! over parts of them (the plants, fog and level items). A decomposed map's
//! BSPs stay where they are in its file; a build lays out its own.
use map::TagId;
use map::build::{Block, BspArray, FixupKind, TagPayload};
use tags::decal_rows::first_moved;
use tags::decorators::CACHE_BLOCK;
use tags::geometry::TagView;

use crate::build::Cx;

/// `scnr`: the BSP descriptors.
pub const DESCRIPTORS: u32 = 0x210;
pub const DESCRIPTOR: usize = 0x44;
/// A descriptor's reference to its BSP.
pub const STRUCTURE: usize = 0x10;
/// `sbsp`: its weather palette and its weather polyhedra.
pub const WEATHER: [usize; 2] = [0x84, 0x8c];
/// `sbsp`: the planes its planar fogs end at.
pub const FOG_PLANES: usize = 0x64;

/// Where a BSP is.
#[derive(Clone)]
enum Home {
    /// In the file of a decomposed map: its root's offset, and how many
    /// bytes from there are its own.
    File(u32, usize),
    /// Laid out by this build.
    Built(Block),
}

/// One BSP the scenario lists.
#[derive(Clone)]
pub struct Structure {
    pub id: TagId,
    home: Home,
    /// Its bytes from its root, with what an earlier build put in the
    /// ordinary metadata for it.
    bytes: Vec<u8>,
    base: u32,
}

/// Every BSP the scenario lists.
pub fn structures(cx: &Cx<'_>, scenario: &Block) -> Result<Vec<Structure>, String> {
    let list = scenario.fixups.iter().find(|f| f.offset == DESCRIPTORS);
    let Some(FixupKind::Block { count, child }) = list.map(|f| &f.kind) else {
        return Err("the map has no structure".into());
    };
    (0..*count as usize)
        .map(|i| {
            let from = i * DESCRIPTOR;
            let named = child.tag_at((from + STRUCTURE) as u32).or_else(|| {
                child.fixups.iter().find_map(|f| match f.kind {
                    FixupKind::TagId(id) if f.offset as usize == from + STRUCTURE + 4 => Some(id),
                    _ => None,
                })
            });
            let is_bsp = |id: &TagId| cx.set.tag(*id).is_some_and(|t| t.group.0 == *b"sbsp");
            let id = named.filter(is_bsp).ok_or("a structure of the map has no tag")?;
            let words = child.bytes.get(from..from + 12).ok_or("the map's list of structures is cut short")?;
            Structure::read(cx, id, words).map_err(|e| format!("structure {i}: {e}"))
        })
        .collect()
}

impl Structure {
    fn read(cx: &Cx<'_>, id: TagId, descriptor: &[u8]) -> Result<Self, String> {
        let (home, bytes, base) = match cx.set.tag(id).map(|t| &t.payload) {
            Some(TagPayload::Built(block)) => {
                let mut bytes = Vec::new();
                flatten(block, &mut bytes);
                (Home::Built(block.clone()), bytes, FLAT)
            }
            _ => {
                let [offset, size, region] = [0, 4, 8].map(|at| word(descriptor, at));
                let (offset, size, region) = (offset?, size?, region?);
                let bytes = cx.read_prefix(u64::from(offset), size as usize)?;
                let base = word(&bytes, 4)?;
                let head = base.checked_sub(region).ok_or("the structure starts before its region")?;
                let own = bytes.get(head as usize..).ok_or("the structure starts past its region")?;
                (Home::File(offset + head, own.len()), with_metadata(cx, own, base)?, base)
            }
        };
        Ok(Self { id, home, bytes, base })
    }

    pub fn is_built(&self) -> bool {
        matches!(self.home, Home::Built(_))
    }

    pub fn view(&self) -> TagView<'_> {
        TagView::new(&self.bytes, self.base)
    }

    /// Put `array` in place of the one at `field` of the root.
    pub fn put_array(&mut self, cx: &mut Cx<'_>, field: usize, count: u32, array: Block) -> Result<(), String> {
        match &mut self.home {
            Home::File(root, _) => cx.set.bsp_arrays.push(BspArray {
                pair: *root + field as u32,
                count,
                array,
            }),
            Home::Built(block) => {
                block.fixups.retain(|f| f.offset != field as u32);
                block.bytes[field..field + 8].fill(0);
                if count > 0 {
                    block.block(field as u32, count, array);
                }
                self.keep(cx)?;
            }
        }
        Ok(())
    }

    /// Write `bytes` at `at` of the element bytes of the array at `field`
    /// of the root, where it is.
    pub fn patch(&mut self, cx: &mut Cx<'_>, field: usize, at: usize, bytes: &[u8]) -> Result<(), String> {
        const LOST: &str = "a structure's array is not where it was";
        match &mut self.home {
            Home::File(root, own) => {
                let array = word(&self.bytes, field + 4)?;
                let from = array.checked_sub(self.base).ok_or(LOST)? as usize + at;
                if from + bytes.len() > *own {
                    return Err(LOST.into());
                }
                cx.set.bsp_patches.push((*root + from as u32, bytes.to_vec()));
            }
            Home::Built(block) => {
                let child = block.fixups.iter_mut().find_map(|f| match &mut f.kind {
                    FixupKind::Block { child, .. } if f.offset as usize == field => Some(child),
                    _ => None,
                });
                let child = child.ok_or(LOST)?;
                // Written over, it is no longer the bytes another shares.
                child.share = None;
                child.bytes.get_mut(at..at + bytes.len()).ok_or(LOST)?.copy_from_slice(bytes);
                self.keep(cx)?;
            }
        }
        Ok(())
    }

    fn keep(&self, cx: &mut Cx<'_>) -> Result<(), String> {
        if let Home::Built(block) = &self.home {
            let entry = cx.set.tag_mut(self.id).ok_or("a structure left the map")?;
            entry.payload = TagPayload::Built(block.clone());
        }
        Ok(())
    }
}

fn word(b: &[u8], at: usize) -> Result<u32, String> {
    let bytes = b.get(at..at + 4).ok_or("the structure is cut short")?;
    Ok(u32::from_le_bytes(bytes.try_into().expect("four bytes")))
}

/// Where a built BSP's bytes are read as if they were.
const FLAT: u32 = 0x8000_0000;

/// A tree's bytes, its arrays after it. What is no array is left as it is.
fn flatten(block: &Block, out: &mut Vec<u8>) -> u32 {
    out.resize(out.len().next_multiple_of(4), 0);
    let at = out.len();
    out.extend(&block.bytes);
    for f in &block.fixups {
        if let FixupKind::Block { count, child } = &f.kind {
            let child = flatten(child, out);
            let field = at + f.offset as usize;
            out[field..field + 4].copy_from_slice(&count.to_le_bytes());
            out[field + 4..field + 8].copy_from_slice(&child.to_le_bytes());
        }
    }
    FLAT + at as u32
}

/// `own`, a BSP's bytes from `base`, and after them what an earlier build
/// put in the ordinary metadata for it: only when one of the arrays the
/// items read is there.
fn with_metadata(cx: &Cx<'_>, own: &[u8], base: u32) -> Result<Vec<u8>, String> {
    let mut out = own.to_vec();
    let end = u64::from(base) + own.len() as u64;
    let past = |field: usize| -> Result<bool, String> {
        Ok(word(own, field)? > 0 && u64::from(word(own, field + 4)?) >= end)
    };
    let past = past(CACHE_BLOCK)? || past(FOG_PLANES)? || past(WEATHER[0])? || past(WEATHER[1])? || first_moved(own, base).is_some();
    let pin = cx.set.pinned.as_ref().filter(|_| past);
    for (at, bytes) in pin.iter().flat_map(|p| &p.unowned) {
        let Some(from) = at.checked_sub(base).map(|n| n as usize).filter(|n| *n >= own.len()) else {
            continue;
        };
        out.resize(out.len().max(from + bytes.len()), 0);
        out[from..from + bytes.len()].copy_from_slice(bytes);
    }
    Ok(out)
}
