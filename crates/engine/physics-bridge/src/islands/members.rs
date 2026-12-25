//! The island's arrays (`{data, size, capacity}`): entities at `+0x3c`,
//! actions at `+0x4c`, constraints at `+0x58` and new broad phase pairs at
//! `+0x74`. `+0x28` marks the island changed after a removal.

use super::*;

const CAPACITY_MASK: u32 = 0x7fff_ffff;

/// Whether an array has no room for one more element. Leaves the flags of
/// the retail `cmp size, capacity`.
fn full(cpu: &mut CpuAbi) -> bool {
    cpu.eax = and(cpu, cpu.eax, CAPACITY_MASK);
    sub_flags(cpu, cpu.ecx, cpu.eax, 32);
    cpu.ecx == cpu.eax
}

/// Leaves in `eax`, which starts at zero, the index of `edi` among `count`
/// words at `cursor`, or -1.
fn find_index(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    cursor: Register,
    count: u32,
) -> Result<(), GuestFault> {
    for _ in 0..(count as i32).max(0) {
        let at = *cursor(cpu);
        let item = read(cpu, mem, pc, at)?;
        sub_flags(cpu, item, cpu.edi, 32);
        if item == cpu.edi {
            return Ok(());
        }
        cpu.eax = inc(cpu, cpu.eax);
        *cursor(cpu) = add(cpu, at, 4);
        sub_flags(cpu, cpu.eax, count, 32);
    }
    cpu.eax = u32::MAX;
    logic_flags(cpu, cpu.eax);
    Ok(())
}

/// `reserve_more(array, element_size)`; `pc` is the first push.
fn reserve(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    size: u32,
    array: u32,
    resume: u32,
) -> Result<TransferAbi, GuestFault> {
    push_at(cpu, mem, pc, size)?;
    push_at(cpu, mem, pc + 2, array)?;
    call(cpu, mem, resume - 5, RESERVE_MORE, resume)
}

/// Moves the last entity into the leaving one's place and takes its motion
/// size off the island.
pub(super) fn remove_entity(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x31_6000 => {
            cpu.eax = stack(cpu, mem, pc, 4)?;
            push_at(cpu, mem, 0x31_6004, cpu.esi)?;
            cpu.esi = cpu.ecx;
            let entities = cpu.esi.wrapping_add(0x3c);
            let size = cpu.esi.wrapping_add(0x40);
            cpu.ecx = read(cpu, mem, 0x31_6007, entities)?;
            cpu.edx = read(cpu, mem, 0x31_600a, size)?;
            let last = cpu
                .ecx
                .wrapping_add(cpu.edx.wrapping_mul(4))
                .wrapping_sub(4);
            cpu.edx = read(cpu, mem, 0x31_600d, last)?;
            push_at(cpu, mem, 0x31_6011, cpu.edi)?;
            cpu.edi = read(cpu, mem, 0x31_6012, cpu.eax.wrapping_add(0x58))?;
            let slot = cpu.ecx.wrapping_add(cpu.edi.wrapping_mul(4));
            write(cpu, mem, 0x31_6015, slot, cpu.edx)?;
            cpu.ecx = read(cpu, mem, 0x31_6018, cpu.eax.wrapping_add(0x58))?;
            cpu.edx = read(cpu, mem, 0x31_601b, entities)?;
            let slot = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
            cpu.edx = read(cpu, mem, 0x31_601e, slot)?;
            write(cpu, mem, 0x31_6021, cpu.edx.wrapping_add(0x58), cpu.ecx)?;
            let count = read(cpu, mem, 0x31_6024, size)?;
            write(cpu, mem, 0x31_6024, size, count.wrapping_sub(1))?;
            dec(cpu, count);
            write(cpu, mem, 0x31_6027, cpu.eax.wrapping_add(0x44), 0)?;
            write(cpu, mem, 0x31_602e, cpu.eax.wrapping_add(0x58), u32::MAX)?;
            cpu.eax = read(cpu, mem, 0x31_6035, cpu.eax.wrapping_add(0x3c))?;
            cpu.edx = read(cpu, mem, 0x31_6038, cpu.eax)?;
            cpu.edi = read(cpu, mem, 0x31_603a, cpu.esi)?;
            cpu.ecx = cpu.eax;
            virtual_call(cpu, mem, 0x31_603e, cpu.edx, 0x14, 0x31_6041)
        }
        0x31_6041 => {
            let size = cpu.eax;
            sub_flags(cpu, 0, size, 32);
            cpu.eax = 0u32.wrapping_sub(size);
            push_at(cpu, mem, 0x31_6043, cpu.eax)?;
            cpu.ecx = cpu.esi;
            virtual_call(cpu, mem, 0x31_6046, cpu.edi, 0x10, 0x31_6049)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x31_6049)?;
            cpu.eip = 0x31_604a;
            mem.set_u8(cpu.esi.wrapping_add(0x28), 1)?;
            cpu.esi = pop_at(cpu, mem, 0x31_604e)?;
            ret(cpu, mem, 0x31_604f, 4)
        }
    }
}

/// Removes a constraint, keeping order, then drops the island's reference to
/// it and destroys it when that was the last one.
pub(super) fn remove_constraint(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x31_6060 => {
            cpu.esp = sub(cpu, cpu.esp, 0x10);
            push_at(cpu, mem, 0x31_6063, cpu.ebx)?;
            push_at(cpu, mem, 0x31_6064, cpu.esi)?;
            cpu.esi = cpu.ecx;
            let data = cpu.esi.wrapping_add(0x58);
            let size = cpu.esi.wrapping_add(0x5c);
            cpu.ecx = read(cpu, mem, 0x31_6067, size)?;
            cpu.eax = zero(cpu);
            test(cpu, cpu.ecx);
            push_at(cpu, mem, 0x31_606e, cpu.edi)?;
            cpu.edi = stack(cpu, mem, 0x31_606f, 0x20)?;
            if (cpu.ecx as i32) > 0 {
                cpu.edx = read(cpu, mem, 0x31_6075, data)?;
            }
            find_index(cpu, mem, 0x31_6078, |c| &mut c.edx, cpu.ecx)?;
            cpu.ebx = read(cpu, mem, 0x31_6087, size)?;
            cpu.ebx = dec(cpu, cpu.ebx);
            cpu.ecx = cpu.ebx;
            sub_flags(cpu, cpu.eax, cpu.ecx, 32);
            write(cpu, mem, 0x31_608f, size, cpu.ebx)?;
            if less(cpu.eax, cpu.ecx) {
                loop {
                    cpu.ecx = read(cpu, mem, 0x31_6094, data)?;
                    let slot = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
                    cpu.edx = read(cpu, mem, 0x31_6097, slot.wrapping_add(4))?;
                    cpu.ecx = slot;
                    write(cpu, mem, 0x31_609e, cpu.ecx, cpu.edx)?;
                    cpu.ecx = read(cpu, mem, 0x31_60a0, size)?;
                    cpu.eax = inc(cpu, cpu.eax);
                    sub_flags(cpu, cpu.eax, cpu.ecx, 32);
                    if !less(cpu.eax, cpu.ecx) {
                        break;
                    }
                }
            }
            cpu.eax = read(cpu, mem, 0x31_60a8, cpu.edi)?;
            cpu.ecx = cpu.esp.wrapping_add(0xc);
            push_at(cpu, mem, 0x31_60ae, cpu.ecx)?;
            cpu.ecx = cpu.edi;
            virtual_call(cpu, mem, 0x31_60b1, cpu.eax, 0x28, 0x31_60b4)
        }
        0x31_60b4 => {
            cpu.edx = read(cpu, mem, pc, cpu.esi)?;
            cpu.eax = cpu.esp.wrapping_add(0xc);
            push_at(cpu, mem, 0x31_60ba, cpu.eax)?;
            push_at(cpu, mem, 0x31_60bb, cpu.edi)?;
            cpu.ecx = cpu.esi;
            virtual_call(cpu, mem, 0x31_60be, cpu.edx, 0xc, 0x31_60c1)
        }
        0x31_60c1 => {
            cpu.eip = pc;
            mem.set_u8(cpu.esi.wrapping_add(0x28), 1)?;
            let references = cpu.edi.wrapping_add(6);
            let count = word(cpu, mem, 0x31_60c5, references)?.wrapping_sub(1);
            set_word(cpu, mem, 0x31_60c5, references, count)?;
            let count = word(cpu, mem, 0x31_60c9, references)?;
            sub_flags(cpu, count.into(), 0, 16);
            write(cpu, mem, 0x31_60ce, cpu.edi.wrapping_add(0x14), 0)?;
            if count != 0 {
                return leave_removal(cpu, mem, 0x31_60fb);
            }
            push_at(cpu, mem, 0x31_60d7, cpu.edi)?;
            call(cpu, mem, 0x31_60d8, KEEP_CONSTRAINT, 0x31_60dd)
        }
        0x31_60dd => {
            cpu.esp = add(cpu, cpu.esp, 4);
            if test_byte(cpu, cpu.eax as u8) {
                set_word(cpu, mem, 0x31_60e4, cpu.edi.wrapping_add(6), 1)?;
                return leave_removal(cpu, mem, 0x31_60ea);
            }
            cpu.edx = read(cpu, mem, 0x31_60f3, cpu.edi)?;
            push_at(cpu, mem, 0x31_60f5, 1)?;
            cpu.ecx = cpu.edi;
            virtual_call(cpu, mem, 0x31_60f9, cpu.edx, 0, 0x31_60fb)
        }
        _ => leave_removal(cpu, mem, 0x31_60fb),
    }
}

/// `pop edi; pop esi; pop ebx; add esp, 10h; ret 4`, at either copy.
fn leave_removal(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop_at(cpu, mem, at)?;
    cpu.esi = pop_at(cpu, mem, at + 1)?;
    cpu.ebx = pop_at(cpu, mem, at + 2)?;
    cpu.esp = add(cpu, cpu.esp, 0x10);
    ret(cpu, mem, at + 6, 4)
}

/// Removes an action, keeping order. An action that is not in the list
/// shifts from index -1, as retail does.
pub(super) fn remove_action(
    _pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let island = cpu.ecx;
    let data = island.wrapping_add(0x4c);
    let size = island.wrapping_add(0x50);
    cpu.edx = read(cpu, mem, 0x31_69c0, size)?;
    push_at(cpu, mem, 0x31_69c3, cpu.ebp)?;
    push_at(cpu, mem, 0x31_69c4, cpu.esi)?;
    cpu.eax = zero(cpu);
    test(cpu, cpu.edx);
    push_at(cpu, mem, 0x31_69c9, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0x31_69ca, 0x10)?;
    if (cpu.edx as i32) > 0 {
        cpu.esi = read(cpu, mem, 0x31_69d0, data)?;
    }
    find_index(cpu, mem, 0x31_69d3, |c| &mut c.esi, cpu.edx)?;
    cpu.ebp = read(cpu, mem, 0x31_69e2, size)?;
    cpu.ebp = dec(cpu, cpu.ebp);
    cpu.edx = cpu.ebp;
    sub_flags(cpu, cpu.eax, cpu.edx, 32);
    write(cpu, mem, 0x31_69ea, size, cpu.ebp)?;
    if less(cpu.eax, cpu.edx) {
        loop {
            cpu.edx = read(cpu, mem, 0x31_69f0, data)?;
            let slot = cpu.edx.wrapping_add(cpu.eax.wrapping_mul(4));
            cpu.esi = read(cpu, mem, 0x31_69f3, slot.wrapping_add(4))?;
            cpu.edx = slot;
            write(cpu, mem, 0x31_69fa, cpu.edx, cpu.esi)?;
            cpu.edx = read(cpu, mem, 0x31_69fc, size)?;
            cpu.eax = inc(cpu, cpu.eax);
            sub_flags(cpu, cpu.eax, cpu.edx, 32);
            if !less(cpu.eax, cpu.edx) {
                break;
            }
        }
    }
    write(cpu, mem, 0x31_6a04, cpu.edi.wrapping_add(0x10), 0)?;
    cpu.edi = pop_at(cpu, mem, 0x31_6a0b)?;
    cpu.esi = pop_at(cpu, mem, 0x31_6a0c)?;
    cpu.eip = 0x31_6a0d;
    mem.set_u8(island.wrapping_add(0x28), 1)?;
    cpu.ebp = pop_at(cpu, mem, 0x31_6a11)?;
    ret(cpu, mem, 0x31_6a12, 4)
}

/// Appends the eight-byte pair at the argument.
pub(super) fn new_broad_phase_pair(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    if pc == 0x31_6c50 {
        cpu.eax = read(cpu, mem, pc, cpu.ecx.wrapping_add(0x7c))?;
        push_at(cpu, mem, 0x31_6c53, cpu.esi)?;
        cpu.esi = cpu.ecx.wrapping_add(0x74);
        cpu.ecx = read(cpu, mem, 0x31_6c57, cpu.esi.wrapping_add(4))?;
        let full = full(cpu);
        push_at(cpu, mem, 0x31_6c61, cpu.edi)?;
        if full {
            return reserve(cpu, mem, 0x31_6c64, 8, cpu.esi, 0x31_6c6c);
        }
    } else {
        cpu.esp = add(cpu, cpu.esp, 8);
    }
    cpu.ecx = read(cpu, mem, 0x31_6c6f, cpu.esi.wrapping_add(4))?;
    cpu.eax = stack(cpu, mem, 0x31_6c72, 0xc)?;
    cpu.edi = read(cpu, mem, 0x31_6c76, cpu.eax)?;
    cpu.edx = read(cpu, mem, 0x31_6c78, cpu.esi)?;
    let slot = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(8));
    write(cpu, mem, 0x31_6c7a, slot, cpu.edi)?;
    cpu.eax = read(cpu, mem, 0x31_6c7d, cpu.eax.wrapping_add(4))?;
    write(cpu, mem, 0x31_6c80, slot.wrapping_add(4), cpu.eax)?;
    cpu.eax = read(cpu, mem, 0x31_6c84, cpu.esi.wrapping_add(4))?;
    cpu.eax = inc(cpu, cpu.eax);
    cpu.edi = pop_at(cpu, mem, 0x31_6c88)?;
    write(cpu, mem, 0x31_6c89, cpu.esi.wrapping_add(4), cpu.eax)?;
    cpu.esi = pop_at(cpu, mem, 0x31_6c8c)?;
    ret(cpu, mem, 0x31_6c8d, 4)
}

/// Appends an entity and adds its motion size to the island.
pub(super) fn add_entity(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x31_6c90 => {
            push_at(cpu, mem, pc, cpu.ebx)?;
            cpu.ebx = stack(cpu, mem, 0x31_6c91, 8)?;
            push_at(cpu, mem, 0x31_6c95, cpu.esi)?;
            push_at(cpu, mem, 0x31_6c96, cpu.edi)?;
            cpu.edi = cpu.ecx;
            cpu.esi = cpu.edi.wrapping_add(0x3c);
            write(cpu, mem, 0x31_6c9c, cpu.ebx.wrapping_add(0x44), cpu.edi)?;
            cpu.eax = read(cpu, mem, 0x31_6c9f, cpu.esi.wrapping_add(8))?;
            cpu.ecx = read(cpu, mem, 0x31_6ca2, cpu.esi.wrapping_add(4))?;
            if full(cpu) {
                return reserve(cpu, mem, 0x31_6cae, 4, cpu.esi, 0x31_6cb6);
            }
            append_entity(cpu, mem)
        }
        0x31_6cb6 => {
            cpu.esp = add(cpu, cpu.esp, 8);
            append_entity(cpu, mem)
        }
        0x31_6cd5 => {
            push_at(cpu, mem, pc, cpu.eax)?;
            cpu.ecx = cpu.edi;
            virtual_call(cpu, mem, 0x31_6cd8, cpu.esi, 0x10, 0x31_6cdb)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x31_6cdb)?;
            cpu.esi = pop_at(cpu, mem, 0x31_6cdc)?;
            cpu.ebx = pop_at(cpu, mem, 0x31_6cdd)?;
            ret(cpu, mem, 0x31_6cde, 4)
        }
    }
}

fn append_entity(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let size = cpu.esi.wrapping_add(4);
    cpu.ecx = read(cpu, mem, 0x31_6cb9, size)?;
    cpu.edx = read(cpu, mem, 0x31_6cbc, cpu.esi)?;
    let slot = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
    write(cpu, mem, 0x31_6cbe, slot, cpu.ebx)?;
    let count = read(cpu, mem, 0x31_6cc1, size)?;
    write(cpu, mem, 0x31_6cc1, size, count.wrapping_add(1))?;
    inc_flags(cpu, count);
    cpu.eax = read(cpu, mem, 0x31_6cc4, cpu.edi.wrapping_add(0x40))?;
    cpu.ecx = read(cpu, mem, 0x31_6cc7, cpu.ebx.wrapping_add(0x3c))?;
    cpu.eax = dec(cpu, cpu.eax);
    write(cpu, mem, 0x31_6ccb, cpu.ebx.wrapping_add(0x58), cpu.eax)?;
    cpu.edx = read(cpu, mem, 0x31_6cce, cpu.ecx)?;
    cpu.esi = read(cpu, mem, 0x31_6cd0, cpu.edi)?;
    virtual_call(cpu, mem, 0x31_6cd2, cpu.edx, 0x14, 0x31_6cd5)
}

/// Appends a constraint, adds its sizes and takes a reference to it.
pub(super) fn add_constraint(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x31_6cf0 => {
            cpu.esp = sub(cpu, cpu.esp, 0x10);
            push_at(cpu, mem, 0x31_6cf3, cpu.ebx)?;
            push_at(cpu, mem, 0x31_6cf4, cpu.esi)?;
            cpu.ebx = cpu.ecx;
            cpu.eax = read(cpu, mem, 0x31_6cf7, cpu.ebx.wrapping_add(0x60))?;
            cpu.ecx = read(cpu, mem, 0x31_6cfa, cpu.ebx.wrapping_add(0x5c))?;
            push_at(cpu, mem, 0x31_6cfd, cpu.edi)?;
            cpu.edi = cpu.ebx.wrapping_add(0x58);
            if full(cpu) {
                return reserve(cpu, mem, 0x31_6d0a, 4, cpu.edi, 0x31_6d12);
            }
            append_constraint(cpu, mem)
        }
        0x31_6d12 => {
            cpu.esp = add(cpu, cpu.esp, 8);
            append_constraint(cpu, mem)
        }
        0x31_6d34 => {
            cpu.edx = read(cpu, mem, pc, cpu.ebx)?;
            cpu.eax = cpu.esp.wrapping_add(0xc);
            push_at(cpu, mem, 0x31_6d3a, cpu.eax)?;
            push_at(cpu, mem, 0x31_6d3b, cpu.esi)?;
            cpu.ecx = cpu.ebx;
            virtual_call(cpu, mem, 0x31_6d3e, cpu.edx, 8, 0x31_6d41)
        }
        _ => {
            let references = cpu.esi.wrapping_add(6);
            let count = word(cpu, mem, 0x31_6d41, references)?;
            set_word(cpu, mem, 0x31_6d41, references, count.wrapping_add(1))?;
            inc_word_flags(cpu, count);
            cpu.edi = pop_at(cpu, mem, 0x31_6d45)?;
            write(cpu, mem, 0x31_6d46, cpu.esi.wrapping_add(0x14), cpu.ebx)?;
            cpu.esi = pop_at(cpu, mem, 0x31_6d49)?;
            cpu.ebx = pop_at(cpu, mem, 0x31_6d4a)?;
            cpu.esp = add(cpu, cpu.esp, 0x10);
            ret(cpu, mem, 0x31_6d4e, 4)
        }
    }
}

fn append_constraint(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let size = cpu.edi.wrapping_add(4);
    cpu.ecx = read(cpu, mem, 0x31_6d15, size)?;
    cpu.esi = stack(cpu, mem, 0x31_6d18, 0x20)?;
    cpu.edx = read(cpu, mem, 0x31_6d1c, cpu.edi)?;
    let slot = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
    write(cpu, mem, 0x31_6d1e, slot, cpu.esi)?;
    cpu.eax = read(cpu, mem, 0x31_6d21, size)?;
    cpu.eax = inc(cpu, cpu.eax);
    cpu.ecx = cpu.esp.wrapping_add(0xc);
    write(cpu, mem, 0x31_6d29, size, cpu.eax)?;
    cpu.eax = read(cpu, mem, 0x31_6d2c, cpu.esi)?;
    push_at(cpu, mem, 0x31_6d2e, cpu.ecx)?;
    cpu.ecx = cpu.esi;
    virtual_call(cpu, mem, 0x31_6d31, cpu.eax, 0x28, 0x31_6d34)
}

/// Appends an action and points it at the island.
pub(super) fn add_action(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    if pc == 0x31_6d60 {
        push_at(cpu, mem, pc, cpu.esi)?;
        push_at(cpu, mem, 0x31_6d61, cpu.edi)?;
        cpu.edi = cpu.ecx;
        cpu.eax = read(cpu, mem, 0x31_6d64, cpu.edi.wrapping_add(0x54))?;
        cpu.ecx = read(cpu, mem, 0x31_6d67, cpu.edi.wrapping_add(0x50))?;
        cpu.esi = cpu.edi.wrapping_add(0x4c);
        if full(cpu) {
            return reserve(cpu, mem, 0x31_6d76, 4, cpu.esi, 0x31_6d7e);
        }
    } else {
        cpu.esp = add(cpu, cpu.esp, 8);
    }
    let size = cpu.esi.wrapping_add(4);
    cpu.ecx = read(cpu, mem, 0x31_6d81, size)?;
    cpu.edx = read(cpu, mem, 0x31_6d84, cpu.esi)?;
    cpu.eax = stack(cpu, mem, 0x31_6d86, 0xc)?;
    let slot = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
    write(cpu, mem, 0x31_6d8a, slot, cpu.eax)?;
    let count = read(cpu, mem, 0x31_6d8d, size)?;
    write(cpu, mem, 0x31_6d8d, size, count.wrapping_add(1))?;
    inc_flags(cpu, count);
    write(cpu, mem, 0x31_6d90, cpu.eax.wrapping_add(0x10), cpu.edi)?;
    cpu.edi = pop_at(cpu, mem, 0x31_6d93)?;
    cpu.esi = pop_at(cpu, mem, 0x31_6d94)?;
    ret(cpu, mem, 0x31_6d95, 4)
}
