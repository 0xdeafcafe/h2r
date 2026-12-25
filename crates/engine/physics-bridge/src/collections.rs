//! Havok's containers and reflection: `hkPointerMapBase`, `hkClass`,
//! `hkListShape` and `hkGroupFilter`. Calls stay guest calls. See
//! docs/recompiler/emit/lift-pruning.md.
//!
//! EIP is set to the retail instruction before each access, so a fault
//! reports it.

mod class;
mod filter_lifetime;
mod group_filter;
mod list_shape;
mod pointer_map;
#[cfg(test)]
mod tests;

use crate::callback_abi::{Site, call, push_at, read, site, write};
use runtime::events::ShimEvent;
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

type Step = Result<TransferAbi, GuestFault>;

/// The global holding the Havok memory manager.
const MEMORY: u32 = 0x48_0118;
/// The manager's vtable offsets.
const ALLOCATE: u32 = 0x10;
const FREE: u32 = 0x14;
/// The memory class of maps and arrays.
const MAP_CLASS: u32 = 0x12;

/// Retail spins forever on a cyclic chain or a table with no empty slot.
/// Stop there as unmodelled.
const HUNG: TransferAbi = TransferAbi::stop(ShimEvent::UNMODELLED);

/// A virtual call through `table`.
fn vcall(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, table: u32, slot: u32, resume: u32) -> Step {
    let target = read(cpu, mem, pc, table.wrapping_add(slot))?;
    call(cpu, mem, pc, target, resume)
}

/// The entry sequence that links an exception record at `fs:[0]`.
fn link_unwind(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    entry: u32,
    handler: u32,
) -> Result<(), GuestFault> {
    push_at(cpu, mem, entry, u32::MAX)?;
    push_at(cpu, mem, entry + 2, handler)?;
    cpu.eax = read(cpu, mem, entry + 7, cpu.fs_base)?;
    push_at(cpu, mem, entry + 0xd, cpu.eax)?;
    write(cpu, mem, entry + 0xe, cpu.fs_base, cpu.esp)
}

/// Every fixed callee and the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 10] = [
    (0x2d_7240, 4),
    (0x2d_8d60, 0),
    (0x2d_8d80, 0),
    (0x2d_8de0, 0),
    (0x2d_9160, 0),
    (0x2d_92f0, 8),
    (0x2d_94d0, 4),
    (0x2d_f200, 4),
    (0x2d_f210, 4),
    (0x2f_c2a0, 12),
];

/// The list shape's exception handlers.
pub(crate) const REFERENCES: [u32; 2] = [list_shape::CONSTRUCT_UNWIND, list_shape::DESTROY_UNWIND];

// In address order.
pub(crate) static SITES: [Site; 42] = [
    site(
        0x2d_9240,
        30,
        0xdb0bd27f5209544d,
        pointer_map::iterator,
        &[],
    ),
    site(0x2d_9260, 18, 0x4739c3776506f2f3, pointer_map::value, &[]),
    site(
        0x2d_9280,
        22,
        0x280cdeaaf8af4354,
        pointer_map::set_value,
        &[],
    ),
    site(0x2d_92a0, 33, 0xf50c26bc43a67d45, pointer_map::next, &[]),
    site(
        0x2d_92d0,
        21,
        0x8faf5a4d1022fe30,
        pointer_map::is_valid,
        &[],
    ),
    site(
        0x2d_92f0,
        123,
        0x00f852865bd8b021,
        pointer_map::insert,
        &[0x2d_930e],
    ),
    site(
        0x2d_9370,
        54,
        0x8578b7ca0a52b8d0,
        pointer_map::find_key,
        &[],
    ),
    site(0x2d_93b0, 183, 0x77641e891c2dd30d, pointer_map::remove, &[]),
    site(
        0x2d_9470,
        57,
        0x5dfd8d1a8b2e0653,
        pointer_map::construct,
        &[0x2d_9485, 0x2d_9494],
    ),
    site(
        0x2d_94b0,
        32,
        0xef753dd535d35b8c,
        pointer_map::destroy,
        &[0x2d_94ce],
    ),
    site(
        0x2d_94d0,
        151,
        0xf80d9b054c63f012,
        pointer_map::resize,
        &[0x2d_94f5, 0x2d_9507, 0x2d_953a, 0x2d_9560],
    ),
    site(0x2d_9570, 42, 0x1bc5241c32502808, class::cinfo, &[]),
    site(
        0x2d_95a0,
        38,
        0x307277566e656fa6,
        class::name,
        &[0x2d_95b6, 0x2d_95bf],
    ),
    site(
        0x2d_95e0,
        54,
        0xacef540aeec531a7,
        class::enum_at,
        &[0x2d_95f1],
    ),
    site(
        0x2d_9620,
        35,
        0x151caf023f160ba4,
        class::num_enums,
        &[0x2d_9631],
    ),
    site(
        0x2d_9650,
        58,
        0xe1f8ab88c3157956,
        class::member_at,
        &[0x2d_9661],
    ),
    site(
        0x2d_9690,
        35,
        0x7b93e75e5d30a6fc,
        class::num_members,
        &[0x2d_96a1],
    ),
    site(0x2d_96c0, 68, 0x4ffa0ccb6c735350, class::from_cinfo, &[]),
    site(
        0x2d_9710,
        49,
        0x9e31c2b703e267af,
        class::is_super,
        &[0x2d_971c],
    ),
    site(0x2d_9750, 73, 0xc3bb6a991122de5f, class::construct, &[]),
    site(
        0x2d_f840,
        42,
        0xab7c06bf36899e14,
        filter_lifetime::cinfo,
        &[],
    ),
    site(
        0x2d_f870,
        42,
        0x6ef7ad9b7ed464f6,
        filter_lifetime::update,
        &[],
    ),
    site(
        0x2d_f8a0,
        73,
        0xdbd3ba832f74fd35,
        group_filter::infos_collide,
        &[],
    ),
    site(
        0x2d_f8f0,
        89,
        0x36826e4521c83489,
        group_filter::child_collides,
        &[0x2d_f901],
    ),
    site(0x2d_f950, 50, 0xa8c224fbd0eced4b, group_filter::enable, &[]),
    site(
        0x2d_f990,
        59,
        0x7f1c486d30bbeb4d,
        group_filter::disable,
        &[],
    ),
    site(
        0x2d_f9d0,
        79,
        0x0eb0eb7a43ddea2f,
        group_filter::bodies_collide,
        &[],
    ),
    site(
        0x2d_fa20,
        191,
        0x77966138cc17f01d,
        group_filter::hit_collides,
        &[0x2d_fa36, 0x2d_fa6d, 0x2d_fab4],
    ),
    site(
        0x2d_fae0,
        79,
        0x61dc689e91b8ddcb,
        group_filter::phantom_collides,
        &[],
    ),
    site(
        0x2d_fb30,
        112,
        0xac6d9cecd5539ec7,
        filter_lifetime::from_cinfo,
        &[],
    ),
    site(
        0x2d_fbf0,
        198,
        0x6c6adce5bb1f0e4f,
        filter_lifetime::construct,
        &[],
    ),
    site(
        0x2f_c0e0,
        56,
        0x80663dc5786692d2,
        list_shape::update,
        &[0x2f_c0ee],
    ),
    site(
        0x2f_c120,
        119,
        0x5fddc7673199070c,
        list_shape::aabb,
        &[0x2f_c144, 0x2f_c168],
    ),
    site(0x2f_c1b0, 18, 0x9d43e5a8d330a878, list_shape::next_key, &[]),
    site(
        0x2f_c1d0,
        13,
        0xcee2415b3c55e705,
        list_shape::child_shape,
        &[],
    ),
    site(
        0x2f_c1e0,
        14,
        0xc3da3d0c6e25e84f,
        list_shape::filter_info,
        &[],
    ),
    site(
        0x2f_c1f0,
        13,
        0xceb9795b3c334119,
        list_shape::acquire_child,
        &[],
    ),
    site(
        0x2f_c200,
        148,
        0x71bc205e9e5371a8,
        list_shape::cinfo,
        &[0x2f_c210, 0x2f_c23a, 0x2f_c260],
    ),
    site(
        0x2f_c2a0,
        122,
        0x013bfb3ccbd668f4,
        list_shape::set_shapes,
        &[0x2f_c2c6],
    ),
    site(
        0x2f_c320,
        111,
        0xf9cc2ee3da9c30fc,
        list_shape::construct,
        &[0x2f_c37b],
    ),
    site(
        0x2f_c390,
        143,
        0x9a1d4b1cc0434e00,
        list_shape::from_cinfo,
        &[0x2f_c40a],
    ),
    site(
        0x2f_c420,
        187,
        0xadc7a0288239705b,
        list_shape::destroy,
        &[0x2f_c46c, 0x2f_c49a, 0x2f_c4c4],
    ),
];
