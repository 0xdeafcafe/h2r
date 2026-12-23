//! The object function variable table (`[0x005107f4]`), the one place its
//! layout is written: [`Table::SLOTS`] slots of `0x14` bytes ([`Slot`]: the
//! variable's name, its start and target reals, the tick it started on and
//! its length in ticks), then, from `+0x280`, the handle of the object that
//! owns each slot, [`Table::FREE`] when the slot is free. `leaves`'
//! `leaf_0010ab80` (start a variable) and `try_set_object_function` read and
//! fill it through the same [`Table`], and the two clears below free slots
//! in it (the leaves `0x0010aca0` and `0x0010ace0`).
use super::GuestHost;
use guest_layout::memory::{GuestMemory, MemFault};
use sim_script::natives::{HostResult, function_variables::FunctionVariableHost};
use std::ops::Range;

/// The pointer to the table.
pub(super) const FUNCTION_VARIABLES: u32 = 0x0051_07f4;

/// The table, by the address it was read from [`FUNCTION_VARIABLES`] at.
#[derive(Clone, Copy)]
pub(super) struct Table(u32);

/// One slot of the table.
#[derive(Clone, Copy)]
pub(super) struct Slot(u32);

impl Table {
    /// The slots, and the handle a free one holds.
    pub(super) const SLOTS: Range<u32> = 0..32;
    pub(super) const FREE: u32 = u32::MAX;
    const SLOT_SIZE: u32 = 0x14;
    const OWNERS: u32 = 0x280;

    /// The table the image points to.
    pub(super) fn open(m: &dyn GuestMemory) -> Result<Self, MemFault> {
        Ok(Self(m.u32(FUNCTION_VARIABLES)?))
    }

    /// Whether the image has made its table (the pointer is neither 0 nor -1).
    pub(super) fn is_installed(self) -> bool {
        !matches!(self.0, 0 | u32::MAX)
    }

    /// Slot `index`.
    pub(super) fn slot(self, index: u32) -> Slot {
        Slot(self.0.wrapping_add(index.wrapping_mul(Self::SLOT_SIZE)))
    }

    /// The address of the handle of the object that owns slot `index`.
    pub(super) fn owner_at(self, index: u32) -> u32 {
        self.0.wrapping_add(Self::OWNERS).wrapping_add(index.wrapping_mul(4))
    }

    /// Free every slot `owner` holds, only the ones that hold `name` when
    /// one is given. A slot's name is read only when its owner matches.
    pub(super) fn free(self, m: &mut dyn GuestMemory, owner: u32, name: Option<u32>) -> Result<(), MemFault> {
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
    pub(super) fn name_at(self) -> u32 {
        self.0
    }
    pub(super) fn start_at(self) -> u32 {
        self.0.wrapping_add(4)
    }
    pub(super) fn target_at(self) -> u32 {
        self.0.wrapping_add(8)
    }
    pub(super) fn tick_at(self) -> u32 {
        self.0.wrapping_add(0xc)
    }
    pub(super) fn length_at(self) -> u32 {
        self.0.wrapping_add(0x10)
    }
}

impl FunctionVariableHost for GuestHost<'_> {
    fn free_function_variables(&mut self, owner: u32, name: Option<u32>) -> HostResult<()> {
        self.at(|m| Table::open(m)?.free(m, owner, name))
    }
}

#[cfg(test)]
mod tests {
    use super::super::leaves::{OBJECTS, try_set_object_function};
    use super::*;
    use guest_layout::{
        testing::FakeGuest,
        view::{fake, objects},
    };

    const TABLE: u32 = 0x3_0000;

    /// A guest with a live object and the table, each slot's owner free.
    fn guest() -> (FakeGuest, guest_layout::DatumHandle) {
        let mut m = FakeGuest::new();
        let pool = fake::datums::<objects::Header>(&mut m, 0x1_0000, 1);
        m.put_u32(OBJECTS, pool.array.addr);
        let (id, header) = fake::push(&mut m, &pool);
        header.set_body(&mut m, 0x2_0000).unwrap();
        m.map(0x2_0000, 0x200).map(TABLE, 0x300);
        m.put_u32(FUNCTION_VARIABLES, TABLE).put_u32(0x0051_0c54, 0x4_0000);
        m.put_u16(0x4_0002, 30).put_u32(0x4_0008, 200).put_f32(0x0045_dc6c, 1. / 30.);
        for slot in Table::SLOTS {
            m.put_u32(TABLE + Table::OWNERS + slot * 4, Table::FREE);
        }
        (m, id)
    }

    fn owner(m: &FakeGuest, slot: u32) -> u32 {
        m.u32(Table::open(m).unwrap().owner_at(slot)).unwrap()
    }

    #[test]
    fn the_clears_free_what_the_setter_filled_through_the_same_table() {
        let (mut m, id) = guest();
        let table = Table::open(&m).unwrap();
        assert!(table.is_installed());
        // Two variables of one object fill the first two free slots, in order.
        assert!(try_set_object_function(&mut m, id, 7, 1.).unwrap());
        assert!(try_set_object_function(&mut m, id, 9, 1.).unwrap());
        assert_eq!((owner(&m, 0), m.u32(table.slot(0).name_at()).unwrap()), (id.raw(), 7));
        assert_eq!((owner(&m, 1), m.u32(table.slot(1).name_at()).unwrap()), (id.raw(), 9));
        // Another owner's slot with the same name, and a missing name.
        m.put_u32(table.owner_at(2), 0xdead_0001).put_u32(table.slot(2).name_at(), 7);
        table.free(&mut m, id.raw(), Some(8)).unwrap();
        assert_eq!((owner(&m, 0), owner(&m, 1), owner(&m, 2)), (id.raw(), id.raw(), 0xdead_0001));
        // One name: the slot is freed and keeps its name; the other owner's stays.
        table.free(&mut m, id.raw(), Some(7)).unwrap();
        assert_eq!((owner(&m, 0), owner(&m, 1), owner(&m, 2)), (Table::FREE, id.raw(), 0xdead_0001));
        assert_eq!(m.u32(table.slot(0).name_at()).unwrap(), 7);
        // Every name.
        table.free(&mut m, id.raw(), None).unwrap();
        assert_eq!((owner(&m, 0), owner(&m, 1), owner(&m, 2)), (Table::FREE, Table::FREE, 0xdead_0001));
    }

    #[test]
    fn a_clear_reads_a_name_only_for_a_slot_its_owner_holds() {
        // The handles start a page; the slots' names, before them, are on a
        // page nothing maps, so reading one would fault.
        let table = 0x3_0000 - Table::OWNERS;
        let mut m = FakeGuest::new();
        m.put_u32(FUNCTION_VARIABLES, table);
        for slot in Table::SLOTS {
            m.put_u32(table + Table::OWNERS + slot * 4, 0xdead_0000 + slot);
        }
        Table::open(&m).unwrap().free(&mut m, 0xe000_0001, Some(7)).unwrap();
        assert_eq!(owner(&m, 3), 0xdead_0003);
    }
}
