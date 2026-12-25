//! `hkListShape`: an `hkArray` of `{ shape, filter info }` children.

use super::{FREE, MAP_CLASS, MEMORY, Step, link_unwind, vcall};
use crate::callback_abi::*;
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

const MEM_SIZE: u32 = 4;
const REFERENCES: u32 = 6;
const USER_DATA: u32 = 8;
const CHILDREN: u32 = 0xc;
const SIZE: u32 = 0x10;
const CAPACITY: u32 = 0x14;
const INLINE: u32 = 0x18;
/// Four children, stored inline.
const INLINE_CAPACITY: u32 = 0x8000_0004;
const CAPACITY_MASK: u32 = 0x7fff_ffff;

const VTABLE: u32 = 0x45_5e00;
const CONVEX_VTABLE: u32 = 0x45_53c8;
const COLLECTION_VTABLE: u32 = 0x45_2c1c;
const OBJECT_VTABLE: u32 = 0x45_2c30;
pub(super) const CONSTRUCT_UNWIND: u32 = 0x37_4e93;
pub(super) const DESTROY_UNWIND: u32 = 0x37_4ebb;

const UPDATE_SHAPE: u32 = 0x2d_f200;
const SHAPE_CINFO: u32 = 0x2d_f210;
const RESERVE: u32 = 0x2d_9160;
const SET_SHAPES: u32 = 0x2f_c2a0;
const REMOVE_REFERENCE: u32 = 0x2d_7240;
/// The child shape's `calcAabb` slot.
const AABB: u32 = 0x18;

fn child(data: u32, index: u32, field: u32) -> u32 {
    data.wrapping_add(index.wrapping_mul(8)).wrapping_add(field)
}

fn word_at(base: u32, index: u32) -> u32 {
    base.wrapping_add(index.wrapping_mul(4))
}

fn add_esp(cpu: &mut CpuAbi, bytes: u32) {
    add_flags(cpu, cpu.esp, bytes);
    cpu.esp = cpu.esp.wrapping_add(bytes);
}

/// `hkArray`'s grow, inlined three times, from `and eax, 0x7fffffff` with
/// the capacity word in EAX: reserves at least `count`, doubling.
fn reserve(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    at: u32,
    count: u32,
    array: u32,
    stride: u32,
) -> Result<Option<TransferAbi>, GuestFault> {
    cpu.eax &= CAPACITY_MASK;
    sub_flags(cpu, cpu.eax, count, 32);
    if cpu.eax as i32 >= count as i32 {
        return Ok(None);
    }
    add_flags(cpu, cpu.eax, cpu.eax);
    cpu.eax = cpu.eax.wrapping_add(cpu.eax);
    sub_flags(cpu, count, cpu.eax, 32);
    if count as i32 >= cpu.eax as i32 {
        cpu.eax = count;
    }
    push_at(cpu, mem, at + 0x11, stride)?;
    push_at(cpu, mem, at + 0x13, cpu.eax)?;
    push_at(cpu, mem, at + 0x14, array)?;
    call(cpu, mem, at + 0x15, RESERVE, at + 0x1a).map(Some)
}

/// Takes the cinfo's filter infos when there is one per child.
pub(super) fn update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2f_c0e0 {
        push_at(cpu, mem, pc, cpu.esi)?;
        push_at(cpu, mem, 0x2f_c0e1, cpu.edi)?;
        cpu.edi = stack(cpu, mem, 0x2f_c0e2, 0xc)?;
        push_at(cpu, mem, 0x2f_c0e6, cpu.edi)?;
        cpu.esi = cpu.ecx;
        return call(cpu, mem, 0x2f_c0e9, UPDATE_SHAPE, 0x2f_c0ee);
    }
    cpu.ecx = read(cpu, mem, pc, cpu.esi.wrapping_add(SIZE))?;
    let infos = read(cpu, mem, 0x2f_c0f1, cpu.edi.wrapping_add(0x14))?;
    sub_flags(cpu, infos, cpu.ecx, 32);
    if infos == cpu.ecx {
        cpu.eax = zero(cpu);
        logic_flags(cpu, cpu.ecx);
        if cpu.ecx as i32 > 0 {
            push_at(cpu, mem, 0x2f_c0fc, cpu.ebx)?;
            // A counted loop up to the child count.
            loop {
                cpu.edx = read(cpu, mem, 0x2f_c100, cpu.edi.wrapping_add(0x10))?;
                cpu.edx = read(cpu, mem, 0x2f_c103, word_at(cpu.edx, cpu.eax))?;
                cpu.ebx = read(cpu, mem, 0x2f_c106, cpu.esi.wrapping_add(CHILDREN))?;
                write(cpu, mem, 0x2f_c109, child(cpu.ebx, cpu.eax, 4), cpu.edx)?;
                inc_flags(cpu, cpu.eax);
                cpu.eax = cpu.eax.wrapping_add(1);
                sub_flags(cpu, cpu.eax, cpu.ecx, 32);
                if cpu.eax as i32 >= cpu.ecx as i32 {
                    break;
                }
            }
            cpu.ebx = pop_at(cpu, mem, 0x2f_c112)?;
        }
    }
    cpu.edi = pop_at(cpu, mem, 0x2f_c113)?;
    cpu.esi = pop_at(cpu, mem, 0x2f_c114)?;
    ret(cpu, mem, 0x2f_c115, 4)
}

/// An aligned 16-byte load; `None` is retail's `#GP`.
fn vector(cpu: &mut CpuAbi, mem: &Guest, pc: u32, at: u32) -> Result<Option<u128>, GuestFault> {
    cpu.eip = pc;
    if at & 0xf != 0 {
        return Ok(None);
    }
    Ok(Some(u128::from_le_bytes(mem.read(at)?)))
}

type Packed = fn(&mut u32, u128, u128) -> Result<u128, simd::Xm>;

/// Folds the child's box at `[esp + 0x10]` into the one at ESI: `minps` on
/// the lower corner, `maxps` on the upper.
fn merge(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<Option<TransferAbi>, GuestFault> {
    macro_rules! load {
        ($register:literal, $pc:expr, $at:expr) => {{
            let at = $at;
            let Some(value) = vector(cpu, mem, $pc, at)? else {
                return Ok(Some(GENERAL_PROTECTION));
            };
            cpu.xmm[$register] = value.to_le_bytes();
        }};
    }
    load!(0, 0x2f_c168, cpu.esp.wrapping_add(0x10));
    let corners: [(u32, Packed, [u32; 3]); 2] = [
        (0, simd::minps, [0x2f_c16d, 0x2f_c170, 0x2f_c178]),
        (0x10, simd::maxps, [0x2f_c17b, 0x2f_c17f, 0x2f_c182]),
    ];
    for (offset, operation, [load, combine, store]) in corners {
        let at = cpu.esi.wrapping_add(offset);
        load!(1, load, at);
        let [theirs, ours] = [0, 1].map(|x| u128::from_le_bytes(cpu.xmm[x]));
        cpu.eip = combine;
        let Ok(result) = operation(&mut cpu.mxcsr, ours, theirs) else {
            return Ok(Some(SIMD_EXCEPTION));
        };
        cpu.xmm[1] = result.to_le_bytes();
        if offset == 0 {
            load!(0, 0x2f_c173, cpu.esp.wrapping_add(0x20));
        }
        cpu.eip = store;
        mem.write(at, result.to_le_bytes())?;
    }
    Ok(None)
}

/// The union of the children's boxes.
pub(super) fn aabb(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2f_c120 => {
            push_at(cpu, mem, pc, cpu.ebp)?;
            cpu.ebp = cpu.esp;
            cpu.esp &= !0xf;
            logic_flags(cpu, cpu.esp);
            sub_flags(cpu, cpu.esp, 0x24, 32);
            cpu.esp = cpu.esp.wrapping_sub(0x24);
            push_at(cpu, mem, 0x2f_c129, cpu.ebx)?;
            push_at(cpu, mem, 0x2f_c12a, cpu.esi)?;
            cpu.esi = read(cpu, mem, 0x2f_c12b, cpu.ebp.wrapping_add(0x10))?;
            push_at(cpu, mem, 0x2f_c12e, cpu.edi)?;
            cpu.edi = cpu.ecx;
            cpu.eax = read(cpu, mem, 0x2f_c131, cpu.edi.wrapping_add(CHILDREN))?;
            cpu.ecx = read(cpu, mem, 0x2f_c134, cpu.eax)?;
            cpu.eax = read(cpu, mem, 0x2f_c136, cpu.ebp.wrapping_add(0xc))?;
            cpu.edx = read(cpu, mem, 0x2f_c139, cpu.ecx)?;
            push_at(cpu, mem, 0x2f_c13b, cpu.esi)?;
            push_at(cpu, mem, 0x2f_c13c, cpu.eax)?;
            cpu.eax = read(cpu, mem, 0x2f_c13d, cpu.ebp.wrapping_add(8))?;
            push_at(cpu, mem, 0x2f_c140, cpu.eax)?;
            vcall(cpu, mem, 0x2f_c141, cpu.edx, AABB, 0x2f_c144)
        }
        0x2f_c144 => {
            cpu.eax = read(cpu, mem, pc, cpu.edi.wrapping_add(SIZE))?;
            cpu.ebx = 1;
            sub_flags(cpu, cpu.eax, cpu.ebx, 32);
            if cpu.eax as i32 <= 1 {
                return aabb_done(cpu, mem);
            }
            child_aabb(cpu, mem)
        }
        _ => {
            if let Some(signal) = merge(cpu, mem)? {
                return Ok(signal);
            }
            cpu.eax = read(cpu, mem, 0x2f_c186, cpu.edi.wrapping_add(SIZE))?;
            inc_flags(cpu, cpu.ebx);
            cpu.ebx = cpu.ebx.wrapping_add(1);
            sub_flags(cpu, cpu.ebx, cpu.eax, 32);
            if (cpu.ebx as i32) < cpu.eax as i32 {
                child_aabb(cpu, mem)
            } else {
                aabb_done(cpu, mem)
            }
        }
    }
}

fn child_aabb(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = read(cpu, mem, 0x2f_c150, cpu.edi.wrapping_add(CHILDREN))?;
    cpu.ecx = read(cpu, mem, 0x2f_c153, child(cpu.ecx, cpu.ebx, 0))?;
    cpu.edx = read(cpu, mem, 0x2f_c156, cpu.ecx)?;
    cpu.eax = cpu.esp.wrapping_add(0x10);
    push_at(cpu, mem, 0x2f_c15c, cpu.eax)?;
    cpu.eax = read(cpu, mem, 0x2f_c15d, cpu.ebp.wrapping_add(0xc))?;
    push_at(cpu, mem, 0x2f_c160, cpu.eax)?;
    cpu.eax = read(cpu, mem, 0x2f_c161, cpu.ebp.wrapping_add(8))?;
    push_at(cpu, mem, 0x2f_c164, cpu.eax)?;
    vcall(cpu, mem, 0x2f_c165, cpu.edx, AABB, 0x2f_c168)
}

fn aabb_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop_at(cpu, mem, 0x2f_c18e)?;
    cpu.esi = pop_at(cpu, mem, 0x2f_c18f)?;
    cpu.ebx = pop_at(cpu, mem, 0x2f_c190)?;
    cpu.esp = cpu.ebp;
    cpu.ebp = pop_at(cpu, mem, 0x2f_c193)?;
    ret(cpu, mem, 0x2f_c194, 12)
}

/// Keys are child indices; -1 ends them.
pub(super) fn next_key(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = stack(cpu, mem, pc, 4)?;
    cpu.edx = read(cpu, mem, 0x2f_c1b4, cpu.ecx.wrapping_add(SIZE))?;
    inc_flags(cpu, cpu.eax);
    cpu.eax = cpu.eax.wrapping_add(1);
    sub_flags(cpu, cpu.eax, cpu.edx, 32);
    if cpu.eax as i32 >= cpu.edx as i32 {
        cpu.eax = u32::MAX;
        logic_flags(cpu, cpu.eax);
    }
    ret(cpu, mem, 0x2f_c1bf, 4)
}

/// `children[key].field`.
fn child_word(cpu: &mut CpuAbi, mem: &mut Guest, entry: u32, field: u32, pops: u32) -> Step {
    cpu.eax = read(cpu, mem, entry, cpu.ecx.wrapping_add(CHILDREN))?;
    cpu.ecx = stack(cpu, mem, entry + 3, 4)?;
    cpu.eax = read(cpu, mem, entry + 7, child(cpu.eax, cpu.ecx, field))?;
    // A displacement makes the load one byte longer.
    ret(cpu, mem, entry + 0xa + u32::from(field != 0), pops)
}

pub(super) fn child_shape(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    child_word(cpu, mem, pc, 0, 8)
}

pub(super) fn filter_info(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    child_word(cpu, mem, pc, 4, 4)
}

pub(super) fn acquire_child(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    child_word(cpu, mem, pc, 0, 4)
}

/// Splits the children into the cinfo's shape and filter info arrays.
pub(super) fn cinfo(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2f_c200 => {
            push_at(cpu, mem, pc, cpu.ebx)?;
            cpu.ebx = stack(cpu, mem, 0x2f_c201, 8)?;
            push_at(cpu, mem, 0x2f_c205, cpu.ebp)?;
            push_at(cpu, mem, 0x2f_c206, cpu.esi)?;
            push_at(cpu, mem, 0x2f_c207, cpu.edi)?;
            push_at(cpu, mem, 0x2f_c208, cpu.ebx)?;
            cpu.edi = cpu.ecx;
            call(cpu, mem, 0x2f_c20b, SHAPE_CINFO, 0x2f_c210)
        }
        0x2f_c210 => {
            write(cpu, mem, pc, cpu.ebx.wrapping_add(8), 0)?;
            cpu.eax = read(cpu, mem, 0x2f_c217, cpu.ebx.wrapping_add(0xc))?;
            cpu.esi = read(cpu, mem, 0x2f_c21a, cpu.edi.wrapping_add(SIZE))?;
            cpu.ebp = cpu.ebx.wrapping_add(4);
            match reserve(cpu, mem, 0x2f_c220, cpu.esi, cpu.ebp, 4)? {
                Some(transfer) => Ok(transfer),
                None => infos_array(cpu, mem),
            }
        }
        0x2f_c23a => {
            add_esp(cpu, 0xc);
            infos_array(cpu, mem)
        }
        _ => {
            add_esp(cpu, 0xc);
            split(cpu, mem)
        }
    }
}

fn infos_array(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    add_flags(cpu, cpu.ebx, 0x10);
    cpu.ebx = cpu.ebx.wrapping_add(0x10);
    write(cpu, mem, 0x2f_c240, cpu.ebp.wrapping_add(4), cpu.esi)?;
    cpu.eax = read(cpu, mem, 0x2f_c243, cpu.ebx.wrapping_add(8))?;
    match reserve(cpu, mem, 0x2f_c246, cpu.esi, cpu.ebx, 4)? {
        Some(transfer) => Ok(transfer),
        None => split(cpu, mem),
    }
}

fn split(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = zero(cpu);
    logic_flags(cpu, cpu.esi);
    write(cpu, mem, 0x2f_c267, cpu.ebx.wrapping_add(4), cpu.esi)?;
    if cpu.esi as i32 > 0 {
        // A counted loop up to the child count.
        loop {
            cpu.ecx = read(cpu, mem, 0x2f_c270, cpu.edi.wrapping_add(CHILDREN))?;
            cpu.ecx = read(cpu, mem, 0x2f_c273, child(cpu.ecx, cpu.eax, 0))?;
            cpu.edx = read(cpu, mem, 0x2f_c276, cpu.ebp)?;
            write(cpu, mem, 0x2f_c279, word_at(cpu.edx, cpu.eax), cpu.ecx)?;
            cpu.edx = read(cpu, mem, 0x2f_c27c, cpu.edi.wrapping_add(CHILDREN))?;
            cpu.edx = read(cpu, mem, 0x2f_c27f, child(cpu.edx, cpu.eax, 4))?;
            cpu.ecx = read(cpu, mem, 0x2f_c283, cpu.ebx)?;
            write(cpu, mem, 0x2f_c285, word_at(cpu.ecx, cpu.eax), cpu.edx)?;
            inc_flags(cpu, cpu.eax);
            cpu.eax = cpu.eax.wrapping_add(1);
            sub_flags(cpu, cpu.eax, cpu.esi, 32);
            if cpu.eax as i32 >= cpu.esi as i32 {
                break;
            }
        }
    }
    cpu.edi = pop_at(cpu, mem, 0x2f_c28d)?;
    cpu.esi = pop_at(cpu, mem, 0x2f_c28e)?;
    cpu.ebp = pop_at(cpu, mem, 0x2f_c28f)?;
    cpu.ebx = pop_at(cpu, mem, 0x2f_c290)?;
    ret(cpu, mem, 0x2f_c291, 4)
}

/// `setShapes(shapes, count, filterInfos)`: stores the non-null shapes and
/// takes a reference on each.
pub(super) fn set_shapes(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == SET_SHAPES {
        cpu.eax = read(cpu, mem, pc, cpu.ecx.wrapping_add(CAPACITY))?;
        push_at(cpu, mem, 0x2f_c2a3, cpu.esi)?;
        cpu.esi = cpu.ecx.wrapping_add(CHILDREN);
        push_at(cpu, mem, 0x2f_c2a7, cpu.edi)?;
        cpu.edi = stack(cpu, mem, 0x2f_c2a8, 0x10)?;
        if let Some(transfer) = reserve(cpu, mem, 0x2f_c2ac, cpu.edi, cpu.esi, 8)? {
            return Ok(transfer);
        }
    } else {
        add_esp(cpu, 0xc);
    }
    cpu.ecx = zero(cpu);
    logic_flags(cpu, cpu.edi);
    write(cpu, mem, 0x2f_c2cd, cpu.esi.wrapping_add(4), cpu.edi)?;
    if cpu.edi as i32 > 0 {
        copy_shapes(cpu, mem)?;
    }
    cpu.edi = pop_at(cpu, mem, 0x2f_c315)?;
    cpu.esi = pop_at(cpu, mem, 0x2f_c316)?;
    ret(cpu, mem, 0x2f_c317, 12)
}

/// The count's argument slot holds the infos' distance from the shapes, so
/// one cursor in EDX walks both.
fn copy_shapes(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.edx = stack(cpu, mem, 0x2f_c2d2, 0xc)?;
    push_at(cpu, mem, 0x2f_c2d6, cpu.ebx)?;
    cpu.ebx = stack(cpu, mem, 0x2f_c2d7, 0x18)?;
    cpu.eax = cpu.ebx.wrapping_sub(cpu.edx);
    push_at(cpu, mem, 0x2f_c2df, cpu.ebp)?;
    write(cpu, mem, 0x2f_c2e0, cpu.esp.wrapping_add(0x18), cpu.eax)?;
    // A counted loop up to EDI.
    loop {
        cpu.eax = read(cpu, mem, 0x2f_c2e4, cpu.edx)?;
        if test(cpu, cpu.eax) {
            logic_flags(cpu, cpu.ebx);
            cpu.ebp = read(cpu, mem, 0x2f_c2ec, cpu.esi)?;
            write(cpu, mem, 0x2f_c2ee, child(cpu.ebp, cpu.ecx, 0), cpu.eax)?;
            if cpu.ebx != 0 {
                cpu.eax = stack(cpu, mem, 0x2f_c2f4, 0x18)?;
                cpu.eax = read(cpu, mem, 0x2f_c2f8, cpu.eax.wrapping_add(cpu.edx))?;
            } else {
                cpu.eax = zero(cpu);
            }
            cpu.ebp = read(cpu, mem, 0x2f_c2ff, cpu.esi)?;
            write(cpu, mem, 0x2f_c301, child(cpu.ebp, cpu.ecx, 4), cpu.eax)?;
            cpu.eax = read(cpu, mem, 0x2f_c305, cpu.edx)?;
            let count = cpu.eax.wrapping_add(REFERENCES);
            let references = word(cpu, mem, 0x2f_c307, count)?;
            set_word(cpu, mem, 0x2f_c307, count, references.wrapping_add(1))?;
        }
        cpu.ecx = cpu.ecx.wrapping_add(1);
        cpu.edx = cpu.edx.wrapping_add(4);
        sub_flags(cpu, cpu.ecx, cpu.edi, 32);
        if cpu.ecx as i32 >= cpu.edi as i32 {
            break;
        }
    }
    cpu.ebp = pop_at(cpu, mem, 0x2f_c313)?;
    cpu.ebx = pop_at(cpu, mem, 0x2f_c314)?;
    Ok(())
}

pub(super) fn construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != 0x2f_c320 {
        cpu.ecx = stack(cpu, mem, pc, 8)?;
        cpu.eax = cpu.esi;
        cpu.esi = pop_at(cpu, mem, 0x2f_c381)?;
        write(cpu, mem, 0x2f_c382, cpu.fs_base, cpu.ecx)?;
        add_esp(cpu, 0x10);
        return ret(cpu, mem, 0x2f_c38c, 8);
    }
    link_unwind(cpu, mem, pc, CONSTRUCT_UNWIND)?;
    push_at(cpu, mem, 0x2f_c335, cpu.ecx)?;
    push_at(cpu, mem, 0x2f_c336, cpu.esi)?;
    cpu.esi = cpu.ecx;
    let this = cpu.esi;
    cpu.ecx = 1;
    cpu.eax = zero(cpu);
    write(cpu, mem, 0x2f_c340, cpu.esp.wrapping_add(4), this)?;
    set_word(cpu, mem, 0x2f_c344, this.wrapping_add(REFERENCES), 1)?;
    write(cpu, mem, 0x2f_c348, this.wrapping_add(USER_DATA), 0)?;
    write(cpu, mem, 0x2f_c34b, this, VTABLE)?;
    cpu.edx = this.wrapping_add(INLINE);
    write(cpu, mem, 0x2f_c354, cpu.esp.wrapping_add(0x10), 0)?;
    write(cpu, mem, 0x2f_c358, this.wrapping_add(CHILDREN), cpu.edx)?;
    write(cpu, mem, 0x2f_c35b, this.wrapping_add(SIZE), 0)?;
    write(
        cpu,
        mem,
        0x2f_c35e,
        this.wrapping_add(CAPACITY),
        INLINE_CAPACITY,
    )?;
    push_at(cpu, mem, 0x2f_c365, cpu.eax)?;
    cpu.eax = stack(cpu, mem, 0x2f_c366, 0x20)?;
    set_byte(cpu, mem, 0x2f_c36a, cpu.esp.wrapping_add(0x14), 1)?;
    cpu.ecx = stack(cpu, mem, 0x2f_c36e, 0x1c)?;
    push_at(cpu, mem, 0x2f_c372, cpu.eax)?;
    push_at(cpu, mem, 0x2f_c373, cpu.ecx)?;
    cpu.ecx = this;
    call(cpu, mem, 0x2f_c376, SET_SHAPES, 0x2f_c37b)
}

pub(super) fn from_cinfo(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != 0x2f_c390 {
        cpu.ecx = stack(cpu, mem, pc, 0xc)?;
        cpu.eax = cpu.esi;
        cpu.esi = pop_at(cpu, mem, 0x2f_c410)?;
        cpu.ebx = pop_at(cpu, mem, 0x2f_c411)?;
        write(cpu, mem, 0x2f_c412, cpu.fs_base, cpu.ecx)?;
        add_esp(cpu, 0x10);
        return ret(cpu, mem, 0x2f_c41c, 4);
    }
    link_unwind(cpu, mem, pc, CONSTRUCT_UNWIND)?;
    push_at(cpu, mem, 0x2f_c3a5, cpu.ecx)?;
    cpu.eax = stack(cpu, mem, 0x2f_c3a6, 0x14)?;
    push_at(cpu, mem, 0x2f_c3aa, cpu.ebx)?;
    push_at(cpu, mem, 0x2f_c3ab, cpu.esi)?;
    cpu.esi = cpu.ecx;
    let this = cpu.esi;
    cpu.ecx = 1;
    set_word(cpu, mem, 0x2f_c3b3, this.wrapping_add(REFERENCES), 1)?;
    write(cpu, mem, 0x2f_c3b7, this, CONVEX_VTABLE)?;
    cpu.edx = read(cpu, mem, 0x2f_c3bd, cpu.eax)?;
    write(cpu, mem, 0x2f_c3bf, cpu.esp.wrapping_add(8), this)?;
    write(cpu, mem, 0x2f_c3c3, this.wrapping_add(USER_DATA), cpu.edx)?;
    write(cpu, mem, 0x2f_c3c6, this, VTABLE)?;
    cpu.edx = this.wrapping_add(INLINE);
    write(cpu, mem, 0x2f_c3cf, cpu.esp.wrapping_add(0x14), 0)?;
    write(cpu, mem, 0x2f_c3d7, this.wrapping_add(CHILDREN), cpu.edx)?;
    write(cpu, mem, 0x2f_c3da, this.wrapping_add(SIZE), 0)?;
    write(
        cpu,
        mem,
        0x2f_c3e1,
        this.wrapping_add(CAPACITY),
        INLINE_CAPACITY,
    )?;
    cpu.ebx = read(cpu, mem, 0x2f_c3e8, cpu.eax.wrapping_add(0x14))?;
    cpu.edx = read(cpu, mem, 0x2f_c3eb, cpu.eax.wrapping_add(4))?;
    set_byte(cpu, mem, 0x2f_c3ee, cpu.esp.wrapping_add(0x14), 1)?;
    cpu.ecx = read(cpu, mem, 0x2f_c3f2, cpu.eax.wrapping_add(8))?;
    sub_flags(cpu, cpu.ebx, cpu.ecx, 32);
    if cpu.ebx == cpu.ecx {
        cpu.eax = read(cpu, mem, 0x2f_c3f9, cpu.eax.wrapping_add(0x10))?;
    } else {
        cpu.eax = zero(cpu);
    }
    push_at(cpu, mem, 0x2f_c400, cpu.eax)?;
    push_at(cpu, mem, 0x2f_c401, cpu.ecx)?;
    push_at(cpu, mem, 0x2f_c402, cpu.edx)?;
    cpu.ecx = this;
    call(cpu, mem, 0x2f_c405, SET_SHAPES, 0x2f_c40a)
}

/// Releases the children, frees an allocated array and leaves the base
/// vtables.
pub(super) fn destroy(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2f_c420 => {
            link_unwind(cpu, mem, pc, DESTROY_UNWIND)?;
            push_at(cpu, mem, 0x2f_c435, cpu.ecx)?;
            push_at(cpu, mem, 0x2f_c436, cpu.esi)?;
            cpu.esi = cpu.ecx;
            push_at(cpu, mem, 0x2f_c439, cpu.edi)?;
            write(cpu, mem, 0x2f_c43a, cpu.esp.wrapping_add(8), cpu.esi)?;
            write(cpu, mem, 0x2f_c43e, cpu.esi, VTABLE)?;
            cpu.eax = read(cpu, mem, 0x2f_c444, cpu.esi.wrapping_add(SIZE))?;
            cpu.edi = zero(cpu);
            logic_flags(cpu, cpu.eax);
            write(cpu, mem, 0x2f_c44b, cpu.esp.wrapping_add(0x14), 1)?;
            if cpu.eax as i32 <= 0 {
                return free_children(cpu, mem);
            }
            release(cpu, mem)
        }
        0x2f_c46c => {
            if next_child(cpu, mem)? {
                release(cpu, mem)
            } else {
                free_children(cpu, mem)
            }
        }
        0x2f_c49a => leave_collection(cpu, mem),
        _ => finish(cpu, mem),
    }
}

/// Drops one reference per child from EDI; the last one deletes it.
fn release(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    // A counted loop up to the child count.
    loop {
        cpu.eax = read(cpu, mem, 0x2f_c455, cpu.esi.wrapping_add(CHILDREN))?;
        cpu.ecx = read(cpu, mem, 0x2f_c458, child(cpu.eax, cpu.edi, 0))?;
        let count = cpu.ecx.wrapping_add(REFERENCES);
        let references = word(cpu, mem, 0x2f_c45b, count)?;
        set_word(cpu, mem, 0x2f_c45b, count, references.wrapping_sub(1))?;
        let left = word(cpu, mem, 0x2f_c45f, count)?;
        sub_flags(cpu, left.into(), 0, 16);
        if left == 0 {
            cpu.edx = read(cpu, mem, 0x2f_c466, cpu.ecx)?;
            push_at(cpu, mem, 0x2f_c468, 1)?;
            return vcall(cpu, mem, 0x2f_c46a, cpu.edx, 0, 0x2f_c46c);
        }
        if !next_child(cpu, mem)? {
            return free_children(cpu, mem);
        }
    }
}

fn next_child(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.eax = read(cpu, mem, 0x2f_c46c, cpu.esi.wrapping_add(SIZE))?;
    cpu.edi = cpu.edi.wrapping_add(1);
    sub_flags(cpu, cpu.edi, cpu.eax, 32);
    Ok((cpu.edi as i32) < cpu.eax as i32)
}

fn free_children(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = read(cpu, mem, 0x2f_c474, cpu.esi.wrapping_add(CAPACITY))?;
    logic_flags(cpu, cpu.eax);
    set_byte(cpu, mem, 0x2f_c479, cpu.esp.wrapping_add(0x14), 0)?;
    if (cpu.eax as i32) < 0 {
        return leave_collection(cpu, mem);
    }
    cpu.edx = read(cpu, mem, 0x2f_c480, cpu.esi.wrapping_add(CHILDREN))?;
    cpu.ecx = read(cpu, mem, 0x2f_c483, MEMORY)?;
    cpu.edi = read(cpu, mem, 0x2f_c489, cpu.ecx)?;
    cpu.eax &= CAPACITY_MASK;
    push_at(cpu, mem, 0x2f_c490, MAP_CLASS)?;
    shl3_flags(cpu);
    push_at(cpu, mem, 0x2f_c495, cpu.eax)?;
    push_at(cpu, mem, 0x2f_c496, cpu.edx)?;
    vcall(cpu, mem, 0x2f_c497, cpu.edi, FREE, 0x2f_c49a)
}

/// `shl eax, 3`, whose flags the free sees: AF and OF are undefined.
fn shl3_flags(cpu: &mut CpuAbi) {
    let carry = cpu.eax >> 29 & 1;
    cpu.eax <<= 3;
    logic_flags(cpu, cpu.eax);
    cpu.eflags |= carry;
    cpu.eflags_defined &= !0x810;
}

fn leave_collection(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    write(cpu, mem, 0x2f_c49a, cpu.esi, COLLECTION_VTABLE)?;
    cpu.eax = zero(cpu);
    let size = word(cpu, mem, 0x2f_c4a2, cpu.esi.wrapping_add(MEM_SIZE))?;
    cpu.eax = size.into();
    let high = (size >> 8) as i8;
    logic_flags(cpu, i32::from(high) as u32);
    write(cpu, mem, 0x2f_c4a8, cpu.esp.wrapping_add(0x14), 2)?;
    if high >= 0 {
        return finish(cpu, mem);
    }
    cpu.eax &= 0x7fff;
    logic_flags(cpu, cpu.eax);
    push_at(cpu, mem, 0x2f_c4b7, 0)?;
    cpu.ecx = cpu.esi;
    let at = cpu.esi.wrapping_add(MEM_SIZE);
    set_word(cpu, mem, 0x2f_c4bb, at, cpu.eax as u16)?;
    call(cpu, mem, 0x2f_c4bf, REMOVE_REFERENCE, 0x2f_c4c4)
}

fn finish(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = stack(cpu, mem, 0x2f_c4c4, 0xc)?;
    write(cpu, mem, 0x2f_c4c8, cpu.esi, OBJECT_VTABLE)?;
    cpu.edi = pop_at(cpu, mem, 0x2f_c4ce)?;
    cpu.esi = pop_at(cpu, mem, 0x2f_c4cf)?;
    write(cpu, mem, 0x2f_c4d0, cpu.fs_base, cpu.ecx)?;
    add_esp(cpu, 0x10);
    ret(cpu, mem, 0x2f_c4da, 0)
}
