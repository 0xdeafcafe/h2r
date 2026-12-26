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

    /// Name `group` tag `path`, which the map does not hold and a package's
    /// build adds, so that placements, undo and the level document take it
    /// like any other. Answers its id: the map's own when it does hold the
    /// tag, else one no map uses.
    ///
    /// The map itself cannot be written with a placement of it
    /// ([`Changes::level_refusal`]); a play copy is written without
    /// ([`Self::playable`]).
    pub fn expect_tag(&mut self, group: FourCC, path: &str) -> TagId {
        let held = self.tags.iter().find(|(_, t)| {
            t.group == group && t.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(path))
        });
        if let Some((id, _)) = held {
            return *id;
        }
        // A map's ids count up from its first salt: none has this one.
        let id = (0u32..)
            .map(|n| TagId(0xffff_0000 | n))
            .find(|id| !self.tags.contains_key(id))
            .expect("a map has under 65535 tags");
        self.tags.insert(id, TagInfo { group, name: Some(path.to_owned()) });
        self.expected.insert(id);
        id
    }

    /// Whether `id` is a tag to come ([`Self::expect_tag`]).
    pub fn is_expected(&self, id: TagId) -> bool {
        self.expected.contains(&id)
    }

    /// The placements of tags to come.
    pub fn expected_rows(&self) -> Vec<(BlockKind, usize)> {
        if self.expected.is_empty() {
            return Vec::new();
        }
        self.blocks
            .iter()
            .filter(|b| b.palette.iter().any(|t| self.is_expected(t.id)))
            .flat_map(|b| (0..b.len()).map(|i| (b.def.kind, i)))
            .filter(|&(kind, i)| self.object_tag(kind, i).is_some_and(|t| self.is_expected(t.id)))
            .collect()
    }

    /// Why the map cannot be written: a palette names a tag it does not hold.
    pub(super) fn expected_refusal(&self) -> Option<String> {
        let tag = self.blocks.iter().flat_map(|b| &b.palette).find(|t| self.is_expected(t.id))?;
        let name = self.tags.get(&tag.id)?.name.as_deref()?;
        Some(format!(
            "the level places {}:{name}, a tag its package adds when it builds: save the level to the package, not to a map",
            tags::defs::fourcc_text(tag.group)
        ))
    }

    /// The scenario without its placements of tags to come, which a game
    /// could not make: what a play copy is written from. `None` when it has
    /// none.
    pub fn playable(&self) -> Result<Option<Self>> {
        if self.expected_refusal().is_none() {
            return Ok(None);
        }
        let mut out = self.clone();
        // From the last: a removal puts the last row in the place it empties.
        for (kind, i) in self.expected_rows().into_iter().rev() {
            out.remove(kind, i)?;
        }
        let expected = std::mem::take(&mut out.expected);
        for b in &mut out.blocks {
            while b.palette.last().is_some_and(|t| expected.contains(&t.id)) {
                b.palette.pop();
            }
            // One with an entry after it keeps its place, naming nothing.
            for t in b.palette.iter_mut().filter(|t| expected.contains(&t.id)) {
                t.id = TagId::NULL;
            }
        }
        Ok(Some(out))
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
