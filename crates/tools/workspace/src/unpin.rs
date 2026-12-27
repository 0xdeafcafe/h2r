//! [`MapUnpin`]: lays out the tags a decomposed map keeps pinned, so an
//! item can change them (the way `ui_kit::retail_edits` lays out a screen).
use std::collections::{BTreeSet, HashSet};
use std::io::{Read, Seek};

use map::build::{Block, TagPayload, TagSet};
use map::{Map, TagId};
use tags::schema::{Relocator, Schema};

use crate::build::Unpin;

/// The base map's relocator.
pub struct MapUnpin {
    relocator: Relocator<'static>,
    preserve: BTreeSet<TagId>,
}

impl MapUnpin {
    /// Read `map`'s metadata once. `map` is the file `TagSet::from_map`
    /// decomposed. It may be one the scenario editor saved or wrote to
    /// play: the lists that outgrew the scenario are read from past the
    /// tags (`MapEditor::append_metadata`), and what they left behind in it
    /// does not stop it being laid out.
    pub fn new<R: Read + Seek>(map: &mut Map<R>) -> Result<Self, String> {
        let read = |e: &dyn std::fmt::Display| format!("reading the map's tags: {e}");
        let mut relocator = Relocator::new(Schema::builtin(), map).map_err(|e| read(&e))?;
        relocator.memory_mut().add_regions(unowned(map).map_err(|e| read(&e))?);
        relocator.allow_left_behind(map.tags().iter().filter(|t| t.group.0 == *b"scnr").map(|t| t.id));
        Ok(Self {
            relocator,
            preserve: BTreeSet::new(),
        })
    }

    /// Keep the old bytes of templates a later builder references by address.
    pub(crate) fn preserving(mut self, preserve: BTreeSet<TagId>) -> Self {
        self.preserve = preserve;
        self
    }

    fn checked_tree(&self, id: TagId, own_arrays: bool) -> Result<Block, String> {
        if let Err(d) = self.relocator.check(id) {
            return Err(format!(
                "the tag schema cannot lay the tag out anew: {} (block path {:x?}, offset {:#x}, value {:#x})",
                d.refusal, d.path, d.offset, d.value
            ));
        }
        let tree = if own_arrays {
            self.relocator.to_built(id)
        } else {
            self.relocator.to_built_among(id, &HashSet::from([id]))
        };
        tree.map_err(|r| format!("the tag schema cannot lay the tag out anew: {r}"))
    }
}

/// What `map`'s metadata holds between and after its tags, by address, but
/// for the gaps that align a tag. An edit's list starts on 16 bytes.
fn unowned<R: Read + Seek>(map: &mut Map<R>) -> map::Result<Vec<(u32, Vec<u8>)>> {
    let Some(space) = map.metadata_space() else { return Ok(Vec::new()) };
    let mut owned: Vec<(u32, u32)> = map
        .tags()
        .iter()
        .filter_map(|t| t.location.filter(|l| l.space == space))
        .map(|l| (l.address, l.address.saturating_add(l.size)))
        .collect();
    owned.sort_unstable();
    let end = space.virtual_base.saturating_add(space.size);
    let mut out = Vec::new();
    let mut at = space.virtual_base;
    for (from, to) in owned.into_iter().chain([(end, end)]) {
        if from.saturating_sub(at) >= 16 {
            let offset = map.file_offset(at, from - at)?;
            out.push((at, map.read_file_range(offset, u64::from(from - at))?));
        }
        at = at.max(to);
    }
    Ok(out)
}

impl Unpin for MapUnpin {
    fn tree(&self, id: TagId) -> Result<Block, String> {
        self.checked_tree(id, false)
    }

    fn owned_tree(&self, id: TagId) -> Result<Block, String> {
        self.checked_tree(id, true)
    }

    fn relocate(&self, set: &mut TagSet, id: TagId) -> Result<(), String> {
        let tree = self.tree(id)?;
        let old = match set.tag(id).map(|t| &t.payload) {
            Some(TagPayload::Pinned { address, bytes }) => (*address, bytes.clone()),
            _ => return Err("the tag is not where the map had it".into()),
        };
        let others = self.relocator.pointed_into(id);
        // Also points the tags that share its bytes (index size 0) at it.
        self.relocator
            .relocate(set, &[id], false)
            .map_err(|e| format!("laying the tag out anew: {e}"))?;
        if !others.is_empty() || self.preserve.contains(&id) {
            // Another tag's array is in its old bytes: they stay where they
            // are, owned by no tag, so that pointer still reads them.
            set.pinned
                .as_mut()
                .ok_or("a decomposed map has its image")?
                .unowned
                .push(old);
        }
        set.tag_mut(id).ok_or("the tag left the set")?.payload = TagPayload::Built(tree);
        Ok(())
    }
}
