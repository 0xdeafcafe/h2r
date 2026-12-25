use super::*;

/// The emblem color and design lists; hides the rows outside the unlock mask.
pub(super) fn emblem_list(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let ebp = cpu.ebp;
    match pc {
        0x2c_b018 => {
            enter(cpu, mem, pc)?;
            push_at(cpu, mem, 0x2c_b01b, cpu.ecx)?;
            push_at(cpu, mem, 0x2c_b01c, cpu.ecx)?;
            push_at(cpu, mem, 0x2c_b01d, cpu.ebx)?;
            push_at(cpu, mem, 0x2c_b01e, cpu.edi)?;
            let owner = read(cpu, mem, 0x2c_b01f, cpu.ebp.wrapping_add(8))?;
            push_at(cpu, mem, 0x2c_b01f, owner)?;
            cpu.eax = cpu.esi;
            call(cpu, mem, 0x2c_b024, BASE_LIST, 0x2c_b029)
        }
        0x2c_b029 => build_items(cpu, mem, pc, 4, 0x45_d7e0),
        0x2c_b047 => {
            cpu.eax = read(cpu, mem, pc, ebp.wrapping_add(0xc))?;
            cpu.ebx = cpu.esi.wrapping_add(0x288);
            push_at(cpu, mem, 0x2c_b050, 4)?;
            cpu.edi = 0;
            zero_flags(cpu);
            for (at, field) in [(0x2c_b054, 8), (0x2c_b057, 4), (0x2c_b05a, 0xc)] {
                write(cpu, mem, at, cpu.ebx.wrapping_add(field), 0)?;
            }
            push_at(cpu, mem, 0x2c_b05d, 0x45_d838)?;
            write(cpu, mem, 0x2c_b062, cpu.ebx, 0x45_bdb0)?;
            write(cpu, mem, 0x2c_b068, cpu.ebx.wrapping_add(0x10), cpu.esi)?;
            write(cpu, mem, 0x2c_b06b, cpu.ebx.wrapping_add(0x14), 0x2c_b102)?;
            push_at(cpu, mem, 0x2c_b072, 0x40)?;
            write(cpu, mem, 0x2c_b074, cpu.esi.wrapping_add(0x2a0), cpu.eax)?;
            cpu.eax = pop_at(cpu, mem, 0x2c_b07a)?;
            call(cpu, mem, 0x2c_b07b, NEW_DATA, 0x2c_b080)
        }
        0x2c_b080 => {
            write(cpu, mem, pc, cpu.esi.wrapping_add(0x70), cpu.eax)?;
            call(cpu, mem, 0x2c_b083, VALIDATE, 0x2c_b088)
        }
        0x2c_b088 => {
            let kind = read(cpu, mem, pc, cpu.esi.wrapping_add(0x2a0))?;
            push_at(cpu, mem, pc, kind)?;
            cpu.edx = ebp.wrapping_sub(8);
            call(cpu, mem, 0x2c_b091, 0x2c_b200, 0x2c_b096)
        }
        0x2c_b096 => {
            cpu.eax = read(cpu, mem, pc, cpu.esi.wrapping_add(0x70))?;
            let count = read(cpu, mem, 0x2c_b099, cpu.eax.wrapping_add(0x20))?;
            sub_flags(cpu, count, cpu.edi, 32);
            if count as i32 > cpu.edi as i32 {
                return emblem_allowed(cpu, mem);
            }
            add_list(cpu, mem, 0x2c_b0c6, cpu.ebx)
        }
        0x2c_b0a9 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                cpu.edx = read(cpu, mem, 0x2c_b0ad, cpu.esi.wrapping_add(0x70))?;
                return call(cpu, mem, 0x2c_b0b0, 0x16_b990, 0x2c_b0b5);
            }
            emblem_next(cpu, mem)
        }
        0x2c_b0b5 => emblem_next(cpu, mem),
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x2c_b0cb)?;
            cpu.eax = cpu.esi;
            cpu.ebx = pop_at(cpu, mem, 0x2c_b0ce)?;
            leave_ret(cpu, mem, 0x2c_b0cf, 8)
        }
    }
}

/// From `0x2cb09e`: asks whether row EDI is in the mask.
fn emblem_allowed(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = cpu.ebp.wrapping_sub(8);
    push_at(cpu, mem, 0x2c_b0a1, cpu.eax)?;
    cpu.edx = cpu.edi;
    call(cpu, mem, 0x2c_b0a4, 0xb_fe60, 0x2c_b0a9)
}

/// From `0x2cb0b5`.
fn emblem_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = read(cpu, mem, 0x2c_b0b5, cpu.esi.wrapping_add(0x70))?;
    inc_flags(cpu, cpu.edi);
    cpu.edi = cpu.edi.wrapping_add(1);
    let count = read(cpu, mem, 0x2c_b0b9, cpu.eax.wrapping_add(0x20))?;
    sub_flags(cpu, cpu.edi, count, 32);
    if (cpu.edi as i32) < count as i32 {
        return emblem_allowed(cpu, mem);
    }
    add_list(cpu, mem, 0x2c_b0c6, cpu.ebx)
}

/// `push esi; mov esi, [esp + 8]; push edi; push 0; push 0; push 6; mov ecx,
/// esi; call` the child lookup.
pub(super) fn item_label(cpu: &mut CpuAbi, mem: &mut Guest, entry: u32, back: u32) -> Out {
    push_at(cpu, mem, entry, cpu.esi)?;
    cpu.esi = stack(cpu, mem, entry + 1, 8)?;
    push_at(cpu, mem, entry + 5, cpu.edi)?;
    push_at(cpu, mem, entry + 6, 0)?;
    push_at(cpu, mem, entry + 8, 0)?;
    push_at(cpu, mem, entry + 0xa, 6)?;
    cpu.ecx = cpu.esi;
    call(cpu, mem, back - 5, FIND_CHILD, back)
}

pub(super) fn emblem_label(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2c_b0d3 => item_label(cpu, mem, pc, 0x2c_b0e6),
        0x2c_b0e6 => {
            cpu.edi = cpu.eax;
            logic_flags(cpu, cpu.edi);
            if cpu.edi == 0 {
                return label_done(cpu, mem, 0x2c_b0fd);
            }
            zero_flags(cpu);
            cpu.eax = byte(cpu, mem, 0x2c_b0ee, cpu.esi.wrapping_add(0x70))?.into();
            push_at(cpu, mem, 0x2c_b0f1, cpu.eax)?;
            call(cpu, mem, 0x2c_b0f2, 0x14_990f, 0x2c_b0f7)
        }
        0x2c_b0f7 => {
            push_at(cpu, mem, pc, cpu.eax)?;
            call(cpu, mem, 0x2c_b0f8, SET_LABEL, 0x2c_b0fd)
        }
        _ => label_done(cpu, mem, 0x2c_b0fd),
    }
}

pub(super) fn emblem_select(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc != 0x2c_b102 {
        return return_to_previous(0x2c_b126, pc, cpu, mem);
    }
    cpu.eax = stack(cpu, mem, pc, 8)?;
    push_at(cpu, mem, 0x2c_b106, cpu.esi)?;
    cpu.esi = cpu.ecx;
    let row = word(cpu, mem, 0x2c_b109, cpu.eax)?;
    cpu.ecx = cpu.ecx & 0xffff_0000 | u32::from(row);
    cpu.eax = read(cpu, mem, 0x2c_b10c, cpu.esi.wrapping_add(0x2a0))?;
    sub_flags(cpu, cpu.eax, 0, 32);
    push_at(cpu, mem, 0x2c_b115, cpu.edi)?;
    let (at, slot) = if cpu.eax == 0 {
        (0x2c_b120, EMBLEM_FOREGROUND)
    } else {
        (0x2c_b118, EMBLEM_BACKGROUND)
    };
    set_byte(cpu, mem, at, slot, cpu.ecx as u8)?;
    return_to_previous(0x2c_b126, 0x2c_b126, cpu, mem)
}

pub(super) fn emblem_initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == 0x2c_b16c {
        cpu.ecx = cpu.esi;
        cpu.esi = pop_at(cpu, mem, 0x2c_b16e)?;
        return jump(cpu, 0x2c_b16f, POST_INITIALIZE);
    }
    push_at(cpu, mem, pc, cpu.esi)?;
    cpu.esi = cpu.ecx;
    cpu.eax = read(cpu, mem, 0x2c_b147, cpu.esi.wrapping_add(0xa9c))?;
    sub_flags(cpu, cpu.eax, 0, 32);
    let background = cpu.eax != 0;
    let value = byte(cpu, mem, 0x2c_b150, EMBLEM_BACKGROUND)?;
    set_al(cpu, value);
    if !background {
        let value = byte(cpu, mem, 0x2c_b157, EMBLEM_FOREGROUND)?;
        set_al(cpu, value);
    }
    cpu.eax = cpu.eax & 0xffff_0000 | cpu.eax & 0xff;
    push_at(cpu, mem, 0x2c_b160, cpu.eax)?;
    cpu.eax = cpu.esi.wrapping_add(0x7f8);
    call(cpu, mem, 0x2c_b167, FOCUS_ITEM, 0x2c_b16c)
}

/// Previews the focused emblem choice.
pub(super) fn emblem_update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2c_b174 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            zero_flags(cpu);
            cpu.esi = cpu.ecx;
            let flags = byte(cpu, mem, 0x2c_b179, cpu.esi.wrapping_add(0x42))?;
            cpu.eax = u32::from(flags >> 1);
            logic8(cpu, cpu.eax as u8 & 1);
            if cpu.eax & 1 != 0 {
                return emblem_post(cpu, mem);
            }
            cpu.eax = cpu.esi.wrapping_add(0x7f8);
            call(cpu, mem, 0x2c_b188, FOCUSED_ITEM, 0x2c_b18d)
        }
        0x2c_b18d => {
            sub_flags(cpu, cpu.eax, u32::MAX, 32);
            if cpu.eax != u32::MAX {
                cpu.ecx = read(cpu, mem, 0x2c_b192, cpu.esi.wrapping_add(0xa9c))?;
                sub_flags(cpu, cpu.ecx, 0, 32);
                let (at, slot) = if cpu.ecx == 0 {
                    (0x2c_b1a4, EMBLEM_FOREGROUND)
                } else {
                    (0x2c_b19d, EMBLEM_BACKGROUND)
                };
                set_byte(cpu, mem, at, slot, cpu.eax as u8)?;
            }
            push_at(cpu, mem, 0x2c_b1a9, 0)?;
            push_at(cpu, mem, 0x2c_b1ab, 0)?;
            push_at(cpu, mem, 0x2c_b1ad, 9)?;
            cpu.ecx = cpu.esi;
            call(cpu, mem, 0x2c_b1b1, FIND_CHILD, 0x2c_b1b6)
        }
        0x2c_b1b6 => {
            logic_flags(cpu, cpu.eax);
            if cpu.eax == 0 {
                return emblem_post(cpu, mem);
            }
            push_at(cpu, mem, 0x2c_b1ba, EMBLEM_PICK)?;
            cpu.ecx |= 0xffff;
            logic_flags(cpu, u32::MAX);
            cpu.edx |= 0xffff;
            logic_flags(cpu, u32::MAX);
            call(cpu, mem, 0x2c_b1c7, 0x2b_12ca, 0x2c_b1cc)
        }
        _ => emblem_post(cpu, mem),
    }
}

/// From `0x2cb1cc`.
fn emblem_post(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.ecx = cpu.esi;
    cpu.esi = pop_at(cpu, mem, 0x2c_b1ce)?;
    jump(cpu, 0x2c_b1cf, POST_UPDATE)
}

/// Button 2 on the foreground screen toggles the emblem's secondary layer.
pub(super) fn emblem_event(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == 0x2c_b1fd {
        return ret(cpu, mem, pc, 4);
    }
    cpu.eax = stack(cpu, mem, pc, 4)?;
    let kind = read(cpu, mem, 0x2c_b1d8, cpu.eax)?;
    sub_flags(cpu, kind, 5, 32);
    if kind == 5 {
        cpu.edx = read(cpu, mem, 0x2c_b1dd, cpu.eax.wrapping_add(8))?;
        cpu.edx = dec(cpu, cpu.edx);
        cpu.edx = dec(cpu, cpu.edx);
        if cpu.edx == 0 {
            let screen = read(cpu, mem, 0x2c_b1e4, cpu.ecx.wrapping_add(0xa9c))?;
            sub_flags(cpu, screen, 0, 32);
            if screen == 0 {
                set_al(cpu, 1);
                let value = byte(cpu, mem, 0x2c_b1ef, EMBLEM_TOGGLE)? ^ 1;
                set_byte(cpu, mem, 0x2c_b1ef, EMBLEM_TOGGLE, value)?;
                logic8(cpu, value);
                return ret(cpu, mem, 0x2c_b1fd, 4);
            }
        }
    }
    push_at(cpu, mem, 0x2c_b1f7, cpu.eax)?;
    call(cpu, mem, 0x2c_b1f8, 0x2c_87fe, 0x2c_b1fd)
}

/// Clears the unlock mask at EDX, then sets its first 64 or 32 bits.
pub(super) fn emblem_mask(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == 0x2c_b21d {
        return ret(cpu, mem, pc, 4);
    }
    push_at(cpu, mem, pc, cpu.edi)?;
    cpu.eax = 0;
    zero_flags(cpu);
    cpu.edi = cpu.edx;
    for at in [0x2c_b205, 0x2c_b206] {
        write(cpu, mem, at, cpu.edi, cpu.eax)?;
        let back = cpu.eflags & 0x400 != 0;
        cpu.edi = cpu
            .edi
            .wrapping_add(if back { 4u32.wrapping_neg() } else { 4 });
    }
    cpu.eax = stack(cpu, mem, 0x2c_b207, 8)?;
    sub_flags(cpu, cpu.eax, 0, 32);
    let foreground = cpu.eax == 0;
    cpu.edi = pop_at(cpu, mem, 0x2c_b20e)?;
    let (at, bits) = if foreground {
        (0x2c_b215, 0x40)
    } else {
        (0x2c_b211, 0x20)
    };
    push_at(cpu, mem, at, bits)?;
    cpu.ecx = pop_at(cpu, mem, 0x2c_b217)?;
    call(cpu, mem, 0x2c_b218, 0x2c_b220, 0x2c_b21d)
}

/// Sets ECX bits, rounded up to whole words, at EDX.
pub(super) fn fill_bits(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    add_flags(cpu, cpu.ecx, 0x1f);
    cpu.ecx = cpu.ecx.wrapping_add(0x1f);
    cpu.ecx = ((cpu.ecx as i32 >> 5) << 2) as u32;
    push_at(cpu, mem, pc + 9, cpu.edi)?;
    cpu.edi = cpu.edx;
    cpu.edx = cpu.ecx;
    cpu.ecx >>= 2;
    cpu.eax = u32::MAX;
    logic_flags(cpu, cpu.eax);
    fill(cpu, mem, 0x2c_b234)?;
    cpu.ecx = cpu.edx & 3;
    logic_flags(cpu, cpu.ecx);
    let step = if cpu.eflags & 0x400 != 0 { u32::MAX } else { 1 };
    while cpu.ecx != 0 {
        set_byte(cpu, mem, 0x2c_b23b, cpu.edi, cpu.eax as u8)?;
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    cpu.edi = pop_at(cpu, mem, 0x2c_b23d)?;
    ret(cpu, mem, 0x2c_b23e, 0)
}
