use super::*;

pub(super) fn mask_initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    focus_saved(0x2c_5de8, VOICE_MASK, pc, cpu, mem)
}

pub(super) fn tv_initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    focus_saved(0x2c_5f3c, VOICE_TV, pc, cpu, mem)
}

/// Sets the label of the item at `+70h` when the screen has its text widget.
pub(super) fn mask_label(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2c_5e02 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = stack(cpu, mem, 0x2c_5e03, 8)?;
            push_at(cpu, mem, 0x2c_5e07, cpu.edi)?;
            cpu.edi = 0;
            zero_flags(cpu);
            push_at(cpu, mem, 0x2c_5e0a, cpu.edi)?;
            push_at(cpu, mem, 0x2c_5e0b, cpu.edi)?;
            push_at(cpu, mem, 0x2c_5e0c, 6)?;
            cpu.ecx = cpu.esi;
            call(cpu, mem, 0x2c_5e10, FIND_CHILD, 0x2c_5e15)
        }
        0x2c_5e15 => {
            sub_flags(cpu, cpu.eax, cpu.edi, 32);
            if cpu.eax == cpu.edi {
                return label_done(cpu, mem, 0x2c_5e3d);
            }
            cpu.ecx = word(cpu, mem, 0x2c_5e19, cpu.esi.wrapping_add(0x70))? as i16 as u32;
            sub_flags(cpu, cpu.ecx, cpu.edi, 32);
            cpu.ecx = cpu.ecx.wrapping_sub(cpu.edi);
            if cpu.ecx == 0 {
                cpu.ecx = 0x0400_021c;
            } else {
                cpu.ecx = dec(cpu, cpu.ecx);
                if cpu.ecx == 0 {
                    cpu.ecx = 0x0900_0303;
                } else {
                    cpu.ecx = u32::MAX;
                    logic_flags(cpu, cpu.ecx);
                }
            }
            push_at(cpu, mem, 0x2c_5e35, cpu.ecx)?;
            cpu.edi = cpu.eax;
            call(cpu, mem, 0x2c_5e38, SET_LABEL, 0x2c_5e3d)
        }
        _ => label_done(cpu, mem, 0x2c_5e3d),
    }
}

/// `pop edi; pop esi; ret 8` from `at`.
pub(super) fn label_done(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Out {
    cpu.edi = pop_at(cpu, mem, at)?;
    cpu.esi = pop_at(cpu, mem, at + 1)?;
    ret(cpu, mem, at + 2, 8)
}

/// A label chosen by the row word: `ids` in row order, `-1` past them. The
/// string call returns to `back` and `miss` is the exit without a widget.
fn labels(entry: u32, ids: &[u32], back: u32, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == entry {
        push_at(cpu, mem, pc, cpu.esi)?;
        cpu.esi = stack(cpu, mem, entry + 1, 8)?;
        push_at(cpu, mem, entry + 5, 0)?;
        push_at(cpu, mem, entry + 7, 0)?;
        push_at(cpu, mem, entry + 9, 6)?;
        cpu.ecx = cpu.esi;
        return call(cpu, mem, entry + 0xd, FIND_CHILD, entry + 0x12);
    }
    if pc == back {
        cpu.edi = pop_at(cpu, mem, back)?;
        cpu.esi = pop_at(cpu, mem, back + 1)?;
        return ret(cpu, mem, back + 2, 8);
    }
    logic_flags(cpu, cpu.eax);
    if cpu.eax == 0 {
        cpu.esi = pop_at(cpu, mem, back + 1)?;
        return ret(cpu, mem, back + 2, 8);
    }
    cpu.ecx = word(cpu, mem, entry + 0x16, cpu.esi.wrapping_add(0x70))? as i16 as u32;
    sub_flags(cpu, cpu.ecx, 0, 32);
    let mut id = u32::MAX;
    for (row, &label) in ids.iter().enumerate() {
        if row != 0 {
            cpu.ecx = dec(cpu, cpu.ecx);
        }
        if cpu.ecx == 0 {
            id = label;
            break;
        }
    }
    if id == u32::MAX {
        logic_flags(cpu, id);
    }
    cpu.ecx = id;
    push_at(cpu, mem, back - 9, cpu.edi)?;
    push_at(cpu, mem, back - 8, cpu.ecx)?;
    cpu.edi = cpu.eax;
    call(cpu, mem, back - 5, SET_LABEL, back)
}

pub(super) fn tv_label(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    const IDS: [u32; 4] = [0x0d00_0304, 0x2500_0305, 0x2100_0306, 0x0e00_0307];
    labels(0x2c_5f56, &IDS, 0x2c_5fa6, pc, cpu, mem)
}

pub(super) fn subtitle_label(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    const IDS: [u32; 3] = [0x0700_0001, 0x0200_0181, 0x0300_0182];
    labels(0x2c_8eaa, &IDS, 0x2c_8ef0, pc, cpu, mem)
}

/// Stores the chosen voice mask, applies it and goes back.
pub(super) fn mask_select(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2c_5e42 => {
            cpu.eax = stack(cpu, mem, pc, 8)?;
            cpu.eax = word(cpu, mem, 0x2c_5e46, cpu.eax)? as i16 as u32;
            push_at(cpu, mem, 0x2c_5e49, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.ecx = 0;
            zero_flags(cpu);
            sub_flags(cpu, cpu.eax, 0, 32);
            push_at(cpu, mem, 0x2c_5e50, cpu.edi)?;
            if cpu.eax == 0 {
                write(cpu, mem, 0x2c_5e62, VOICE_MASK, 0)?;
            } else {
                cpu.eax = dec(cpu, cpu.eax);
                if cpu.eax == 0 {
                    write(cpu, mem, 0x2c_5e56, VOICE_MASK, 1)?;
                }
            }
            let sound = byte(cpu, mem, 0x2c_5e68, cpu.esi.wrapping_add(0x188))?;
            sub_flags(cpu, sound.into(), 0, 8);
            if sound != 0 {
                return call(cpu, mem, 0x2c_5e70, PLAY_ACCEPT, 0x2c_5e75);
            }
            mask_apply(cpu, mem)
        }
        0x2c_5e75 => mask_apply(cpu, mem),
        0x2c_5e89 => return_to_previous(pc, pc, cpu, mem),
        _ => return_to_previous(0x2c_5e89, pc, cpu, mem),
    }
}

/// From `0x2c5e75`.
fn mask_apply(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = stack(cpu, mem, 0x2c_5e75, 0xc)?;
    cpu.eax = read(cpu, mem, 0x2c_5e79, cpu.eax)?;
    let user = read(cpu, mem, 0x2c_5e7b, cpu.eax.wrapping_add(4))?;
    push_at(cpu, mem, 0x2c_5e7b, user)?;
    cpu.ecx = read(cpu, mem, 0x2c_5e7e, VOICE_MASK)?;
    call(cpu, mem, 0x2c_5e84, 0x5_3810, 0x2c_5e89)
}

/// Stores the voice output choice, applies it and goes back.
pub(super) fn tv_select(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2c_5fab => {
            cpu.eax = stack(cpu, mem, pc, 8)?;
            cpu.eax = word(cpu, mem, 0x2c_5faf, cpu.eax)? as i16 as u32;
            push_at(cpu, mem, 0x2c_5fb2, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.ecx = 0;
            zero_flags(cpu);
            sub_flags(cpu, cpu.eax, 0, 32);
            push_at(cpu, mem, 0x2c_5fb9, cpu.edi)?;
            if cpu.eax == 0 {
                write(cpu, mem, 0x2c_5fe9, VOICE_TV, 0)?;
            } else {
                for (at, value) in [(0x2c_5fdd, 1), (0x2c_5fd1, 2), (0x2c_5fc5, 3)] {
                    cpu.eax = dec(cpu, cpu.eax);
                    if cpu.eax == 0 {
                        write(cpu, mem, at, VOICE_TV, value)?;
                        break;
                    }
                }
            }
            let sound = byte(cpu, mem, 0x2c_5fef, cpu.esi.wrapping_add(0x288))?;
            sub_flags(cpu, sound.into(), 0, 8);
            if sound != 0 {
                return call(cpu, mem, 0x2c_5ff7, PLAY_ACCEPT, 0x2c_5ffc);
            }
            tv_apply(cpu, mem)
        }
        0x2c_5ffc => tv_apply(cpu, mem),
        0x2c_6010 => return_to_previous(pc, pc, cpu, mem),
        _ => return_to_previous(0x2c_6010, pc, cpu, mem),
    }
}

/// From `0x2c5ffc`.
fn tv_apply(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = stack(cpu, mem, 0x2c_5ffc, 0xc)?;
    cpu.eax = read(cpu, mem, 0x2c_6000, cpu.eax)?;
    let choice = read(cpu, mem, 0x2c_6002, VOICE_TV)?;
    push_at(cpu, mem, 0x2c_6002, choice)?;
    cpu.ecx = read(cpu, mem, 0x2c_6008, cpu.eax.wrapping_add(4))?;
    call(cpu, mem, 0x2c_600b, 0x5_4fc0, 0x2c_6010)
}

/// Opens the screen of the chosen multiplayer settings row.
pub(super) fn multiplayer_select(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2c_8cfc => {
            enter(cpu, mem, pc)?;
            push_at(cpu, mem, 0x2c_8cff, cpu.esi)?;
            cpu.esi = read(cpu, mem, 0x2c_8d00, cpu.ecx.wrapping_add(0x70))?;
            push_at(cpu, mem, 0x2c_8d03, cpu.edi)?;
            cpu.edi = read(cpu, mem, 0x2c_8d04, cpu.ebp.wrapping_add(0xc))?;
            cpu.eax = read(cpu, mem, 0x2c_8d07, cpu.edi)?;
            call(cpu, mem, 0x2c_8d09, 0x16_bae0, 0x2c_8d0e)
        }
        0x2c_8d0e => {
            logic_flags(cpu, cpu.eax);
            if cpu.eax == 0 {
                return multiplayer_done(cpu, mem);
            }
            cpu.eax = word(cpu, mem, 0x2c_8d12, cpu.edi)? as i16 as u32;
            sub_flags(cpu, cpu.eax, 0, 32);
            let rows = [
                (0x2c_8d5e, 0x2c_8a8f),
                (0x2c_8d57, 0x2c_8998),
                (0x2c_8d50, 0x2c_89a8),
                (0x2c_8d49, 0x2c_89b9),
                (0x2c_8d42, 0x2c_89ca),
            ];
            for (i, (at, screen)) in rows.into_iter().enumerate() {
                if i != 0 {
                    cpu.eax = dec(cpu, cpu.eax);
                }
                if cpu.eax == 0 {
                    push_at(cpu, mem, at, screen)?;
                    multiplayer_controller(cpu, mem, 0x2c_8d63)?;
                    zero_flags(cpu);
                    inc_flags(cpu, 0);
                    cpu.edx = 1;
                    return multiplayer_open(cpu, mem);
                }
            }
            cpu.edx = 0;
            zero_flags(cpu);
            inc_flags(cpu, 0);
            cpu.edx = 1;
            cpu.eax = dec(cpu, cpu.eax);
            let last = cpu.eax == 0;
            multiplayer_controller(cpu, mem, 0x2c_8d2a)?;
            let (at, screen) = if last {
                (0x2c_8d3b, 0x2c_8858)
            } else {
                (0x2c_8d34, 0x2c_8896)
            };
            push_at(cpu, mem, at, screen)?;
            multiplayer_open(cpu, mem)
        }
        _ => multiplayer_done(cpu, mem),
    }
}

/// `mov eax, [ebp + 8]; mov eax, [eax]; mov ecx, [eax + 4]`.
fn multiplayer_controller(cpu: &mut CpuAbi, mem: &Guest, at: u32) -> Result<(), GuestFault> {
    cpu.eax = read(cpu, mem, at, cpu.ebp.wrapping_add(8))?;
    cpu.eax = read(cpu, mem, at + 3, cpu.eax)?;
    cpu.ecx = read(cpu, mem, at + 5, cpu.eax.wrapping_add(4))?;
    Ok(())
}

/// From `0x2c8d6e`.
fn multiplayer_open(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    shift_edx(cpu);
    push_at(cpu, mem, 0x2c_8d70, cpu.edx)?;
    call(cpu, mem, 0x2c_8d71, 0x14_9ef3, 0x2c_8d76)
}

/// From `0x2c8d76`.
fn multiplayer_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.edi = pop_at(cpu, mem, 0x2c_8d76)?;
    cpu.esi = pop_at(cpu, mem, 0x2c_8d77)?;
    cpu.ebp = pop_at(cpu, mem, 0x2c_8d78)?;
    ret(cpu, mem, 0x2c_8d79, 8)
}

pub(super) fn subtitle_initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2c_8e7d => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = cpu.ecx;
            call(cpu, mem, 0x2c_8e80, INITIALIZE_LIST, 0x2c_8e85)
        }
        0x2c_8e85 => {
            cpu.eax = byte(cpu, mem, pc, SUBTITLES)?.into();
            cpu.ecx = 0;
            zero_flags(cpu);
            sub_flags(cpu, cpu.eax, 0, 32);
            if cpu.eax != 0 {
                cpu.eax = dec(cpu, cpu.eax);
                if cpu.eax == 0 {
                    zero_flags(cpu);
                    inc_flags(cpu, 0);
                    cpu.ecx = 1;
                } else {
                    cpu.eax = dec(cpu, cpu.eax);
                    if cpu.eax == 0 {
                        push_at(cpu, mem, 0x2c_8e98, 2)?;
                        cpu.ecx = pop_at(cpu, mem, 0x2c_8e9a)?;
                    }
                }
            }
            push_at(cpu, mem, 0x2c_8ea0, cpu.ecx)?;
            cpu.eax = cpu.esi;
            call(cpu, mem, 0x2c_8ea3, FOCUS_ITEM, 0x2c_8ea8)
        }
        _ => {
            cpu.esi = pop_at(cpu, mem, 0x2c_8ea8)?;
            ret(cpu, mem, 0x2c_8ea9, 0)
        }
    }
}

/// Stores the subtitle choice and goes back.
pub(super) fn subtitle_select(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc != 0x2c_8ef5 {
        return return_to_previous(0x2c_8f18, pc, cpu, mem);
    }
    cpu.eax = stack(cpu, mem, pc, 8)?;
    cpu.eax = word(cpu, mem, 0x2c_8ef9, cpu.eax)? as i16 as u32;
    push_at(cpu, mem, 0x2c_8efc, cpu.esi)?;
    cpu.esi = cpu.ecx;
    cpu.ecx = 0;
    zero_flags(cpu);
    sub_flags(cpu, cpu.eax, 0, 32);
    push_at(cpu, mem, 0x2c_8f03, cpu.edi)?;
    if cpu.eax != 0 {
        cpu.eax = dec(cpu, cpu.eax);
        if cpu.eax == 0 {
            cpu.ecx = 1;
        } else {
            cpu.eax = dec(cpu, cpu.eax);
            if cpu.eax == 0 {
                cpu.ecx = 2;
            }
        }
    }
    set_byte(cpu, mem, 0x2c_8f12, SUBTITLES, cpu.ecx as u8)?;
    return_to_previous(0x2c_8f18, 0x2c_8f18, cpu, mem)
}
