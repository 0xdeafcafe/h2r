//! The simulation island (`hkSimulationIsland`): its size totals, the entities,
//! constraints and actions it owns, its broad phase pairs and its lifetime.
//! Calls stay guest calls. The integrate step `0x316a20` is a hook point and is
//! not here. See docs/engine/sim-havok/sim-rewrite-havok.md.
//!
//! EIP is set to the retail instruction before each access, so a fault
//! reports it.

mod lifetime;
mod members;
mod pairs;
mod sizes;
mod step_pairs;

use crate::callback_abi::*;
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

const RESERVE_MORE: u32 = 0x2d_91d0;
const KEEP_CONSTRAINT: u32 = 0x27_9740;
const WAKE_ISLAND: u32 = 0x30_ccd0;
const MERGE_ISLANDS: u32 = 0x30_d160;
const NEW_BROAD_PHASE_PAIR: u32 = 0x31_6c50;
const DESTRUCTOR: u32 = 0x31_7280;
const PAIR_BUFFER_CTOR: u32 = 0x30_d9a0;
const PAIR_BUFFER_DTOR: u32 = 0x30_da30;
const SORT_PAIRS: u32 = 0x37_2b50;
const UPDATE_PAIRS: u32 = 0x37_28c0;
const MEMBER_DTOR: u32 = 0x30_c640;

/// Every fixed callee and the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 11] = [
    (RESERVE_MORE, 0),
    (KEEP_CONSTRAINT, 0),
    (WAKE_ISLAND, 4),
    (MERGE_ISLANDS, 8),
    (NEW_BROAD_PHASE_PAIR, 4),
    (DESTRUCTOR, 0),
    (PAIR_BUFFER_CTOR, 4),
    (PAIR_BUFFER_DTOR, 0),
    (SORT_PAIRS, 0),
    (UPDATE_PAIRS, 20),
    (MEMBER_DTOR, 0),
];

/// The unwind handlers the three framed bodies register.
pub(crate) const REFERENCES: [u32; 3] = [0x37_5ca8, 0x37_5d34, 0x37_5d48];

/// The global holding the allocator object.
const MEMORY: u32 = 0x48_0118;

// In address order.
pub(crate) static SITES: [Site; 20] = [
    site(
        0x31_5f60,
        68,
        0x74d112dd6afb6fcf,
        sizes::add_constraint_sizes,
        &[],
    ),
    site(
        0x31_5fb0,
        37,
        0x0fc56346653ea70b,
        sizes::remove_constraint_sizes,
        &[],
    ),
    site(
        0x31_5fe0,
        15,
        0x206bf5a9f272564f,
        sizes::add_motion_size,
        &[],
    ),
    site(
        0x31_5ff0,
        15,
        0x6cd316e310b73927,
        sizes::remove_motion_size,
        &[],
    ),
    site(
        0x31_6000,
        82,
        0xa0ec3b9ee40e5794,
        members::remove_entity,
        &[0x31_6041, 0x31_6049],
    ),
    site(
        0x31_6060,
        164,
        0x5c02d4b9870f13d6,
        members::remove_constraint,
        &[0x31_60b4, 0x31_60c1, 0x31_60dd, 0x31_60fb],
    ),
    site(
        0x31_6110,
        680,
        0x439c1d56dcb786de,
        pairs::remove_collision_pair,
        &[0x31_61fe, 0x31_6205, 0x31_636c, 0x31_6374],
    ),
    site(
        0x31_69c0,
        85,
        0xb90ad2673ab8a35b,
        members::remove_action,
        &[],
    ),
    site(
        0x31_6c50,
        64,
        0x49890156de889e02,
        members::new_broad_phase_pair,
        &[0x31_6c6c],
    ),
    site(
        0x31_6c90,
        81,
        0xb2934ace0fe93707,
        members::add_entity,
        &[0x31_6cb6, 0x31_6cd5, 0x31_6cdb],
    ),
    site(
        0x31_6cf0,
        97,
        0x879db6139e0c4e33,
        members::add_constraint,
        &[0x31_6d12, 0x31_6d34, 0x31_6d41],
    ),
    site(
        0x31_6d60,
        56,
        0xf123b15cdc356f5f,
        members::add_action,
        &[0x31_6d7e],
    ),
    site(
        0x31_6da0,
        40,
        0xe46d9fb975d484c4,
        lifetime::release_elements,
        &[0x31_6dc6],
    ),
    site(
        0x31_6dd0,
        644,
        0x6a964a4175c2239b,
        pairs::add_collision_pair,
        &[
            0x31_6f1a, 0x31_6f33, 0x31_6f55, 0x31_6f75, 0x31_6f8e, 0x31_6f97, 0x31_6fb5, 0x31_6fdc,
            0x31_6ff4, 0x31_7015, 0x31_7043,
        ],
    ),
    site(
        0x31_7100,
        160,
        0xb0059d7def5397e0,
        lifetime::release_buffer,
        &[0x31_7152, 0x31_718f],
    ),
    site(0x31_71a0, 194, 0xa17ac79e8c0b28bb, lifetime::construct, &[]),
    site(
        0x31_7280,
        356,
        0x77b33aff05d8189d,
        lifetime::destruct,
        &[
            0x31_72dc, 0x31_7308, 0x31_732e, 0x31_7354, 0x31_737a, 0x31_73a0, 0x31_73c6,
        ],
    ),
    site(
        0x31_73f0,
        487,
        0x4245d8640ba44af6,
        step_pairs::add_and_remove_pairs,
        &[
            0x31_742d, 0x31_7438, 0x31_744a, 0x31_74b8, 0x31_7561, 0x31_7576, 0x31_75c2,
        ],
    ),
    site(
        0x31_7fe0,
        40,
        0xd37bac927c6783b9,
        lifetime::delete,
        &[0x31_7fe8, 0x31_8002],
    ),
    site(
        0x37_5cc8,
        39,
        0xad85e03811611f84,
        lifetime::unwind_member,
        &[],
    ),
];

type Register = fn(&mut CpuAbi) -> &mut u32;

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn sub(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(cpu, a, b, 32);
    a.wrapping_sub(b)
}

fn and(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(cpu, a & b);
    a & b
}

/// `inc`, which keeps CF.
fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(cpu, a);
    a.wrapping_add(1)
}

/// `test` of one byte.
fn test_byte(cpu: &mut CpuAbi, value: u8) -> bool {
    logic_flags(cpu, value as i8 as u32);
    value != 0
}

/// `shl value, count` for `1 < count < 32`: OF is undefined.
fn shl(cpu: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = value << count;
    logic_flags(cpu, result);
    cpu.eflags |= value >> (32 - count) & 1;
    cpu.eflags_defined &= !0x800;
    result
}

/// `sar value, count` for `1 < count < 32`: OF is undefined.
fn sar(cpu: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = ((value as i32) >> count) as u32;
    logic_flags(cpu, result);
    cpu.eflags |= value >> (count - 1) & 1;
    cpu.eflags_defined &= !0x800;
    result
}

/// `inc word`, which keeps CF.
fn inc_word_flags(cpu: &mut CpuAbi, before: u16) {
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    sub_flags(cpu, before.wrapping_add(1).into(), 0, 16);
    let adjust = u32::from(before & 0xf == 0xf) << 4;
    let overflow = u32::from(before == 0x7fff) << 11;
    cpu.eflags |= adjust | overflow | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
}

fn less(a: u32, b: u32) -> bool {
    (a as i32) < (b as i32)
}

/// A call through `[table + slot]`.
fn virtual_call(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    table: u32,
    slot: u32,
    resume: u32,
) -> Result<TransferAbi, GuestFault> {
    let target = read(cpu, mem, pc, table.wrapping_add(slot))?;
    call(cpu, mem, pc, target, resume)
}

/// Copies one 16-byte pair record, a word at a time through `scratch`; the
/// last word goes through `last`, which held the source. `load_to`, when
/// present, is the destination register's reload `(pc, address)`, which
/// retail places after the first load.
#[allow(clippy::too_many_arguments)]
fn copy_record(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    source: u32,
    load_to: (u32, u32),
    destination: Register,
    scratch: Register,
    last: Register,
    pcs: [u32; 8],
) -> Result<(), GuestFault> {
    for word in 0..4u32 {
        let from = source.wrapping_add(word * 4);
        let value = read(cpu, mem, pcs[word as usize * 2], from)?;
        let through = if word == 3 { last } else { scratch };
        *through(cpu) = value;
        if word == 0 {
            let to = read(cpu, mem, load_to.0, load_to.1)?;
            *destination(cpu) = to;
        }
        let to = destination(cpu).wrapping_add(word * 4);
        write(cpu, mem, pcs[word as usize * 2 + 1], to, value)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
