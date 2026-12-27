//! Script setters and clears share the object deletion kernel's table.
use super::GuestHost;
#[cfg(test)]
pub(super) use sim_objects::functions::evaluator::SCRIPT_VARIABLES as FUNCTION_VARIABLES;
pub(super) use sim_objects::object_delete::function_variables::Table;
use sim_script::natives::{HostResult, function_variables::FunctionVariableHost};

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
        GuestMemory,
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
