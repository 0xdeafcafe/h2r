//! The tags to come a play copy holds: what builds them, for the writer of
//! the copy to add with the placements that name them
//! (docs/tools/scenario-edit/scenario-editor.md, "Palettes").
use super::*;
use crate::MapSource;
use content::level_doc::LevelDoc;
use map::build::{Block, new_tag_id};

/// Builds [`PlayTags::tags`] on the source a copy is written from, in order.
pub type BuildTags = dyn Fn(&MapSource) -> std::result::Result<Vec<Block>, String> + Send + Sync;

/// The tags a play copy adds to its map. The copy's writer builds them, on
/// its own thread, since only a package's build knows how.
#[derive(Clone)]
pub struct PlayTags {
    /// Each tag's group and path, in the order they are added. One the level
    /// does not place itself is there for another that names it (a light's
    /// beam).
    pub tags: Vec<(FourCC, String)>,
    /// Stands for all they are built from: two with one key are the same.
    pub key: [u8; 32],
    pub build: std::sync::Arc<BuildTags>,
}

impl PartialEq for PlayTags {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && self.tags == other.tags
    }
}

impl Eq for PlayTags {}

impl std::fmt::Debug for PlayTags {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("PlayTags").field(&self.tags).finish()
    }
}

impl Scenario {
    /// Give the tags to come that a play copy holds, or none. It is no edit:
    /// a map that is kept is refused with or without
    /// ([`Changes::level_refusal`]).
    pub fn set_play_tags(&mut self, tags: Option<PlayTags>) {
        self.play_tags = tags;
    }

    pub fn play_tags(&self) -> Option<&PlayTags> {
        self.play_tags.as_ref()
    }

    /// The id each tag to come of [`Self::play_tags`] has in the copy: the
    /// map's next index slots, in turn.
    fn play_ids(&self) -> Result<std::collections::BTreeMap<TagId, TagId>> {
        let mut out = std::collections::BTreeMap::new();
        for (n, (group, path)) in self.play_tags.iter().flat_map(|t| &t.tags).enumerate() {
            let expected = self.expected.iter().find(|id| {
                self.tags.get(id).is_some_and(|t| {
                    t.group == *group && t.name.as_deref().is_some_and(|name| name.eq_ignore_ascii_case(path))
                })
            });
            if let Some(id) = expected {
                out.insert(*id, new_tag_id(self.index_slots as usize + n)?);
            }
        }
        Ok(out)
    }

    /// The placements a play copy is written without: of tags to come that
    /// [`Self::play_tags`] does not build.
    pub fn left_out_of_play(&self) -> Vec<(BlockKind, usize)> {
        let built = self.play_ids().unwrap_or_default();
        let left = |&(kind, i): &(BlockKind, usize)| {
            let to_come = |t: &TagRef| self.is_expected(t.id) && !built.contains_key(&t.id);
            self.placed_tags(kind, i).iter().any(to_come)
        };
        self.expected_rows().into_iter().filter(left).collect()
    }

    /// The level document that puts placements the copy was written without
    /// back into it, each in its own place in its block, for a build over
    /// the copy that adds their tags. `copy` is the scenario as the copy
    /// has it, and `built` names the tags to come that build adds; a
    /// placement of any other stays out. `None` when there is none to put
    /// back.
    pub fn left_out_doc(&self, copy: &mut Self, map: &str, built: &dyn Fn(TagId) -> bool) -> Result<Option<LevelDoc>> {
        let mut without = self.clone();
        let mut gone = Vec::new();
        // As [`Self::playable`] took them out: from the last.
        for (kind, i) in self.left_out_of_play().into_iter().rev() {
            gone.push((self.placed_tags(kind, i), without.remove(kind, i)?));
        }
        let mut back = false;
        for (tags, mut row) in gone.into_iter().rev() {
            if tags.iter().any(|t| self.is_expected(t.id) && !built(t.id)) {
                continue;
            }
            // The copy's own id of a tag, by its path.
            let mut there = |tag: TagRef| -> Result<TagRef> {
                let name = self.tags.get(&tag.id).and_then(|t| t.name.as_deref());
                let name = name.ok_or(Error::Value("tag", "a tag to come has a path"))?;
                Ok(TagRef { group: tag.group, id: copy.expect_tag(tag.group, name) })
            };
            if let Some(field) = layout::block(row.kind).role(Role::PaletteIndex) {
                let tag = there(*tags.first().ok_or(Error::Value("tag", "the placement names no tag"))?)?;
                let listed = copy.block(row.kind).palette.iter().position(|t| t.id == tag.id);
                let index = match listed {
                    Some(index) => index,
                    None => copy.add_palette(row.kind, tag)?,
                };
                let index = i16::try_from(index).map_err(|_| Error::Value("tag", "the palette is full"))?;
                let at = field.offset as usize;
                row.entry[at..at + 2].copy_from_slice(&index.to_le_bytes());
            } else {
                for at in palette::tag_fields(row.kind) {
                    let tag = TagRef::decode(&row.entry[at..at + 8]);
                    if self.is_expected(tag.id) {
                        row.entry[at..at + 8].copy_from_slice(&there(tag)?.encode());
                    }
                }
            }
            row.id = PlacementId::Added(next_layout_rev());
            row.index = row.index.min(copy.block(row.kind).len());
            copy.unremove(&row)?;
            back = true;
        }
        if back { copy.level_doc(map) } else { Ok(None) }
    }

    /// The scenario a play copy is written from: each tag to come that
    /// [`Self::play_tags`] builds has the id it gets in the copy, and the
    /// placements of the others, which a game could not make, are out.
    /// `None` when it places no tag to come.
    pub fn playable(&self) -> Result<Option<Self>> {
        if self.expected_refusal().is_none() {
            return Ok(None);
        }
        let built = self.play_ids()?;
        let mut out = self.clone();
        // From the last: a removal puts the last row in the place it empties.
        for (kind, i) in self.left_out_of_play().into_iter().rev() {
            out.remove(kind, i)?;
        }
        let expected = std::mem::take(&mut out.expected);
        let mut used = false;
        for b in &mut out.blocks {
            for t in &mut b.palette {
                if let Some(id) = built.get(&t.id) {
                    t.id = *id;
                    used = true;
                }
            }
            while b.palette.last().is_some_and(|t| expected.contains(&t.id)) {
                b.palette.pop();
            }
            // A row that names its tags itself: those left have all theirs
            // built.
            let kind = b.def.kind;
            for entry in b.entries.iter_mut().filter(|_| b.def.palette.is_none()) {
                for at in palette::tag_fields(kind) {
                    let tag = TagRef::decode(&entry[at..at + 8]);
                    if let Some(id) = built.get(&tag.id) {
                        entry[at..at + 8].copy_from_slice(&TagRef { id: *id, ..tag }.encode());
                        used = true;
                    }
                }
            }
            // One with an entry after it keeps its place, naming nothing.
            for t in b.palette.iter_mut().filter(|t| expected.contains(&t.id)) {
                t.id = TagId::NULL;
            }
        }
        for (old, new) in built {
            if let Some(info) = out.tags.remove(&old) {
                out.tags.insert(new, info);
            }
        }
        if !used {
            out.play_tags = None;
        }
        Ok(Some(out))
    }
}
