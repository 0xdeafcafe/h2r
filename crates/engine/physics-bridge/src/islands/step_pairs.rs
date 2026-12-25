//! The island's step over added and removed broad phase pairs: both lists are
//! sorted, the broad phase rewrites the records into a stack buffer and the
//! result replaces the island's record array at `+0x68`.

use super::*;

pub(super) fn add_and_remove_pairs(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x31_73f0 => enter(cpu, mem),
        0x31_742d => {
            cpu.eax = stack(cpu, mem, pc, 0x44)?;
            push_at(cpu, mem, 0x31_7431, cpu.ebx)?;
            push_at(cpu, mem, 0x31_7432, cpu.eax)?;
            call(cpu, mem, 0x31_7433, SORT_PAIRS, 0x31_7438)
        }
        0x31_7438 => {
            cpu.eax = read(cpu, mem, pc, cpu.esi.wrapping_add(0x6c))?;
            cpu.esp = add(cpu, cpu.esp, 0x10);
            cpu.eax = add(cpu, cpu.eax, cpu.edi);
            push_at(cpu, mem, 0x31_7440, cpu.eax)?;
            cpu.ecx = cpu.esp.wrapping_add(0x14);
            call(cpu, mem, 0x31_7445, PAIR_BUFFER_CTOR, 0x31_744a)
        }
        0x31_744a => update(cpu, mem),
        0x31_74b8 => collect(cpu, mem),
        0x31_7561 => {
            cpu.eax = stack(cpu, mem, pc, 0x14)?;
            allocate(cpu, mem)
        }
        0x31_7576 => {
            write(cpu, mem, pc, cpu.esi.wrapping_add(0x68), cpu.eax)?;
            cpu.eax = stack(cpu, mem, 0x31_7579, 0x14)?;
            write(cpu, mem, 0x31_757d, cpu.esi.wrapping_add(0x70), cpu.eax)?;
            store(cpu, mem)
        }
        _ => {
            cpu.ebp = pop_at(cpu, mem, 0x31_75c2)?;
            leave_step(cpu, mem)
        }
    }
}

/// Returns at once when nothing was added or removed, else sorts the first
/// list.
fn enter(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = read(cpu, mem, 0x31_73f0, cpu.fs_base)?;
    push_at(cpu, mem, 0x31_73f6, u32::MAX)?;
    push_at(cpu, mem, 0x31_73f8, REFERENCES[2])?;
    push_at(cpu, mem, 0x31_73fd, cpu.eax)?;
    write(cpu, mem, 0x31_73fe, cpu.fs_base, cpu.esp)?;
    cpu.esp = sub(cpu, cpu.esp, 0x14);
    push_at(cpu, mem, 0x31_7408, cpu.ebx)?;
    cpu.ebx = stack(cpu, mem, 0x31_7409, 0x34)?;
    push_at(cpu, mem, 0x31_740d, cpu.esi)?;
    push_at(cpu, mem, 0x31_740e, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0x31_740f, 0x34)?;
    test(cpu, cpu.edi);
    cpu.esi = cpu.ecx;
    if cpu.edi == 0 && !test(cpu, cpu.ebx) {
        return leave_step(cpu, mem);
    }
    push_at(cpu, mem, 0x31_7421, cpu.ebp)?;
    cpu.ebp = stack(cpu, mem, 0x31_7422, 0x34)?;
    push_at(cpu, mem, 0x31_7426, cpu.edi)?;
    push_at(cpu, mem, 0x31_7427, cpu.ebp)?;
    call(cpu, mem, 0x31_7428, SORT_PAIRS, 0x31_742d)
}

/// Sets the record cursors and lets the broad phase call back per pair.
fn update(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let base = cpu.esi;
    let island = |offset: u32| base.wrapping_add(offset);
    cpu.eax = read(cpu, mem, 0x31_744a, island(0x68))?;
    cpu.edx = stack(cpu, mem, 0x31_744d, 0x10)?;
    write(cpu, mem, 0x31_7451, island(0x9c), cpu.eax)?;
    cpu.ecx = read(cpu, mem, 0x31_7457, island(0x6c))?;
    cpu.ecx = shl(cpu, cpu.ecx, 4);
    cpu.ecx = add(cpu, cpu.ecx, cpu.eax);
    cpu.eax = read(cpu, mem, 0x31_745f, island(0x20))?;
    write(cpu, mem, 0x31_7462, island(0xa0), cpu.ecx)?;
    write(cpu, mem, 0x31_7468, island(0xa4), cpu.edx)?;
    cpu.ecx = read(cpu, mem, 0x31_746e, cpu.eax.wrapping_add(0xcc))?;
    write(cpu, mem, 0x31_7474, island(0x98), cpu.ecx)?;
    cpu.eax = read(cpu, mem, 0x31_747a, cpu.eax.wrapping_add(0x138))?;
    cpu.ecx = island(0x1c);
    write(cpu, mem, 0x31_7483, cpu.eax.wrapping_add(0x24), cpu.ecx)?;
    cpu.eax = read(cpu, mem, 0x31_7486, island(0x20))?;
    cpu.ecx = read(cpu, mem, 0x31_7489, cpu.eax.wrapping_add(0xd0))?;
    test(cpu, cpu.ecx);
    write(cpu, mem, 0x31_7491, cpu.esp.wrapping_add(0x2c), 0)?;
    cpu.ecx = if cpu.ecx != 0 {
        add(cpu, cpu.ecx, 8)
    } else {
        zero(cpu)
    };
    cpu.eax = read(cpu, mem, 0x31_74a2, cpu.eax.wrapping_add(0x138))?;
    push_at(cpu, mem, 0x31_74a8, cpu.ecx)?;
    cpu.ecx = stack(cpu, mem, 0x31_74a9, 0x40)?;
    push_at(cpu, mem, 0x31_74ad, cpu.ebx)?;
    push_at(cpu, mem, 0x31_74ae, cpu.ecx)?;
    push_at(cpu, mem, 0x31_74af, cpu.edi)?;
    push_at(cpu, mem, 0x31_74b0, cpu.ebp)?;
    cpu.ecx = cpu.eax;
    call(cpu, mem, 0x31_74b3, UPDATE_PAIRS, 0x31_74b8)
}

/// Copies the untouched tail of the old records and sizes the island's array
/// for the result.
fn collect(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = read(cpu, mem, 0x31_74b8, cpu.esi.wrapping_add(0x20))?;
    cpu.eax = read(cpu, mem, 0x31_74bb, cpu.edx.wrapping_add(0x138))?;
    cpu.ecx = cpu.eax.wrapping_add(0x100);
    write(cpu, mem, 0x31_74c7, cpu.eax.wrapping_add(0x24), cpu.ecx)?;
    let cursor = cpu.esi.wrapping_add(0x9c);
    let end = cpu.esi.wrapping_add(0xa0);
    let written = cpu.esi.wrapping_add(0xa4);
    cpu.edx = read(cpu, mem, 0x31_74ca, cursor)?;
    let limit = read(cpu, mem, 0x31_74d0, end)?;
    sub_flags(cpu, cpu.edx, limit, 32);
    cpu.edi = 0x10;
    if cpu.edx < limit {
        // The cursor rises by one record each turn.
        loop {
            cpu.eax = read(cpu, mem, 0x31_74e0, cursor)?;
            copy_record(
                cpu,
                mem,
                cpu.eax,
                (0x31_74e8, written),
                |c| &mut c.ecx,
                |c| &mut c.edx,
                |c| &mut c.eax,
                [
                    0x31_74e6, 0x31_74ee, 0x31_74f0, 0x31_74f3, 0x31_74f6, 0x31_74f9, 0x31_74fc,
                    0x31_74ff,
                ],
            )?;
            cpu.edx = read(cpu, mem, 0x31_7502, written)?;
            cpu.ecx = read(cpu, mem, 0x31_7508, cursor)?;
            cpu.edx = add(cpu, cpu.edx, cpu.edi);
            cpu.ecx = add(cpu, cpu.ecx, cpu.edi);
            write(cpu, mem, 0x31_7512, written, cpu.edx)?;
            write(cpu, mem, 0x31_7518, cursor, cpu.ecx)?;
            let limit = read(cpu, mem, 0x31_751e, end)?;
            sub_flags(cpu, cpu.ecx, limit, 32);
            if cpu.ecx >= limit {
                break;
            }
        }
    }
    cpu.edx = stack(cpu, mem, 0x31_7526, 0x10)?;
    cpu.eax = read(cpu, mem, 0x31_752a, written)?;
    cpu.ecx = read(cpu, mem, 0x31_7530, cpu.esi.wrapping_add(0x70))?;
    cpu.eax = sub(cpu, cpu.eax, cpu.edx);
    cpu.edx = cpu.ecx;
    cpu.eax = sar(cpu, cpu.eax, 4);
    cpu.edx = and(cpu, cpu.edx, 0x7fff_ffff);
    sub_flags(cpu, cpu.edx, cpu.eax, 32);
    write(cpu, mem, 0x31_7542, cpu.esp.wrapping_add(0x14), cpu.eax)?;
    if !less(cpu.edx, cpu.eax) {
        return store(cpu, mem);
    }
    test(cpu, cpu.ecx);
    if (cpu.ecx as i32) < 0 {
        return allocate(cpu, mem);
    }
    cpu.eax = read(cpu, mem, 0x31_754c, cpu.esi.wrapping_add(0x68))?;
    cpu.ecx = read(cpu, mem, 0x31_754f, MEMORY)?;
    cpu.ebx = read(cpu, mem, 0x31_7555, cpu.ecx)?;
    push_at(cpu, mem, 0x31_7557, 0x12)?;
    cpu.edx = shl(cpu, cpu.edx, 4);
    push_at(cpu, mem, 0x31_755c, cpu.edx)?;
    push_at(cpu, mem, 0x31_755d, cpu.eax)?;
    virtual_call(cpu, mem, 0x31_755e, cpu.ebx, 0x14, 0x31_7561)
}

fn allocate(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = read(cpu, mem, 0x31_7565, MEMORY)?;
    cpu.edx = read(cpu, mem, 0x31_756b, cpu.ecx)?;
    push_at(cpu, mem, 0x31_756d, 0x12)?;
    cpu.eax = shl(cpu, cpu.eax, 4);
    push_at(cpu, mem, 0x31_7572, cpu.eax)?;
    virtual_call(cpu, mem, 0x31_7573, cpu.edx, 0x10, 0x31_7576)
}

/// Copies the buffer into the island and destroys the buffer.
fn store(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    test(cpu, cpu.eax);
    cpu.edx = read(cpu, mem, 0x31_7582, cpu.esi.wrapping_add(0x68))?;
    write(cpu, mem, 0x31_7585, cpu.esi.wrapping_add(0x6c), cpu.eax)?;
    if (cpu.eax as i32) > 0 {
        cpu.ecx = stack(cpu, mem, 0x31_758a, 0x10)?;
        loop {
            cpu.esi = cpu.ecx;
            cpu.ebp = read(cpu, mem, 0x31_7592, cpu.esi)?;
            cpu.ebx = cpu.edx;
            write(cpu, mem, 0x31_7596, cpu.ebx, cpu.ebp)?;
            cpu.ebp = read(cpu, mem, 0x31_7598, cpu.esi.wrapping_add(4))?;
            write(cpu, mem, 0x31_759b, cpu.ebx.wrapping_add(4), cpu.ebp)?;
            cpu.ebp = read(cpu, mem, 0x31_759e, cpu.esi.wrapping_add(8))?;
            write(cpu, mem, 0x31_75a1, cpu.ebx.wrapping_add(8), cpu.ebp)?;
            cpu.esi = read(cpu, mem, 0x31_75a4, cpu.esi.wrapping_add(0xc))?;
            cpu.ecx = add(cpu, cpu.ecx, cpu.edi);
            cpu.edx = add(cpu, cpu.edx, cpu.edi);
            cpu.eax = dec(cpu, cpu.eax);
            write(cpu, mem, 0x31_75ac, cpu.ebx.wrapping_add(0xc), cpu.esi)?;
            if cpu.eax == 0 {
                break;
            }
        }
    }
    cpu.ecx = cpu.esp.wrapping_add(0x10);
    write(cpu, mem, 0x31_75b5, cpu.esp.wrapping_add(0x2c), u32::MAX)?;
    call(cpu, mem, 0x31_75bd, PAIR_BUFFER_DTOR, 0x31_75c2)
}

fn leave_step(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = stack(cpu, mem, 0x31_75c3, 0x20)?;
    cpu.edi = pop_at(cpu, mem, 0x31_75c7)?;
    cpu.esi = pop_at(cpu, mem, 0x31_75c8)?;
    cpu.ebx = pop_at(cpu, mem, 0x31_75c9)?;
    write(cpu, mem, 0x31_75ca, cpu.fs_base, cpu.ecx)?;
    cpu.esp = add(cpu, cpu.esp, 0x20);
    ret(cpu, mem, 0x31_75d4, 0x10)
}
