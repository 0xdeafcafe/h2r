//! The squad array's reservation and the actor-state table behind the group array
//! (docs/engine/sim-ai/ai-pools.md, "The reservation").
//!
//! A game that needs more squads than retail's 335 (a converted campaign: [`LIMIT`]) sets an
//! [`super::Reservation`]; the pools' hooks then make the squad array with that many rows of
//! memory and the retail count in its header, and the group array with an actor-state row
//! behind it for each slot of the actor array. [`prepare`] raises the header's count to what the
//! loaded scenario needs, between maps. The group array keeps the capacity it was made with and
//! nothing moves between maps.
//!
//! The actor-state table has the actor array's capacity (`[0x4f55f0]`'s maximum count):
//! `1c7790` makes the actors (`1dfae0`, called at `1c7804`) before the squads (`200930`, called
//! at `1c7813`), so the group allocation is sized from the array header.

use guest_layout::datum::{self, DatumArray, flags, layout};
use guest_layout::global::ACTORS;
use guest_layout::memory::{GuestMemory, MemFault};

/// The squad rows a converted campaign reserves: its heaviest level has 384 live or
/// script-addressed squads and two further maneuver targets.
pub const LIMIT: usize = 386;
/// Retail's squad count (`200974`: `ebx = 0x14f`), the least a map's header gets.
pub const RETAIL_SQUADS: usize = 335;
const GROUPS: usize = 100;
pub const SQUAD_SIZE: usize = 0x98;
const GROUP_SIZE: usize = 0x38;
pub const SQUAD_ARRAY: u32 = 0x51e9d8;
pub const GROUP_ARRAY: u32 = 0x51e9dc;
const SQUAD_NAME: u32 = 0x4561f0;

/// Bytes of a datum array of `count` rows of `stride` bytes, no alignment (`16b5f0` with `ecx` 0).
pub const fn bytes(count: usize, stride: usize) -> u32 {
    (layout::HEADER_SIZE as usize + count * stride + count.div_ceil(32) * 4) as u32
}

/// The squad array reserved for [`LIMIT`] rows.
pub const SQUAD_BYTES: u32 = bytes(LIMIT, SQUAD_SIZE);
pub const GROUP_BYTES: u32 = bytes(GROUPS, GROUP_SIZE);
/// Last heard weapon report, after the actor's focus timestamp.
pub const ACTOR_LAST_REPORT: u32 = 0x18;
/// One actor-state row.
pub const ACTOR_STATE_SIZE: u32 = ACTOR_LAST_REPORT + 4;

/// Bytes of the group allocation: the group array, then one actor-state row for each of
/// `actors` slots (the actor array's capacity, [`actors`]).
pub const fn group_allocation_bytes(actors: u32) -> u32 {
    GROUP_BYTES + actors * ACTOR_STATE_SIZE
}

/// The actor array's capacity, which is the actor-state table's row count. `None` before the
/// actor array is made, or when `[0x4f55f0]` holds no datum array.
pub fn actors(m: &dyn GuestMemory) -> Result<Option<u32>, MemFault> {
    let array = m.u32(ACTORS.base)?;
    if array == 0 || m.u32(array + layout::SIGNATURE)? != datum::SIGNATURE {
        return Ok(None);
    }
    Ok(Some((m.u32(array + layout::MAXIMUM_COUNT)? as i32).max(0) as u32))
}

/// Where the actor-state table starts behind the group array at `group`: past the rows the
/// array was made with.
fn group_end(m: &dyn GuestMemory, group: u32) -> Result<u32, MemFault> {
    Ok(group + bytes(m.u32(group + layout::MAXIMUM_COUNT)? as usize, GROUP_SIZE))
}

/// Whether a scenario's squads and groups fit the reservation.
pub fn holds(squads: usize, groups: usize) -> bool {
    squads <= LIMIT && groups <= GROUPS
}

fn invalid(addr: u32) -> MemFault {
    MemFault {
        addr,
        len: 4,
        write: false,
    }
}

/// Called between maps, at the same point the native initializer clears all active slots
/// (`AI_SQUADS_INITIALIZE`): the squad header's count becomes the scenario's squads, at least
/// `floor` (the count the array was made with), at most `reserved`, the rows of memory it was
/// made with (both [`super::squads_made`]); the actor-state table is cleared. Refused when the
/// group array was made without the actor-state table ([`super::group_tail_made`]).
pub fn prepare(m: &mut dyn GuestMemory, floor: usize, reserved: usize) -> Result<(), MemFault> {
    if super::group_tail_made(m)? < ACTOR_STATE_SIZE {
        return Err(invalid(GROUP_ARRAY));
    }
    let scenario = m.u32(guest_layout::points::SCENARIO.base)?;
    let squads = m.u32(scenario + 0x160)? as usize;
    let groups = m.u32(scenario + 0x158)? as usize;
    if squads > reserved {
        return Err(invalid(scenario + 0x160));
    }
    let count = squads.max(floor);
    let squad = m.u32(SQUAD_ARRAY)?;
    let group = m.u32(GROUP_ARRAY)?;
    if squad == 0
        || group == 0
        || m.u32(squad + layout::SIGNATURE)? != datum::SIGNATURE
        || m.u32(squad + layout::ELEMENT_SIZE)? != SQUAD_SIZE as u32
        || m.u8(squad + layout::FLAGS)? & flags::CONTIGUOUS == 0
    {
        return Err(invalid(SQUAD_ARRAY));
    }
    if groups > m.u32(group + layout::MAXIMUM_COUNT)? as usize {
        return Err(invalid(scenario + 0x158));
    }
    clear_actor_state(m, group)?;
    if m.u32(squad + layout::MAXIMUM_COUNT)? as usize == count {
        return Ok(());
    }
    let allocator = m.u32(squad + layout::ALLOCATOR)?;
    DatumArray::at(squad).initialize_contiguous(m, SQUAD_NAME, count as i32, SQUAD_SIZE as i32, 0, allocator)?;
    m.set_u8(squad + layout::FLAGS, flags::CONTIGUOUS)
}

fn clear_actor_state(m: &mut dyn GuestMemory, group: u32) -> Result<(), MemFault> {
    let rows = actors(m)?.ok_or_else(|| invalid(ACTORS.base))?;
    m.write(group_end(m, group)?, &vec![0; (rows * ACTOR_STATE_SIZE) as usize])
}

/// Rewindable campaign state behind the native group array, one row per slot of the actor
/// array. `None` when the group array was made without it ([`super::group_tail_made`]). The
/// caller verifies the full actor handle before reusing a slot.
pub fn actor_state(m: &dyn GuestMemory, index: u16) -> Result<Option<u32>, MemFault> {
    let index = u32::from(index);
    if actors(m)?.is_none_or(|rows| index >= rows) {
        return Ok(None);
    }
    let group = m.u32(GROUP_ARRAY)?;
    if group == 0 || super::group_tail_made(m)? < ACTOR_STATE_SIZE {
        return Ok(None);
    }
    Ok(Some(group_end(m, group)? + index * ACTOR_STATE_SIZE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::{DatumHandle, memory::FlatMemory};

    const ACTOR_ARRAY: u32 = 0x460000;

    fn put_actor_array(m: &mut FlatMemory, capacity: u32) {
        m.set_u32(ACTORS.base, ACTOR_ARRAY).unwrap();
        m.set_u32(ACTOR_ARRAY + layout::SIGNATURE, datum::SIGNATURE).unwrap();
        m.set_u32(ACTOR_ARRAY + layout::MAXIMUM_COUNT, capacity).unwrap();
    }

    /// The squad and group arrays as the hooked `200930` leaves them: the squad array made at
    /// the retail count in [`SQUAD_BYTES`] of memory, the group array behind it.
    fn made(m: &mut FlatMemory, squad: u32, group: u32) {
        super::super::assume_made(m, RETAIL_SQUADS as u32, LIMIT as u32, ACTOR_STATE_SIZE).unwrap();
        DatumArray::at(squad).initialize_contiguous(m, SQUAD_NAME, RETAIL_SQUADS as i32, SQUAD_SIZE as i32, 0, 0x40000).unwrap();
        m.set_u8(squad + layout::FLAGS, flags::CONTIGUOUS).unwrap();
        DatumArray::at(group).initialize_contiguous(m, 0x4561e4, GROUPS as i32, GROUP_SIZE as i32, 0, 0x40000).unwrap();
        m.set_u32(SQUAD_ARRAY, squad).unwrap();
        m.set_u32(GROUP_ARRAY, group).unwrap();
    }

    #[test]
    fn named_destinations_have_independent_native_records_and_keep_group_storage() {
        let mut m = FlatMemory::new(0x450000, 0x100000);
        let squad = 0x480000;
        let group = squad + SQUAD_BYTES;
        let scenario = 0x470000;
        put_actor_array(&mut m, 256);
        m.set_u32(guest_layout::points::SCENARIO.base, scenario).unwrap();
        made(&mut m, squad, group);
        m.set_u32(group + GROUP_BYTES, 0x7856_3412).unwrap();
        m.set_u32(scenario + 0x160, LIMIT as u32).unwrap();
        m.set_u32(scenario + 0x158, 75).unwrap();
        prepare(&mut m, RETAIL_SQUADS, LIMIT).unwrap();
        let data = m.u32(squad + layout::DATA).unwrap();
        let bank = DatumArray::at(squad);
        m.set_u32(squad + layout::HIGH_WATER, LIMIT as u32).unwrap();
        for index in [344, 361, 384, 385] {
            let row = data + index * SQUAD_SIZE as u32;
            m.set_u16(row, 0x8000).unwrap();
            m.set_u32(row + 0x10, index).unwrap();
            let at = bank
                .try_get(&m, DatumHandle::new(0x8000, index))
                .unwrap()
                .unwrap();
            assert_eq!(at, row);
            assert_eq!(m.u32(at + 0x10).unwrap(), index);
        }
        m.set_u32(scenario + 0x160, 20).unwrap();
        prepare(&mut m, RETAIL_SQUADS, LIMIT).unwrap();
        assert_eq!(m.u32(squad + layout::MAXIMUM_COUNT).unwrap(), 335);
        assert_eq!(m.u32(GROUP_ARRAY).unwrap(), group);
        assert_eq!(m.u32(group + layout::MAXIMUM_COUNT).unwrap(), 100);
        assert_eq!(actor_state(&m, 0).unwrap(), Some(group + GROUP_BYTES));
        assert_eq!(m.u32(group + GROUP_BYTES).unwrap(), 0);
        assert_eq!(actor_state(&m, 255).unwrap(), Some(group + group_allocation_bytes(256) - ACTOR_STATE_SIZE));
        assert_eq!(actor_state(&m, 256).unwrap(), None);
        m.set_u32(scenario + 0x158, GROUPS as u32 + 1).unwrap();
        assert!(prepare(&mut m, RETAIL_SQUADS, LIMIT).is_err(), "past the group array's rows");
        m.set_u32(scenario + 0x158, 75).unwrap();
        assert!(!holds(LIMIT + 1, 75));
        m.set_u32(scenario + 0x160, LIMIT as u32 + 1).unwrap();
        assert!(prepare(&mut m, RETAIL_SQUADS, LIMIT).is_err(), "past the reserved rows");
    }

    #[test]
    fn the_actor_state_table_follows_a_wider_actor_array() {
        let mut m = FlatMemory::new(0x450000, 0x100000);
        let squad = 0x480000;
        let group = squad + SQUAD_BYTES;
        let scenario = 0x470000;
        put_actor_array(&mut m, 512);
        m.set_u32(guest_layout::points::SCENARIO.base, scenario).unwrap();
        m.set_u32(scenario + 0x160, 20).unwrap();
        made(&mut m, squad, group);
        let end = group + group_allocation_bytes(512);
        m.set_u32(end - 4, 0x7856_3412).unwrap();
        prepare(&mut m, RETAIL_SQUADS, LIMIT).unwrap();
        assert_eq!(m.u32(end - 4).unwrap(), 0, "the last of 512 rows is cleared");
        assert_eq!(actor_state(&m, 256).unwrap(), Some(group + GROUP_BYTES + 256 * ACTOR_STATE_SIZE));
        assert_eq!(actor_state(&m, 511).unwrap(), Some(end - ACTOR_STATE_SIZE));
        assert_eq!(actor_state(&m, 512).unwrap(), None);
    }

    #[test]
    fn a_wider_floor_keeps_the_count_the_array_was_made_with() {
        let mut m = FlatMemory::new(0x450000, 0x100000);
        let squad = 0x480000;
        let group = squad + bytes(670, SQUAD_SIZE);
        let scenario = 0x470000;
        put_actor_array(&mut m, 256);
        m.set_u32(guest_layout::points::SCENARIO.base, scenario).unwrap();
        m.set_u32(scenario + 0x160, 20).unwrap();
        made(&mut m, squad, group);
        prepare(&mut m, 670, 670).unwrap();
        assert_eq!(m.u32(squad + layout::MAXIMUM_COUNT).unwrap(), 670);
    }

    #[test]
    fn no_actor_array_has_no_actor_state() {
        let mut m = FlatMemory::new(0x450000, 0x100000);
        assert_eq!(actor_state(&m, 0).unwrap(), None);
        put_actor_array(&mut m, 256);
        m.set_u32(ACTOR_ARRAY + layout::SIGNATURE, 0).unwrap();
        assert_eq!(actors(&m).unwrap(), None);
    }
}
