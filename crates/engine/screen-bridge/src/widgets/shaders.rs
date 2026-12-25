use super::*;

// ---- shader widgets ----

pub(super) fn shader_layer(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = read(cpu, mem, 0x2b_116a, cpu.ecx.wrapping_add(0x70))?;
    if test(cpu, cpu.eax) {
        let layer = word(cpu, mem, 0x2b_1171, cpu.eax.wrapping_add(6))?;
        cpu.eax = layer as i16 as u32;
        return ret(cpu, mem, 0x2b_1175, 0);
    }
    cpu.eax = zero(cpu);
    ret(cpu, mem, 0x2b_1178, 0)
}

pub(super) fn shader_hidden(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = read(cpu, mem, 0x2b_12ba, cpu.eax.wrapping_add(0x70))?;
    if test(cpu, cpu.eax) {
        cpu.eax = read(cpu, mem, 0x2b_12c1, cpu.eax)? & 1;
        logic_flags(cpu, cpu.eax);
        return ret(cpu, mem, 0x2b_12c6, 0);
    }
    cpu.eax = zero(cpu);
    ret(cpu, mem, 0x2b_12c9, 0)
}

pub(super) fn update_shader(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_1179 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = cpu.ecx;
            call(cpu, mem, 0x2b_117c, 0x22_e391, 0x2b_1181)
        }
        0x2b_1181 => {
            cpu.eax = read(cpu, mem, pc, cpu.esi.wrapping_add(0x70))?;
            let sequence = word(cpu, mem, 0x2b_1184, cpu.eax.wrapping_add(0xa))?;
            set_low(&mut cpu.ecx, sequence);
            cpu.eax = read(cpu, mem, 0x2b_1188, cpu.eax.wrapping_add(0x10))?;
            call(cpu, mem, 0x2b_118b, 0x13_7550, 0x2b_1190)
        }
        0x2b_1190 => {
            if test(cpu, cpu.eax) {
                cpu.xmm[2] = [0; 16];
                return call(cpu, mem, 0x2b_1197, 0x1_2360, 0x2b_119c);
            }
            shader_effect(cpu, mem)
        }
        0x2b_119c => shader_effect(cpu, mem),
        _ => {
            cpu.edi = pop_at(cpu, mem, pc)?;
            ret(cpu, mem, 0x2b_11c8, 0)
        }
    }
}

fn shader_effect(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = read(cpu, mem, 0x2b_119c, cpu.esi.wrapping_add(0x70))?;
    cpu.eax = read(cpu, mem, 0x2b_119f, cpu.eax.wrapping_add(0x18))?;
    compare(cpu, cpu.eax, u32::MAX);
    let tag = cpu.eax;
    cpu.esi = pop_at(cpu, mem, 0x2b_11a5)?;
    if tag == u32::MAX {
        return ret(cpu, mem, 0x2b_11c8, 0);
    }
    cpu.ecx = read(cpu, mem, 0x2b_11a8, TAGS)?;
    cpu.eax &= 0xffff;
    logic_flags(cpu, cpu.eax);
    cpu.eax = shift4(cpu, cpu.eax, 4);
    let at = cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8);
    cpu.eax = read(cpu, mem, 0x2b_11b6, at)?;
    push_at(cpu, mem, 0x2b_11ba, cpu.edi)?;
    cpu.eax = add(cpu, cpu.eax, 0x2c);
    push_at(cpu, mem, 0x2b_11be, cpu.eax)?;
    set_low(&mut cpu.edi, 0);
    zero(cpu);
    call(cpu, mem, 0x2b_11c2, 0x16_e5e0, 0x2b_11c7)
}

/// Copy a player's 16-byte emblem, team and slot into the widget in EAX, and
/// show it unless an empty slot's widget asks to stay hidden.
pub(super) fn set_emblem(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let slot = cpu.ecx as u16;
    compare16(cpu, slot, u16::MAX);
    push_at(cpu, mem, 0x2b_12ce, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0x2b_12cf, 8)?;
    push_at(cpu, mem, 0x2b_12d3, cpu.edi)?;
    cpu.edi = cpu.eax.wrapping_add(0x74);
    for pc in 0x2b_12d7..0x2b_12db {
        copy_word(cpu, mem, pc)?;
    }
    cpu.edi = pop_at(cpu, mem, 0x2b_12db)?;
    set_word(
        cpu,
        mem,
        0x2b_12dc,
        cpu.eax.wrapping_add(0x84),
        cpu.edx as u16,
    )?;
    set_word(cpu, mem, 0x2b_12e3, cpu.eax.wrapping_add(0x86), slot)?;
    cpu.esi = pop_at(cpu, mem, 0x2b_12ea)?;
    let mut hidden = false;
    if slot == u16::MAX {
        cpu.ecx = read(cpu, mem, 0x2b_12ed, cpu.eax.wrapping_add(0x70))?;
        if test(cpu, cpu.ecx) {
            let flags = byte(cpu, mem, 0x2b_12f4, cpu.ecx)?;
            logic8(cpu, flags & 2);
            hidden = flags & 2 != 0;
        }
    }
    if hidden {
        cpu.ecx = cpu.ecx & !0xff | 1;
    } else {
        cpu.ecx &= !0xff;
        zero(cpu);
    }
    logic8(cpu, hidden.into());
    let shown = u8::from(!hidden);
    cpu.ecx = cpu.ecx & !0xff | u32::from(shown);
    set_byte(cpu, mem, 0x2b_1304, cpu.eax.wrapping_add(0x6e), shown)?;
    ret(cpu, mem, 0x2b_1307, 4)
}
