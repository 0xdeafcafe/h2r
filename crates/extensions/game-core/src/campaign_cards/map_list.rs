//! The multiplayer map list in mainmenu, grown
//! (docs/extensions/game/map-select.md, "The slot list").
//!
//! Retail's list (globals `+0x178`, element 0, block at `+0x10`) holds 50
//! `0xc64`-byte slots: 12 maps and 38 free ones, each with a picture of its
//! own that a content package's record is copied into
//! (docs/formats/content/map-pack-playing.md, 8.1). [`grow`] adds free slots
//! to the end, each a copy of a free slot of retail's with a picture of its
//! own (a new `bitm` shaped like the template, as the cards are), so every
//! imported level and mod can take one. The block moves: the new array is
//! written past the map's metadata and the globals' header points at it
//! (`PinnedImage::grown`); retail's slots keep their bytes in the new
//! array. The guest's side of the list is count-driven (`0x19c5f0`'s lookup,
//! `0x19c580`'s lowest id, the content scan's `0x19be00`) except the two
//! places that hold 50 (`list_slots`: the array's capacity and the
//! array build's buffers).

use std::io::Cursor;

use anyhow::{Context, Result, bail};
use content::map_list::SLOT_LEN;
use map::build::{GrownTag, TagPayload, TagSet};
use map::Map;
use tags::rgba_bitmap::{self, Template};

/// `matg +0x178`: the UI level data, one element of `0x18` bytes.
const MATG_LEVELS: usize = 0x178;
const LEVEL_DATA_LEN: usize = 0x18;
/// The element's multiplayer block: count, then address.
const LEVEL_DATA_MP: usize = 0x10;
/// A slot's picture: the tag reference's datum.
const SLOT_PICTURE: usize = 0x8;
/// The name of the picture of slot `n`, `{PICTURE}{n:03}`.
pub const PICTURE: &str = "ui\\code_global_bitmaps\\map_slot";

fn word(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// `len` bytes at `address` in the set's pinned metadata: a pinned tag's
/// bytes or a region an edit wrote.
fn pinned(set: &TagSet, address: u32, len: usize) -> Option<&[u8]> {
    let tags = set.slots.iter().filter_map(|s| match &s.tag.as_ref()?.payload {
        TagPayload::Pinned { address, bytes } => Some((*address, bytes.as_slice())),
        _ => None,
    });
    let regions = set
        .pinned
        .iter()
        .flat_map(|p| p.unowned.iter().map(|(a, b)| (*a, b.as_slice())));
    tags.chain(regions).find_map(|(base, bytes)| {
        let i = address.checked_sub(base)? as usize;
        bytes.get(i..i.checked_add(len)?)
    })
}

/// Writes `value` at `address` in the set's pinned metadata.
fn put(set: &mut TagSet, address: u32, value: u32) -> Result<()> {
    let tags = set.slots.iter_mut().filter_map(|s| match &mut s.tag.as_mut()?.payload {
        TagPayload::Pinned { address, bytes } => Some((*address, bytes.as_mut_slice())),
        _ => None,
    });
    let regions = set
        .pinned
        .iter_mut()
        .flat_map(|p| p.unowned.iter_mut().map(|(a, b)| (*a, b.as_mut_slice())));
    for (base, bytes) in tags.chain(regions) {
        if let Some(i) = address.checked_sub(base).map(|i| i as usize)
            && let Some(dst) = bytes.get_mut(i..i + 4)
        {
            dst.copy_from_slice(&value.to_le_bytes());
            return Ok(());
        }
    }
    bail!("{address:#x} is outside the map's pinned metadata")
}

/// Grows the set's multiplayer list to `total` slots, each new one free
/// with a picture of its own shaped like `template` (`width` x `height`,
/// blank). Returns the list's length: `total`, or what it is when that is
/// as long already. The set is a decomposed map
/// (`TagSet::from_map`) whose index has room for the pictures.
pub fn grow(
    set: &mut TagSet,
    template: &Template,
    width: u16,
    height: u16,
    total: usize,
) -> Result<usize> {
    let globals = set.globals;
    let (element, count, base) = {
        let Some(TagPayload::Pinned { bytes, .. }) = set.tag(globals).map(|t| &t.payload) else {
            bail!("the globals are not pinned");
        };
        let n = word(bytes, MATG_LEVELS).context("short globals")?;
        let at = word(bytes, MATG_LEVELS + 4).context("short globals")?;
        if n == 0 {
            bail!("the globals have no UI level data");
        }
        let el = pinned(set, at, LEVEL_DATA_LEN).context("the UI level data is outside the map")?;
        (
            at,
            word(el, LEVEL_DATA_MP).context("short element")? as usize,
            word(el, LEVEL_DATA_MP + 4).context("short element")?,
        )
    };
    if count >= total {
        return Ok(count);
    }
    let old = pinned(set, base, count * SLOT_LEN)
        .context("the multiplayer slots are outside the map")?
        .to_vec();
    let free = old
        .chunks_exact(SLOT_LEN)
        .find(|s| s[..4] == [0xff; 4])
        .context("the list has no free slot to copy")?
        .to_vec();
    let mut slots = old;
    slots.reserve((total - count) * SLOT_LEN);
    let blank = vec![0u8; usize::from(width) * usize::from(height) * 4];
    for i in count..total {
        let id = rgba_bitmap::install(set, template, &format!("{PICTURE}{i:03}"), width, height, &blank)
            .with_context(|| format!("the picture of slot {i}"))?;
        let at = slots.len();
        slots.extend_from_slice(&free);
        slots[at + SLOT_PICTURE..at + SLOT_PICTURE + 4].copy_from_slice(&id.0.to_le_bytes());
    }
    // The new array past the metadata, the globals recorded as grown
    // (the same as the Halo 1 skies' and damage matrix's: `PinnedImage::grown`).
    let image = set.pinned.as_ref().context("a decomposed map has its image")?;
    let offset = image
        .metadata_size
        .checked_next_multiple_of(16)
        .context("metadata size overflow")?;
    let address = image
        .metadata_base
        .checked_add(offset)
        .context("metadata address overflow")?;
    let len = u32::try_from(slots.len()).context("the list is over 4 GiB")?;
    put(set, element + LEVEL_DATA_MP as u32, total as u32)?;
    put(set, element + LEVEL_DATA_MP as u32 + 4, address)?;
    let image = set.pinned.as_mut().expect("read above");
    image.metadata_size = offset + len;
    image.unowned.push((address, slots));
    image.grown.push(GrownTag {
        tag: globals,
        region: address,
        replaced: vec![(base, (count * SLOT_LEN) as u32)],
    });
    Ok(total)
}

/// The multiplayer block's count and address in `m`'s globals.
fn block<R: std::io::Read + std::io::Seek>(m: &mut Map<R>) -> Option<(usize, u32)> {
    let globals = m.globals()?.id;
    let matg = m.read_tag_bytes(globals).ok()?;
    let (n, at) = (word(&matg, MATG_LEVELS)?, word(&matg, MATG_LEVELS + 4)?);
    if n == 0 {
        return None;
    }
    let off = m.file_offset(at, LEVEL_DATA_LEN as u32).ok()?;
    let el = m.read_file_range(off, LEVEL_DATA_LEN as u64).ok()?;
    Some((word(&el, LEVEL_DATA_MP)? as usize, word(&el, LEVEL_DATA_MP + 4)?))
}

/// How many slots `mainmenu`'s multiplayer list has.
pub fn slot_count(mainmenu: &[u8]) -> Option<usize> {
    let mut m = Map::from_reader(Cursor::new(mainmenu)).ok()?;
    block(&mut m).map(|(n, _)| n)
}

/// `mainmenu`'s multiplayer slots, `0xc64` bytes each.
pub fn read_slots(mainmenu: &[u8]) -> Option<Vec<Vec<u8>>> {
    let mut m = Map::from_reader(Cursor::new(mainmenu)).ok()?;
    let (n, at) = block(&mut m)?;
    let size = n.checked_mul(SLOT_LEN)?;
    let off = m.file_offset(at, u32::try_from(size).ok()?).ok()?;
    let all = m.read_file_range(off, size as u64).ok()?;
    Some(all.chunks_exact(SLOT_LEN).map(<[u8]>::to_vec).collect())
}
