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

/// Where an element of `kind` names a tag itself.
pub(super) fn tag_fields(kind: BlockKind) -> impl Iterator<Item = usize> {
    let fields = layout::block(kind).fields.iter();
    fields.filter(|f| f.ty == FieldType::TagRef).map(|f| f.offset as usize)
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
    /// ([`Changes::level_refusal`]); a play copy holds the tag when
    /// [`Self::set_play_tags`] says what builds it, and is else written
    /// without ([`Self::playable`]).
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

    /// [`Self::expect_tag`] under the id `id`, which a tag document opened
    /// before the level has for it already. Answers whether it has that id.
    pub fn expect_tag_as(&mut self, id: TagId, group: FourCC, path: &str) -> bool {
        let same = |t: &TagInfo| t.group == group && t.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(path));
        if let Some((held, _)) = self.tags.iter().find(|(_, t)| same(t)) {
            return *held == id;
        }
        if self.tags.contains_key(&id) {
            return false;
        }
        self.tags.insert(id, TagInfo { group, name: Some(path.to_owned()) });
        self.expected.insert(id);
        true
    }

    /// Whether `id` is a tag to come ([`Self::expect_tag`]).
    pub fn is_expected(&self, id: TagId) -> bool {
        self.expected.contains(&id)
    }

    /// Every tag an element names: its palette entry, or its own item
    /// references (the netgame equipment's one, the starting equipment's
    /// several).
    pub fn placed_tags(&self, kind: BlockKind, index: usize) -> Vec<TagRef> {
        if self.block(kind).def.role(Role::PaletteIndex).is_some() {
            return self.object_tag(kind, index).into_iter().collect();
        }
        let Some(entry) = self.block(kind).entries.get(index) else { return Vec::new() };
        let held = tag_fields(kind).map(|at| TagRef::decode(&entry[at..at + 8]));
        held.filter(|t| !t.is_none()).collect()
    }

    /// The placements of tags to come.
    pub fn expected_rows(&self) -> Vec<(BlockKind, usize)> {
        if self.expected.is_empty() {
            return Vec::new();
        }
        self.blocks
            .iter()
            .filter(|b| b.def.palette.is_none() || b.palette.iter().any(|t| self.is_expected(t.id)))
            .flat_map(|b| (0..b.len()).map(|i| (b.def.kind, i)))
            .filter(|&(kind, i)| self.placed_tags(kind, i).iter().any(|t| self.is_expected(t.id)))
            .collect()
    }

    /// The palette of `kind` as a level document lists it. An added entry
    /// of a tag to come that no element places (its copy was taken back) is
    /// no tag a build would add: at the end it is left out, and one with an
    /// entry after it keeps its place as another of the list.
    pub(super) fn listed_palette(&self, kind: BlockKind) -> Vec<TagRef> {
        let block = self.block(kind);
        let mut out = block.palette.clone();
        let from = block.palette_capacity();
        if !out[from..].iter().any(|t| self.is_expected(t.id)) {
            return out;
        }
        let placed: std::collections::HashSet<TagId> =
            (0..block.len()).filter_map(|i| self.object_tag(kind, i)).map(|t| t.id).collect();
        let spare = |t: &TagRef| self.is_expected(t.id) && !placed.contains(&t.id);
        while out.len() > from && out.last().is_some_and(spare) {
            out.pop();
        }
        if let Some(other) = out.iter().find(|t| !spare(t) && !t.is_none()).copied() {
            for t in out[from..].iter_mut().filter(|t| spare(t)) {
                *t = other;
            }
        }
        out
    }

    /// Why the map cannot be written: a palette or a placement names a tag
    /// it does not hold.
    pub(super) fn expected_refusal(&self) -> Option<String> {
        if self.expected.is_empty() {
            return None;
        }
        let listed = self.blocks.iter().flat_map(|b| &b.palette).copied().find(|t| self.is_expected(t.id));
        let named = || {
            let rows = self.expected_rows().into_iter().flat_map(|(kind, i)| self.placed_tags(kind, i));
            rows.into_iter().find(|t| self.is_expected(t.id))
        };
        let tag = listed.or_else(named)?;
        let name = self.tags.get(&tag.id)?.name.as_deref()?;
        Some(format!(
            "the level places {}:{name}, a tag its package adds when it builds: save the level to the package, not to a map",
            tags::defs::fourcc_text(tag.group)
        ))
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
