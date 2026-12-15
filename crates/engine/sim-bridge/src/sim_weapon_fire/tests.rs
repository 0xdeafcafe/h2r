//! The typed barrel-fire entries against the lifted bodies on one memory
//! (`crate::lifted_diff`; needs `H2_XBE`, else each test passes without
//! running). Their guest callees are stubs. Every case writes every word
//! the typed side reads, since it faults on the rest.

use super::*;
use crate::lifted_diff::{Answer, Case, Stub, check, check_masked};
use guest_layout::datum::layout::DATA;
use guest_layout::entry::{EntryFn, Regs};

mod fire_aim;
mod fire_ammo;
mod fire_barrel;
mod fire_barrel_unit;
mod fire_callees;
mod fire_more;
mod fire_start;
mod fire_step;
mod fire_effects;
mod fire_eye;
mod fire_leaves;
mod fire_magazine;
mod fire_origin;
mod fire_shots;
mod fire_slot;
mod fire_state;
mod fire_states;
mod fire_triggers;

pub(super) const ARRAY: u32 = 0x0060_0000;
pub(super) const DATA_PTR: u32 = 0x0060_0100;
pub(super) const BODIES: u32 = 0x0060_1000;
pub(super) const TAGS: u32 = 0x0060_8000;
pub(super) const DEFS: u32 = 0x0060_9000;
/// The weapon: slot 1, its parent: slot 2, the parent's parent: slot 3.
pub(super) const WEAPON: u32 = 0xe200_0001;
pub(super) const PARENT: u32 = 0xe200_0002;
pub(super) const GRAND: u32 = 0xe200_0003;
pub(super) const NONE: u32 = u32::MAX;
pub(super) const JUNK: u32 = 0xdead_beef;

pub(super) type Writes = Vec<(u32, Vec<u8>)>;

pub(super) fn put(w: &mut Writes, at: u32, v: u32) {
    w.push((at, v.to_le_bytes().to_vec()));
}

pub(super) fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

pub(super) fn put8(w: &mut Writes, at: u32, v: u8) {
    w.push((at, vec![v]));
}

/// The body of slot `n`: `0x400` bytes each.
pub(super) fn body(slot: u32) -> u32 {
    BODIES + slot * 0x400
}

/// The definition of tag index `n`.
pub(super) fn def(n: u32) -> u32 {
    DEFS + n * 0x400
}

/// The tag handle of index `n`.
pub(super) fn tag(n: u32) -> u32 {
    0x1234_0000 | n
}

/// The arena, the tag table, and bodies for slots 1 to 3 (tags 1 to 3,
/// their header type bytes as given).
pub(super) fn world(types: [u8; 3]) -> Writes {
    let mut w = Writes::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + DATA, DATA_PTR);
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    for slot in 1..=3u32 {
        let header = DATA_PTR + 12 * slot;
        put8(&mut w, header + 3, types[slot as usize - 1]);
        put(&mut w, header + 8, body(slot));
        put(&mut w, body(slot), tag(slot));
        put(&mut w, TAGS + slot * 16 + 8, def(slot));
    }
    w
}

pub(super) fn regs(eax: u32) -> Regs {
    Regs { eax, ecx: JUNK, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() }
}

pub(super) fn run(name: &str, point: u32, w: &Writes, regs: Regs, stack: &[u32], stubs: &[Stub], mask: u32, entry: &EntryFn) -> bool {
    let case = Case { point, writes: w, regs, stack, stubs, watch: &[] };
    if mask == u32::MAX { check(name, &case, entry) } else { check_masked(name, &case, entry, mask) }
}

pub(super) const ANSWER_NONE: Answer = Answer { eax: 0, effect: None };
#[test]
fn offhand_aim_requires_the_published_local_unit_and_weapon() {
    super::set_offhand_aim(Some(super::OffhandAim {
        unit: 0x10002,
        weapon: 0x20003,
        direction: [0.0, 1.0, 0.0],
    }));
    assert_eq!(super::offhand_aim_for(0x10002, 0x20003), Some([0.0, 1.0, 0.0]));
    assert_eq!(super::offhand_aim_for(0x10004, 0x20003), None, "another player's unit keeps retail aim");
    assert_eq!(super::offhand_aim_for(0x10002, 0x20005), None, "the right or stale weapon keeps retail aim");
    super::set_offhand_aim(None);
    assert_eq!(super::offhand_aim_for(0x10002, 0x20003), None, "missing admitted hand clears override");
}
