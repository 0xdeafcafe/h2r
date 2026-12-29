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
    /// does not stop it being laid out. So it is with the globals of a main
    /// menu whose list of levels the game made longer.
    pub fn new<R: Read + Seek>(map: &mut Map<R>) -> Result<Self, String> {
        let read = |e: &dyn std::fmt::Display| format!("reading the map's tags: {e}");
        let mut relocator = Relocator::new(Schema::builtin(), map).map_err(|e| read(&e))?;
        relocator.memory_mut().add_regions(map.unowned_metadata().map_err(|e| read(&e))?);
        relocator.allow_left_behind(map.tags().iter().filter(|t| matches!(&t.group.0, b"scnr" | b"matg")).map(|t| t.id));
        Ok(Self {
            relocator,
            preserve: BTreeSet::new(),
        })
    }

    /// Keep the old bytes of templates a later builder references by address.
    #[cfg(feature = "game")]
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
