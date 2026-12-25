//! The buffered reader's constructor and destructor.

use super::{DEBUG_RELEASE, MEMORY, UNWIND, reader, vcall};
use crate::callback_abi::*;
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

type Step = Result<TransferAbi, GuestFault>;

const VTABLE: u32 = 0x41_1e84;
/// `hkReferencedObject`'s vtable.
const BASE_VTABLE: u32 = 0x45_2c30;
/// The memory class of the read buffer.
const BUFFER_CLASS: u32 = 0x15;
/// The memory manager's vtable offsets.
const ALLOCATE: u32 = 8;
const FREE: u32 = 0xc;

/// The entry sequence that links an exception record at `fs:[0]`.
fn link_unwind(cpu: &mut CpuAbi, mem: &mut Guest, entry: u32) -> Result<(), GuestFault> {
    push_at(cpu, mem, entry, u32::MAX)?;
    push_at(cpu, mem, entry + 2, UNWIND)?;
    cpu.eax = read(cpu, mem, entry + 7, cpu.fs_base)?;
    push_at(cpu, mem, entry + 0xd, cpu.eax)?;
    write(cpu, mem, entry + 0xe, cpu.fs_base, cpu.esp)
}

/// `new hkBufferedStreamReader(stream, size)`: takes a reference on the
/// stream and allocates the buffer.
pub(super) fn construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != 0x2d_9c00 {
        cpu.ecx = stack(cpu, mem, 0x2d_9c60, 8)?;
        let buffer = cpu.esi.wrapping_add(reader::BUFFER);
        write(cpu, mem, 0x2d_9c64, buffer, cpu.eax)?;
        cpu.eax = cpu.esi;
        cpu.esi = pop_at(cpu, mem, 0x2d_9c69)?;
        write(cpu, mem, 0x2d_9c6a, cpu.fs_base, cpu.ecx)?;
        add_flags(cpu, cpu.esp, 0x10);
        cpu.esp = cpu.esp.wrapping_add(0x10);
        return ret(cpu, mem, 0x2d_9c74, 8);
    }
    link_unwind(cpu, mem, pc)?;
    push_at(cpu, mem, 0x2d_9c15, cpu.ecx)?;
    push_at(cpu, mem, 0x2d_9c16, cpu.esi)?;
    cpu.esi = cpu.ecx;
    let this = cpu.esi;
    write(cpu, mem, 0x2d_9c19, cpu.esp.wrapping_add(4), this)?;
    set_word(
        cpu,
        mem,
        0x2d_9c1d,
        this.wrapping_add(reader::REFERENCES),
        1,
    )?;
    cpu.eax = stack(cpu, mem, 0x2d_9c23, 0x18)?;
    cpu.edx = stack(cpu, mem, 0x2d_9c27, 0x1c)?;
    cpu.ecx = zero(cpu);
    write(cpu, mem, 0x2d_9c2d, this.wrapping_add(reader::CURRENT), 0)?;
    write(cpu, mem, 0x2d_9c30, this.wrapping_add(reader::END), 0)?;
    write(cpu, mem, 0x2d_9c33, cpu.esp.wrapping_add(0x10), 0)?;
    cpu.ecx = u32::MAX;
    logic_flags(cpu, cpu.ecx);
    for (pc, field, value) in [
        (0x2d_9c3a, 0, VTABLE),
        (0x2d_9c40, reader::INNER, cpu.eax),
        (0x2d_9c43, reader::CAPACITY, cpu.edx),
        (0x2d_9c46, reader::MARK, cpu.ecx),
        (0x2d_9c49, reader::MARK_LIMIT, cpu.ecx),
    ] {
        write(cpu, mem, pc, this.wrapping_add(field), value)?;
    }
    let count = cpu.eax.wrapping_add(reader::REFERENCES);
    let references = word(cpu, mem, 0x2d_9c4c, count)?;
    set_word(cpu, mem, 0x2d_9c4c, count, references.wrapping_add(1))?;
    inc_word_flags(cpu, references);
    cpu.ecx = read(cpu, mem, 0x2d_9c50, MEMORY)?;
    cpu.eax = read(cpu, mem, 0x2d_9c56, cpu.ecx)?;
    push_at(cpu, mem, 0x2d_9c58, BUFFER_CLASS)?;
    push_at(cpu, mem, 0x2d_9c5a, cpu.edx)?;
    push_at(cpu, mem, 0x2d_9c5b, 0x40)?;
    let table = cpu.eax;
    vcall(cpu, mem, 0x2d_9c5d, table, ALLOCATE, 0x2d_9c60)
}

/// `inc word`: CF is preserved.
fn inc_word_flags(cpu: &mut CpuAbi, value: u16) {
    let carry = cpu.eflags & 1;
    let carry_defined = cpu.eflags_defined & 1;
    let result = value.wrapping_add(1);
    sub_flags(cpu, result.into(), 0, 16);
    cpu.eflags |= carry | u32::from((value ^ result) & 0x10) | (u32::from(value == 0x7fff) << 11);
    cpu.eflags_defined = cpu.eflags_defined & !1 | carry_defined;
}

/// Releases the inner stream and frees the buffer.
pub(super) fn destroy(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2d_9b40 => {
            link_unwind(cpu, mem, pc)?;
            push_at(cpu, mem, 0x2d_9b55, cpu.ecx)?;
            push_at(cpu, mem, 0x2d_9b56, cpu.esi)?;
            push_at(cpu, mem, 0x2d_9b57, cpu.edi)?;
            cpu.edi = cpu.ecx;
            write(cpu, mem, 0x2d_9b5a, cpu.esp.wrapping_add(8), cpu.edi)?;
            write(cpu, mem, 0x2d_9b5e, cpu.edi, VTABLE)?;
            cpu.esi = read(cpu, mem, 0x2d_9b64, cpu.edi.wrapping_add(reader::INNER))?;
            logic_flags(cpu, cpu.esi);
            write(cpu, mem, 0x2d_9b69, cpu.esp.wrapping_add(0x14), 0)?;
            if cpu.esi == 0 {
                return free_buffer(cpu, mem);
            }
            release(cpu, mem)
        }
        0x2d_9b84 => {
            add_flags(cpu, cpu.esp, 4);
            cpu.esp = cpu.esp.wrapping_add(4);
            let keep = cpu.eax as u8;
            // `test al, al`: the sign is bit 7.
            logic_flags(cpu, i32::from(keep as i8) as u32);
            if keep != 0 {
                let count = cpu.esi.wrapping_add(reader::REFERENCES);
                set_word(cpu, mem, 0x2d_9b8b, count, 1)?;
                return free_buffer(cpu, mem);
            }
            cpu.eax = read(cpu, mem, 0x2d_9b93, cpu.esi)?;
            push_at(cpu, mem, 0x2d_9b95, 1)?;
            cpu.ecx = cpu.esi;
            let table = cpu.eax;
            vcall(cpu, mem, 0x2d_9b99, table, 0, 0x2d_9b9b)
        }
        0x2d_9b9b => free_buffer(cpu, mem),
        _ => {
            cpu.ecx = stack(cpu, mem, 0x2d_9baa, 0xc)?;
            write(cpu, mem, 0x2d_9bae, cpu.edi, BASE_VTABLE)?;
            cpu.edi = pop_at(cpu, mem, 0x2d_9bb4)?;
            cpu.esi = pop_at(cpu, mem, 0x2d_9bb5)?;
            write(cpu, mem, 0x2d_9bb6, cpu.fs_base, cpu.ecx)?;
            add_flags(cpu, cpu.esp, 0x10);
            cpu.esp = cpu.esp.wrapping_add(0x10);
            ret(cpu, mem, 0x2d_9bc0, 0)
        }
    }
}

/// Drops the reference on the inner stream in ESI; the last one asks before
/// deleting it.
fn release(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let count = cpu.esi.wrapping_add(reader::REFERENCES);
    let references = word(cpu, mem, 0x2d_9b73, count)?;
    set_word(cpu, mem, 0x2d_9b73, count, references.wrapping_sub(1))?;
    let left = word(cpu, mem, 0x2d_9b77, count)?;
    sub_flags(cpu, left.into(), 0, 16);
    if left != 0 {
        return free_buffer(cpu, mem);
    }
    push_at(cpu, mem, 0x2d_9b7e, cpu.esi)?;
    call(cpu, mem, 0x2d_9b7f, DEBUG_RELEASE, 0x2d_9b84)
}

fn free_buffer(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = read(cpu, mem, 0x2d_9b9b, MEMORY)?;
    cpu.eax = read(cpu, mem, 0x2d_9ba1, cpu.edi.wrapping_add(reader::BUFFER))?;
    cpu.edx = read(cpu, mem, 0x2d_9ba4, cpu.ecx)?;
    push_at(cpu, mem, 0x2d_9ba6, cpu.eax)?;
    let table = cpu.edx;
    vcall(cpu, mem, 0x2d_9ba7, table, FREE, 0x2d_9baa)
}
