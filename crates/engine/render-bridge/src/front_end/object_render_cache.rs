//! The shared object render state array and its first-person owner.

use guest_layout::game_state;
use guest_layout::global::GAME_STATE_ALLOCATOR;
use guest_layout::memory::{GuestMemory, MemFault};

use super::OBJECT_CACHE;

const FIRST_PERSON_OWNER: u32 = 0x004c_1bd0;
const CACHE_NAME: u32 = 0x0045_08c0;
const CACHE_CAPACITY: i32 = 256;
const RECORD_BYTES: i32 = 256;

pub(super) fn initialize(mem: &mut dyn GuestMemory) -> Result<(), MemFault> {
    // Game-state initialization installs the arena allocator in this slot.
    let allocator = mem.u32(GAME_STATE_ALLOCATOR.base)?;
    let header = game_state::data_new(mem, CACHE_CAPACITY, allocator, CACHE_NAME, RECORD_BYTES, 0)?
        .expect("render initialization uses the game-state arena allocator");
    mem.set_u32(OBJECT_CACHE, header)?;
    mem.set_u32(FIRST_PERSON_OWNER, u32::MAX)
}
