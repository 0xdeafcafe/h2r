use super::*;

/// Eight team rows, hiding the ones the game type does not allow.
pub(super) fn teams_list(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_4ce1 => {
            push_at(cpu, mem, pc, cpu.ebx)?;
            push_at(cpu, mem, 0x2b_4ce2, cpu.ebp)?;
            push_at(cpu, mem, 0x2b_4ce3, cpu.edi)?;
            push_stack(cpu, mem, 0x2b_4ce4, 0x10)?;
            cpu.eax = cpu.esi;
            call(cpu, mem, 0x2b_4cea, BASE_LIST, 0x2b_4cef)
        }
        0x2b_4cef => build_items(cpu, mem, pc, 5, 0x45_b950),
        0x2b_4d0d => {
            cpu.edi = cpu.esi.wrapping_add(0x308);
            cpu.ebp = 0;
            zero_flags(cpu);
            for (at, field) in [(0x2b_4d15, 8), (0x2b_4d18, 4), (0x2b_4d1b, 0xc)] {
                write(cpu, mem, at, cpu.edi.wrapping_add(field), 0)?;
            }
            write(cpu, mem, 0x2b_4d1e, cpu.edi, 0x45_bdb0)?;
            write(cpu, mem, 0x2b_4d24, cpu.edi.wrapping_add(0x10), cpu.esi)?;
            write(cpu, mem, 0x2b_4d27, cpu.edi.wrapping_add(0x14), 0x2b_4e5a)?;
            call(cpu, mem, 0x2b_4d2e, 0x6_49c0, 0x2b_4d33)
        }
        0x2b_4d33 => {
            push_at(cpu, mem, pc, 4)?;
            push_at(cpu, mem, 0x2b_4d35, 0x45_b9a8)?;
            push_at(cpu, mem, 0x2b_4d3a, 9)?;
            cpu.ebx = cpu.eax;
            cpu.eax = pop_at(cpu, mem, 0x2b_4d3e)?;
            call(cpu, mem, 0x2b_4d3f, NEW_DATA, 0x2b_4d44)
        }
        0x2b_4d44 => {
            write(cpu, mem, pc, cpu.esi.wrapping_add(0x70), cpu.eax)?;
            call(cpu, mem, 0x2b_4d47, VALIDATE, 0x2b_4d4c)
        }
        0x2b_4d4c => {
            let flags = byte(cpu, mem, pc, cpu.ebx.wrapping_add(0x48))?;
            logic8(cpu, flags & 1);
            if flags & 1 == 0 {
                return last_team(cpu, mem);
            }
            call(cpu, mem, 0x2b_4d52, 0x15_7a40, 0x2b_4d57)
        }
        0x2b_4d57 => {
            cpu.eax &= 0xffff;
            write(cpu, mem, 0x2b_4d5a, cpu.esp.wrapping_add(0x10), cpu.eax)?;
            next_team(cpu, mem)
        }
        0x2b_4d75 => {
            sub_flags(cpu, cpu.eax, u32::MAX, 32);
            if cpu.eax != u32::MAX {
                cpu.ecx = read(cpu, mem, 0x2b_4d7a, cpu.esi.wrapping_add(0x70))?;
                cpu.ecx = read(cpu, mem, 0x2b_4d7d, cpu.ecx.wrapping_add(0x44))?;
                cpu.eax &= 0xffff;
                logic_flags(cpu, cpu.eax);
                let at = cpu
                    .ecx
                    .wrapping_add(cpu.eax.wrapping_mul(4))
                    .wrapping_add(2);
                set_word(cpu, mem, 0x2b_4d85, at, cpu.ebp as u16)?;
            }
            if step_team(cpu) {
                return next_team(cpu, mem);
            }
            last_team(cpu, mem)
        }
        0x2b_4da2 => {
            sub_flags(cpu, cpu.eax, u32::MAX, 32);
            if cpu.eax != u32::MAX {
                cpu.ecx = read(cpu, mem, 0x2b_4da7, cpu.esi.wrapping_add(0x70))?;
                cpu.ecx = read(cpu, mem, 0x2b_4daa, cpu.ecx.wrapping_add(0x44))?;
                cpu.eax &= 0xffff;
                let at = cpu
                    .ecx
                    .wrapping_add(cpu.eax.wrapping_mul(4))
                    .wrapping_add(2);
                word(cpu, mem, 0x2b_4db2, at)?;
                set_word(cpu, mem, 0x2b_4db2, at, 0xffff)?;
                logic_flags(cpu, u32::MAX);
            }
            add_list(cpu, mem, 0x2b_4dc0, cpu.edi)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x2b_4dc5)?;
            cpu.ebp = pop_at(cpu, mem, 0x2b_4dc6)?;
            cpu.eax = cpu.esi;
            cpu.ebx = pop_at(cpu, mem, 0x2b_4dc9)?;
            ret(cpu, mem, 0x2b_4dca, 4)
        }
    }
}

/// `inc ebp; cmp ebp, 8; jl`.
fn step_team(cpu: &mut CpuAbi) -> bool {
    inc_flags(cpu, cpu.ebp);
    cpu.ebp = cpu.ebp.wrapping_add(1);
    sub_flags(cpu, cpu.ebp, 8, 32);
    (cpu.ebp as i32) < 8
}

/// From `0x2b4d5e`: adds a row for the next team in the mask.
fn next_team(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    loop {
        cpu.eax = 0;
        zero_flags(cpu);
        inc_flags(cpu, 0);
        cpu.ecx = cpu.ebp;
        cpu.eax = 1u32.wrapping_shl(cpu.ecx);
        cpu.ecx = read(cpu, mem, 0x2b_4d65, cpu.esp.wrapping_add(0x10))?;
        logic_flags(cpu, cpu.ecx & cpu.eax);
        if cpu.ecx & cpu.eax != 0 {
            return add_row(cpu, mem, 0x2b_4d6d);
        }
        if !step_team(cpu) {
            return last_team(cpu, mem);
        }
    }
}

/// From `0x2b4d90`: the random-team row.
fn last_team(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = read(cpu, mem, 0x2b_4d90, cpu.ebx.wrapping_add(0x48))?;
    cpu.eax >>= 5;
    logic8(cpu, cpu.eax as u8 & 1);
    if cpu.eax & 1 != 0 {
        return add_row(cpu, mem, 0x2b_4d9a);
    }
    add_list(cpu, mem, 0x2b_4dc0, cpu.edi)
}
