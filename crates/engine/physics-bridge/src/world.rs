//! `hkWorld`: the constraints and entities it takes in and drops, the island
//! merges those cause, the scratch buffers they use, its construction info and
//! the property list world objects share. Calls stay
//! guest calls. The deferred queues `0x30cda0`, `0x30f6b0` and `0x30fc30` are
//! hook points and are not here. See
//! docs/engine/sim-havok/sim-rewrite-havok.md.
//!
//! EIP is set to the retail instruction before each access, so a fault
//! reports it.

mod buffers;
mod cinfo;
mod compaction;
mod constraints;
mod entities;
mod merge_islands;
mod merge_pairs;
mod objects;
mod release;
#[cfg(test)]
mod tests;

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use crate::callback_abi::*;

type Step = Result<TransferAbi, GuestFault>;
type Done = Result<(), GuestFault>;
/// The register a retail loop keeps a value in.
type Register = fn(&mut CpuAbi) -> &mut u32;

const RESERVE: u32 = 0x2d_9160;
const RESERVE_MORE: u32 = 0x2d_91d0;
const KEEP_OBJECT: u32 = 0x27_9740;
const NEW_PAIR_BUFFER: u32 = 0x30_d9a0;
const FREE_PAIR_BUFFER: u32 = 0x30_da30;
const REQUEST_MERGE: u32 = 0x30_d160;
const ACTIVATE_ISLAND: u32 = 0x30_ccd0;
const CLEAN_CONSTRAINTS: u32 = 0x30_d320;
const CLEAN_ACTIONS: u32 = 0x30_d390;
const CLEAN_LISTENERS: u32 = 0x30_d400;
const REMOVE_FROM_BROAD_PHASE: u32 = 0x30_e140;
const REMOVE_FROM_SIMULATION: u32 = 0x30_e2c0;
const MERGE_SORTED_PAIRS: u32 = 0x30_ed40;
const MERGE_REQUESTED: u32 = 0x30_f6b0;
const DETACH_ACTIONS: u32 = 0x31_5c90;
const ISLAND_REMOVE_ENTITY: u32 = 0x31_6000;
const ISLAND_ADD_CONSTRAINT: u32 = 0x31_6cf0;
const ENTITY_REMOVED: u32 = 0x31_80f0;
const CONSTRAINT_ADDED: u32 = 0x31_8240;
const CONSTRAINT_REMOVED: u32 = 0x31_82b0;
const ISLAND_ACTIVATED: u32 = 0x31_8540;
const DESTRUCT_OBJECT: u32 = 0x30_d280;
const CONSTRUCT_WORLD: u32 = 0x31_01c0;
const UPDATE_FROM_INFO: u32 = 0x31_24c0;

/// Every fixed callee and the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 24] = [
    (RESERVE, 0),
    (RESERVE_MORE, 0),
    (KEEP_OBJECT, 0),
    (NEW_PAIR_BUFFER, 4),
    (FREE_PAIR_BUFFER, 0),
    (REQUEST_MERGE, 8),
    (ACTIVATE_ISLAND, 4),
    (CLEAN_CONSTRAINTS, 0),
    (CLEAN_ACTIONS, 0),
    (CLEAN_LISTENERS, 0),
    (REMOVE_FROM_BROAD_PHASE, 4),
    (REMOVE_FROM_SIMULATION, 4),
    (MERGE_SORTED_PAIRS, 0),
    (MERGE_REQUESTED, 0),
    (DETACH_ACTIONS, 0),
    (ISLAND_REMOVE_ENTITY, 4),
    (ISLAND_ADD_CONSTRAINT, 4),
    (ENTITY_REMOVED, 0),
    (CONSTRAINT_ADDED, 0),
    (CONSTRAINT_REMOVED, 0),
    (ISLAND_ACTIVATED, 0),
    (DESTRUCT_OBJECT, 0),
    (CONSTRUCT_WORLD, 8),
    (UPDATE_FROM_INFO, 4),
];

/// The unwind handlers the framed bodies register.
pub(crate) const REFERENCES: [u32; 6] = [
    0x37_5368, 0x37_5388, 0x37_54d8, 0x37_5348, 0x37_57cb, 0x37_59b3,
];

/// The global holding the allocator object.
const MEMORY: u32 = 0x48_0118;
const CAPACITY_MASK: u32 = 0x7fff_ffff;

/// In address order.
#[rustfmt::skip]
pub(crate) static SITES: [Site; 28] = [
    site(0x30_ca30, 128, 0x73d5_19db_6d5b_3d94, constraints::remove_constraint, &[0x30_ca5a, 0x30_ca99, 0x30_caa4]),
    site(0x30_ccd0, 118, 0xc105_231b_fe99_c92d, constraints::activate_island, &[0x30_ccef, 0x30_cd3a]),
    site(0x30_cd50, 65, 0x25c2_5dfe_9cd8_4e08, constraints::queue_listener_cleanup, &[0x30_cd7a]),
    site(0x30_d130, 37, 0xe1c2_6c61_0895_a421, release::element_array, &[0x30_d153]),
    site(0x30_d160, 79, 0x37f0_8a2f_df0e_fcf0, constraints::request_merge, &[0x30_d189]),
    site(0x30_d250, 40, 0xa9c1_82d6_3c0a_6d62, release::delete_object, &[0x30_d258, 0x30_d272]),
    site(0x30_d2b0, 106, 0x77b0_01b2_26e6_ae8f, constraints::add_constraint, &[0x30_d2d5, 0x30_d2f0, 0x30_d2f8, 0x30_d307, 0x30_d30e]),
    site(0x30_d320, 105, 0x8e68_9b04_3680_d72a, compaction::constraints, &[0x30_d37f]),
    site(0x30_d390, 105, 0xc9ae_bc89_9ad0_4892, compaction::actions, &[0x30_d3ef]),
    site(0x30_d400, 119, 0xce5c_9abc_99c2_55fc, compaction::listeners, &[0x30_d45f, 0x30_d46c]),
    site(0x30_d870, 143, 0x6728_65c4_930b_1111, buffers::construct_array, &[0x30_d8c1]),
    site(0x30_d900, 155, 0xdd09_afaf_58fe_22fb, buffers::destroy_array, &[0x30_d950, 0x30_d98a]),
    site(0x30_d9a0, 144, 0xd52f_3496_cc30_390b, buffers::construct, &[0x30_d9f2]),
    site(0x30_da30, 154, 0x10f5_9153_134c_91da, buffers::destroy, &[0x30_da7f, 0x30_dab9]),
    site(0x30_dc80, 92, 0x0b97_5cb5_9c02_a4e4, buffers::destroy_collector, &[0x30_dcc6]),
    site(0x30_e2c0, 234, 0x2fdd_3372_bcd6_0c25, entities::remove_from_simulation, &[0x30_e2db, 0x30_e337, 0x30_e35e, 0x30_e378, 0x30_e38f]),
    site(0x30_ed40, 746, 0xd4e2_43b6_12b2_3008, merge_pairs::merge, &[0x30_ed68, 0x30_ed93, 0x30_edff, 0x30_eed9, 0x30_eee0, 0x30_ef6f, 0x30_f018]),
    site(0x30_f030, 620, 0xd618_acef_0914_2beb, merge_islands::merge, &[0x30_f057, 0x30_f066, 0x30_f073, 0x30_f09e, 0x30_f103, 0x30_f16c, 0x30_f207, 0x30_f293]),
    site(0x30_f800, 194, 0x9875_93b0_43a0_8432, entities::remove, &[0x30_f830, 0x30_f860, 0x30_f86c, 0x30_f873, 0x30_f879, 0x30_f884, 0x30_f895, 0x30_f8b6]),
    site(0x31_1120, 26, 0x17e7_35be_6f8b_52b7, release::small_info, &[0x31_1138]),
    site(0x31_1140, 89, 0x0be3_5813_9310_1bdd, cinfo::create_world, &[0x31_1168, 0x31_118a]),
    site(0x31_11d0, 197, 0x3596_5b1f_025d_60a9, cinfo::construct, &[]),
    site(0x31_23a0, 138, 0xa0e9_a1d5_0c18_b1e7, objects::remove_property, &[]),
    site(0x31_2430, 131, 0xd307_f3a0_8a61_896b, objects::get_info, &[0x31_2468]),
    site(0x31_24c0, 104, 0x09c4_fd44_e9da_ca5b, objects::update_from_info, &[0x31_24f6]),
    site(0x31_2530, 85, 0xecb3_e90c_e9dd_6fc8, objects::add_property, &[0x31_256d]),
    site(0x31_2590, 154, 0xee4d_f438_6298_dad8, objects::construct, &[0x31_2615]),
    site(0x31_8950, 26, 0xde0a_d629_2776_6bc4, release::small_object, &[0x31_8968]),
];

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

fn less(a: u32, b: u32) -> bool {
    (a as i32) < (b as i32)
}

/// `cmp a, b`, then `jl`.
fn compare_less(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    less(a, b)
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

/// `inc word [at]`, which keeps CF.
fn increment_word(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, at: u32) -> Done {
    let before = word(cpu, mem, pc, at)?;
    set_word(cpu, mem, pc, at, before.wrapping_add(1))?;
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    sub_flags(cpu, before.wrapping_add(1).into(), 0, 16);
    let adjust = u32::from(before & 0xf == 0xf) << 4;
    let overflow = u32::from(before == 0x7fff) << 11;
    cpu.eflags |= adjust | overflow | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
    Ok(())
}

/// `dec word [at]`, which keeps CF.
fn decrement_word(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, at: u32) -> Done {
    let before = word(cpu, mem, pc, at)?;
    set_word(cpu, mem, pc, at, before.wrapping_sub(1))?;
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    sub_flags(cpu, before.into(), 1, 16);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
    Ok(())
}

/// A call through `[table + slot]`.
fn virtual_call(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    table: u32,
    slot: u32,
    resume: u32,
) -> Step {
    let target = read(cpu, mem, pc, table.wrapping_add(slot))?;
    call(cpu, mem, pc, target, resume)
}

/// The five instructions at `entry` that link an unwind frame: state -1, the
/// handler and `fs:[0]`.
fn enter_frame(cpu: &mut CpuAbi, mem: &mut Guest, entry: u32, handler: u32) -> Done {
    push_at(cpu, mem, entry, u32::MAX)?;
    push_at(cpu, mem, entry + 2, handler)?;
    cpu.eax = read(cpu, mem, entry + 7, cpu.fs_base)?;
    push_at(cpu, mem, entry + 0xd, cpu.eax)?;
    write(cpu, mem, entry + 0xe, cpu.fs_base, cpu.esp)
}

/// Appending to an array with ECX elements and EAX as its capacity word: asks
/// for room for `size`-byte elements when it is full. The first push is at `pc`.
fn reserve_if_full(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    size: u32,
    array: u32,
    pc: u32,
) -> Result<Option<TransferAbi>, GuestFault> {
    cpu.eax = and(cpu, cpu.eax, CAPACITY_MASK);
    sub_flags(cpu, cpu.ecx, cpu.eax, 32);
    if cpu.ecx != cpu.eax {
        return Ok(None);
    }
    push_at(cpu, mem, pc, size)?;
    push_at(cpu, mem, pc + 2, array)?;
    call(cpu, mem, pc + 3, RESERVE_MORE, pc + 8).map(Some)
}

/// Resizing an array with EAX as its capacity word to hold `want` elements of
/// `size` bytes: asks for the larger of `want` and twice the capacity. The
/// first push is at `pc`.
fn reserve_for(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    want: u32,
    size: u32,
    array: u32,
    pc: u32,
) -> Result<Option<TransferAbi>, GuestFault> {
    cpu.eax = and(cpu, cpu.eax, CAPACITY_MASK);
    if !compare_less(cpu, cpu.eax, want) {
        return Ok(None);
    }
    cpu.eax = add(cpu, cpu.eax, cpu.eax);
    if !compare_less(cpu, want, cpu.eax) {
        cpu.eax = want;
    }
    push_at(cpu, mem, pc, size)?;
    push_at(cpu, mem, pc + 2, cpu.eax)?;
    push_at(cpu, mem, pc + 3, array)?;
    call(cpu, mem, pc + 4, RESERVE, pc + 9).map(Some)
}
