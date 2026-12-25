use super::*;

// ---- squad join progress ----

pub(super) fn update_join_progress(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            0x24_f927 => {
                push_at(cpu, mem, pc, cpu.edi)?;
                cpu.edi = cpu.ecx;
                cpu.eax = cpu.edi;
                return go(cpu, mem, 0x22_f0ff, 0x24_f931);
            }
            0x24_f931 => {
                if test8(cpu, cpu.eax) {
                    0x24_f9a0
                } else {
                    pushes(cpu, mem, 0x24_f935, &[cpu.ebx, cpu.esi])?;
                    cpu.ebx &= !0xff;
                    logic_flags(cpu, 0);
                    return go(cpu, mem, 0x19_9cfc, 0x24_f93e);
                }
            }
            0x24_f93e => {
                sub_flags(cpu, cpu.eax, 0xa, 32);
                // The retail jump table at `24F9A8h`.
                let text = match cpu.eax {
                    0 | 1 => None,
                    3 => {
                        return go(cpu, mem, 0x5_9280, 0x24_f98c);
                    }
                    2 => Some((0x24_f94a, 0x3d)),
                    4..=9 => Some((0x24_f94e + 4 * (cpu.eax - 4), 0x3e + cpu.eax - 4)),
                    10 => Some((0x24_f966, 0x45)),
                    _ => Some((0x24_f96a, 0x44)),
                };
                match text {
                    None => 0x24_f98c,
                    Some((push_pc, value)) => {
                        push_at(cpu, mem, push_pc, value)?;
                        // Only the first message jumps past mov bl,1 at 0x24f96c.
                        if value != 0x3d {
                            cpu.ebx = cpu.ebx & !0xff | 1;
                        }
                        cpu.esi = pop_at(cpu, mem, 0x24_f96e)?;
                        pushes(cpu, mem, 0x24_f96f, &[0, 0])?;
                        return go(cpu, mem, 0x19_01fc, 0x24_f978);
                    }
                }
            }
            0x24_f978 => {
                pushes(cpu, mem, pc, &[cpu.eax, 4, cpu.esi, 1])?;
                return go(cpu, mem, 0x19_b527, 0x24_f983);
            }
            0x24_f983 => {
                if test8(cpu, cpu.ebx) {
                    return go(cpu, mem, 0x5_9280, 0x24_f98c);
                }
                0x24_f98c
            }
            0x24_f98c => return go(cpu, mem, 0x5_9260, 0x24_f991),
            0x24_f991 => {
                let busy = test8(cpu, cpu.eax);
                cpu.esi = pop_at(cpu, mem, 0x24_f993)?;
                cpu.ebx = pop_at(cpu, mem, 0x24_f994)?;
                if busy {
                    0x24_f9a0
                } else {
                    push_at(cpu, mem, 0x24_f997, 3)?;
                    cpu.ecx = cpu.edi;
                    return go(cpu, mem, 0x22_e957, 0x24_f9a0);
                }
            }
            _ => {
                cpu.ecx = cpu.edi;
                cpu.edi = pop_at(cpu, mem, 0x24_f9a2)?;
                return Ok(TransferAbi::jump(UPDATE_WIDGET));
            }
        };
    }
}

pub(super) fn show_join_progress(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != 0x24_f9d4 {
        cpu.edi = pop_at(cpu, mem, pc)?;
        return leave_ret(cpu, mem, 0x24_fa10, 0);
    }
    enter(cpu, mem, pc, 0x20)?;
    cpu.eax = zero(cpu);
    push_at(cpu, mem, 0x24_f9dc, cpu.edi)?;
    write(cpu, mem, 0x24_f9dd, frame(cpu, -0x14), 0)?;
    set_word(cpu, mem, 0x24_f9e0, frame(cpu, -0x20), 0)?;
    set_word(cpu, mem, 0x24_f9e4, frame(cpu, -0x1e), 0)?;
    cpu.eax = ones(cpu);
    write(cpu, mem, 0x24_f9eb, frame(cpu, -0x1c), 3)?;
    write(cpu, mem, 0x24_f9f2, frame(cpu, -0x18), 4)?;
    cpu.edi = frame(cpu, -0x10);
    let step = string_step(cpu, 4);
    for at in 0..3 {
        write(cpu, mem, 0x24_f9fc + at, cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(step);
    }
    cpu.eax = frame(cpu, -0x20);
    push_at(cpu, mem, 0x24_fa02, cpu.eax)?;
    write(cpu, mem, 0x24_fa03, frame(cpu, -4), 0x24_f8c6)?;
    go(cpu, mem, 0x24_f8c6, 0x24_fa0f)
}

// ---- delegate squad leader ----

/// EAX the list: four rows, its datum array and its press handler.
pub(super) fn player_list(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2b_8323 => {
            pushes(cpu, mem, pc, &[cpu.ebx, cpu.esi])?;
            let owner = stack(cpu, mem, 0x2b_8325, 0xc)?;
            push_at(cpu, mem, 0x2b_8325, owner)?;
            cpu.ebx = cpu.eax;
            go(cpu, mem, LIST_CTOR, 0x2b_8330)
        }
        0x2b_8330 => {
            pushes(cpu, mem, pc, &[0x24_abae, 4, 0x80])?;
            cpu.eax = cpu.ebx.wrapping_add(0x88);
            push_at(cpu, mem, 0x2b_8342, cpu.eax)?;
            write(cpu, mem, 0x2b_8343, cpu.ebx, 0x45_c150)?;
            go(cpu, mem, BUILD_ITEMS, 0x2b_834e)
        }
        0x2b_834e => {
            cpu.eax = zero(cpu);
            set_byte(cpu, mem, 0x2b_8350, cpu.ebx.wrapping_add(0x288), 0)?;
            push_at(cpu, mem, 0x2b_8356, 8)?;
            cpu.esi = cpu.ebx.wrapping_add(0x28c);
            push_at(cpu, mem, 0x2b_835e, 0x45_c1a8)?;
            for field in [8, 4, 0xc] {
                write(cpu, mem, 0x2b_8363, cpu.esi.wrapping_add(field), 0)?;
            }
            push_at(cpu, mem, 0x2b_836c, 0x10)?;
            cpu.eax = pop_at(cpu, mem, 0x2b_836e)?;
            write(cpu, mem, 0x2b_836f, cpu.esi, 0x45_bdb0)?;
            write(cpu, mem, 0x2b_8375, cpu.esi.wrapping_add(0x10), cpu.ebx)?;
            write(cpu, mem, 0x2b_8378, cpu.esi.wrapping_add(0x14), 0x2b_8497)?;
            go(cpu, mem, NEW_DATUMS, 0x2b_8384)
        }
        0x2b_8384 => {
            write(cpu, mem, pc, cpu.ebx.wrapping_add(0x70), cpu.eax)?;
            go(cpu, mem, DATUMS_VALID, 0x2b_838c)
        }
        0x2b_838c => {
            cpu.ecx = cpu.ebx.wrapping_add(0x84);
            cpu.edx = cpu.esi;
            go(cpu, mem, ADD_HANDLER, 0x2b_8399)
        }
        0x2b_8399 => go(cpu, mem, 0x2b_8446, 0x2b_839e),
        _ => {
            cpu.esi = pop_at(cpu, mem, 0x2b_839e)?;
            cpu.eax = cpu.ebx;
            cpu.ebx = pop_at(cpu, mem, 0x2b_83a1)?;
            ret(cpu, mem, 0x2b_83a2, 4)
        }
    }
}

/// ECX the list and the row on the stack: the member's name.
pub(super) fn format_member(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            0x2b_83db => {
                push_at(cpu, mem, pc, cpu.ebx)?;
                cpu.ebx = stack(cpu, mem, 0x2b_83dc, 8)?;
                pushes(cpu, mem, 0x2b_83e0, &[cpu.esi, cpu.edi])?;
                cpu.edi = cpu.ecx;
                return child(cpu, mem, cpu.ebx, 6, 0, 0x2b_83f1);
            }
            0x2b_83f1 => {
                cpu.esi = cpu.eax;
                if !test(cpu, cpu.esi) {
                    0x2b_8440
                } else {
                    cpu.eax = read(cpu, mem, 0x2b_83f7, cpu.ebx.wrapping_add(0x70))?;
                    if equal(cpu, cpu.eax, u32::MAX) {
                        0x2b_8440
                    } else {
                        cpu.ecx = read(cpu, mem, 0x2b_83ff, cpu.edi.wrapping_add(0x70))?;
                        cpu.ecx = read(cpu, mem, 0x2b_8402, cpu.ecx.wrapping_add(0x44))?;
                        cpu.eax = and(cpu, cpu.eax, 0xffff);
                        cpu.edi = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(8));
                        cpu.eax = read(cpu, mem, 0x2b_840d, cpu.edi.wrapping_add(4))?;
                        return go(cpu, mem, 0x19_a951, 0x2b_8415);
                    }
                }
            }
            0x2b_8415 => {
                if test8(cpu, cpu.eax) {
                    cpu.eax = read(cpu, mem, 0x2b_8419, cpu.edi.wrapping_add(4))?;
                    return go(cpu, mem, 0x19_aaa5, 0x2b_8421);
                }
                return text_of(cpu, mem, cpu.esi, 0x2b_8434);
            }
            0x2b_8421 => {
                cpu.edi = cpu.eax;
                return text_of(cpu, mem, cpu.esi, 0x2b_842a);
            }
            0x2b_842a => return set_text(cpu, mem, cpu.edi, 0x2b_8440),
            0x2b_8434 => return set_text(cpu, mem, 0x45_0aac, 0x2b_8440),
            _ => {
                cpu.edi = pop_at(cpu, mem, 0x2b_8440)?;
                cpu.esi = pop_at(cpu, mem, 0x2b_8441)?;
                cpu.ebx = pop_at(cpu, mem, 0x2b_8442)?;
                return ret(cpu, mem, 0x2b_8443, 8);
            }
        };
    }
}

/// EBX the list: a row for each other member, newest first.
pub(super) fn list_members(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            0x2b_8446 => {
                enter(cpu, mem, pc, 0x40)?;
                pushes(cpu, mem, 0x2b_844c, &[cpu.esi, cpu.edi])?;
                cpu.esi = zero(cpu);
                cpu.edi = zero(cpu);
                0x2b_8452
            }
            0x2b_8452 => {
                cpu.eax = cpu.edi;
                return go(cpu, mem, 0x19_a951, 0x2b_8459);
            }
            0x2b_8459 => {
                if test8(cpu, cpu.eax) {
                    cpu.eax = cpu.edi;
                    return go(cpu, mem, 0x19_ab77, 0x2b_8464);
                }
                0x2b_846d
            }
            0x2b_8464 => {
                if !test8(cpu, cpu.eax) {
                    let at = frame(cpu, -0x40).wrapping_add(cpu.esi.wrapping_mul(4));
                    write(cpu, mem, 0x2b_8468, at, cpu.edi)?;
                    cpu.esi = inc(cpu, cpu.esi);
                }
                0x2b_846d
            }
            0x2b_846d => {
                cpu.edi = inc(cpu, cpu.edi);
                if less(cpu, cpu.edi, 0x10) {
                    0x2b_8452
                } else {
                    0x2b_8490
                }
            }
            0x2b_8475 => {
                cpu.edx = read(cpu, mem, pc, cpu.ebx.wrapping_add(0x70))?;
                return go(cpu, mem, ADD_DATUM, 0x2b_847d);
            }
            0x2b_847d => {
                cpu.ecx = read(cpu, mem, pc, cpu.ebx.wrapping_add(0x70))?;
                cpu.ecx = read(cpu, mem, 0x2b_8480, cpu.ecx.wrapping_add(0x44))?;
                let at = frame(cpu, -0x40).wrapping_add(cpu.esi.wrapping_mul(4));
                cpu.edx = read(cpu, mem, 0x2b_8483, at)?;
                cpu.eax = and(cpu, cpu.eax, 0xffff);
                let at = cpu
                    .ecx
                    .wrapping_add(cpu.eax.wrapping_mul(8))
                    .wrapping_add(4);
                write(cpu, mem, 0x2b_848c, at, cpu.edx)?;
                0x2b_8490
            }
            0x2b_8490 => {
                cpu.esi = dec(cpu, cpu.esi);
                if (cpu.esi as i32) >= 0 {
                    0x2b_8475
                } else {
                    0x2b_8493
                }
            }
            _ => {
                cpu.edi = pop_at(cpu, mem, 0x2b_8493)?;
                cpu.esi = pop_at(cpu, mem, 0x2b_8494)?;
                return leave_ret(cpu, mem, 0x2b_8495, 0);
            }
        };
    }
}

// ---- campaign options and saved playlists ----

/// The dialog's `(object, _, speed_out, mode_out)` update.
pub(super) fn save_dialog_update(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = stack(cpu, mem, 0x2b_186e, 4)?;
    cpu.eax = zero(cpu);
    cpu.ecx = cpu.edx.wrapping_add(0x224);
    let shown = byte(cpu, mem, 0x2b_187a, cpu.ecx)?;
    sub_flags(cpu, shown.into(), 0, 8);
    let speed = read(cpu, mem, 0x2b_187c, cpu.edx.wrapping_add(0x32c))?;
    cpu.xmm[0] = [0; 16];
    cpu.xmm[0][..4].copy_from_slice(&speed.to_le_bytes());
    push_at(cpu, mem, 0x2b_1884, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0x2b_1885, 0x10)?;
    write(cpu, mem, 0x2b_1889, cpu.esi, speed)?;
    set_al(cpu, (shown != 0).into());
    let shown = byte(cpu, mem, 0x2b_1890, cpu.ecx)?;
    sub_flags(cpu, shown.into(), 0, 8);
    cpu.esi = pop_at(cpu, mem, 0x2b_1893)?;
    if shown != 0 {
        let fixed = byte(cpu, mem, 0x2b_1896, cpu.edx.wrapping_add(0x226))?;
        sub_flags(cpu, fixed.into(), 0, 8);
        if fixed != 0 {
            cpu.ecx = stack(cpu, mem, 0x2b_189f, 0x10)?;
            write(cpu, mem, 0x2b_18a3, cpu.ecx, 0)?;
            logic_flags(cpu, 0);
        } else {
            cpu.ecx = read(cpu, mem, 0x2b_18a8, cpu.edx.wrapping_add(0x228))?;
            cpu.edx = stack(cpu, mem, 0x2b_18ae, 0x10)?;
            write(cpu, mem, 0x2b_18b2, cpu.edx, cpu.ecx)?;
        }
    }
    ret(cpu, mem, 0x2b_18b4, 0x10)
}

pub(super) fn delete_corrupt_playlist(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2b_2310 {
        let playlist = read(cpu, mem, pc, 0x50_493c)?;
        push_at(cpu, mem, pc, playlist)?;
        return go(cpu, mem, 0x14_8b27, 0x2b_231b);
    }
    write(cpu, mem, pc, 0x50_493c, u32::MAX)?;
    logic_flags(cpu, u32::MAX);
    set_al(cpu, 1);
    ret(cpu, mem, 0x2b_2324, 4)
}
