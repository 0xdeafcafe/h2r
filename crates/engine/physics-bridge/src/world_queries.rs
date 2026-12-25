//! Queries and lifetimes of the Havok shapes that wrap another shape: the
//! transform shape, the MOPP and bounding-volume tree shapes and the
//! bounding-volume shape. Virtual and direct calls stay guest calls.

use crate::callback_abi::*;
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

mod forward;
mod lifetime;
mod records;
mod transform;

#[cfg(test)]
mod tests;

type Step = Result<TransferAbi, GuestFault>;
type Done = Result<(), GuestFault>;

/// The vtable every shape starts from.
const BASE_VTABLE: u32 = 0x45_53c8;
const TRANSFORM_VTABLE: u32 = 0x45_53f0;
/// The bounding-volume tree shape's own vtable and its tree base's.
const TREE_VTABLE: u32 = 0x45_5eb8;
const TREE_BASE_VTABLE: u32 = 0x45_5dc8;
const BOUNDING_VTABLE: u32 = 0x45_5f30;
/// The allocator global.
const MEMORY: u32 = 0x48_0118;
/// The unwind handlers.
const TRANSFORM_HANDLER: u32 = 0x37_3f08;
const CREATE_HANDLER: u32 = 0x37_3fab;
const TREE_HANDLER: u32 = 0x37_3fe8;

/// Every fixed callee and the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 16] = [
    (0x0d_c370, 0),
    (0x1e_b350, 0),
    (0x2d_a450, 8),
    (0x2d_a6e0, 8),
    (0x2d_ec70, 4),
    (0x2d_f1e0, 0),
    (0x2d_f210, 4),
    (0x2d_f670, 0),
    (0x2f_c4e0, 4),
    (0x2f_ff90, 0x14),
    (0x30_0150, 0xc),
    (0x30_08d0, 0xc),
    (0x30_09b0, 0),
    (0x30_09c0, 0),
    (0x30_1720, 0x14),
    (0x30_1800, 0x14),
];

pub(crate) const REFERENCES: [u32; 3] = [TRANSFORM_HANDLER, CREATE_HANDLER, TREE_HANDLER];

/// A body that runs on the vector machine, behind the adapter's signature.
macro_rules! body {
    ($body:path) => {
        |pc, cpu, mem| crate::shape_math::run($body, pc, cpu, mem)
    };
}

/// In address order.
#[rustfmt::skip]
pub(crate) static SITES: [Site; 24] = [
    site(0x2d_e7b0, 94, 0xe6c3_d35c_38ac_e995, lifetime::destroy_transform, &[0x2d_e7ef, 0x2d_e7fe]),
    site(0x2d_e810, 57, 0xd621_689f_cb07_8adb, body!(records::transform_info), &[0x2d_e81e]),
    site(0x2d_e850, 57, 0xbff3_ffa5_6d20_fe5e, forward::transform_bounds, &[0x2d_e86d, 0x2d_e882]),
    site(0x2d_e890, 79, 0x0891_a06e_88d2_f536, body!(records::transform_identity), &[]),
    site(0x2d_e8e0, 256, 0x0f89_5c13_34bf_17db, body!(transform::maximum_projection), &[0x2d_e95d]),
    site(0x2d_e9e0, 305, 0x87db_bf0e_43a9_65d8, body!(transform::cast_ray), &[0x2d_eae3, 0x2d_eb00]),
    site(0x2d_eb20, 336, 0xa853_6147_ddf5_2ac4, body!(transform::cast_ray_collect), &[0x2d_ec39, 0x2d_ec68]),
    site(0x2d_ec70, 74, 0x76c6_f176_4e2b_440e, body!(records::transform_construct), &[]),
    site(0x2d_f4c0, 96, 0xb421_2c10_4f4a_8460, lifetime::create_transform, &[0x2d_f4e5, 0x2d_f500]),
    site(0x2d_f5b0, 25, 0xbdba_cc54_de95_65f2, records::tree_info, &[0x2d_f5be]),
    site(0x2d_f5e0, 36, 0xd530_1221_2e88_9857, forward::query_sphere, &[0x2d_f5fe]),
    site(0x2d_f610, 44, 0x59f6_0166_654c_f5b0, forward::query_obb, &[0x2d_f636]),
    site(0x2d_f640, 36, 0x9506_d6c0_df27_260f, forward::query_aabb, &[0x2d_f65e]),
    site(0x2d_f670, 10, 0xc546_0bef_2ebe_a0ff, records::reset_query, &[]),
    site(0x2d_f680, 82, 0x0ad8_bec8_f359_d651, lifetime::destroy_tree, &[0x2d_f6b3, 0x2d_f6c2]),
    site(0x2d_f6e0, 59, 0x3e42_edec_60b6_6872, forward::tree_cast_ray, &[0x2d_f6f5, 0x2d_f712]),
    site(0x2d_f720, 57, 0x21c4_1720_2f99_e90e, forward::tree_cast_collect, &[0x2d_f735, 0x2d_f752]),
    site(0x2d_f760, 99, 0x818b_9a32_c43f_3eaf, lifetime::construct_tree, &[0x2d_f7af]),
    site(0x2d_f7d0, 111, 0xdb0d_0fa3_8b3e_001a, lifetime::construct_tree_record, &[0x2d_f82b]),
    site(0x2f_c500, 19, 0xb29b_a661_e9ed_8b09, records::tree_record, &[0x2f_c508]),
    site(0x2f_e170, 31, 0xc69d_39bd_86d0_67f8, records::bounding_info, &[0x2f_e17e]),
    site(0x2f_e1a0, 30, 0xaf45_8880_2844_0098, forward::bounding_cast_ray, &[0x2f_e1b8]),
    site(0x2f_e1c0, 59, 0xd35d_593d_2c3a_8c25, forward::bounding_cast_collect, &[0x2f_e1f5]),
    site(0x2f_e200, 55, 0x146e_6691_941c_3b4a, records::bounding_construct, &[]),
];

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

/// `inc word` and `dec word`, which keep CF.
fn step_word(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, at: u32, up: bool) -> Done {
    let before = word(cpu, mem, pc, at)?;
    let after = if up {
        before.wrapping_add(1)
    } else {
        before.wrapping_sub(1)
    };
    set_word(cpu, mem, pc, at, after)?;
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    if up {
        sub_flags(cpu, after.into(), 0, 16);
        let adjust = u32::from(before & 0xf == 0xf) << 4;
        let overflow = u32::from(before == 0x7fff) << 11;
        cpu.eflags |= adjust | overflow;
    } else {
        sub_flags(cpu, before.into(), 1, 16);
    }
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
    Ok(())
}

/// `push ebp; mov ebp, esp; and esp, -16`, then `sub esp, locals` when there
/// are any.
fn frame(cpu: &mut CpuAbi, mem: &mut Guest, entry: u32, locals: u32) -> Done {
    push_at(cpu, mem, entry, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    cpu.esp &= !0xf;
    logic_flags(cpu, cpu.esp);
    if locals != 0 {
        sub_flags(cpu, cpu.esp, locals, 32);
        cpu.esp = cpu.esp.wrapping_sub(locals);
    }
    Ok(())
}

/// `mov esp, ebp; pop ebp; ret pops`, starting at `pc`.
fn unframe(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, pops: u32) -> Step {
    cpu.esp = cpu.ebp;
    cpu.ebp = pop_at(cpu, mem, pc + 2)?;
    ret(cpu, mem, pc + 3, pops)
}

/// The five instructions at `entry` that link an unwind frame and reserve a
/// word: state -1, the handler and `fs:[0]`.
fn enter_frame(cpu: &mut CpuAbi, mem: &mut Guest, entry: u32, handler: u32) -> Done {
    push_at(cpu, mem, entry, u32::MAX)?;
    push_at(cpu, mem, entry + 2, handler)?;
    cpu.eax = read(cpu, mem, entry + 7, cpu.fs_base)?;
    push_at(cpu, mem, entry + 0xd, cpu.eax)?;
    write(cpu, mem, entry + 0xe, cpu.fs_base, cpu.esp)?;
    push_at(cpu, mem, entry + 0x15, cpu.ecx)
}

/// `add esp, 10h`.
fn drop_frame(cpu: &mut CpuAbi) {
    add_flags(cpu, cpu.esp, 0x10);
    cpu.esp = cpu.esp.wrapping_add(0x10);
}
