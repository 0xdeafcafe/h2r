use super::*;

// ---- level select ----

/// ECX the list: focuses the last level played.
pub(super) fn initialize_levels(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            0x2c_4ff5 => {
                enter(cpu, mem, pc, 0x10)?;
                pushes(cpu, mem, 0x2c_4ffb, &[cpu.ebx, cpu.edi])?;
                cpu.edi = cpu.ecx;
                return go(cpu, mem, 0x19_10d9, 0x2c_5004);
            }
            0x2c_5004 => {
                cpu.ecx = cpu.edi;
                cpu.ebx = cpu.eax;
                return go(cpu, mem, 0x24_bb9c, 0x2c_500d);
            }
            0x2c_500d => {
                let reached = read(cpu, mem, pc, cpu.edi.wrapping_add(0x824))?;
                sub_flags(cpu, cpu.ebx, reached, 32);
                if (cpu.ebx as i32) > (reached as i32) {
                    0x2c_5045
                } else {
                    cpu.eax = read(cpu, mem, 0x2c_5015, cpu.edi.wrapping_add(0x70))?;
                    write(cpu, mem, 0x2c_5018, frame(cpu, -4), u32::MAX)?;
                    write(cpu, mem, 0x2c_501c, frame(cpu, -8), u32::MAX)?;
                    logic_flags(cpu, u32::MAX);
                    push_at(cpu, mem, 0x2c_5020, cpu.esi)?;
                    write(cpu, mem, 0x2c_5021, frame(cpu, -0xc), cpu.eax)?;
                    0x2c_502e
                }
            }
            0x2c_502e => {
                cpu.esi = frame(cpu, -0x10);
                return go(cpu, mem, 0x6_b380, 0x2c_5036);
            }
            0x2c_5036 => {
                if !test8(cpu, cpu.eax) {
                    0x2c_5044
                } else {
                    cpu.eax = read(cpu, mem, 0x2c_5026, frame(cpu, -0x10))?;
                    let level = read(cpu, mem, 0x2c_5029, cpu.eax.wrapping_add(4))?;
                    if !equal(cpu, cpu.ebx, level) {
                        0x2c_502e
                    } else {
                        let row = read(cpu, mem, 0x2c_503c, frame(cpu, -8))?;
                        push_at(cpu, mem, 0x2c_503c, row)?;
                        return go(cpu, mem, SELECT, 0x2c_5044);
                    }
                }
            }
            0x2c_5044 => {
                cpu.esi = pop_at(cpu, mem, pc)?;
                0x2c_5045
            }
            _ => {
                cpu.edi = pop_at(cpu, mem, 0x2c_5045)?;
                cpu.ebx = pop_at(cpu, mem, 0x2c_5046)?;
                return leave_ret(cpu, mem, 0x2c_5047, 0);
            }
        };
    }
}

/// ECX the list and the row on the stack: the level's name.
pub(super) fn format_level(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            0x2c_5049 => {
                push_at(cpu, mem, pc, cpu.esi)?;
                cpu.esi = stack(cpu, mem, 0x2c_504a, 8)?;
                cpu.eax = read(cpu, mem, 0x2c_504e, cpu.esi.wrapping_add(0x70))?;
                if equal(cpu, cpu.eax, u32::MAX) {
                    0x2c_5098
                } else {
                    cpu.ecx = read(cpu, mem, 0x2c_5056, cpu.ecx.wrapping_add(0x70))?;
                    cpu.ecx = read(cpu, mem, 0x2c_5059, cpu.ecx.wrapping_add(0x44))?;
                    push_at(cpu, mem, 0x2c_505c, cpu.edi)?;
                    cpu.eax = and(cpu, cpu.eax, 0xffff);
                    let at = cpu
                        .ecx
                        .wrapping_add(cpu.eax.wrapping_mul(8))
                        .wrapping_add(4);
                    let level = read(cpu, mem, 0x2c_5062, at)?;
                    push_at(cpu, mem, 0x2c_5062, level)?;
                    return go(cpu, mem, 0x19_c1f0, 0x2c_506b);
                }
            }
            0x2c_506b => {
                cpu.edi = cpu.eax;
                if !test(cpu, cpu.edi) {
                    0x2c_5097
                } else {
                    return child(cpu, mem, cpu.esi, 6, 0, 0x2c_507e);
                }
            }
            0x2c_507e => {
                push_at(cpu, mem, pc, cpu.edi)?;
                cpu.esi = cpu.eax;
                return go(cpu, mem, 0x2a_fd10, 0x2c_5086);
            }
            0x2c_5086 => {
                cpu.edi = cpu.eax;
                return text_of(cpu, mem, cpu.esi, 0x2c_508f);
            }
            0x2c_508f => return set_text(cpu, mem, cpu.edi, 0x2c_5097),
            0x2c_5097 => {
                cpu.edi = pop_at(cpu, mem, pc)?;
                0x2c_5098
            }
            _ => {
                cpu.esi = pop_at(cpu, mem, 0x2c_5098)?;
                return ret(cpu, mem, 0x2c_5099, 8);
            }
        };
    }
}

/// ECX the screen: the focused level's picture and description.
pub(super) fn update_levels(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            0x2c_51a2 => {
                pushes(cpu, mem, pc, &[cpu.ebx, cpu.esi, cpu.edi])?;
                cpu.edi = cpu.ecx;
                cpu.eax = cpu.edi.wrapping_add(0x614);
                return go(cpu, mem, FOCUSED, 0x2c_51b2);
            }
            0x2c_51b2 => {
                cpu.esi = read(cpu, mem, pc, cpu.edi.wrapping_add(0x684))?;
                return go(cpu, mem, DATUM_AT, 0x2c_51bd);
            }
            0x2c_51bd => {
                cpu.ebx = zero(cpu);
                if equal(cpu, cpu.eax, 0) {
                    0x2c_521a
                } else {
                    push_at(cpu, mem, 0x2c_51c3, cpu.ebp)?;
                    let level = read(cpu, mem, 0x2c_51c4, cpu.eax.wrapping_add(4))?;
                    push_at(cpu, mem, 0x2c_51c4, level)?;
                    return go(cpu, mem, 0x19_c1f0, 0x2c_51cc);
                }
            }
            0x2c_51cc => {
                cpu.ebp = cpu.eax;
                if equal(cpu, cpu.ebp, cpu.ebx) {
                    0x2c_5219
                } else {
                    pushes(cpu, mem, 0x2c_51d2, &[cpu.ebx, cpu.ebx, 8])?;
                    cpu.ecx = cpu.edi;
                    return go(cpu, mem, FIND_CHILD, 0x2c_51dd);
                }
            }
            0x2c_51dd => {
                pushes(cpu, mem, pc, &[cpu.ebx, 2, 6])?;
                cpu.ecx = cpu.edi;
                cpu.esi = cpu.eax;
                return go(cpu, mem, FIND_CHILD, 0x2c_51eb);
            }
            0x2c_51eb => {
                let pictured = test(cpu, cpu.esi);
                cpu.ebx = cpu.eax;
                if pictured {
                    cpu.eax = read(cpu, mem, 0x2c_51f1, cpu.ebp.wrapping_add(0xc))?;
                    low16(&mut cpu.ecx, 0);
                    logic_flags(cpu, 0);
                    return go(cpu, mem, MAP_PICTURE, 0x2c_51fc);
                }
                0x2c_5202
            }
            0x2c_51fc => {
                push_at(cpu, mem, pc, cpu.eax)?;
                return go(cpu, mem, SET_PICTURE, 0x2c_5202);
            }
            0x2c_5202 => {
                push_at(cpu, mem, pc, cpu.ebp)?;
                return go(cpu, mem, 0x2a_fd40, 0x2c_5208);
            }
            0x2c_5208 => {
                cpu.esi = cpu.eax;
                return text_of(cpu, mem, cpu.ebx, 0x2c_5211);
            }
            0x2c_5211 => return set_text(cpu, mem, cpu.esi, 0x2c_5219),
            0x2c_5219 => {
                cpu.ebp = pop_at(cpu, mem, pc)?;
                0x2c_521a
            }
            _ => {
                cpu.ecx = cpu.edi;
                cpu.edi = pop_at(cpu, mem, 0x2c_521c)?;
                cpu.esi = pop_at(cpu, mem, 0x2c_521d)?;
                cpu.ebx = pop_at(cpu, mem, 0x2c_521e)?;
                return Ok(TransferAbi::jump(UPDATE_WIDGET));
            }
        };
    }
}
