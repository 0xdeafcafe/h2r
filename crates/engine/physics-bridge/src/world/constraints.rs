//! Constraints joining and leaving the world, the islands they wake or ask to
//! merge, and the queue of objects whose listeners need closing up.

use super::*;

/// Queues the constraint while the world is stepping (`+0x12c`), else removes
/// it from the island that holds it. The first argument receives whether it
/// was removed now.
pub(super) fn remove_constraint(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30_ca30 => {
            let stepping = byte(cpu, mem, pc, cpu.ecx.wrapping_add(0x12c))?;
            sub_flags(cpu, stepping.into(), 1, 8);
            push_at(cpu, mem, 0x30_ca37, cpu.esi)?;
            if stepping == 1 {
                cpu.eax = read(cpu, mem, 0x30_ca3a, cpu.ecx.wrapping_add(0x104))?;
                cpu.esi = cpu.ecx.wrapping_add(0xfc);
                cpu.ecx = read(cpu, mem, 0x30_ca46, cpu.esi.wrapping_add(4))?;
                if let Some(out) = reserve_if_full(cpu, mem, 4, cpu.esi, 0x30_ca52)? {
                    return Ok(out);
                }
                return queue_removal(cpu, mem);
            }
            push_at(cpu, mem, 0x30_ca7b, cpu.edi)?;
            cpu.edi = stack(cpu, mem, 0x30_ca7c, 0x10)?;
            cpu.eax = read(cpu, mem, 0x30_ca80, cpu.edi.wrapping_add(0xc))?;
            cpu.esi = read(cpu, mem, 0x30_ca83, cpu.eax.wrapping_add(0x44))?;
            let index = read(cpu, mem, 0x30_ca86, cpu.esi.wrapping_add(0x24))?;
            sub_flags(cpu, index, u32::MAX, 32);
            if index == u32::MAX {
                cpu.edx = read(cpu, mem, 0x30_ca8c, cpu.edi.wrapping_add(0x10))?;
                cpu.esi = read(cpu, mem, 0x30_ca8f, cpu.edx.wrapping_add(0x44))?;
            }
            push_at(cpu, mem, 0x30_ca92, cpu.edi)?;
            push_at(cpu, mem, 0x30_ca93, cpu.ecx)?;
            call(cpu, mem, 0x30_ca94, CONSTRAINT_REMOVED, 0x30_ca99)
        }
        0x30_ca5a => {
            cpu.esp = add(cpu, cpu.esp, 8);
            queue_removal(cpu, mem)
        }
        0x30_ca99 => {
            cpu.eax = read(cpu, mem, pc, cpu.esi)?;
            cpu.esp = add(cpu, cpu.esp, 8);
            push_at(cpu, mem, 0x30_ca9e, cpu.edi)?;
            cpu.ecx = cpu.esi;
            virtual_call(cpu, mem, 0x30_caa1, cpu.eax, 4, 0x30_caa4)
        }
        _ => {
            cpu.eax = stack(cpu, mem, 0x30_caa4, 0xc)?;
            cpu.edi = pop_at(cpu, mem, 0x30_caa8)?;
            set_byte(cpu, mem, 0x30_caa9, cpu.eax, 1)?;
            cpu.esi = pop_at(cpu, mem, 0x30_caac)?;
            ret(cpu, mem, 0x30_caad, 8)
        }
    }
}

fn queue_removal(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = read(cpu, mem, 0x30_ca5d, cpu.esi.wrapping_add(4))?;
    cpu.edx = read(cpu, mem, 0x30_ca60, cpu.esi)?;
    cpu.eax = stack(cpu, mem, 0x30_ca62, 0xc)?;
    let slot = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
    write(cpu, mem, 0x30_ca66, slot, cpu.eax)?;
    let size = cpu.esi.wrapping_add(4);
    let before = read(cpu, mem, 0x30_ca69, size)?;
    let after = inc(cpu, before);
    write(cpu, mem, 0x30_ca69, size, after)?;
    increment_word(cpu, mem, 0x30_ca6c, cpu.eax.wrapping_add(6))?;
    cpu.eax = stack(cpu, mem, 0x30_ca70, 8)?;
    set_byte(cpu, mem, 0x30_ca74, cpu.eax, 0)?;
    cpu.esi = pop_at(cpu, mem, 0x30_ca77)?;
    ret(cpu, mem, 0x30_ca78, 8)
}

/// Moves a sleeping island from the inactive array (`+0x14`) to the active one
/// (`+8`), clears its deactivation timers and tells the listeners.
pub(super) fn activate_island(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30_ccd0 => {
            push_at(cpu, mem, pc, cpu.ebx)?;
            push_at(cpu, mem, 0x30_ccd1, cpu.esi)?;
            push_at(cpu, mem, 0x30_ccd2, cpu.edi)?;
            cpu.edi = cpu.ecx;
            cpu.eax = read(cpu, mem, 0x30_ccd5, cpu.edi.wrapping_add(0x10))?;
            cpu.ecx = read(cpu, mem, 0x30_ccd8, cpu.edi.wrapping_add(0xc))?;
            cpu.ebx = cpu.edi.wrapping_add(8);
            if let Some(out) = reserve_if_full(cpu, mem, 4, cpu.ebx, 0x30_cce7)? {
                return Ok(out);
            }
            move_island(cpu, mem)
        }
        0x30_ccef => {
            cpu.esp = add(cpu, cpu.esp, 8);
            move_island(cpu, mem)
        }
        _ => {
            cpu.esp = add(cpu, cpu.esp, 8);
            cpu.edi = pop_at(cpu, mem, 0x30_cd3d)?;
            set_byte(
                cpu,
                mem,
                0x30_cd3e,
                cpu.esi.wrapping_add(0x30),
                cpu.ebx as u8,
            )?;
            cpu.esi = pop_at(cpu, mem, 0x30_cd41)?;
            cpu.ebx = pop_at(cpu, mem, 0x30_cd42)?;
            ret(cpu, mem, 0x30_cd43, 4)
        }
    }
}

fn move_island(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = read(cpu, mem, 0x30_ccf2, cpu.ebx.wrapping_add(4))?;
    cpu.edx = read(cpu, mem, 0x30_ccf5, cpu.ebx)?;
    cpu.esi = stack(cpu, mem, 0x30_ccf7, 0x10)?;
    let slot = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
    write(cpu, mem, 0x30_ccfb, slot, cpu.esi)?;
    let size = cpu.ebx.wrapping_add(4);
    let before = read(cpu, mem, 0x30_ccfe, size)?;
    let after = inc(cpu, before);
    write(cpu, mem, 0x30_ccfe, size, after)?;

    let inactive = cpu.edi.wrapping_add(0x14);
    let count = cpu.edi.wrapping_add(0x18);
    cpu.eax = read(cpu, mem, 0x30_cd01, inactive)?;
    cpu.ecx = read(cpu, mem, 0x30_cd04, count)?;
    let last = cpu
        .eax
        .wrapping_add(cpu.ecx.wrapping_mul(4))
        .wrapping_sub(4);
    cpu.ecx = read(cpu, mem, 0x30_cd07, last)?;
    cpu.edx = read(cpu, mem, 0x30_cd0b, cpu.esi.wrapping_add(0x24))?;
    let hole = cpu.eax.wrapping_add(cpu.edx.wrapping_mul(4));
    write(cpu, mem, 0x30_cd0e, hole, cpu.ecx)?;
    cpu.edx = read(cpu, mem, 0x30_cd11, inactive)?;
    cpu.eax = read(cpu, mem, 0x30_cd14, cpu.esi.wrapping_add(0x24))?;
    let moved = cpu.edx.wrapping_add(cpu.eax.wrapping_mul(4));
    cpu.ecx = read(cpu, mem, 0x30_cd17, moved)?;
    write(cpu, mem, 0x30_cd1a, cpu.ecx.wrapping_add(0x24), cpu.eax)?;
    let before = read(cpu, mem, 0x30_cd1d, count)?;
    let after = dec(cpu, before);
    write(cpu, mem, 0x30_cd1d, count, after)?;

    cpu.edx = read(cpu, mem, 0x30_cd20, cpu.edi.wrapping_add(0xc))?;
    cpu.edx = dec(cpu, cpu.edx);
    write(cpu, mem, 0x30_cd24, cpu.esi.wrapping_add(0x24), cpu.edx)?;
    set_byte(cpu, mem, 0x30_cd27, cpu.esi.wrapping_add(0x29), 1)?;
    cpu.ebx = zero(cpu);
    push_at(cpu, mem, 0x30_cd2d, cpu.esi)?;
    push_at(cpu, mem, 0x30_cd2e, cpu.edi)?;
    write(cpu, mem, 0x30_cd2f, cpu.esi.wrapping_add(0x34), cpu.ebx)?;
    write(cpu, mem, 0x30_cd32, cpu.esi.wrapping_add(0x38), cpu.ebx)?;
    call(cpu, mem, 0x30_cd35, ISLAND_ACTIVATED, 0x30_cd3a)
}

/// References the object and appends it to the cleanup list at `+0x114`.
pub(super) fn queue_listener_cleanup(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x30_cd50 {
        push_at(cpu, mem, pc, cpu.esi)?;
        push_at(cpu, mem, 0x30_cd51, cpu.edi)?;
        cpu.edi = stack(cpu, mem, 0x30_cd52, 0xc)?;
        increment_word(cpu, mem, 0x30_cd56, cpu.edi.wrapping_add(6))?;
        cpu.eax = read(cpu, mem, 0x30_cd5a, cpu.ecx.wrapping_add(0x11c))?;
        cpu.esi = cpu.ecx.wrapping_add(0x114);
        cpu.ecx = read(cpu, mem, 0x30_cd66, cpu.esi.wrapping_add(4))?;
        if let Some(out) = reserve_if_full(cpu, mem, 4, cpu.esi, 0x30_cd72)? {
            return Ok(out);
        }
    } else {
        cpu.esp = add(cpu, cpu.esp, 8);
    }
    cpu.ecx = read(cpu, mem, 0x30_cd7d, cpu.esi.wrapping_add(4))?;
    cpu.edx = read(cpu, mem, 0x30_cd80, cpu.esi)?;
    let slot = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
    write(cpu, mem, 0x30_cd82, slot, cpu.edi)?;
    cpu.eax = read(cpu, mem, 0x30_cd85, cpu.esi.wrapping_add(4))?;
    cpu.eax = inc(cpu, cpu.eax);
    cpu.edi = pop_at(cpu, mem, 0x30_cd89)?;
    write(cpu, mem, 0x30_cd8a, cpu.esi.wrapping_add(4), cpu.eax)?;
    cpu.esi = pop_at(cpu, mem, 0x30_cd8d)?;
    ret(cpu, mem, 0x30_cd8e, 4)
}

/// Appends an island pair to the merge requests at `+0x20`.
pub(super) fn request_merge(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x30_d160 {
        push_at(cpu, mem, pc, cpu.ebx)?;
        push_at(cpu, mem, 0x30_d161, cpu.esi)?;
        cpu.ebx = cpu.ecx;
        cpu.esi = read(cpu, mem, 0x30_d164, cpu.ebx.wrapping_add(0x24))?;
        cpu.eax = read(cpu, mem, 0x30_d167, cpu.ebx.wrapping_add(0x28))?;
        push_at(cpu, mem, 0x30_d16a, cpu.edi)?;
        cpu.edi = cpu.ebx.wrapping_add(0x20);
        cpu.esi = inc(cpu, cpu.esi);
        if let Some(out) = reserve_for(cpu, mem, cpu.esi, 8, cpu.edi, 0x30_d180)? {
            return Ok(out);
        }
    } else {
        cpu.esp = add(cpu, cpu.esp, 0xc);
    }
    cpu.edx = stack(cpu, mem, 0x30_d18c, 0x10)?;
    write(cpu, mem, 0x30_d190, cpu.edi.wrapping_add(4), cpu.esi)?;
    let size = cpu.ebx.wrapping_add(0x24);
    cpu.eax = read(cpu, mem, 0x30_d193, size)?;
    cpu.ecx = read(cpu, mem, 0x30_d196, cpu.edi)?;
    let entry = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(8));
    write(cpu, mem, 0x30_d198, entry.wrapping_sub(8), cpu.edx)?;
    cpu.ecx = read(cpu, mem, 0x30_d19c, cpu.edi)?;
    cpu.eax = read(cpu, mem, 0x30_d19e, size)?;
    cpu.edx = stack(cpu, mem, 0x30_d1a1, 0x14)?;
    cpu.edi = pop_at(cpu, mem, 0x30_d1a5)?;
    cpu.esi = pop_at(cpu, mem, 0x30_d1a6)?;
    let entry = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(8));
    write(cpu, mem, 0x30_d1a7, entry.wrapping_sub(4), cpu.edx)?;
    cpu.ebx = pop_at(cpu, mem, 0x30_d1ab)?;
    ret(cpu, mem, 0x30_d1ac, 8)
}

/// Gives the constraint to the island of its entities, asking for a merge when
/// they are on two islands that both move (the fixed island is at `+0x2c`).
pub(super) fn add_constraint(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30_d2b0 => {
            push_at(cpu, mem, pc, cpu.ebx)?;
            push_at(cpu, mem, 0x30_d2b1, cpu.ebp)?;
            cpu.ebp = stack(cpu, mem, 0x30_d2b2, 0xc)?;
            cpu.edx = read(cpu, mem, 0x30_d2b6, cpu.ebp.wrapping_add(0x10))?;
            cpu.ebx = read(cpu, mem, 0x30_d2b9, cpu.edx.wrapping_add(0x44))?;
            push_at(cpu, mem, 0x30_d2bc, cpu.esi)?;
            push_at(cpu, mem, 0x30_d2bd, cpu.edi)?;
            cpu.edi = cpu.ecx;
            cpu.ecx = read(cpu, mem, 0x30_d2c0, cpu.ebp.wrapping_add(0xc))?;
            cpu.esi = read(cpu, mem, 0x30_d2c3, cpu.ecx.wrapping_add(0x44))?;
            cpu.eax = read(cpu, mem, 0x30_d2c6, cpu.edi.wrapping_add(0x2c))?;
            sub_flags(cpu, cpu.esi, cpu.eax, 32);
            if cpu.esi == cpu.eax {
                push_at(cpu, mem, 0x30_d2cd, cpu.ebp)?;
                cpu.ecx = cpu.ebx;
                return call(cpu, mem, 0x30_d2d0, ISLAND_ADD_CONSTRAINT, 0x30_d2d5);
            }
            sub_flags(cpu, cpu.ebx, cpu.eax, 32);
            let merge = cpu.ebx != cpu.eax && {
                sub_flags(cpu, cpu.esi, cpu.ebx, 32);
                cpu.esi != cpu.ebx
            };
            if merge {
                push_at(cpu, mem, 0x30_d2e7, cpu.edx)?;
                push_at(cpu, mem, 0x30_d2e8, cpu.ecx)?;
                cpu.ecx = cpu.edi;
                return call(cpu, mem, 0x30_d2eb, REQUEST_MERGE, 0x30_d2f0);
            }
            add_to_first(cpu, mem)
        }
        0x30_d2d5 => {
            let active = byte(cpu, mem, pc, cpu.ebx.wrapping_add(0x29))?;
            set_al(cpu, active);
            if test_byte(cpu, active) {
                return announce(cpu, mem);
            }
            push_at(cpu, mem, 0x30_d2dc, cpu.ebx)?;
            wake(cpu, mem)
        }
        0x30_d2f0 => add_to_first(cpu, mem),
        0x30_d2f8 => {
            let active = byte(cpu, mem, pc, cpu.esi.wrapping_add(0x29))?;
            set_al(cpu, active);
            if test_byte(cpu, active) {
                return announce(cpu, mem);
            }
            push_at(cpu, mem, 0x30_d2ff, cpu.esi)?;
            wake(cpu, mem)
        }
        0x30_d307 => announce(cpu, mem),
        _ => {
            cpu.esp = add(cpu, cpu.esp, 8);
            cpu.edi = pop_at(cpu, mem, 0x30_d311)?;
            cpu.esi = pop_at(cpu, mem, 0x30_d312)?;
            cpu.eax = cpu.ebp;
            cpu.ebp = pop_at(cpu, mem, 0x30_d315)?;
            cpu.ebx = pop_at(cpu, mem, 0x30_d316)?;
            ret(cpu, mem, 0x30_d317, 4)
        }
    }
}

fn add_to_first(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push_at(cpu, mem, 0x30_d2f0, cpu.ebp)?;
    cpu.ecx = cpu.esi;
    call(cpu, mem, 0x30_d2f3, ISLAND_ADD_CONSTRAINT, 0x30_d2f8)
}

fn wake(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = cpu.edi;
    call(cpu, mem, 0x30_d302, ACTIVATE_ISLAND, 0x30_d307)
}

fn announce(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push_at(cpu, mem, 0x30_d307, cpu.ebp)?;
    push_at(cpu, mem, 0x30_d308, cpu.edi)?;
    call(cpu, mem, 0x30_d309, CONSTRAINT_ADDED, 0x30_d30e)
}
