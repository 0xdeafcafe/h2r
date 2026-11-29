//! Shared channel and graph operations for unit and first-person animation.

use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points::TAG_ENTRIES;
use sim_anim::manager_channels::ClipRef;

const ONE: u32 = 0x45dbc0;

/// Address of a live channel record. A callback can change the record, so
/// each operation reads its inputs at the point of use.
#[derive(Clone, Copy)]
pub struct Channel(pub u32);

impl Channel {
    fn at(self, offset: u32) -> u32 {
        self.0.wrapping_add(offset)
    }

    /// Retail 0xb6760 short-circuits on an absent graph.
    pub fn is_bound(self, memory: &dyn GuestMemory) -> Result<bool, MemFault> {
        Ok(memory.u32(self.0)? != u32::MAX && memory.u16(self.at(6))? != u16::MAX)
    }

    /// Retail 0x1c63f0 leaves the channel's graph and clip unbound.
    pub fn reset(self, memory: &mut dyn GuestMemory) -> Result<(), MemFault> {
        let speed = memory.u32(ONE)?;
        memory.set_u32(self.0, u32::MAX)?;
        memory.set_u16(self.at(4), ClipRef::NONE.slot())?;
        memory.set_u16(self.at(6), ClipRef::NONE.index())?;
        memory.set_u32(self.at(0x1c), 0)?;
        memory.set_u8(self.at(0x10), 0)?;
        memory.set_u8(self.at(0x11), 0)?;
        memory.set_u16(self.at(0x12), 0)?;
        memory.set_u32(self.at(0x18), speed)?;
        memory.set_u16(self.at(0x14), 0)?;
        memory.set_u16(self.at(0x16), 0)?;
        memory.set_u32(self.at(8), u32::MAX)?;
        memory.set_u8(self.at(0xc), u8::MAX)?;
        memory.set_u8(self.at(0xd), u8::MAX)?;
        memory.set_u16(self.at(0xe), u16::MAX)
    }
}

/// Address of the manager containing the three channel records.
#[derive(Clone, Copy)]
pub(crate) struct Manager(pub u32);

pub(crate) struct GraphBinding {
    pub table: u32,
    pub offset: u32,
    pub graph: u32,
}

impl Manager {
    pub(crate) fn graph<E>(self, read: impl Fn(u32) -> Result<u32, E>) -> Result<GraphBinding, E> {
        let handle = read(self.0.wrapping_add(0x68))?;
        let table = read(TAG_ENTRIES.base)?;
        let offset = (handle & 0xffff) << 4;
        let graph = read(table.wrapping_add(offset).wrapping_add(8))?;
        Ok(GraphBinding { table, offset, graph })
    }
}
