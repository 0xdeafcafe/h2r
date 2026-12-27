//! Object script variables shared by the scripting host and object deletion.
//! The value records precede a parallel array of full, salted owner handles.
use guest_layout::{Datum, GuestMemory, MemFault};
use std::ops::Range;

use super::DeleteHost;
use crate::fields::Fields;
use crate::functions::evaluator::SCRIPT_VARIABLES;
use crate::object_core::ObjectCore;

/// The table, by the address it was read from [`SCRIPT_VARIABLES`] at.
#[derive(Clone, Copy)]
pub struct Table(u32);

/// One slot of the table.
#[derive(Clone, Copy)]
pub struct Slot(u32);

impl Table {
    /// The slots, and the handle a free one holds.
    pub const SLOTS: Range<u32> = 0..32;
    pub const FREE: u32 = u32::MAX;
    const SLOT_SIZE: u32 = 0x14;
    pub const OWNERS: u32 = Self::SLOTS.end * Self::SLOT_SIZE;

    /// The table the image points to.
    pub fn open(m: &dyn GuestMemory) -> Result<Self, MemFault> {
        Ok(Self(m.u32(SCRIPT_VARIABLES)?))
    }

    /// Whether the image has made its table (the pointer is neither 0 nor -1).
    pub fn is_installed(self) -> bool {
        !matches!(self.0, 0 | u32::MAX)
    }

    /// Slot `index`.
    pub fn slot(self, index: u32) -> Slot {
        Slot(self.0.wrapping_add(index.wrapping_mul(Self::SLOT_SIZE)))
    }

    /// The address of the handle of the object that owns slot `index`.
    pub fn owner_at(self, index: u32) -> u32 {
        self.0.wrapping_add(Self::OWNERS).wrapping_add(index.wrapping_mul(4))
    }

    /// Free every slot `owner` holds, only the ones that hold `name` when
    /// one is given. A slot's name is read only when its owner matches.
    pub fn free(self, m: &mut dyn GuestMemory, owner: u32, name: Option<u32>) -> Result<(), MemFault> {
        for index in Self::SLOTS {
            if m.u32(self.owner_at(index))? != owner {
                continue;
            }
            if let Some(name) = name
                && m.u32(self.slot(index).name_at())? != name
            {
                continue;
            }
            m.set_u32(self.owner_at(index), Self::FREE)?;
        }
        Ok(())
    }
}

impl Slot {
    /// The addresses of the slot's words.
    pub fn name_at(self) -> u32 {
        self.0
    }
    pub fn start_at(self) -> u32 {
        self.0.wrapping_add(4)
    }
    pub fn target_at(self) -> u32 {
        self.0.wrapping_add(8)
    }
    pub fn tick_at(self) -> u32 {
        self.0.wrapping_add(0xc)
    }
    pub fn length_at(self) -> u32 {
        self.0.wrapping_add(0x10)
    }
}

/// Free all of an object's rows, preserving their values. The enclosing
/// delete returns the end of the owner scan or the shifted flags if the
/// scan was skipped. A null handle leaves the caller's result alone.
pub fn clear_all(h: &mut impl DeleteHost, object: Datum) -> Option<u32> {
    const OWNS_VARIABLES: u8 = 2;
    if object.is_none() {
        return None;
    }
    let body = h.body(object);
    let flags = h.field(body, ObjectCore::PHYSICS_FLAGS_2);
    if flags & OWNS_VARIABLES == 0 {
        return Some(u32::from(flags >> 1));
    }
    let end = h.with_memory(|m| {
        let table = Table::open(m)?;
        table.free(m, object.raw(), None)?;
        Ok(table.owner_at(Table::SLOTS.end))
    });
    let flags = h.field(body, ObjectCore::PHYSICS_FLAGS_2);
    h.set_field(body, ObjectCore::PHYSICS_FLAGS_2, flags & !OWNS_VARIABLES);
    Some(end)
}
