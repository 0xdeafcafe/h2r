//! Recoloured pictures as writes to a copy of the level: for those the
//! World's picture cannot be painted with, that only things standing in
//! the level wear (docs/apps/studio/level-view.md, "Edits").
//!
//! Every size of a picture is recoloured in the format it has. Pixels in
//! the level's own file change where they are. Those of a file the levels
//! share go into the copy, which then names them.

use ::workspace::stored_colours;
use bitmap_edit::Recolour;
use map::{ResourceFile, TagId};
use scenario_edit::{GeometryChanges, MapSource, RawAppend, RawPatch, scene};
use tags::bitmap_grow::IMAGE_LEN;
use tags::rebuild::BITMAP_RAW_ALIGN;
use tags::{DecodedTag, TagData};

/// Where a picture's record names its pixels, one word a size.
const LOD_POINTERS: u32 = 0x1c;

/// What a copy of `source` with the pictures of `worn` has other than it.
pub(crate) fn changes(source: &MapSource, worn: &[(TagId, Recolour)]) -> Result<GeometryChanges, String> {
    let mut out = GeometryChanges::default();
    if worn.is_empty() {
        return Ok(out);
    }
    let mut map = source.open().map_err(|e| e.to_string())?;
    let mut files = scene::resource_files(source);
    // Two pictures may name the same pixels: the first to have them wins.
    let mut taken = std::collections::HashSet::new();
    for (tag, how) in worn {
        let decoded = DecodedTag::read(&mut map, *tag).map_err(|e| e.to_string())?;
        let TagData::Bitmap(b) = decoded.data else { continue };
        for (n, image) in b.images.iter().enumerate() {
            for (lod, range) in image.lods.iter().enumerate() {
                let Some(range) = range else { continue };
                let local = range.pointer.file == ResourceFile::Local;
                if local && !taken.insert(range.pointer.offset) {
                    continue;
                }
                let mut bytes = files.read(range.pointer.file, range.pointer.offset, range.size).map_err(|e| e.to_string())?;
                stored_colours::recolour(image.format, &mut bytes, how)?;
                if local {
                    out.raw_patches.push(RawPatch { block: range.pointer, block_size: range.size, offset: 0, bytes });
                } else {
                    out.raw_appends.push(RawAppend {
                        bytes,
                        align: BITMAP_RAW_ALIGN,
                        pointer_space: None,
                        pointer_address: b.header.images.address + (IMAGE_LEN * n) as u32 + LOD_POINTERS + 4 * lod as u32,
                    });
                }
            }
        }
    }
    Ok(out)
}
