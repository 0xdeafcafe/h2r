//! The island as a broad phase listener (`this` is the island `+0x1c`). The
//! step's sorted 16-byte records `{body a, body b, agent}` are read at
//! `+0x80..+0x84` and the surviving ones rewritten at `+0x88`; a body's sort
//! key is its word `+4`.

use super::*;

/// Drops the record of a pair, or takes it out of the new pairs list of
/// either body's island.
pub(super) fn remove_collision_pair(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x31_6110 => remove_from_records(cpu, mem),
        0x31_61fe => {
            cpu.edx = read(cpu, mem, pc, cpu.esi)?;
            cpu.ecx = cpu.esi;
            virtual_call(cpu, mem, 0x31_6202, cpu.edx, 0x10, 0x31_6205)
        }
        0x31_6205 => skip_removed(cpu, mem),
        0x31_636c => {
            cpu.edx = read(cpu, mem, pc, cpu.ebp)?;
            cpu.ecx = cpu.ebp;
            virtual_call(cpu, mem, 0x31_6371, cpu.edx, 0x10, 0x31_6374)
        }
        _ => close_gap(cpu, mem),
    }
}

/// `pop edi; pop esi; pop ebp; pop ebx; add esp, 8; ret 4`, at any copy.
fn leave_removal(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop_at(cpu, mem, at)?;
    cpu.esi = pop_at(cpu, mem, at + 1)?;
    cpu.ebp = pop_at(cpu, mem, at + 2)?;
    cpu.ebx = pop_at(cpu, mem, at + 3)?;
    cpu.esp = add(cpu, cpu.esp, 8);
    ret(cpu, mem, at + 7, 4)
}

fn remove_from_records(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = stack(cpu, mem, 0x31_6110, 4)?;
    cpu.esp = sub(cpu, cpu.esp, 8);
    push_at(cpu, mem, 0x31_6117, cpu.ebx)?;
    push_at(cpu, mem, 0x31_6118, cpu.ebp)?;
    push_at(cpu, mem, 0x31_6119, cpu.esi)?;
    push_at(cpu, mem, 0x31_611a, cpu.edi)?;
    cpu.edi = cpu.ecx;
    let cursor = cpu.edi.wrapping_add(0x80);
    let end = cpu.edi.wrapping_add(0x84);
    cpu.eax = read(cpu, mem, 0x31_611d, cursor)?;
    cpu.ebx = read(cpu, mem, 0x31_6123, end)?;
    sub_flags(cpu, cpu.eax, cpu.ebx, 32);
    cpu.eip = 0x31_612b;
    mem.set_u8(cpu.edi.wrapping_add(0xc), 1)?;
    if cpu.eax < cpu.ebx {
        cpu.ecx = read(cpu, mem, 0x31_6131, cpu.edx)?;
        cpu.esi = read(cpu, mem, 0x31_6133, cpu.ecx.wrapping_add(4))?;
        // The records are sorted: walk forward while the record sorts before
        // the pair. The cursor rises each turn.
        loop {
            cpu.ecx = read(cpu, mem, 0x31_6136, cpu.eax)?;
            cpu.ecx = read(cpu, mem, 0x31_6138, cpu.ecx.wrapping_add(4))?;
            sub_flags(cpu, cpu.ecx, cpu.esi, 32);
            if cpu.ecx >= cpu.esi {
                if cpu.ecx != cpu.esi {
                    break;
                }
                cpu.ecx = read(cpu, mem, 0x31_6141, cpu.eax.wrapping_add(4))?;
                cpu.ecx = read(cpu, mem, 0x31_6144, cpu.ecx.wrapping_add(4))?;
                cpu.ebp = read(cpu, mem, 0x31_6147, cpu.edx.wrapping_add(4))?;
                let key = read(cpu, mem, 0x31_614a, cpu.ebp.wrapping_add(4))?;
                sub_flags(cpu, cpu.ecx, key, 32);
                let below = cpu.ecx < key;
                cpu.ecx = cpu.ecx & !0xff | u32::from(below);
                if !test_byte(cpu, u8::from(below)) {
                    break;
                }
            }
            cpu.ecx = read(cpu, mem, 0x31_6154, end)?;
            cpu.eax = add(cpu, cpu.eax, 0x10);
            sub_flags(cpu, cpu.eax, cpu.ecx, 32);
            if cpu.eax >= cpu.ecx {
                break;
            }
        }
        sub_flags(cpu, cpu.eax, cpu.ebx, 32);
    }
    if cpu.eax == cpu.ebx {
        return remove_from_new_pairs(cpu, mem);
    }
    cpu.ecx = read(cpu, mem, 0x31_6169, cpu.eax)?;
    cpu.esi = read(cpu, mem, 0x31_616b, cpu.edx)?;
    cpu.ecx = read(cpu, mem, 0x31_616d, cpu.ecx.wrapping_add(4))?;
    let key = read(cpu, mem, 0x31_6170, cpu.esi.wrapping_add(4))?;
    sub_flags(cpu, cpu.ecx, key, 32);
    if cpu.ecx != key {
        return remove_from_new_pairs(cpu, mem);
    }
    cpu.ecx = read(cpu, mem, 0x31_6179, cpu.eax.wrapping_add(4))?;
    cpu.esi = read(cpu, mem, 0x31_617c, cpu.edx.wrapping_add(4))?;
    cpu.ecx = read(cpu, mem, 0x31_617f, cpu.ecx.wrapping_add(4))?;
    let key = read(cpu, mem, 0x31_6182, cpu.esi.wrapping_add(4))?;
    sub_flags(cpu, cpu.ecx, key, 32);
    if cpu.ecx != key {
        return remove_from_new_pairs(cpu, mem);
    }
    // Found: copy the records before it down to the write position.
    let start = read(cpu, mem, 0x31_618b, cursor)?;
    sub_flags(cpu, start, cpu.eax, 32);
    if start < cpu.eax {
        loop {
            cpu.edx = read(cpu, mem, 0x31_61a0, cursor)?;
            let written = cpu.edi.wrapping_add(0x88);
            copy_record(
                cpu,
                mem,
                cpu.edx,
                (0x31_61a8, written),
                |c| &mut c.ecx,
                |c| &mut c.esi,
                |c| &mut c.edx,
                [
                    0x31_61a6, 0x31_61ae, 0x31_61b0, 0x31_61b3, 0x31_61b6, 0x31_61b9, 0x31_61bc,
                    0x31_61bf,
                ],
            )?;
            cpu.edx = read(cpu, mem, 0x31_61c2, cursor)?;
            cpu.esi = read(cpu, mem, 0x31_61c8, written)?;
            cpu.ecx = 0x10;
            cpu.edx = add(cpu, cpu.edx, cpu.ecx);
            cpu.esi = add(cpu, cpu.esi, cpu.ecx);
            cpu.ecx = cpu.edx;
            sub_flags(cpu, cpu.ecx, cpu.eax, 32);
            write(cpu, mem, 0x31_61db, written, cpu.esi)?;
            write(cpu, mem, 0x31_61e1, cursor, cpu.edx)?;
            if cpu.ecx >= cpu.eax {
                break;
            }
        }
    }
    cpu.eax = read(cpu, mem, 0x31_61e9, cursor)?;
    cpu.ecx = read(cpu, mem, 0x31_61ef, cpu.eax.wrapping_add(8))?;
    if test(cpu, cpu.ecx) {
        cpu.eax = read(cpu, mem, 0x31_61f6, cpu.ecx)?;
        cpu.esi = read(cpu, mem, 0x31_61f8, cpu.ecx.wrapping_add(8))?;
        return virtual_call(cpu, mem, 0x31_61fb, cpu.eax, 0x14, 0x31_61fe);
    }
    skip_removed(cpu, mem)
}

fn skip_removed(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let cursor = cpu.edi.wrapping_add(0x80);
    let at = read(cpu, mem, 0x31_6205, cursor)?;
    write(cpu, mem, 0x31_6205, cursor, at.wrapping_add(0x10))?;
    leave_removal(cpu, mem, 0x31_620c)
}

/// An embedded broad phase handle's owner starts 16 bytes before it.
fn owner_of(cpu: &mut CpuAbi, handle: u32) -> u32 {
    test(cpu, handle);
    if handle != 0 {
        handle.wrapping_sub(0x10)
    } else {
        zero(cpu)
    }
}

/// The pair was added during this step: it is in the new pairs of the island
/// of one body, or else already among another island's records.
fn remove_from_new_pairs(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ebx = read(cpu, mem, 0x31_6216, cpu.edx)?;
    write(cpu, mem, 0x31_621a, cpu.esp.wrapping_add(0x14), cpu.ebx)?;
    cpu.eax = owner_of(cpu, cpu.ebx);
    cpu.eax = read(cpu, mem, 0x31_6227, cpu.eax.wrapping_add(0x20))?;
    cpu.eax = read(cpu, mem, 0x31_622a, cpu.eax.wrapping_add(0x44))?;
    cpu.esi = read(cpu, mem, 0x31_622d, cpu.eax.wrapping_add(0x78))?;
    cpu.eax = add(cpu, cpu.eax, 0x74);
    cpu.ecx = zero(cpu);
    test(cpu, cpu.esi);
    if (cpu.esi as i32) > 0 {
        cpu.esi = read(cpu, mem, 0x31_6239, cpu.ebx.wrapping_add(4))?;
        cpu.edx = read(cpu, mem, 0x31_623c, cpu.eax)?;
        write(cpu, mem, 0x31_623e, cpu.esp.wrapping_add(0x10), cpu.esi)?;
        cpu.esi = cpu.edx;
        loop {
            cpu.ebx = read(cpu, mem, 0x31_6244, cpu.esi)?;
            cpu.ebp = stack(cpu, mem, 0x31_6246, 0x10)?;
            let key = read(cpu, mem, 0x31_624a, cpu.ebx.wrapping_add(4))?;
            sub_flags(cpu, key, cpu.ebp, 32);
            if key == cpu.ebp {
                cpu.ebx = read(cpu, mem, 0x31_624f, cpu.esi.wrapping_add(4))?;
                cpu.ebp = stack(cpu, mem, 0x31_6252, 0x1c)?;
                cpu.ebp = read(cpu, mem, 0x31_6256, cpu.ebp.wrapping_add(4))?;
                cpu.ebx = read(cpu, mem, 0x31_6259, cpu.ebx.wrapping_add(4))?;
                let key = read(cpu, mem, 0x31_625c, cpu.ebp.wrapping_add(4))?;
                sub_flags(cpu, cpu.ebx, key, 32);
                if cpu.ebx == key {
                    return erase_new_pair(cpu, mem);
                }
            }
            cpu.ebx = read(cpu, mem, 0x31_6261, cpu.eax.wrapping_add(4))?;
            cpu.ecx = inc(cpu, cpu.ecx);
            cpu.esi = add(cpu, cpu.esi, 8);
            sub_flags(cpu, cpu.ecx, cpu.ebx, 32);
            if !less(cpu.ecx, cpu.ebx) {
                break;
            }
        }
        cpu.edx = stack(cpu, mem, 0x31_626c, 0x1c)?;
        cpu.ebx = stack(cpu, mem, 0x31_6270, 0x14)?;
    }
    cpu.ebp = read(cpu, mem, 0x31_6274, cpu.edx.wrapping_add(4))?;
    test(cpu, cpu.ebp);
    write(cpu, mem, 0x31_6279, cpu.esp.wrapping_add(0x1c), cpu.ebp)?;
    cpu.eax = if cpu.ebp != 0 {
        cpu.ebp.wrapping_sub(0x10)
    } else {
        zero(cpu)
    };
    cpu.ecx = read(cpu, mem, 0x31_62a5, cpu.eax.wrapping_add(0x20))?;
    cpu.eax = read(cpu, mem, 0x31_62a8, cpu.ecx.wrapping_add(0x44))?;
    cpu.edx = read(cpu, mem, 0x31_62ab, cpu.eax.wrapping_add(0x78))?;
    cpu.eax = add(cpu, cpu.eax, 0x74);
    cpu.ecx = zero(cpu);
    test(cpu, cpu.edx);
    if (cpu.edx as i32) > 0 {
        cpu.esi = read(cpu, mem, 0x31_62b7, cpu.ebx.wrapping_add(4))?;
        cpu.edx = read(cpu, mem, 0x31_62ba, cpu.eax)?;
        write(cpu, mem, 0x31_62bc, cpu.esp.wrapping_add(0x10), cpu.esi)?;
        cpu.esi = cpu.edx;
        loop {
            cpu.ebp = stack(cpu, mem, 0x31_62c2, 0x10)?;
            cpu.ebx = read(cpu, mem, 0x31_62c6, cpu.esi)?;
            let key = read(cpu, mem, 0x31_62c8, cpu.ebx.wrapping_add(4))?;
            sub_flags(cpu, key, cpu.ebp, 32);
            let first = key == cpu.ebp;
            cpu.ebp = stack(cpu, mem, 0x31_62cb, 0x1c)?;
            if first {
                cpu.ebx = read(cpu, mem, 0x31_62d1, cpu.esi.wrapping_add(4))?;
                cpu.ebx = read(cpu, mem, 0x31_62d4, cpu.ebx.wrapping_add(4))?;
                let key = read(cpu, mem, 0x31_62d7, cpu.ebp.wrapping_add(4))?;
                sub_flags(cpu, cpu.ebx, key, 32);
                if cpu.ebx == key {
                    return erase_new_pair(cpu, mem);
                }
            }
            cpu.ebx = read(cpu, mem, 0x31_62dc, cpu.eax.wrapping_add(4))?;
            cpu.ecx = inc(cpu, cpu.ecx);
            cpu.esi = add(cpu, cpu.esi, 8);
            sub_flags(cpu, cpu.ecx, cpu.ebx, 32);
            if !less(cpu.ecx, cpu.ebx) {
                break;
            }
        }
        cpu.ebx = stack(cpu, mem, 0x31_62e7, 0x14)?;
    }
    remove_from_other_island(cpu, mem)
}

/// Fills the found slot with the array's last pair.
fn erase_new_pair(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let size = cpu.eax.wrapping_add(4);
    cpu.esi = read(cpu, mem, 0x31_6284, size)?;
    cpu.esi = dec(cpu, cpu.esi);
    write(cpu, mem, 0x31_6288, size, cpu.esi)?;
    let last = cpu.edx.wrapping_add(cpu.esi.wrapping_mul(8));
    let slot = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(8));
    cpu.eax = read(cpu, mem, 0x31_628b, last)?;
    cpu.edi = pop_at(cpu, mem, 0x31_628e)?;
    write(cpu, mem, 0x31_628f, slot, cpu.eax)?;
    cpu.eax = read(cpu, mem, 0x31_6292, last.wrapping_add(4))?;
    cpu.esi = pop_at(cpu, mem, 0x31_6296)?;
    cpu.ebp = pop_at(cpu, mem, 0x31_6297)?;
    write(cpu, mem, 0x31_6298, slot.wrapping_add(4), cpu.eax)?;
    cpu.ebx = pop_at(cpu, mem, 0x31_629c)?;
    cpu.esp = add(cpu, cpu.esp, 8);
    ret(cpu, mem, 0x31_62a0, 4)
}

fn remove_from_other_island(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = owner_of(cpu, cpu.ebx);
    cpu.ecx = read(cpu, mem, 0x31_62f6, cpu.eax.wrapping_add(0x20))?;
    cpu.esi = read(cpu, mem, 0x31_62f9, cpu.ecx.wrapping_add(0x44))?;
    cpu.edi = add(cpu, cpu.edi, 0xffff_ffe4);
    sub_flags(cpu, cpu.esi, cpu.edi, 32);
    if cpu.esi == cpu.edi {
        cpu.eax = owner_of(cpu, cpu.ebp);
        cpu.edx = read(cpu, mem, 0x31_630e, cpu.eax.wrapping_add(0x20))?;
        cpu.esi = read(cpu, mem, 0x31_6311, cpu.edx.wrapping_add(0x44))?;
    }
    let size = cpu.esi.wrapping_add(0x6c);
    cpu.eax = read(cpu, mem, 0x31_6314, size)?;
    cpu.edi = zero(cpu);
    test(cpu, cpu.eax);
    if (cpu.eax as i32) <= 0 {
        return leave_removal(cpu, mem, 0x31_63ae);
    }
    cpu.ecx = read(cpu, mem, 0x31_6321, cpu.esi.wrapping_add(0x68))?;
    cpu.ebx = read(cpu, mem, 0x31_6324, cpu.ebx.wrapping_add(4))?;
    cpu.eax = cpu.ecx;
    loop {
        cpu.edx = read(cpu, mem, 0x31_6330, cpu.eax)?;
        let key = read(cpu, mem, 0x31_6332, cpu.edx.wrapping_add(4))?;
        sub_flags(cpu, key, cpu.ebx, 32);
        if key == cpu.ebx {
            cpu.edx = read(cpu, mem, 0x31_6337, cpu.eax.wrapping_add(4))?;
            cpu.edx = read(cpu, mem, 0x31_633a, cpu.edx.wrapping_add(4))?;
            let key = read(cpu, mem, 0x31_633d, cpu.ebp.wrapping_add(4))?;
            sub_flags(cpu, cpu.edx, key, 32);
            if cpu.edx == key {
                break;
            }
        }
        cpu.edx = read(cpu, mem, 0x31_6342, size)?;
        cpu.edi = inc(cpu, cpu.edi);
        cpu.eax = add(cpu, cpu.eax, 0x10);
        sub_flags(cpu, cpu.edi, cpu.edx, 32);
        if !less(cpu.edi, cpu.edx) {
            return leave_removal(cpu, mem, 0x31_634d);
        }
    }
    cpu.ebx = shl(cpu, cpu.edi, 4);
    let agent = cpu.ecx.wrapping_add(cpu.ebx).wrapping_add(8);
    cpu.ecx = read(cpu, mem, 0x31_635c, agent)?;
    if test(cpu, cpu.ecx) {
        cpu.eax = read(cpu, mem, 0x31_6364, cpu.ecx)?;
        cpu.ebp = read(cpu, mem, 0x31_6366, cpu.ecx.wrapping_add(8))?;
        return virtual_call(cpu, mem, 0x31_6369, cpu.eax, 0x14, 0x31_636c);
    }
    close_gap(cpu, mem)
}

/// Shifts the later records down over the removed one, keeping order.
fn close_gap(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let size = cpu.esi.wrapping_add(0x6c);
    cpu.ebp = read(cpu, mem, 0x31_6374, size)?;
    cpu.ebp = dec(cpu, cpu.ebp);
    cpu.eax = cpu.ebp;
    sub_flags(cpu, cpu.edi, cpu.eax, 32);
    write(cpu, mem, 0x31_637c, size, cpu.ebp)?;
    cpu.ecx = cpu.edi;
    if less(cpu.edi, cpu.eax) {
        cpu.edx = cpu.ebx;
        loop {
            cpu.eax = read(cpu, mem, 0x31_6385, cpu.esi.wrapping_add(0x68))?;
            cpu.eax = add(cpu, cpu.eax, cpu.edx);
            cpu.edi = cpu.eax.wrapping_add(0x10);
            for (offset, load, store) in [
                (0, 0x31_638d, 0x31_638f),
                (4, 0x31_6391, 0x31_6394),
                (8, 0x31_6397, 0x31_639a),
            ] {
                cpu.ebx = read(cpu, mem, load, cpu.edi.wrapping_add(offset))?;
                write(cpu, mem, store, cpu.eax.wrapping_add(offset), cpu.ebx)?;
            }
            cpu.edi = read(cpu, mem, 0x31_639d, cpu.edi.wrapping_add(0xc))?;
            write(cpu, mem, 0x31_63a0, cpu.eax.wrapping_add(0xc), cpu.edi)?;
            cpu.eax = read(cpu, mem, 0x31_63a3, size)?;
            cpu.ecx = inc(cpu, cpu.ecx);
            cpu.edx = add(cpu, cpu.edx, 0x10);
            sub_flags(cpu, cpu.ecx, cpu.eax, 32);
            if !less(cpu.ecx, cpu.eax) {
                break;
            }
        }
    }
    leave_removal(cpu, mem, 0x31_63ae)
}

/// Keeps a pair's existing record, queues it on the island it belongs to, or
/// creates its collision agent and appends a record.
pub(super) fn add_collision_pair(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x31_6dd0 => find_record(cpu, mem),
        0x31_6f1a => {
            cpu.ecx = stack(cpu, mem, pc, 0x10)?;
            cpu.edx = stack(cpu, mem, 0x31_6f1e, 0x18)?;
            queue_or_create(cpu, mem)
        }
        0x31_6f33 => {
            cpu.ebp = pop_at(cpu, mem, pc)?;
            leave_addition(cpu, mem, 0x31_6f34)
        }
        0x31_6f55 => {
            cpu.edx = stack(cpu, mem, pc, 0x18)?;
            create_agent(cpu, mem)
        }
        0x31_6f75 => {
            cpu.ecx = read(cpu, mem, pc, cpu.ebp)?;
            cpu.edx = read(cpu, mem, 0x31_6f78, cpu.ecx)?;
            write(cpu, mem, 0x31_6f7a, cpu.esp.wrapping_add(0x18), cpu.eax)?;
            cpu.eax = read(cpu, mem, 0x31_6f7e, cpu.edi.wrapping_add(0x7c))?;
            write(cpu, mem, 0x31_6f81, cpu.esp.wrapping_add(0x10), cpu.eax)?;
            cpu.eax = read(cpu, mem, 0x31_6f85, cpu.eax)?;
            write(cpu, mem, 0x31_6f87, cpu.esp.wrapping_add(0x20), cpu.eax)?;
            virtual_call(cpu, mem, 0x31_6f8b, cpu.edx, 0x14, 0x31_6f8e)
        }
        0x31_6f8e => {
            cpu.ecx = read(cpu, mem, pc, cpu.ebx)?;
            cpu.esi = cpu.eax;
            cpu.eax = read(cpu, mem, 0x31_6f92, cpu.ecx)?;
            virtual_call(cpu, mem, 0x31_6f94, cpu.eax, 0x14, 0x31_6f97)
        }
        0x31_6f97 => {
            cpu.ecx = stack(cpu, mem, pc, 0x20)?;
            cpu.edx = stack(cpu, mem, 0x31_6f9b, 0x10)?;
            cpu.esi = shl(cpu, cpu.esi, 5);
            cpu.esi = add(cpu, cpu.esi, cpu.eax);
            let entry = cpu
                .ecx
                .wrapping_add(cpu.esi.wrapping_mul(4))
                .wrapping_add(0x18c);
            cpu.eax = read(cpu, mem, 0x31_6fa4, entry)?;
            cpu.esi = stack(cpu, mem, 0x31_6fab, 0x18)?;
            push_at(cpu, mem, 0x31_6faf, cpu.esi)?;
            push_at(cpu, mem, 0x31_6fb0, cpu.edx)?;
            push_at(cpu, mem, 0x31_6fb1, cpu.ebx)?;
            push_at(cpu, mem, 0x31_6fb2, cpu.ebp)?;
            call(cpu, mem, 0x31_6fb3, cpu.eax, 0x31_6fb5)
        }
        0x31_6fb5 => take_agent(cpu, mem),
        0x31_6fdc => {
            sub_flags(cpu, cpu.eax, 6, 32);
            if cpu.eax != 6 {
                let fixed = byte(cpu, mem, 0x31_6fe1, cpu.esi.wrapping_add(0x40))?;
                set_al(cpu, fixed);
                if !test_byte(cpu, fixed) {
                    return ask_filter(cpu, mem);
                }
            }
            cpu.esi = stack(cpu, mem, 0x31_6fe8, 0x20)?;
            cpu.ecx = read(cpu, mem, 0x31_6fec, cpu.esi.wrapping_add(0x3c))?;
            cpu.eax = read(cpu, mem, 0x31_6fef, cpu.ecx)?;
            virtual_call(cpu, mem, 0x31_6ff1, cpu.eax, 0x18, 0x31_6ff4)
        }
        0x31_6ff4 => {
            sub_flags(cpu, cpu.eax, 6, 32);
            if cpu.eax != 6 {
                let fixed = byte(cpu, mem, 0x31_6ff9, cpu.esi.wrapping_add(0x40))?;
                set_al(cpu, fixed);
                if !test_byte(cpu, fixed) {
                    return ask_filter(cpu, mem);
                }
            }
            cpu.eax = stack(cpu, mem, 0x31_7028, 0x14)?;
            write(cpu, mem, 0x31_702c, cpu.eax.wrapping_add(0xc), u32::MAX)?;
            keep_record(cpu, mem)
        }
        0x31_7015 => {
            let allowed = byte(cpu, mem, pc, cpu.eax)?;
            cpu.edx = cpu.edx & !0xff | u32::from(allowed);
            cpu.ecx = zero(cpu);
            test_byte(cpu, allowed);
            cpu.edx = stack(cpu, mem, 0x31_701b, 0x14)?;
            cpu.ecx = u32::from(allowed != 0);
            cpu.ecx = dec(cpu, cpu.ecx);
            write(cpu, mem, 0x31_7023, cpu.edx.wrapping_add(0xc), cpu.ecx)?;
            keep_record(cpu, mem)
        }
        _ => keep_record(cpu, mem),
    }
}

/// `pop edi; pop esi; pop ebx; add esp, 0ch; ret 4`, at either copy.
fn leave_addition(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop_at(cpu, mem, at)?;
    cpu.esi = pop_at(cpu, mem, at + 1)?;
    cpu.ebx = pop_at(cpu, mem, at + 2)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    ret(cpu, mem, at + 6, 4)
}

/// Copies the records sorting before the pair, then keeps a matching one.
fn find_record(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = sub(cpu, cpu.esp, 0xc);
    push_at(cpu, mem, 0x31_6dd3, cpu.ebx)?;
    push_at(cpu, mem, 0x31_6dd4, cpu.esi)?;
    push_at(cpu, mem, 0x31_6dd5, cpu.edi)?;
    cpu.edi = cpu.ecx;
    let cursor = cpu.edi.wrapping_add(0x80);
    let end = cpu.edi.wrapping_add(0x84);
    let written = cpu.edi.wrapping_add(0x88);
    cpu.eax = read(cpu, mem, 0x31_6dd8, cursor)?;
    let limit = read(cpu, mem, 0x31_6dde, end)?;
    sub_flags(cpu, cpu.eax, limit, 32);
    if cpu.eax >= limit {
        cpu.esi = stack(cpu, mem, 0x31_6e64, 0x1c)?;
    } else {
        // The cursor rises by one record each turn.
        loop {
            cpu.eax = read(cpu, mem, 0x31_6df0, cursor)?;
            cpu.esi = stack(cpu, mem, 0x31_6df6, 0x1c)?;
            cpu.ecx = read(cpu, mem, 0x31_6dfa, cpu.esi)?;
            cpu.edx = read(cpu, mem, 0x31_6dfc, cpu.eax)?;
            cpu.ecx = read(cpu, mem, 0x31_6dfe, cpu.ecx.wrapping_add(4))?;
            cpu.edx = read(cpu, mem, 0x31_6e01, cpu.edx.wrapping_add(4))?;
            sub_flags(cpu, cpu.edx, cpu.ecx, 32);
            if cpu.edx >= cpu.ecx {
                if cpu.edx != cpu.ecx {
                    break;
                }
                cpu.ecx = read(cpu, mem, 0x31_6e0a, cpu.eax.wrapping_add(4))?;
                cpu.edx = read(cpu, mem, 0x31_6e0d, cpu.esi.wrapping_add(4))?;
                cpu.ecx = read(cpu, mem, 0x31_6e10, cpu.ecx.wrapping_add(4))?;
                let key = read(cpu, mem, 0x31_6e13, cpu.edx.wrapping_add(4))?;
                sub_flags(cpu, cpu.ecx, key, 32);
                let below = cpu.ecx < key;
                cpu.ecx = cpu.ecx & !0xff | u32::from(below);
                if !test_byte(cpu, u8::from(below)) {
                    break;
                }
            }
            copy_record(
                cpu,
                mem,
                cpu.eax,
                (0x31_6e1f, written),
                |c| &mut c.edx,
                |c| &mut c.ecx,
                |c| &mut c.eax,
                [
                    0x31_6e1d, 0x31_6e25, 0x31_6e27, 0x31_6e2a, 0x31_6e2d, 0x31_6e30, 0x31_6e33,
                    0x31_6e36,
                ],
            )?;
            cpu.edx = read(cpu, mem, 0x31_6e39, written)?;
            cpu.ecx = read(cpu, mem, 0x31_6e3f, cursor)?;
            cpu.eax = 0x10;
            cpu.edx = add(cpu, cpu.edx, cpu.eax);
            cpu.ecx = add(cpu, cpu.ecx, cpu.eax);
            write(cpu, mem, 0x31_6e4e, written, cpu.edx)?;
            write(cpu, mem, 0x31_6e54, cursor, cpu.ecx)?;
            let limit = read(cpu, mem, 0x31_6e5a, end)?;
            sub_flags(cpu, cpu.ecx, limit, 32);
            if cpu.ecx >= limit {
                break;
            }
        }
    }
    cpu.eax = read(cpu, mem, 0x31_6e68, cpu.edi.wrapping_add(0x50))?;
    if test(cpu, cpu.eax) {
        cpu.eax = read(cpu, mem, 0x31_6e6f, cursor)?;
        let limit = read(cpu, mem, 0x31_6e75, end)?;
        sub_flags(cpu, cpu.eax, limit, 32);
        if cpu.eax != limit {
            cpu.edx = read(cpu, mem, 0x31_6e7d, cpu.esi)?;
            cpu.ecx = read(cpu, mem, 0x31_6e7f, cpu.eax)?;
            cpu.ecx = read(cpu, mem, 0x31_6e81, cpu.ecx.wrapping_add(4))?;
            let key = read(cpu, mem, 0x31_6e84, cpu.edx.wrapping_add(4))?;
            sub_flags(cpu, cpu.ecx, key, 32);
            if cpu.ecx == key {
                cpu.edx = read(cpu, mem, 0x31_6e89, cpu.eax.wrapping_add(4))?;
                cpu.eax = read(cpu, mem, 0x31_6e8c, cpu.esi.wrapping_add(4))?;
                cpu.ecx = read(cpu, mem, 0x31_6e8f, cpu.edx.wrapping_add(4))?;
                let key = read(cpu, mem, 0x31_6e92, cpu.eax.wrapping_add(4))?;
                sub_flags(cpu, cpu.ecx, key, 32);
                if cpu.ecx == key {
                    return leave_addition(cpu, mem, 0x31_704b);
                }
            }
        }
    }
    classify(cpu, mem)
}

/// The record's handle word: the owner's `+0x10`, or null.
fn collidable(cpu: &mut CpuAbi, owner: u32) -> u32 {
    test(cpu, owner);
    if owner != 0 {
        owner.wrapping_add(0x10)
    } else {
        zero(cpu)
    }
}

/// `owner_of` with the flags of the retail `add reg, -10h`.
fn body_of(cpu: &mut CpuAbi, handle: u32) -> u32 {
    test(cpu, handle);
    if handle != 0 {
        add(cpu, handle, 0xffff_fff0)
    } else {
        zero(cpu)
    }
}

/// Starts the record and, when the bodies are on different islands, wakes or
/// merges as the island holding the other body requires.
fn classify(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = read(cpu, mem, 0x31_6e9b, cpu.edi.wrapping_add(0x88))?;
    push_at(cpu, mem, 0x31_6ea1, cpu.ebp)?;
    cpu.ebp = read(cpu, mem, 0x31_6ea2, cpu.esi)?;
    test(cpu, cpu.ebp);
    write(cpu, mem, 0x31_6ea6, cpu.esp.wrapping_add(0x14), cpu.ecx)?;
    cpu.ebp = body_of(cpu, cpu.ebp);
    cpu.ebx = read(cpu, mem, 0x31_6eb3, cpu.esi.wrapping_add(4))?;
    cpu.ebx = body_of(cpu, cpu.ebx);
    cpu.eax = collidable(cpu, cpu.ebp);
    test(cpu, cpu.ebx);
    write(cpu, mem, 0x31_6ece, cpu.ecx, cpu.eax)?;
    cpu.eax = if cpu.ebx != 0 {
        cpu.ebx.wrapping_add(0x10)
    } else {
        zero(cpu)
    };
    write(cpu, mem, 0x31_6ed9, cpu.ecx.wrapping_add(4), cpu.eax)?;
    cpu.edx = read(cpu, mem, 0x31_6edc, cpu.ebx.wrapping_add(0x20))?;
    cpu.esi = read(cpu, mem, 0x31_6edf, cpu.ebp.wrapping_add(0x20))?;
    cpu.eax = read(cpu, mem, 0x31_6ee2, cpu.esi.wrapping_add(0x44))?;
    let other = read(cpu, mem, 0x31_6ee5, cpu.edx.wrapping_add(0x44))?;
    sub_flags(cpu, cpu.eax, other, 32);
    write(cpu, mem, 0x31_6ee8, cpu.esp.wrapping_add(0x18), cpu.edx)?;
    if cpu.eax == other {
        return create_agent(cpu, mem);
    }
    cpu.ecx = cpu.edi.wrapping_sub(0x1c);
    sub_flags(cpu, cpu.eax, cpu.ecx, 32);
    if cpu.eax == cpu.ecx {
        cpu.ecx = read(cpu, mem, 0x31_6ef5, cpu.edx.wrapping_add(0x44))?;
        write(cpu, mem, 0x31_6ef8, cpu.esp.wrapping_add(0x10), cpu.ecx)?;
    } else {
        write(cpu, mem, 0x31_6efe, cpu.esp.wrapping_add(0x10), cpu.eax)?;
        cpu.ecx = cpu.eax;
    }
    let index = read(cpu, mem, 0x31_6f04, cpu.ecx.wrapping_add(0x24))?;
    sub_flags(cpu, index, u32::MAX, 32);
    if index != u32::MAX {
        let active = byte(cpu, mem, 0x31_6f0a, cpu.ecx.wrapping_add(0x29))?;
        set_al(cpu, active);
        if !test_byte(cpu, active) {
            push_at(cpu, mem, 0x31_6f11, cpu.ecx)?;
            cpu.ecx = read(cpu, mem, 0x31_6f12, cpu.edi.wrapping_add(4))?;
            return call(cpu, mem, 0x31_6f15, WAKE_ISLAND, 0x31_6f1a);
        }
    }
    queue_or_create(cpu, mem)
}

fn queue_or_create(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let split = byte(cpu, mem, 0x31_6f22, cpu.ecx.wrapping_add(0x30))?;
    set_al(cpu, split);
    if !test_byte(cpu, split) {
        cpu.edx = stack(cpu, mem, 0x31_6f29, 0x20)?;
        push_at(cpu, mem, 0x31_6f2d, cpu.edx)?;
        return call(cpu, mem, 0x31_6f2e, NEW_BROAD_PHASE_PAIR, 0x31_6f33);
    }
    let fixed = byte(cpu, mem, 0x31_6f3d, cpu.esi.wrapping_add(0x40))?;
    set_al(cpu, fixed);
    if !test_byte(cpu, fixed) {
        let fixed = byte(cpu, mem, 0x31_6f44, cpu.edx.wrapping_add(0x40))?;
        set_al(cpu, fixed);
        if !test_byte(cpu, fixed) {
            cpu.ecx = read(cpu, mem, 0x31_6f4b, cpu.edi.wrapping_add(4))?;
            push_at(cpu, mem, 0x31_6f4e, cpu.edx)?;
            push_at(cpu, mem, 0x31_6f4f, cpu.esi)?;
            return call(cpu, mem, 0x31_6f50, MERGE_ISLANDS, 0x31_6f55);
        }
    }
    create_agent(cpu, mem)
}

/// Asks the dispatcher for a contact manager for the two bodies' types.
fn create_agent(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = byte(cpu, mem, 0x31_6f59, cpu.edx.wrapping_add(0x48))? as i8 as u32;
    cpu.ecx = byte(cpu, mem, 0x31_6f5d, cpu.esi.wrapping_add(0x48))? as i8 as u32;
    cpu.eax = read(cpu, mem, 0x31_6f61, cpu.edi.wrapping_add(0x7c))?;
    cpu.ecx = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(8));
    cpu.edx = read(cpu, mem, 0x31_6f67, cpu.eax)?;
    let factory = cpu
        .edx
        .wrapping_add(cpu.ecx.wrapping_mul(4))
        .wrapping_add(0xc);
    cpu.ecx = read(cpu, mem, 0x31_6f69, factory)?;
    cpu.edx = read(cpu, mem, 0x31_6f6d, cpu.ecx)?;
    push_at(cpu, mem, 0x31_6f6f, cpu.eax)?;
    push_at(cpu, mem, 0x31_6f70, cpu.ebx)?;
    push_at(cpu, mem, 0x31_6f71, cpu.ebp)?;
    virtual_call(cpu, mem, 0x31_6f72, cpu.edx, 4, 0x31_6f75)
}

/// Stores the new agent; without a usable one the contact manager is released.
fn take_agent(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = stack(cpu, mem, 0x31_6fb5, 0x24)?;
    cpu.esp = add(cpu, cpu.esp, 0x10);
    test(cpu, cpu.eax);
    write(cpu, mem, 0x31_6fbe, cpu.ecx.wrapping_add(8), cpu.eax)?;
    let mut usable = false;
    if cpu.eax != 0 {
        cpu.edx = read(cpu, mem, 0x31_6fc3, cpu.eax.wrapping_add(8))?;
        usable = test(cpu, cpu.edx);
    }
    if !usable {
        write(cpu, mem, 0x31_7035, cpu.ecx.wrapping_add(8), 0)?;
        cpu.edx = read(cpu, mem, 0x31_703c, cpu.esi)?;
        cpu.ecx = cpu.esi;
        return virtual_call(cpu, mem, 0x31_7040, cpu.edx, 0x10, 0x31_7043);
    }
    cpu.esi = read(cpu, mem, 0x31_6fca, cpu.ebp.wrapping_add(0x20))?;
    cpu.ecx = read(cpu, mem, 0x31_6fcd, cpu.esi.wrapping_add(0x3c))?;
    cpu.eax = read(cpu, mem, 0x31_6fd0, cpu.ebx.wrapping_add(0x20))?;
    cpu.edx = read(cpu, mem, 0x31_6fd3, cpu.ecx)?;
    write(cpu, mem, 0x31_6fd5, cpu.esp.wrapping_add(0x20), cpu.eax)?;
    virtual_call(cpu, mem, 0x31_6fd9, cpu.edx, 0x18, 0x31_6fdc)
}

/// Neither motion is fixed: the collision filter sets the record's flags.
fn ask_filter(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = read(cpu, mem, 0x31_7000, cpu.edi.wrapping_add(4))?;
    cpu.ecx = read(cpu, mem, 0x31_7003, cpu.ecx.wrapping_add(0x250))?;
    cpu.edx = read(cpu, mem, 0x31_7009, cpu.ecx)?;
    push_at(cpu, mem, 0x31_700b, cpu.ebx)?;
    push_at(cpu, mem, 0x31_700c, cpu.ebp)?;
    cpu.eax = cpu.esp.wrapping_add(0x28);
    push_at(cpu, mem, 0x31_7011, cpu.eax)?;
    virtual_call(cpu, mem, 0x31_7012, cpu.edx, 4, 0x31_7015)
}

fn keep_record(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let written = cpu.edi.wrapping_add(0x88);
    let at = read(cpu, mem, 0x31_7043, written)?;
    write(cpu, mem, 0x31_7043, written, at.wrapping_add(0x10))?;
    cpu.ebp = pop_at(cpu, mem, 0x31_704a)?;
    leave_addition(cpu, mem, 0x31_704b)
}
