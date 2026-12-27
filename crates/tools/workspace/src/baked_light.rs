//! The light baked for a level of the disc, taken to another colour where it
//! lies in the map's file (`tags::relight`): no light is traced.

use std::collections::BTreeSet;

use map::build::{Block, FixupKind, TagPayload};
use map::{ResourceFile, TagId};
use tags::geometry::{RawSource, TagView};
use tags::relight::{At, Baked};

use crate::build::Cx;
use crate::level_item::elements;
use crate::structures::{DESCRIPTOR, DESCRIPTORS};

/// Of a scenario's BSP descriptor: its lightmap, whether it has a sky of its
/// own, and which.
const LIGHTMAP: usize = 0x18;
const OWN_SKY: usize = 0x3c;
const SKY: usize = 0x40;

fn word(b: &[u8], at: usize) -> Result<u32, String> {
    let bytes = b.get(at..at + 4).ok_or("the level's baked light is cut short")?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

struct Shipped<'a, 'b>(&'a Cx<'b>);

impl RawSource for Shipped<'_, '_> {
    fn read_raw(&mut self, pointer: map::RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        if pointer.file != ResourceFile::Local {
            return Err(tags::Error::Invalid("a level's baked light is in another file"));
        }
        let read = self.0.read_prefix(u64::from(pointer.offset), size as usize);
        read.map_err(|_| tags::Error::Invalid("a level's baked light does not read"))
    }
}

/// What came of [`relight`].
#[derive(Debug, Default, PartialEq)]
pub struct Relit {
    /// BSPs whose light was changed.
    pub changed: usize,
    /// BSPs with a lightmap the build made, which is baked under its own sky.
    pub made: usize,
}

/// Multiplies the light baked for each BSP that stands under the sky `sky` of
/// the scenario's list by `by`.
pub fn relight(cx: &mut Cx<'_>, scenario: &Block, sky: usize, by: [f32; 3]) -> Result<Relit, String> {
    let (mut out, mut done) = (Relit::default(), BTreeSet::new());
    for (i, (bytes, fixups)) in elements(scenario, DESCRIPTORS, DESCRIPTOR as u32)?.into_iter().enumerate() {
        let fail = |e: &dyn std::fmt::Display| format!("the light baked for BSP {i}: {e}");
        let own = (bytes[OWN_SKY] & 1 != 0).then(|| i16::from_le_bytes([bytes[SKY], bytes[SKY + 1]]));
        // One with none of its own has the first.
        if own.map_or(0, |n| usize::try_from(n).unwrap_or(0)) != sky {
            continue;
        }
        let named = fixups.iter().find_map(|f| match f.kind {
            FixupKind::TagRef(id) if f.offset as usize == LIGHTMAP => Some(id),
            FixupKind::TagId(id) if f.offset as usize == LIGHTMAP + 4 => Some(id),
            _ => None,
        });
        let id = named.unwrap_or(TagId(word(&bytes, LIGHTMAP + 4)?));
        match cx.set.tag(id).map(|t| &t.payload) {
            None => continue,
            Some(TagPayload::Built(_)) => {
                out.made += 1;
                continue;
            }
            Some(_) => {}
        }
        let [offset, size, base] = [word(&bytes, 0)?, word(&bytes, 4)?, word(&bytes, 8)?];
        if !done.insert(offset) {
            continue;
        }
        let region = cx.read_prefix(u64::from(offset), size as usize).map_err(|e| fail(&e))?;
        let from = word(&region, 8)?.checked_sub(base).ok_or_else(|| fail(&"it starts before its region"))?;
        let own = region.get(from as usize..).ok_or_else(|| fail(&"it starts past its region"))?;
        let baked = Baked::read(id, &TagView::new(own, base + from), &mut Shipped(cx)).map_err(|e| fail(&e))?;
        if baked.is_empty() {
            continue;
        }
        let patches = baked.times(by).into_iter().map(|(at, bytes)| match at {
            At::Tag(n) => (offset + from + n, bytes),
            At::File(n) => (n, bytes),
        });
        cx.set.bsp_patches.extend(patches);
        out.changed += 1;
    }
    Ok(out)
}
