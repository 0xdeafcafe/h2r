use super::*;

// ---- network squad browser ----

/// The status line for a game type (the row) and its session kind.
fn squad_status(cpu: &mut CpuAbi) {
    // The retail jump table at `252E78h`.
    let lines: [u32; 3] = match cpu.eax {
        0 => [0x0900_0238, 0x0b00_023f, 0x0b00_0246],
        1 => [0x0900_0239, 0x0b00_0240, 0x0b00_0247],
        6 => [0x1000_023a, 0x1200_0241, 0x1200_0248],
        2 | 7 => [0x1200_023c, 0x1400_0243, 0x1400_024a],
        3 | 8 => [0x0b00_023d, 0x0d00_0244, 0x0d00_024b],
        4 | 9 => [0x0d00_023e, 0x0f00_0245, 0x0f00_024c],
        _ => return,
    };
    let (first, second, third) = (cpu.edx, cpu.ebx, cpu.ecx);
    if test8(cpu, first) {
        cpu.esi = lines[0];
    } else if test8(cpu, second) {
        cpu.esi = lines[1];
    } else if test8(cpu, third) {
        cpu.esi = lines[2];
    }
}

/// ECX the list and the row on the stack: one network squad.
pub(super) fn format_squad(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            0x25_2c6a => {
                pushes(cpu, mem, pc, &[cpu.ecx, cpu.ebx, cpu.ebp, cpu.esi])?;
                cpu.esi = stack(cpu, mem, 0x25_2c6e, 0x14)?;
                push_at(cpu, mem, 0x25_2c72, cpu.edi)?;
                cpu.ebx = zero(cpu);
                cpu.ebp = cpu.ecx;
                return child(cpu, mem, cpu.esi, 6, 0, 0x25_2c82);
            }
            0x25_2c82 => {
                cpu.edi = cpu.eax;
                return child(cpu, mem, cpu.esi, 6, 1, 0x25_2c90);
            }
            0x25_2c90 => {
                cpu.ebx = cpu.eax;
                cpu.eax = read(cpu, mem, 0x25_2c92, cpu.esi.wrapping_add(0x70))?;
                let none = equal(cpu, cpu.eax, u32::MAX);
                let slot = cpu.esp.wrapping_add(0x10);
                write(cpu, mem, 0x25_2c98, slot, cpu.ebx)?;
                if none {
                    0x25_2e70
                } else {
                    cpu.ecx = read(cpu, mem, 0x25_2ca2, cpu.ebp.wrapping_add(0x70))?;
                    cpu.ecx = read(cpu, mem, 0x25_2ca5, cpu.ecx.wrapping_add(0x44))?;
                    cpu.eax = and(cpu, cpu.eax, 0xffff);
                    let named = test(cpu, cpu.edi);
                    cpu.eax = cpu.eax.wrapping_mul(3);
                    cpu.esi = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
                    if !named {
                        0x25_2d08
                    } else {
                        let locked = byte(cpu, mem, 0x25_2cb7, cpu.esi.wrapping_add(8))?;
                        if !equal8(cpu, locked.into(), 0) {
                            push_at(cpu, mem, 0x25_2cbd, 0x0f00_0236)?;
                            return go(cpu, mem, SET_STRING, 0x25_2cc7);
                        }
                        cpu.ebp = read(cpu, mem, 0x25_2cc9, cpu.esi.wrapping_add(4))?;
                        let none = equal(cpu, cpu.ebp, u32::MAX);
                        let slot = cpu.esp.wrapping_add(0x18);
                        write(cpu, mem, 0x25_2ccf, slot, 0x45_0aac)?;
                        if none {
                            0x25_2cf6
                        } else {
                            cpu.ecx = cpu.ebp;
                            return go(cpu, mem, 0x19_9ba5, 0x25_2ce0);
                        }
                    }
                }
            }
            0x25_2cc7 => 0x25_2d08,
            0x25_2ce0 => {
                if test8(cpu, cpu.eax) {
                    cpu.ecx = cpu.ebp;
                    return go(cpu, mem, 0x19_9bbf, 0x25_2ceb);
                }
                0x25_2cf6
            }
            0x25_2ceb => {
                if test(cpu, cpu.eax) {
                    cpu.eax = add(cpu, cpu.eax, 0x18);
                    let slot = cpu.esp.wrapping_add(0x18);
                    write(cpu, mem, 0x25_2cf2, slot, cpu.eax)?;
                }
                0x25_2cf6
            }
            0x25_2cf6 => return text_of(cpu, mem, cpu.edi, 0x25_2cfd),
            0x25_2cfd => {
                let name = stack(cpu, mem, pc, 0x18)?;
                push_at(cpu, mem, pc, name)?;
                cpu.edx = read(cpu, mem, 0x25_2d01, cpu.eax)?;
                cpu.ecx = cpu.eax;
                return virtual_call(cpu, mem, cpu.edx, 4, 0x25_2d08);
            }
            0x25_2d08 => {
                if !test(cpu, cpu.ebx) {
                    0x25_2e70
                } else {
                    return text_of(cpu, mem, cpu.ebx, 0x25_2d17);
                }
            }
            0x25_2d17 => return set_text(cpu, mem, 0x45_0aac, 0x25_2d23),
            0x25_2d23 => {
                let locked = byte(cpu, mem, pc, cpu.esi.wrapping_add(8))?;
                if !equal8(cpu, locked.into(), 0) {
                    0x25_2e70
                } else {
                    cpu.esi = read(cpu, mem, 0x25_2d2d, cpu.esi.wrapping_add(4))?;
                    if equal(cpu, cpu.esi, u32::MAX) {
                        0x25_2e70
                    } else {
                        cpu.ecx = cpu.esi;
                        return go(cpu, mem, 0x19_9ba5, 0x25_2d40);
                    }
                }
            }
            0x25_2d40 => {
                if !test8(cpu, cpu.eax) {
                    0x25_2e70
                } else {
                    cpu.ecx = cpu.esi;
                    return go(cpu, mem, 0x19_9bbf, 0x25_2d4f);
                }
            }
            0x25_2d4f => {
                if !test(cpu, cpu.eax) {
                    0x25_2e70
                } else {
                    let kind = word(cpu, mem, 0x25_2d57, cpu.eax.wrapping_add(0x14))?;
                    low16(&mut cpu.ecx, kind);
                    let game = word(cpu, mem, 0x25_2d5b, cpu.eax.wrapping_add(0x9e))?;
                    cpu.eax = game as i16 as u32;
                    cpu.esi = zero(cpu);
                    set_al_of(&mut cpu.edx, kind == 0);
                    set_al_of(&mut cpu.ebx, kind == 1);
                    sub_flags(cpu, kind.into(), 2, 16);
                    set_al_of(&mut cpu.ecx, kind == 2);
                    sub_flags(cpu, cpu.eax, 9, 32);
                    squad_status(cpu);
                    cpu.edi = stack(cpu, mem, 0x25_2e66, 0x10)?;
                    push_at(cpu, mem, 0x25_2e6a, cpu.esi)?;
                    return go(cpu, mem, SET_STRING, 0x25_2e70);
                }
            }
            _ => {
                cpu.edi = pop_at(cpu, mem, 0x25_2e70)?;
                cpu.esi = pop_at(cpu, mem, 0x25_2e71)?;
                cpu.ebp = pop_at(cpu, mem, 0x25_2e72)?;
                cpu.ebx = pop_at(cpu, mem, 0x25_2e73)?;
                cpu.ecx = pop_at(cpu, mem, 0x25_2e74)?;
                return ret(cpu, mem, 0x25_2e75, 8);
            }
        };
    }
}

/// `sete` into a low byte.
pub(super) fn set_al_of(reg: &mut u32, value: bool) {
    *reg = *reg & !0xff | u32::from(value);
}

/// The list on the stack: a row for each open session, keeping the chosen
/// one in place.
pub(super) fn update_squads(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            0x25_2ed8 => {
                enter(cpu, mem, pc, 0x34)?;
                push_at(cpu, mem, 0x25_2ede, cpu.edi)?;
                cpu.edi = read(cpu, mem, 0x25_2edf, frame(cpu, 8))?;
                let datums = read(cpu, mem, 0x25_2ee2, cpu.edi.wrapping_add(0x70))?;
                if equal(cpu, datums, 0) {
                    0x25_309f
                } else {
                    push_at(cpu, mem, 0x25_2eec, cpu.esi)?;
                    cpu.esi = cpu.edi.wrapping_add(0x324);
                    let mode = byte(cpu, mem, 0x25_2ef3, cpu.esi)?;
                    set_al(cpu, mode);
                    return go(cpu, mem, 0x19_9b5b, 0x25_2efa);
                }
            }
            0x25_2efa => {
                let mode = byte(cpu, mem, pc, cpu.esi)?;
                if equal8(cpu, mode.into(), 0) {
                    0x25_309e
                } else {
                    push_at(cpu, mem, 0x25_2f03, cpu.ebx)?;
                    cpu.ebx = zero(cpu);
                    cpu.eax = frame(cpu, -0x34);
                    return go(cpu, mem, 0x7_aaa0, 0x25_2f0e);
                }
            }
            0x25_2f0e => {
                set_byte(cpu, mem, pc, frame(cpu, -2), cpu.eax as u8)?;
                cpu.eax = cpu.edi;
                return go(cpu, mem, FOCUSED, 0x25_2f18);
            }
            0x25_2f18 => {
                let none = equal(cpu, cpu.eax, u32::MAX);
                write(cpu, mem, 0x25_2f1b, frame(cpu, -0x10), cpu.eax)?;
                if none {
                    cpu.esi = read(cpu, mem, 0x25_2f20, cpu.edi.wrapping_add(0x70))?;
                    logic_flags(cpu, cpu.eax);
                    return go(cpu, mem, ADD_AT, 0x25_2f2a);
                }
                0x25_2f2d
            }
            0x25_2f2a => {
                write(cpu, mem, pc, frame(cpu, -0x10), cpu.eax)?;
                0x25_2f2d
            }
            0x25_2f2d => {
                cpu.esi = read(cpu, mem, pc, cpu.edi.wrapping_add(0x70))?;
                cpu.eax = read(cpu, mem, 0x25_2f30, cpu.esi.wrapping_add(0x3c))?;
                write(cpu, mem, 0x25_2f33, frame(cpu, -0xc), cpu.eax)?;
                return go(cpu, mem, DATUMS_EMPTY, 0x25_2f3b);
            }
            0x25_2f3b => {
                cpu.edx = read(cpu, mem, pc, cpu.edi.wrapping_add(0x70))?;
                return go(cpu, mem, ADD_DATUM, 0x25_2f43);
            }
            0x25_2f43 => {
                cpu.ecx = read(cpu, mem, pc, cpu.edi.wrapping_add(0x70))?;
                cpu.ecx = read(cpu, mem, 0x25_2f46, cpu.ecx.wrapping_add(0x44))?;
                cpu.ebx = 0xffff;
                cpu.eax = and(cpu, cpu.eax, cpu.ebx);
                cpu.eax = cpu.eax.wrapping_mul(3);
                cpu.eax = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
                write(cpu, mem, 0x25_2f56, cpu.eax.wrapping_add(4), u32::MAX)?;
                set_byte(cpu, mem, 0x25_2f5a, cpu.eax.wrapping_add(8), 1)?;
                cpu.eax = ones(cpu);
                return go(cpu, mem, 0x19_9b6a, 0x25_2fe6);
            }
            0x25_2f63 => {
                cpu.ecx = read(cpu, mem, pc, frame(cpu, -8))?;
                set_byte(cpu, mem, 0x25_2f66, frame(cpu, -1), 0)?;
                return go(cpu, mem, 0x19_9ba5, 0x25_2f6f);
            }
            0x25_2f6f => {
                if test8(cpu, cpu.eax) {
                    cpu.ecx = read(cpu, mem, 0x25_2f73, frame(cpu, -8))?;
                    return go(cpu, mem, 0x19_9bbf, 0x25_2f7b);
                }
                cpu.esi = zero(cpu);
                cpu.eax = zero(cpu);
                0x25_2f8b
            }
            0x25_2f7b => {
                cpu.ecx = read(cpu, mem, pc, frame(cpu, -8))?;
                cpu.esi = cpu.eax;
                return go(cpu, mem, 0xb_35e0, 0x25_2f85);
            }
            0x25_2f85 => 0x25_2f8b,
            0x25_2f8b => {
                let online = byte(cpu, mem, pc, frame(cpu, -2))?;
                if !equal8(cpu, online.into(), 0) && test(cpu, cpu.esi) {
                    push_at(cpu, mem, 0x25_2f95, 9)?;
                    cpu.esi = add(cpu, cpu.esi, 0x70);
                    cpu.ecx = pop_at(cpu, mem, 0x25_2f9a)?;
                    cpu.edi = frame(cpu, -0x34);
                    cpu.edx = zero(cpu);
                    // repe cmpsd: is this our own address?
                    let step = string_step(cpu, 4);
                    while cpu.ecx != 0 {
                        let theirs = read(cpu, mem, 0x25_2fa0, cpu.esi)?;
                        let ours = read(cpu, mem, 0x25_2fa0, cpu.edi)?;
                        sub_flags(cpu, theirs, ours, 32);
                        cpu.esi = cpu.esi.wrapping_add(step);
                        cpu.edi = cpu.edi.wrapping_add(step);
                        cpu.ecx -= 1;
                        if theirs != ours {
                            break;
                        }
                    }
                    cpu.edi = read(cpu, mem, 0x25_2fa2, frame(cpu, 8))?;
                    let same = cpu.eflags & 0x40 != 0;
                    set_byte(cpu, mem, 0x25_2fa5, frame(cpu, -1), same.into())?;
                }
                0x25_2fa9
            }
            0x25_2fa9 => {
                if !test(cpu, cpu.eax) {
                    0x25_2fde
                } else {
                    let open = byte(cpu, mem, 0x25_2fad, cpu.eax.wrapping_add(0x44))?;
                    if equal8(cpu, open.into(), 0) {
                        0x25_2fde
                    } else {
                        let own = byte(cpu, mem, 0x25_2fb3, frame(cpu, -1))?;
                        if !equal8(cpu, own.into(), 0) {
                            0x25_2fde
                        } else {
                            cpu.edx = read(cpu, mem, 0x25_2fb9, cpu.edi.wrapping_add(0x70))?;
                            return go(cpu, mem, ADD_DATUM, 0x25_2fc1);
                        }
                    }
                }
            }
            0x25_2fc1 => {
                if equal(cpu, cpu.eax, u32::MAX) {
                    0x25_2ff2
                } else {
                    cpu.ecx = read(cpu, mem, 0x25_2fc6, cpu.edi.wrapping_add(0x70))?;
                    cpu.ecx = read(cpu, mem, 0x25_2fc9, cpu.ecx.wrapping_add(0x44))?;
                    cpu.eax = and(cpu, cpu.eax, cpu.ebx);
                    cpu.eax = cpu.eax.wrapping_mul(3);
                    cpu.eax = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
                    cpu.ecx = read(cpu, mem, 0x25_2fd4, frame(cpu, -8))?;
                    set_byte(cpu, mem, 0x25_2fd7, cpu.eax.wrapping_add(8), 0)?;
                    write(cpu, mem, 0x25_2fdb, cpu.eax.wrapping_add(4), cpu.ecx)?;
                    0x25_2fde
                }
            }
            0x25_2fde => {
                cpu.eax = read(cpu, mem, pc, frame(cpu, -8))?;
                return go(cpu, mem, 0x19_9b6a, 0x25_2fe6);
            }
            0x25_2fe6 => {
                let done = equal(cpu, cpu.eax, u32::MAX);
                write(cpu, mem, 0x25_2fe9, frame(cpu, -8), cpu.eax)?;
                if done { 0x25_2ff2 } else { 0x25_2f63 }
            }
            0x25_2ff2 => {
                cpu.eax = cpu.edi.wrapping_add(0xf8);
                let first = read(cpu, mem, 0x25_2ff8, cpu.eax)?;
                let mut stale = equal(cpu, first, u32::MAX);
                if !stale {
                    cpu.ecx = read(cpu, mem, 0x25_2ffd, cpu.edi.wrapping_add(0x70))?;
                    cpu.edx = read(cpu, mem, 0x25_3000, frame(cpu, -0xc))?;
                    let rows = read(cpu, mem, 0x25_3003, cpu.ecx.wrapping_add(0x3c))?;
                    stale = !equal(cpu, cpu.edx, rows);
                    set_byte(cpu, mem, 0x25_3006, frame(cpu, 0xb), 0)?;
                }
                if stale {
                    set_byte(cpu, mem, 0x25_300c, frame(cpu, 0xb), 1)?;
                }
                write(cpu, mem, 0x25_3010, frame(cpu, -8), 0)?;
                logic_flags(cpu, 0);
                write(cpu, mem, 0x25_3014, frame(cpu, -0xc), cpu.eax)?;
                cpu.ebx = 0x80;
                0x25_301c
            }
            0x25_301c => {
                let stale = byte(cpu, mem, pc, frame(cpu, 0xb))?;
                if !equal8(cpu, stale.into(), 0) {
                    0x25_304e
                } else {
                    cpu.eax = read(cpu, mem, 0x25_3022, frame(cpu, -0xc))?;
                    cpu.eax = read(cpu, mem, 0x25_3025, cpu.eax)?;
                    if equal(cpu, cpu.eax, u32::MAX) {
                        0x25_309d
                    } else {
                        cpu.esi = read(cpu, mem, 0x25_302c, cpu.edi.wrapping_add(0x70))?;
                        return go(cpu, mem, DATUM_AT, 0x25_3034);
                    }
                }
            }
            0x25_3034 => {
                if !test(cpu, cpu.eax) {
                    set_byte(cpu, mem, 0x25_3038, frame(cpu, 0xb), 1)?;
                }
                let count = read(cpu, mem, 0x25_303c, frame(cpu, -8))?;
                let count = inc(cpu, count);
                write(cpu, mem, 0x25_303c, frame(cpu, -8), count)?;
                let at = read(cpu, mem, 0x25_303f, frame(cpu, -0xc))?;
                let at = add(cpu, at, cpu.ebx);
                write(cpu, mem, 0x25_303f, frame(cpu, -0xc), at)?;
                sub_flags(cpu, count, 5, 32);
                if count < 5 {
                    0x25_301c
                } else {
                    let stale = byte(cpu, mem, 0x25_3048, frame(cpu, 0xb))?;
                    if equal8(cpu, stale.into(), 0) {
                        0x25_309d
                    } else {
                        0x25_304e
                    }
                }
            }
            0x25_304e => {
                push_at(cpu, mem, pc, 5)?;
                cpu.eax = cpu.edi.wrapping_add(0xf8);
                cpu.ecx = pop_at(cpu, mem, 0x25_3056)?;
                loop {
                    write(cpu, mem, 0x25_3057, cpu.eax, u32::MAX)?;
                    logic_flags(cpu, u32::MAX);
                    cpu.eax = add(cpu, cpu.eax, cpu.ebx);
                    cpu.ecx = dec(cpu, cpu.ecx);
                    if cpu.ecx == 0 {
                        break;
                    }
                }
                cpu.esi = read(cpu, mem, 0x25_305f, cpu.edi.wrapping_add(0x70))?;
                cpu.eax = ones(cpu);
                return go(cpu, mem, ADD_AT, 0x25_306a);
            }
            0x25_306a => {
                write(cpu, mem, pc, frame(cpu, -8), 0)?;
                logic_flags(cpu, 0);
                cpu.ecx = cpu.edi.wrapping_add(0xf8);
                write(cpu, mem, 0x25_3074, frame(cpu, 8), cpu.ecx)?;
                0x25_3077
            }
            0x25_3077 => {
                if equal(cpu, cpu.eax, u32::MAX) {
                    0x25_3095
                } else {
                    cpu.ecx = read(cpu, mem, 0x25_307c, frame(cpu, 8))?;
                    write(cpu, mem, 0x25_307f, cpu.ecx, cpu.eax)?;
                    cpu.esi = read(cpu, mem, 0x25_3081, cpu.edi.wrapping_add(0x70))?;
                    return go(cpu, mem, ADD_AT, 0x25_3089);
                }
            }
            0x25_3089 => {
                let count = read(cpu, mem, pc, frame(cpu, -8))?;
                let count = inc(cpu, count);
                write(cpu, mem, pc, frame(cpu, -8), count)?;
                let at = read(cpu, mem, 0x25_308c, frame(cpu, 8))?;
                let at = add(cpu, at, cpu.ebx);
                write(cpu, mem, 0x25_308c, frame(cpu, 8), at)?;
                sub_flags(cpu, count, 5, 32);
                if count < 5 { 0x25_3077 } else { 0x25_3095 }
            }
            0x25_3095 => {
                let row = read(cpu, mem, pc, frame(cpu, -0x10))?;
                push_at(cpu, mem, pc, row)?;
                return go(cpu, mem, SELECT, 0x25_309d);
            }
            0x25_309d => {
                cpu.ebx = pop_at(cpu, mem, pc)?;
                0x25_309e
            }
            0x25_309e => {
                cpu.esi = pop_at(cpu, mem, pc)?;
                0x25_309f
            }
            _ => {
                cpu.edi = pop_at(cpu, mem, 0x25_309f)?;
                return leave_ret(cpu, mem, 0x25_30a0, 4);
            }
        };
    }
}

/// EAX the list: EAX the focused row's open session, or zero.
pub(super) fn target_squad(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            0x25_30a4 => {
                pushes(cpu, mem, pc, &[cpu.esi, cpu.edi])?;
                cpu.esi = cpu.eax;
                cpu.edi = zero(cpu);
                return go(cpu, mem, FOCUSED, 0x25_30af);
            }
            0x25_30af => {
                if equal(cpu, cpu.eax, u32::MAX) {
                    0x25_30e7
                } else {
                    cpu.ecx = read(cpu, mem, 0x25_30b4, cpu.esi.wrapping_add(0x70))?;
                    cpu.ecx = read(cpu, mem, 0x25_30b7, cpu.ecx.wrapping_add(0x44))?;
                    cpu.eax = and(cpu, cpu.eax, 0xffff);
                    cpu.eax = cpu.eax.wrapping_mul(3);
                    cpu.eax = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
                    let locked = byte(cpu, mem, 0x25_30c5, cpu.eax.wrapping_add(8))?;
                    if !equal8(cpu, locked.into(), 0) {
                        0x25_30e7
                    } else {
                        cpu.esi = read(cpu, mem, 0x25_30cb, cpu.eax.wrapping_add(4))?;
                        if equal(cpu, cpu.esi, u32::MAX) {
                            0x25_30e7
                        } else {
                            cpu.ecx = cpu.esi;
                            return go(cpu, mem, 0x19_9ba5, 0x25_30da);
                        }
                    }
                }
            }
            0x25_30da => {
                if test8(cpu, cpu.eax) {
                    cpu.ecx = cpu.esi;
                    return go(cpu, mem, 0x19_9bbf, 0x25_30e5);
                }
                0x25_30e7
            }
            0x25_30e5 => {
                cpu.edi = cpu.eax;
                0x25_30e7
            }
            _ => {
                cpu.eax = cpu.edi;
                cpu.edi = pop_at(cpu, mem, 0x25_30e9)?;
                cpu.esi = pop_at(cpu, mem, 0x25_30ea)?;
                return ret(cpu, mem, 0x25_30eb, 0);
            }
        };
    }
}
