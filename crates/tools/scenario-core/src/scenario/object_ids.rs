//! The IDs new object placements get. The engine matches a placement's ID
//! (`+0x28`) by value (`0x000bf760`), so every row of one command takes its
//! own (docs/tools/scenario-edit/scenario-editor.md, "What refers to
//! entries by index").
use std::collections::HashSet;

use super::*;

/// Where an object placement holds its ID.
const ID: std::ops::Range<usize> = 0x28..0x2c;

/// The IDs a scenario's placements have, and the ones given out since.
#[derive(Clone, Debug)]
pub struct ObjectIds {
    used: HashSet<u32>,
    next: u32,
}

impl ObjectIds {
    /// Give `entry`, a whole placement row, the lowest ID nothing has.
    pub fn give(&mut self, entry: &mut [u8]) -> Result<()> {
        let id = (self.next..=i32::MAX as u32)
            .find(|id| !self.used.contains(id))
            .ok_or(Error::Invalid("no free scenario object ID"))?;
        entry
            .get_mut(ID)
            .ok_or(Error::Invalid("the entry has no object ID"))?
            .copy_from_slice(&id.to_le_bytes());
        self.used.insert(id);
        self.next = id + 1;
        Ok(())
    }
}

impl Scenario {
    /// The object IDs in use. Ask once for a command that adds several
    /// rows, and [`ObjectIds::give`] each its own.
    pub fn object_ids(&self) -> ObjectIds {
        let used = self
            .blocks
            .iter()
            .filter(|b| b.def.object_type.is_some())
            .flat_map(|b| &b.entries)
            .map(|row| u32_at(row, ID.start))
            .collect();
        ObjectIds { used, next: 1 }
    }
}
