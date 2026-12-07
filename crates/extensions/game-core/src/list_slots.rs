//! The multiplayer map list's guest code for a list longer than retail's 50
//! (docs/extensions/game/map-select.md, "The slot list"): the one place
//! that keeps the list's length in the retail image is made to hold the
//! most the list can have ([`content::map_list::MAX_SLOTS`]).
//!
//! `mainmenu.map`'s list is grown by the rewrite that adds the campaign
//! cards (`campaign_cards::map_list`). Everything of retail's that reads the
//! slots is driven by the block's own count: `0x19c5f0` (the slot of a map
//! id, every caller's lookup), `0x19c580` (the lowest id), `0x19be00`
//! (the content scan's fill) and the lobby's map setter `0x19a6f2` (through
//! `0x19c970`). Two things hold 50:
//!
//! | Where | What it holds | Here |
//! |---|---|---|
//! | `0x19bcd0` (the lifecycle's init, once) | the multiplayer data array `[0x4ee4e4]`: `0x32` elements of 8 bytes (`mov ebx, 0x32` at `0x19bd31`) in a `0x1e4`-byte allocation (`push 0x1e4` at `0x19bd0e`); a datum beyond it is refused (`0x16b840` returns -1) | init replaced: both arrays are built in memory of ours, the multiplayer one for [`content::map_list::MAX_SLOTS`] elements |
//! | `0x19c7e0` (the array's build, `0x19c190`'s last step) | two stack buffers: the ids sorted by order (`[esp+0xe0]`, 46 dwords before the saved registers) and the ids of the locked slots (`[esp+0x18]`, 50 dwords), neither bounded | replaced: the same array from the same slots ([`build_plan`]) |
//!
//! The campaign array (`[0x4ee4e8]`, 20 elements, `0x19c6d0`) is rebuilt
//! as retail makes it, its stack buffer being the campaign picker's
//! (docs/games/h1-runtime/campaign-picker.md).
//!
//! Retail's init asks the game's allocator for each array and keeps the
//! allocator in the header at `+0x30`, which the dispose (`0x19bd50`) frees
//! through; ours are the feature's memory with no allocator in the header,
//! which the dispose then leaves alone. Both are guest memory, so a
//! snapshot carries them.

use std::sync::Arc;

use guest_layout::datum::{self, DatumArray, layout};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points::{MP_LEVEL_BUILD, MP_LEVEL_LISTS_INIT};
use hooks::{BuildError, Builder, Flow, Manifest};

use crate::mod_slots::{MP_ARRAY, Slot, WriteGm, read_slots};

pub const FEATURE: &str = "map-list-slots";

/// The campaign array (`0x4ee4e8`), retail's: 20 elements of 8 bytes, named
/// by the string at `0x4546f8`.
const CAMPAIGN_ARRAY: u32 = 0x004e_e4e8;
const CAMPAIGN_NAME: u32 = 0x0045_46f8;
const CAMPAIGN_CAPACITY: i32 = 0x14;
/// The multiplayer array's name (`0x4546dc`) and capacity: the list's
/// ceiling.
const MP_NAME: u32 = 0x0045_46dc;
const MP_CAPACITY: i32 = content::map_list::MAX_SLOTS as i32;
/// An element: the datum's salt word, the lock byte at `+2`, the map id at
/// `+4`.
const ELEMENT: i32 = 8;

/// The always-on feature.
pub struct ListSlots;

impl hooks::Feature for ListSlots {
    fn manifest(&self) -> Manifest {
        Manifest::new(FEATURE, "The multiplayer map list's guest arrays hold the grown list")
            .always_on()
            .doc("docs/extensions/game/map-select.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        // Everything is in guest memory.
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        let rw = runtime::guest::Permissions::RW;
        let campaign = b.guest_alloc(datum::allocation_size(CAMPAIGN_CAPACITY, ELEMENT, 0), rw)?;
        let multiplayer = b.guest_alloc(datum::allocation_size(MP_CAPACITY, ELEMENT, 0), rw)?;

        b.raw().before(&MP_LEVEL_LISTS_INIT, "the UI level arrays hold the grown list", move |c| {
            let rt = Arc::clone(c.ctx.runtime());
            let mut mem = rt.memory();
            let built = (|| -> Result<(), MemFault> {
                init_array(&mut *mem, campaign, CAMPAIGN_NAME, CAMPAIGN_CAPACITY)?;
                init_array(&mut *mem, multiplayer, MP_NAME, MP_CAPACITY)?;
                GuestMemory::set_u32(&mut *mem, CAMPAIGN_ARRAY, campaign)?;
                GuestMemory::set_u32(&mut *mem, MP_ARRAY, multiplayer)
            })();
            if built.is_err() {
                // Retail's own arrays, its 50 slots.
                return Ok(Flow::Continue);
            }
            drop(mem);
            c.ret(0).map(Flow::Return)
        });

        b.raw().before(&MP_LEVEL_BUILD, "the multiplayer array from every slot", move |c| {
            let rt = Arc::clone(c.ctx.runtime());
            let mut mem = rt.memory();
            let array = GuestMemory::u32(&*mem, c.cpu.esp.wrapping_add(4)).unwrap_or(0);
            if array == 0 {
                return Ok(Flow::Continue);
            }
            let slots = read_slots(&WriteGm(&mut *mem));
            if fill(&mut *mem, array, &slots).is_err() {
                return Ok(Flow::Continue);
            }
            drop(mem);
            c.ret(4).map(Flow::Return)
        });
        Ok(())
    }
}

/// `array` as retail's init builds one: contiguous, `capacity` elements of
/// [`ELEMENT`] bytes, no allocator, not yet valid (the refresh sets that).
fn init_array(
    m: &mut dyn GuestMemory,
    at: u32,
    name: u32,
    capacity: i32,
) -> Result<(), MemFault> {
    DatumArray::at(at).initialize_contiguous(m, name, capacity, ELEMENT, 0, 0)?;
    let flags = m.u8(at + layout::FLAGS)?;
    m.set_u8(at + layout::FLAGS, flags | datum::flags::CONTIGUOUS)
}

/// The ids the array holds, in order, each with whether its slot is
/// locked: every used slot (map id not `-1`) by its sort order (`+0xc4c`,
/// signed; the slots' own order among equals), locked when bit 0 of its
/// flags (`+0xc50`) is set.
pub fn build_plan(slots: &[Slot]) -> Vec<(u32, bool)> {
    let mut used: Vec<(i32, u32, bool)> = slots
        .iter()
        .filter(|s| s.id() != u32::MAX)
        .map(|s| (s.sort(), s.id(), s.locks()))
        .collect();
    used.sort_by_key(|&(sort, ..)| sort);
    used.into_iter().map(|(_, id, locked)| (id, locked)).collect()
}

/// `0x19c7e0`: the array emptied (`0x16b7a0`), then one datum a planned id
/// (`0x16b840`) with the id at `+4` and the lock byte at `+2`.
pub fn fill(m: &mut dyn GuestMemory, array: u32, slots: &[Slot]) -> Result<(), MemFault> {
    let a = DatumArray::at(array);
    a.delete_all(m)?;
    for (id, locked) in build_plan(slots) {
        let Some(h) = a.new_datum(m)? else { break };
        let e = a.element_addr(m, h.index() as i32)?;
        m.set_u8(e + 2, u8::from(locked))?;
        m.set_u32(e + 4, id)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "list_slots_tests.rs"]
mod tests;
