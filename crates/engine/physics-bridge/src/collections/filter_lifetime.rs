//! `hkGroupFilter`'s constructors and `hkGroupFilterCinfo`: the flags word
//! and the thirty-two table rows.

use super::Step;
use crate::callback_abi::*;
use runtime::{CpuAbi, Guest, GuestFault};

const REFERENCES: u32 = 6;
const FLAGS: u32 = 0x18;
const TABLE: u32 = 0x1c;
const ROWS: u32 = 32;

/// The object's and its interfaces' vtables, in the order retail stores
/// them: the base classes' first, then the filter's own.
const VTABLES: [(u32, u32); 9] = [
    (8, 0x41_2588),
    (0xc, 0x45_5570),
    (0x10, 0x45_5590),
    (0x14, 0x41_2588),
    (0, 0x41_259c),
    (8, 0x45_55e8),
    (0xc, 0x41_2594),
    (0x10, 0x41_258c),
    (0x14, 0x45_55d4),
];

type Register = fn(&mut CpuAbi) -> &mut u32;

/// Copies the table: `mov ebx, [from]; mov [to], ebx`, ESI counting down.
fn copy_rows(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    load: u32,
    from: Register,
    to: Register,
) -> Result<(), GuestFault> {
    cpu.esi = ROWS;
    for _ in 0..ROWS {
        let at = *from(cpu);
        cpu.ebx = read(cpu, mem, load, at)?;
        let at = *to(cpu);
        write(cpu, mem, load + 2, at, cpu.ebx)?;
        for register in [from, to] {
            let value = *register(cpu);
            add_flags(cpu, value, 4);
            *register(cpu) = value.wrapping_add(4);
        }
        cpu.esi = dec(cpu, cpu.esi);
    }
    Ok(())
}

/// Pushes the three saved registers and loads the cinfo argument.
fn open_cinfo(cpu: &mut CpuAbi, mem: &mut Guest, entry: u32) -> Result<(), GuestFault> {
    push_at(cpu, mem, entry, cpu.ebx)?;
    push_at(cpu, mem, entry + 1, cpu.esi)?;
    push_at(cpu, mem, entry + 2, cpu.edi)?;
    cpu.edi = stack(cpu, mem, entry + 3, 0x10)?;
    Ok(())
}

pub(super) fn cinfo(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    open_cinfo(cpu, mem, pc)?;
    cpu.edx = cpu.edi.wrapping_add(4);
    cpu.eax = cpu.ecx.wrapping_add(TABLE);
    copy_rows(cpu, mem, 0x2d_f852, |c| &mut c.eax, |c| &mut c.edx)?;
    cpu.eax = read(cpu, mem, 0x2d_f85f, cpu.ecx.wrapping_add(FLAGS))?;
    write(cpu, mem, 0x2d_f862, cpu.edi, cpu.eax)?;
    cpu.edi = pop_at(cpu, mem, 0x2d_f864)?;
    cpu.esi = pop_at(cpu, mem, 0x2d_f865)?;
    cpu.ebx = pop_at(cpu, mem, 0x2d_f866)?;
    ret(cpu, mem, 0x2d_f867, 4)
}

pub(super) fn update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    open_cinfo(cpu, mem, pc)?;
    cpu.edx = cpu.ecx.wrapping_add(TABLE);
    cpu.eax = cpu.edi.wrapping_add(4);
    copy_rows(cpu, mem, 0x2d_f882, |c| &mut c.eax, |c| &mut c.edx)?;
    cpu.eax = read(cpu, mem, 0x2d_f88f, cpu.edi)?;
    cpu.edi = pop_at(cpu, mem, 0x2d_f891)?;
    cpu.esi = pop_at(cpu, mem, 0x2d_f892)?;
    write(cpu, mem, 0x2d_f893, cpu.ecx.wrapping_add(FLAGS), cpu.eax)?;
    cpu.ebx = pop_at(cpu, mem, 0x2d_f896)?;
    ret(cpu, mem, 0x2d_f897, 4)
}

/// Stores `VTABLES[first + n]` at each of `pcs`.
fn store_vtables(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    first: usize,
    pcs: &[u32],
) -> Result<(), GuestFault> {
    for (&pc, &(offset, vtable)) in pcs.iter().zip(&VTABLES[first..]) {
        write(cpu, mem, pc, cpu.eax.wrapping_add(offset), vtable)?;
    }
    Ok(())
}

pub(super) fn from_cinfo(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.ecx;
    push_at(cpu, mem, pc + 2, cpu.ebx)?;
    set_word(cpu, mem, 0x2d_fb33, cpu.eax.wrapping_add(REFERENCES), 1)?;
    store_vtables(cpu, mem, 0, &[0x2d_fb39, 0x2d_fb40, 0x2d_fb47])?;
    push_at(cpu, mem, 0x2d_fb4e, cpu.esi)?;
    store_vtables(cpu, mem, 3, &[0x2d_fb4f])?;
    push_at(cpu, mem, 0x2d_fb56, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0x2d_fb57, 0x10)?;
    store_vtables(
        cpu,
        mem,
        4,
        &[0x2d_fb5b, 0x2d_fb61, 0x2d_fb68, 0x2d_fb6f, 0x2d_fb76],
    )?;
    cpu.edx = cpu.eax.wrapping_add(TABLE);
    cpu.ecx = cpu.edi.wrapping_add(4);
    copy_rows(cpu, mem, 0x2d_fb88, |c| &mut c.ecx, |c| &mut c.edx)?;
    cpu.ecx = read(cpu, mem, 0x2d_fb95, cpu.edi)?;
    cpu.edi = pop_at(cpu, mem, 0x2d_fb97)?;
    cpu.esi = pop_at(cpu, mem, 0x2d_fb98)?;
    write(cpu, mem, 0x2d_fb99, cpu.eax.wrapping_add(FLAGS), cpu.ecx)?;
    cpu.ebx = pop_at(cpu, mem, 0x2d_fb9c)?;
    ret(cpu, mem, 0x2d_fb9d, 4)
}

/// Every layer collides with every other.
pub(super) fn construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.ecx;
    set_word(cpu, mem, pc + 2, cpu.eax.wrapping_add(REFERENCES), 1)?;
    store_vtables(
        cpu,
        mem,
        0,
        &[
            0x2d_fbf8, 0x2d_fbff, 0x2d_fc06, 0x2d_fc0d, 0x2d_fc14, 0x2d_fc1a, 0x2d_fc21, 0x2d_fc28,
            0x2d_fc2f,
        ],
    )?;
    cpu.ecx = u32::MAX;
    logic_flags(cpu, cpu.ecx);
    for row in 0..ROWS {
        // Stores past the 8-bit displacements are three bytes longer.
        let pc = if row < 25 {
            0x2d_fc39 + 3 * row
        } else {
            0x2d_fc84 + 6 * (row - 25)
        };
        let at = cpu.eax.wrapping_add(TABLE + 4 * row);
        write(cpu, mem, pc, at, cpu.ecx)?;
    }
    write(cpu, mem, 0x2d_fcae, cpu.eax.wrapping_add(FLAGS), 0)?;
    ret(cpu, mem, 0x2d_fcb5, 0)
}
