//! Merging the second island into the first: its pairs, entities (`+0x3c`),
//! actions (`+0x4c`), constraints (`+0x58`), pending pairs (`+0x74`) and size
//! totals move over, then it leaves the active array and is deleted.
//!
//! Each copy loop walks the second island's array once over a guest `i32`
//! count.

use super::*;

pub(super) fn merge(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30_f030 => start(cpu, mem),
        0x30_f057 => wake_second(cpu, mem),
        0x30_f066 => merge_broad_phase(cpu, mem),
        0x30_f073 => size_entities(cpu, mem),
        0x30_f09e => {
            cpu.esp = add(cpu, cpu.esp, 0xc);
            move_entities(cpu, mem)
        }
        0x30_f103 => {
            cpu.ecx = stack(cpu, mem, pc, 0x24)?;
            cpu.esp = add(cpu, cpu.esp, 0xc);
            move_actions(cpu, mem)
        }
        0x30_f16c => {
            cpu.ecx = stack(cpu, mem, pc, 0x24)?;
            cpu.esp = add(cpu, cpu.esp, 0xc);
            move_constraints(cpu, mem)
        }
        0x30_f207 => {
            cpu.ecx = stack(cpu, mem, pc, 0x24)?;
            cpu.esp = add(cpu, cpu.esp, 0xc);
            move_pending_pairs(cpu, mem)
        }
        _ => leave_merge(cpu, mem),
    }
}

fn start(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push_at(cpu, mem, 0x30_f030, cpu.ecx)?;
    push_at(cpu, mem, 0x30_f031, cpu.ebx)?;
    cpu.ebx = stack(cpu, mem, 0x30_f032, 0xc)?;
    push_at(cpu, mem, 0x30_f036, cpu.esi)?;
    push_at(cpu, mem, 0x30_f037, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0x30_f038, 0x18)?;
    sub_flags(cpu, cpu.ebx, cpu.edi, 32);
    cpu.esi = cpu.ecx;
    write(cpu, mem, 0x30_f040, cpu.esp.wrapping_add(0xc), cpu.esi)?;
    if cpu.ebx == cpu.edi {
        return leave_merge(cpu, mem);
    }
    let active = byte(cpu, mem, 0x30_f04a, cpu.ebx.wrapping_add(0x29))?;
    set_al(cpu, active);
    if !test_byte(cpu, active) {
        push_at(cpu, mem, 0x30_f051, cpu.ebx)?;
        return call(cpu, mem, 0x30_f052, ACTIVATE_ISLAND, 0x30_f057);
    }
    wake_second(cpu, mem)
}

fn wake_second(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let active = byte(cpu, mem, 0x30_f057, cpu.edi.wrapping_add(0x29))?;
    set_al(cpu, active);
    if !test_byte(cpu, active) {
        push_at(cpu, mem, 0x30_f05e, cpu.edi)?;
        cpu.ecx = cpu.esi;
        return call(cpu, mem, 0x30_f061, ACTIVATE_ISLAND, 0x30_f066);
    }
    merge_broad_phase(cpu, mem)
}

fn merge_broad_phase(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.edi.wrapping_add(0x68);
    push_at(cpu, mem, 0x30_f069, cpu.ebp)?;
    push_at(cpu, mem, 0x30_f06a, cpu.eax)?;
    cpu.esi = cpu.ebx.wrapping_add(0x68);
    call(cpu, mem, 0x30_f06e, MERGE_SORTED_PAIRS, 0x30_f073)
}

fn size_entities(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebp = read(cpu, mem, 0x30_f073, cpu.ebx.wrapping_add(0x40))?;
    cpu.esi = read(cpu, mem, 0x30_f076, cpu.edi.wrapping_add(0x40))?;
    cpu.eax = read(cpu, mem, 0x30_f079, cpu.ebx.wrapping_add(0x44))?;
    cpu.ecx = cpu.ebx.wrapping_add(0x3c);
    cpu.esi = add(cpu, cpu.esi, cpu.ebp);
    cpu.esp = add(cpu, cpu.esp, 4);
    if let Some(out) = reserve_for(cpu, mem, cpu.esi, 4, cpu.ecx, 0x30_f095)? {
        return Ok(out);
    }
    move_entities(cpu, mem)
}

fn move_entities(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let (from, count) = (cpu.edi.wrapping_add(0x3c), cpu.edi.wrapping_add(0x40));
    write(cpu, mem, 0x30_f0a1, cpu.ebx.wrapping_add(0x40), cpu.esi)?;
    cpu.ecx = read(cpu, mem, 0x30_f0a4, count)?;
    cpu.eax = zero(cpu);
    test(cpu, cpu.ecx);
    if cpu.ecx as i32 > 0 {
        loop {
            cpu.ecx = read(cpu, mem, 0x30_f0b0, from)?;
            let at = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
            cpu.ecx = read(cpu, mem, 0x30_f0b3, at)?;
            cpu.edx = read(cpu, mem, 0x30_f0b6, cpu.ebx.wrapping_add(0x3c))?;
            let to = cpu.edx.wrapping_add(cpu.ebp.wrapping_mul(4));
            write(cpu, mem, 0x30_f0b9, to, cpu.ecx)?;
            cpu.edx = read(cpu, mem, 0x30_f0bc, from)?;
            let at = cpu.edx.wrapping_add(cpu.eax.wrapping_mul(4));
            cpu.ecx = read(cpu, mem, 0x30_f0bf, at)?;
            write(cpu, mem, 0x30_f0c2, cpu.ecx.wrapping_add(0x44), cpu.ebx)?;
            cpu.edx = read(cpu, mem, 0x30_f0c5, from)?;
            let at = cpu.edx.wrapping_add(cpu.eax.wrapping_mul(4));
            cpu.ecx = read(cpu, mem, 0x30_f0c8, at)?;
            write(cpu, mem, 0x30_f0cb, cpu.ecx.wrapping_add(0x58), cpu.ebp)?;
            cpu.ecx = read(cpu, mem, 0x30_f0ce, count)?;
            cpu.eax = inc(cpu, cpu.eax);
            cpu.ebp = inc(cpu, cpu.ebp);
            if !compare_less(cpu, cpu.eax, cpu.ecx) {
                break;
            }
        }
    }
    cpu.ecx = read(cpu, mem, 0x30_f0d7, cpu.ebx.wrapping_add(0x50))?;
    cpu.esi = read(cpu, mem, 0x30_f0da, cpu.edi.wrapping_add(0x50))?;
    cpu.eax = read(cpu, mem, 0x30_f0dd, cpu.ebx.wrapping_add(0x54))?;
    cpu.ebp = cpu.ebx.wrapping_add(0x4c);
    cpu.esi = add(cpu, cpu.esi, cpu.ecx);
    write(cpu, mem, 0x30_f0ec, cpu.esp.wrapping_add(0x18), cpu.ecx)?;
    if let Some(out) = reserve_for(cpu, mem, cpu.esi, 4, cpu.ebp, 0x30_f0fa)? {
        return Ok(out);
    }
    move_actions(cpu, mem)
}

fn move_actions(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let (from, count) = (cpu.edi.wrapping_add(0x4c), cpu.edi.wrapping_add(0x50));
    write(cpu, mem, 0x30_f10a, cpu.ebp.wrapping_add(4), cpu.esi)?;
    cpu.edx = read(cpu, mem, 0x30_f10d, count)?;
    cpu.eax = zero(cpu);
    test(cpu, cpu.edx);
    if cpu.edx as i32 > 0 {
        cpu.ecx = shl(cpu, cpu.ecx, 2);
        loop {
            cpu.edx = read(cpu, mem, 0x30_f120, from)?;
            let at = cpu.edx.wrapping_add(cpu.eax.wrapping_mul(4));
            cpu.edx = read(cpu, mem, 0x30_f123, at)?;
            cpu.esi = read(cpu, mem, 0x30_f126, cpu.ebp)?;
            write(cpu, mem, 0x30_f129, cpu.ecx.wrapping_add(cpu.esi), cpu.edx)?;
            cpu.edx = read(cpu, mem, 0x30_f12c, from)?;
            let at = cpu.edx.wrapping_add(cpu.eax.wrapping_mul(4));
            cpu.edx = read(cpu, mem, 0x30_f12f, at)?;
            write(cpu, mem, 0x30_f132, cpu.edx.wrapping_add(0x10), cpu.ebx)?;
            cpu.edx = read(cpu, mem, 0x30_f135, count)?;
            cpu.eax = inc(cpu, cpu.eax);
            cpu.ecx = add(cpu, cpu.ecx, 4);
            if !compare_less(cpu, cpu.eax, cpu.edx) {
                break;
            }
        }
    }
    cpu.ecx = read(cpu, mem, 0x30_f140, cpu.ebx.wrapping_add(0x5c))?;
    cpu.esi = read(cpu, mem, 0x30_f143, cpu.edi.wrapping_add(0x5c))?;
    cpu.eax = read(cpu, mem, 0x30_f146, cpu.ebx.wrapping_add(0x60))?;
    cpu.ebp = cpu.ebx.wrapping_add(0x58);
    cpu.esi = add(cpu, cpu.esi, cpu.ecx);
    write(cpu, mem, 0x30_f155, cpu.esp.wrapping_add(0x18), cpu.ecx)?;
    if let Some(out) = reserve_for(cpu, mem, cpu.esi, 4, cpu.ebp, 0x30_f163)? {
        return Ok(out);
    }
    move_constraints(cpu, mem)
}

fn move_constraints(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let (from, count) = (cpu.edi.wrapping_add(0x58), cpu.edi.wrapping_add(0x5c));
    write(cpu, mem, 0x30_f173, cpu.ebp.wrapping_add(4), cpu.esi)?;
    cpu.edx = read(cpu, mem, 0x30_f176, count)?;
    cpu.eax = zero(cpu);
    test(cpu, cpu.edx);
    if cpu.edx as i32 > 0 {
        cpu.edx = cpu.ecx.wrapping_mul(4);
        loop {
            cpu.ecx = read(cpu, mem, 0x30_f186, from)?;
            let at = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
            cpu.ecx = read(cpu, mem, 0x30_f189, at)?;
            cpu.esi = read(cpu, mem, 0x30_f18c, cpu.ebp)?;
            write(cpu, mem, 0x30_f18f, cpu.edx.wrapping_add(cpu.esi), cpu.ecx)?;
            write(cpu, mem, 0x30_f192, cpu.ecx.wrapping_add(0x14), cpu.ebx)?;
            cpu.ecx = read(cpu, mem, 0x30_f195, count)?;
            cpu.eax = inc(cpu, cpu.eax);
            cpu.edx = add(cpu, cpu.edx, 4);
            if !compare_less(cpu, cpu.eax, cpu.ecx) {
                break;
            }
        }
    }
    add_totals(cpu, mem)
}

fn add_totals(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = read(cpu, mem, 0x30_f1a0, cpu.edi.wrapping_add(8))?;
    cpu.ecx = read(cpu, mem, 0x30_f1a3, cpu.ebx.wrapping_add(8))?;
    sub_flags(cpu, cpu.ecx, cpu.eax, 32);
    if cpu.ecx as i32 > cpu.eax as i32 {
        cpu.eax = cpu.ecx;
    }
    cpu.ebp = read(cpu, mem, 0x30_f1ac, cpu.ebx.wrapping_add(0xc))?;
    cpu.esi = read(cpu, mem, 0x30_f1af, cpu.ebx.wrapping_add(0x10))?;
    write(cpu, mem, 0x30_f1b2, cpu.ebx.wrapping_add(8), cpu.eax)?;
    cpu.edx = read(cpu, mem, 0x30_f1b5, cpu.edi.wrapping_add(0xc))?;
    cpu.ebp = add(cpu, cpu.ebp, cpu.edx);
    cpu.edx = read(cpu, mem, 0x30_f1ba, cpu.ebx.wrapping_add(0x18))?;
    write(cpu, mem, 0x30_f1bd, cpu.ebx.wrapping_add(0xc), cpu.ebp)?;
    cpu.eax = read(cpu, mem, 0x30_f1c0, cpu.edi.wrapping_add(0x10))?;
    cpu.esi = add(cpu, cpu.esi, cpu.eax);
    cpu.eax = read(cpu, mem, 0x30_f1c5, cpu.ebx.wrapping_add(0x14))?;
    write(cpu, mem, 0x30_f1c8, cpu.ebx.wrapping_add(0x10), cpu.esi)?;
    cpu.ecx = read(cpu, mem, 0x30_f1cb, cpu.edi.wrapping_add(0x18))?;
    cpu.edx = add(cpu, cpu.edx, cpu.ecx);
    cpu.ecx = read(cpu, mem, 0x30_f1d0, cpu.ebx.wrapping_add(0x78))?;
    write(cpu, mem, 0x30_f1d3, cpu.ebx.wrapping_add(0x18), cpu.edx)?;
    cpu.edx = read(cpu, mem, 0x30_f1d6, cpu.edi.wrapping_add(0x14))?;
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    write(cpu, mem, 0x30_f1db, cpu.ebx.wrapping_add(0x14), cpu.eax)?;
    cpu.esi = read(cpu, mem, 0x30_f1de, cpu.edi.wrapping_add(0x78))?;
    cpu.eax = read(cpu, mem, 0x30_f1e1, cpu.ebx.wrapping_add(0x7c))?;
    cpu.ebp = cpu.ebx.wrapping_add(0x74);
    cpu.esi = add(cpu, cpu.esi, cpu.ecx);
    write(cpu, mem, 0x30_f1f0, cpu.esp.wrapping_add(0x18), cpu.ecx)?;
    if let Some(out) = reserve_for(cpu, mem, cpu.esi, 8, cpu.ebp, 0x30_f1fe)? {
        return Ok(out);
    }
    move_pending_pairs(cpu, mem)
}

fn move_pending_pairs(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let (from, count) = (cpu.edi.wrapping_add(0x74), cpu.edi.wrapping_add(0x78));
    let into = cpu.ebx.wrapping_add(0x74);
    write(cpu, mem, 0x30_f20e, cpu.ebp.wrapping_add(4), cpu.esi)?;
    cpu.edx = read(cpu, mem, 0x30_f211, count)?;
    cpu.eax = zero(cpu);
    test(cpu, cpu.edx);
    if cpu.edx as i32 > 0 {
        cpu.ecx = shl(cpu, cpu.ecx, 3);
        loop {
            cpu.edx = read(cpu, mem, 0x30_f220, from)?;
            let at = cpu.edx.wrapping_add(cpu.eax.wrapping_mul(8));
            cpu.ebp = read(cpu, mem, 0x30_f223, at)?;
            cpu.esi = read(cpu, mem, 0x30_f226, into)?;
            write(cpu, mem, 0x30_f229, cpu.ecx.wrapping_add(cpu.esi), cpu.ebp)?;
            cpu.edx = read(cpu, mem, 0x30_f22c, at.wrapping_add(4))?;
            let to = cpu.ecx.wrapping_add(cpu.esi).wrapping_add(4);
            write(cpu, mem, 0x30_f230, to, cpu.edx)?;
            cpu.edx = read(cpu, mem, 0x30_f234, count)?;
            cpu.eax = inc(cpu, cpu.eax);
            cpu.ecx = add(cpu, cpu.ecx, 8);
            if !compare_less(cpu, cpu.eax, cpu.edx) {
                break;
            }
        }
    }
    retire_second(cpu, mem)
}

/// Removes the second island from the active array, carries its flags over
/// and deletes it.
fn retire_second(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = stack(cpu, mem, 0x30_f23f, 0x10)?;
    let (array, size) = (cpu.eax.wrapping_add(8), cpu.eax.wrapping_add(0xc));
    let index = cpu.edi.wrapping_add(0x24);
    cpu.ecx = read(cpu, mem, 0x30_f243, array)?;
    cpu.edx = read(cpu, mem, 0x30_f246, size)?;
    let last = cpu
        .ecx
        .wrapping_add(cpu.edx.wrapping_mul(4))
        .wrapping_sub(4);
    cpu.edx = read(cpu, mem, 0x30_f249, last)?;
    cpu.esi = read(cpu, mem, 0x30_f24d, index)?;
    let hole = cpu.ecx.wrapping_add(cpu.esi.wrapping_mul(4));
    write(cpu, mem, 0x30_f250, hole, cpu.edx)?;
    cpu.ecx = read(cpu, mem, 0x30_f253, index)?;
    cpu.edx = read(cpu, mem, 0x30_f256, array)?;
    let moved = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
    cpu.edx = read(cpu, mem, 0x30_f259, moved)?;
    write(cpu, mem, 0x30_f25c, cpu.edx.wrapping_add(0x24), cpu.ecx)?;
    let before = read(cpu, mem, 0x30_f25f, size)?;
    let after = dec(cpu, before);
    write(cpu, mem, 0x30_f25f, size, after)?;

    let changed = byte(cpu, mem, 0x30_f262, cpu.ebx.wrapping_add(0x28))?;
    set_al(cpu, changed);
    let first = test_byte(cpu, changed);
    cpu.ebp = pop_at(cpu, mem, 0x30_f267)?;
    let changed = first || {
        let second = byte(cpu, mem, 0x30_f26a, cpu.edi.wrapping_add(0x28))?;
        set_al(cpu, second);
        test_byte(cpu, second)
    };
    if changed {
        set_al(cpu, 1);
    } else {
        set_al(cpu, 0);
        logic_flags(cpu, 0);
    }
    set_byte(
        cpu,
        mem,
        0x30_f277,
        cpu.ebx.wrapping_add(0x28),
        cpu.eax as u8,
    )?;
    let flag = byte(cpu, mem, 0x30_f27a, cpu.edi.wrapping_add(0xae))?;
    set_al(cpu, flag);
    if test_byte(cpu, flag) {
        set_byte(cpu, mem, 0x30_f284, cpu.ebx.wrapping_add(0xae), 1)?;
    }
    cpu.eax = read(cpu, mem, 0x30_f28b, cpu.edi)?;
    push_at(cpu, mem, 0x30_f28d, 1)?;
    cpu.ecx = cpu.edi;
    virtual_call(cpu, mem, 0x30_f291, cpu.eax, 0, 0x30_f293)
}

fn leave_merge(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop_at(cpu, mem, 0x30_f293)?;
    cpu.esi = pop_at(cpu, mem, 0x30_f294)?;
    cpu.eax = cpu.ebx;
    cpu.ebx = pop_at(cpu, mem, 0x30_f297)?;
    cpu.ecx = pop_at(cpu, mem, 0x30_f298)?;
    ret(cpu, mem, 0x30_f299, 8)
}
