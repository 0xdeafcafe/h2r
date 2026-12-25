//! Entities leaving the world: from their island, the island list and the
//! listener cleanup queue, or onto the removal queue while the world steps.

use super::*;

/// Takes the entity off its island, deletes the island if that emptied it,
/// then closes up and releases every object queued for listener cleanup.
pub(super) fn remove_from_simulation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30_e2c0 => {
            cpu.eax = stack(cpu, mem, pc, 4)?;
            push_at(cpu, mem, 0x30_e2c4, cpu.ebp)?;
            push_at(cpu, mem, 0x30_e2c5, cpu.esi)?;
            push_at(cpu, mem, 0x30_e2c6, cpu.edi)?;
            cpu.edi = read(cpu, mem, 0x30_e2c7, cpu.eax.wrapping_add(0x44))?;
            cpu.esi = cpu.ecx;
            push_at(cpu, mem, 0x30_e2cc, cpu.eax)?;
            cpu.ecx = cpu.edi;
            write(cpu, mem, 0x30_e2cf, cpu.eax.wrapping_add(8), 0)?;
            call(cpu, mem, 0x30_e2d6, ISLAND_REMOVE_ENTITY, 0x30_e2db)
        }
        0x30_e2db => drop_empty_island(cpu, mem),
        0x30_e337 => start_cleanup(cpu, mem),
        0x30_e35e => {
            cpu.edx = read(cpu, mem, pc, cpu.esi.wrapping_add(0x114))?;
            let at = cpu.edx.wrapping_add(cpu.ebp.wrapping_mul(4));
            cpu.edi = read(cpu, mem, 0x30_e364, at)?;
            let references = cpu.edi.wrapping_add(6);
            decrement_word(cpu, mem, 0x30_e367, references)?;
            let left = word(cpu, mem, 0x30_e36b, references)?;
            sub_flags(cpu, left.into(), 0, 16);
            if left != 0 {
                return next_cleanup(cpu, mem);
            }
            push_at(cpu, mem, 0x30_e372, cpu.edi)?;
            call(cpu, mem, 0x30_e373, KEEP_OBJECT, 0x30_e378)
        }
        0x30_e378 => {
            cpu.esp = add(cpu, cpu.esp, 4);
            if test_byte(cpu, cpu.eax as u8) {
                set_word(cpu, mem, 0x30_e37f, cpu.edi.wrapping_add(6), 1)?;
                return next_cleanup(cpu, mem);
            }
            cpu.eax = read(cpu, mem, 0x30_e387, cpu.edi)?;
            push_at(cpu, mem, 0x30_e389, 1)?;
            cpu.ecx = cpu.edi;
            virtual_call(cpu, mem, 0x30_e38d, cpu.eax, 0, 0x30_e38f)
        }
        _ => next_cleanup(cpu, mem),
    }
}

fn drop_empty_island(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let index = cpu.edi.wrapping_add(0x24);
    let value = read(cpu, mem, 0x30_e2db, index)?;
    sub_flags(cpu, value, u32::MAX, 32);
    if value == u32::MAX {
        return start_cleanup(cpu, mem);
    }
    cpu.eax = read(cpu, mem, 0x30_e2e1, cpu.edi.wrapping_add(0x40))?;
    if test(cpu, cpu.eax) {
        return start_cleanup(cpu, mem);
    }
    let active = byte(cpu, mem, 0x30_e2e8, cpu.edi.wrapping_add(0x29))?;
    set_al(cpu, active);
    if !test_byte(cpu, active) {
        let array = cpu.esi.wrapping_add(0x14);
        let count = cpu.esi.wrapping_add(0x18);
        cpu.eax = read(cpu, mem, 0x30_e2ef, array)?;
        cpu.ecx = read(cpu, mem, 0x30_e2f2, count)?;
        let last = cpu
            .eax
            .wrapping_add(cpu.ecx.wrapping_mul(4))
            .wrapping_sub(4);
        cpu.ecx = read(cpu, mem, 0x30_e2f5, last)?;
        cpu.edx = read(cpu, mem, 0x30_e2f9, index)?;
        let hole = cpu.eax.wrapping_add(cpu.edx.wrapping_mul(4));
        write(cpu, mem, 0x30_e2fc, hole, cpu.ecx)?;
        cpu.eax = read(cpu, mem, 0x30_e2ff, index)?;
        cpu.edx = read(cpu, mem, 0x30_e302, array)?;
        let moved = cpu.edx.wrapping_add(cpu.eax.wrapping_mul(4));
        cpu.ecx = read(cpu, mem, 0x30_e305, moved)?;
        write(cpu, mem, 0x30_e308, cpu.ecx.wrapping_add(0x24), cpu.eax)?;
        let before = read(cpu, mem, 0x30_e30b, count)?;
        let after = dec(cpu, before);
        write(cpu, mem, 0x30_e30b, count, after)?;
    } else {
        let array = cpu.esi.wrapping_add(8);
        let count = cpu.esi.wrapping_add(0xc);
        cpu.eax = read(cpu, mem, 0x30_e310, array)?;
        cpu.edx = read(cpu, mem, 0x30_e313, count)?;
        let last = cpu
            .eax
            .wrapping_add(cpu.edx.wrapping_mul(4))
            .wrapping_sub(4);
        cpu.edx = read(cpu, mem, 0x30_e316, last)?;
        cpu.ecx = read(cpu, mem, 0x30_e31a, index)?;
        let hole = cpu.eax.wrapping_add(cpu.ecx.wrapping_mul(4));
        write(cpu, mem, 0x30_e31d, hole, cpu.edx)?;
        cpu.eax = read(cpu, mem, 0x30_e320, index)?;
        cpu.ecx = read(cpu, mem, 0x30_e323, array)?;
        let moved = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
        cpu.edx = read(cpu, mem, 0x30_e326, moved)?;
        write(cpu, mem, 0x30_e329, cpu.edx.wrapping_add(0x24), cpu.eax)?;
        let before = read(cpu, mem, 0x30_e32c, count)?;
        let after = dec(cpu, before);
        write(cpu, mem, 0x30_e32c, count, after)?;
    }
    cpu.eax = read(cpu, mem, 0x30_e32f, cpu.edi)?;
    push_at(cpu, mem, 0x30_e331, 1)?;
    cpu.ecx = cpu.edi;
    virtual_call(cpu, mem, 0x30_e335, cpu.eax, 0, 0x30_e337)
}

fn start_cleanup(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = read(cpu, mem, 0x30_e337, cpu.esi.wrapping_add(0x118))?;
    cpu.ebp = zero(cpu);
    test(cpu, cpu.eax);
    if cpu.eax as i32 <= 0 {
        return finish_cleanup(cpu, mem);
    }
    cleanup(cpu, mem)
}

fn cleanup(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = read(cpu, mem, 0x30_e350, cpu.esi.wrapping_add(0x114))?;
    let at = cpu.ecx.wrapping_add(cpu.ebp.wrapping_mul(4));
    cpu.ecx = read(cpu, mem, 0x30_e356, at)?;
    call(cpu, mem, 0x30_e359, CLEAN_LISTENERS, 0x30_e35e)
}

fn next_cleanup(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = read(cpu, mem, 0x30_e38f, cpu.esi.wrapping_add(0x118))?;
    cpu.ebp = inc(cpu, cpu.ebp);
    if compare_less(cpu, cpu.ebp, cpu.eax) {
        return cleanup(cpu, mem);
    }
    finish_cleanup(cpu, mem)
}

fn finish_cleanup(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop_at(cpu, mem, 0x30_e39a)?;
    write(cpu, mem, 0x30_e39b, cpu.esi.wrapping_add(0x118), 0)?;
    cpu.esi = pop_at(cpu, mem, 0x30_e3a5)?;
    cpu.ebp = pop_at(cpu, mem, 0x30_e3a6)?;
    ret(cpu, mem, 0x30_e3a7, 4)
}

/// Queues the entity while the world is stepping, else runs the pending merges
/// and removes it everywhere. The first argument receives whether it was
/// removed now.
pub(super) fn remove(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30_f800 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            push_at(cpu, mem, 0x30_f801, cpu.edi)?;
            cpu.edi = cpu.ecx;
            let stepping = byte(cpu, mem, 0x30_f804, cpu.edi.wrapping_add(0x12c))?;
            sub_flags(cpu, stepping.into(), 1, 8);
            if stepping == 1 {
                cpu.eax = read(cpu, mem, 0x30_f80d, cpu.edi.wrapping_add(0xf8))?;
                cpu.ecx = read(cpu, mem, 0x30_f813, cpu.edi.wrapping_add(0xf4))?;
                cpu.esi = cpu.edi.wrapping_add(0xf0);
                if let Some(out) = reserve_if_full(cpu, mem, 4, cpu.esi, 0x30_f828)? {
                    return Ok(out);
                }
                return queue_removal(cpu, mem);
            }
            cpu.eax = read(cpu, mem, 0x30_f852, cpu.edi.wrapping_add(0x24))?;
            test(cpu, cpu.eax);
            if cpu.eax as i32 > 0 {
                cpu.ecx = cpu.edi;
                return call(cpu, mem, 0x30_f85b, MERGE_REQUESTED, 0x30_f860);
            }
            leave_broad_phase(cpu, mem)
        }
        0x30_f830 => {
            cpu.esp = add(cpu, cpu.esp, 8);
            queue_removal(cpu, mem)
        }
        0x30_f860 => leave_broad_phase(cpu, mem),
        0x30_f86c => {
            push_at(cpu, mem, pc, cpu.esi)?;
            push_at(cpu, mem, 0x30_f86d, cpu.edi)?;
            call(cpu, mem, 0x30_f86e, ENTITY_REMOVED, 0x30_f873)
        }
        0x30_f873 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            call(cpu, mem, 0x30_f874, DETACH_ACTIONS, 0x30_f879)
        }
        0x30_f879 => {
            cpu.esp = add(cpu, cpu.esp, 0xc);
            push_at(cpu, mem, 0x30_f87c, cpu.esi)?;
            cpu.ecx = cpu.edi;
            call(cpu, mem, 0x30_f87f, REMOVE_FROM_SIMULATION, 0x30_f884)
        }
        0x30_f884 => {
            let references = cpu.esi.wrapping_add(6);
            decrement_word(cpu, mem, pc, references)?;
            let left = word(cpu, mem, 0x30_f888, references)?;
            sub_flags(cpu, left.into(), 0, 16);
            if left != 0 {
                return removed(cpu, mem);
            }
            push_at(cpu, mem, 0x30_f88f, cpu.esi)?;
            call(cpu, mem, 0x30_f890, KEEP_OBJECT, 0x30_f895)
        }
        0x30_f895 => {
            cpu.esp = add(cpu, cpu.esp, 4);
            if test_byte(cpu, cpu.eax as u8) {
                cpu.eax = stack(cpu, mem, 0x30_f89c, 0xc)?;
                set_word(cpu, mem, 0x30_f8a0, cpu.esi.wrapping_add(6), 1)?;
                cpu.edi = pop_at(cpu, mem, 0x30_f8a6)?;
                set_byte(cpu, mem, 0x30_f8a7, cpu.eax, 1)?;
                cpu.esi = pop_at(cpu, mem, 0x30_f8aa)?;
                return ret(cpu, mem, 0x30_f8ab, 8);
            }
            cpu.eax = read(cpu, mem, 0x30_f8ae, cpu.esi)?;
            push_at(cpu, mem, 0x30_f8b0, 1)?;
            cpu.ecx = cpu.esi;
            virtual_call(cpu, mem, 0x30_f8b4, cpu.eax, 0, 0x30_f8b6)
        }
        _ => removed(cpu, mem),
    }
}

fn queue_removal(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = read(cpu, mem, 0x30_f833, cpu.esi.wrapping_add(4))?;
    cpu.edx = read(cpu, mem, 0x30_f836, cpu.esi)?;
    cpu.eax = stack(cpu, mem, 0x30_f838, 0x10)?;
    let slot = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
    write(cpu, mem, 0x30_f83c, slot, cpu.eax)?;
    let size = cpu.esi.wrapping_add(4);
    let before = read(cpu, mem, 0x30_f83f, size)?;
    let after = inc(cpu, before);
    write(cpu, mem, 0x30_f83f, size, after)?;
    increment_word(cpu, mem, 0x30_f842, cpu.eax.wrapping_add(6))?;
    cpu.eax = stack(cpu, mem, 0x30_f846, 0xc)?;
    cpu.edi = pop_at(cpu, mem, 0x30_f84a)?;
    set_byte(cpu, mem, 0x30_f84b, cpu.eax, 0)?;
    cpu.esi = pop_at(cpu, mem, 0x30_f84e)?;
    ret(cpu, mem, 0x30_f84f, 8)
}

fn leave_broad_phase(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = stack(cpu, mem, 0x30_f860, 0x10)?;
    push_at(cpu, mem, 0x30_f864, cpu.esi)?;
    cpu.ecx = cpu.edi;
    call(cpu, mem, 0x30_f867, REMOVE_FROM_BROAD_PHASE, 0x30_f86c)
}

fn removed(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = stack(cpu, mem, 0x30_f8b6, 0xc)?;
    cpu.edi = pop_at(cpu, mem, 0x30_f8ba)?;
    set_byte(cpu, mem, 0x30_f8bb, cpu.eax, 1)?;
    cpu.esi = pop_at(cpu, mem, 0x30_f8be)?;
    ret(cpu, mem, 0x30_f8bf, 8)
}
