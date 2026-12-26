//! Palettes that grow: placing a tag the map holds but no palette lists
//! appends its entry to the block that places its group
//! (docs/tools/scenario-edit/scenario-editor.md, "Palettes").
//!
//! Placements name palette entries by index, so an entry is only ever
//! appended, and only an undo takes one off again. The source's entries
//! are kept as read; an added one is its tag reference in an otherwise
//! zero entry.
use super::*;
use crate::edit::Op;

/// How the open map places a tag through a palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaletteSlot {
    pub kind: BlockKind,
    /// The palette entry's index, as a placement stores it. One past the
    /// last entry when [`Self::add`] is set.
    pub index: i16,
    /// The entry to append first, when no palette lists the tag.
    pub add: Option<TagRef>,
}

impl PaletteSlot {
    /// The operation the placement's command starts with, so that the
    /// entry and the placement are one undo step. `None` when the palette
    /// lists the tag already.
    pub fn op(&self) -> Option<Op> {
        self.add.map(|tag| Op::PaletteAdd {
            block: self.kind,
            tag,
        })
    }
}

impl Block {
    /// How many palette entries the source map had.
    pub fn palette_capacity(&self) -> usize {
        self.palette_rows.len()
    }

    pub(super) fn palette_modified(&self) -> bool {
        self.palette.len() != self.palette_rows.len()
    }

    /// The whole palette as a block to append, when it outgrew the source.
    pub(super) fn palette_grown(&self, scenario: u32) -> Option<TagGrown> {
        let def = self.def.palette.as_ref()?;
        if !self.palette_modified() {
            return None;
        }
        let mut bytes = self.palette_rows.concat();
        for tag in &self.palette[self.palette_rows.len()..] {
            let at = bytes.len();
            bytes.resize(at + def.stride as usize, 0);
            bytes[at..at + 8].copy_from_slice(&tag.encode());
        }
        Some(TagGrown {
            root: scenario + def.offset,
            count: self.palette.len() as u32,
            bytes,
        })
    }
}

impl Scenario {
    /// How a palette places tag `id`: the entry that lists it, or the
    /// entry to add to the palette that takes its group. `None` for a tag
    /// the map does not hold and for one no palette takes.
    pub fn palette_slot(&self, id: TagId) -> Option<PaletteSlot> {
        let info = self.tags.get(&id)?;
        let listed = self.blocks.iter().find_map(|b| {
            let index = b.palette.iter().position(|r| r.id == id)?;
            Some(PaletteSlot {
                kind: b.def.kind,
                index: i16::try_from(index).ok()?,
                add: None,
            })
        });
        listed.or_else(|| {
            let takes = |b: &&Block| {
                b.def
                    .palette
                    .as_ref()
                    .is_some_and(|p| p.groups.contains(&info.group.0))
            };
            let b = self.blocks.iter().find(takes)?;
            Some(PaletteSlot {
                kind: b.def.kind,
                index: i16::try_from(b.palette.len()).ok()?,
                add: Some(TagRef {
                    group: info.group,
                    id,
                }),
            })
        })
    }

    /// Append `tag` to `kind`'s palette and return its index. Refused for
    /// a block with no palette, a tag the map does not hold under that
    /// group, a group the palette does not take, a tag it lists already
    /// and an index past what a placement can store.
    pub(crate) fn add_palette(&mut self, kind: BlockKind, tag: TagRef) -> Result<usize> {
        let def = layout::block(kind)
            .palette
            .as_ref()
            .ok_or_else(|| Error::Declined(format!("{} has no palette", kind.name())))?;
        let info = self
            .tags
            .get(&tag.id)
            .ok_or(Error::Value("tag", "tag is not in this map"))?;
        if info.group != tag.group {
            return Err(Error::Value("tag", "group does not match the tag"));
        }
        if !def.groups.contains(&tag.group.0) {
            return Err(Error::Value(
                "tag",
                "the palette does not take this kind of tag",
            ));
        }
        let palette = &mut self.block_mut(kind).palette;
        if palette.iter().any(|r| r.id == tag.id) {
            return Err(Error::Value("tag", "the palette lists it already"));
        }
        if i16::try_from(palette.len()).is_err() {
            return Err(Error::Refused(
                "the palette is full: a placement's index is 16 bits",
            ));
        }
        palette.push(tag);
        Ok(palette.len() - 1)
    }

    /// Undo [`Self::add_palette`]: drop the last entry, which must be `tag`.
    pub(crate) fn unadd_palette(&mut self, kind: BlockKind, tag: TagRef) -> Result<()> {
        let block = self.block_mut(kind);
        if !block.palette_modified() || block.palette.last() != Some(&tag) {
            return Err(Error::Invalid("the added palette entry is no longer last"));
        }
        block.palette.pop();
        Ok(())
    }
}
