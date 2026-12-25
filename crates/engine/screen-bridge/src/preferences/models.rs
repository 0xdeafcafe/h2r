use super::*;

pub(super) fn model_list(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2c_b3e0 => list_base(cpu, mem, pc),
        0x2c_b3ed => build_items(cpu, mem, pc, 2, 0x45_d8c8),
        0x2c_b40b => {
            push_at(cpu, mem, pc, 4)?;
            cpu.edi = cpu.esi.wrapping_add(0x188);
            push_at(cpu, mem, 0x2c_b413, 0x45_d920)?;
            cpu.ebx = 0;
            zero_flags(cpu);
            for (at, field) in [(0x2c_b41a, 8), (0x2c_b41d, 4), (0x2c_b420, 0xc)] {
                write(cpu, mem, at, cpu.edi.wrapping_add(field), 0)?;
            }
            push_at(cpu, mem, 0x2c_b423, 2)?;
            cpu.eax = pop_at(cpu, mem, 0x2c_b425)?;
            write(cpu, mem, 0x2c_b426, cpu.edi, 0x45_bdb0)?;
            write(cpu, mem, 0x2c_b42c, cpu.edi.wrapping_add(0x10), cpu.esi)?;
            write(cpu, mem, 0x2c_b42f, cpu.edi.wrapping_add(0x14), 0x2c_b4a2)?;
            call(cpu, mem, 0x2c_b436, NEW_DATA, 0x2c_b43b)
        }
        0x2c_b43b => {
            write(cpu, mem, pc, cpu.esi.wrapping_add(0x70), cpu.eax)?;
            call(cpu, mem, 0x2c_b43e, VALIDATE, 0x2c_b443)
        }
        0x2c_b443 | 0x2c_b453 => {
            cpu.eax = read(cpu, mem, pc, cpu.esi.wrapping_add(0x70))?;
            let first = pc == 0x2c_b443;
            if !first {
                inc_flags(cpu, cpu.ebx);
                cpu.ebx = cpu.ebx.wrapping_add(1);
            }
            let compare = if first { 0x2c_b446 } else { 0x2c_b457 };
            let count = read(cpu, mem, compare, cpu.eax.wrapping_add(0x20))?;
            let more = if first {
                sub_flags(cpu, count, cpu.ebx, 32);
                count as i32 > cpu.ebx as i32
            } else {
                sub_flags(cpu, cpu.ebx, count, 32);
                (cpu.ebx as i32) < count as i32
            };
            if more {
                return add_row(cpu, mem, 0x2c_b44b);
            }
            add_list(cpu, mem, 0x2c_b464, cpu.edi)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x2c_b469)?;
            cpu.eax = cpu.esi;
            cpu.ebx = pop_at(cpu, mem, 0x2c_b46c)?;
            ret(cpu, mem, 0x2c_b46d, 4)
        }
    }
}

pub(super) fn model_label(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2c_b470 => item_label(cpu, mem, pc, 0x2c_b483),
        0x2c_b483 => {
            cpu.edi = cpu.eax;
            logic_flags(cpu, cpu.edi);
            if cpu.edi == 0 {
                return label_done(cpu, mem, 0x2c_b49d);
            }
            cpu.ecx = read(cpu, mem, 0x2c_b489, cpu.esi.wrapping_add(0x70))?;
            cpu.ecx &= 0xffff;
            logic_flags(cpu, cpu.ecx);
            call(cpu, mem, 0x2c_b492, 0x23_65e0, 0x2c_b497)
        }
        0x2c_b497 => {
            push_at(cpu, mem, pc, cpu.eax)?;
            call(cpu, mem, 0x2c_b498, SET_LABEL, 0x2c_b49d)
        }
        _ => label_done(cpu, mem, 0x2c_b49d),
    }
}

/// Stores the chosen model, or keeps it when the check refuses, and goes back.
pub(super) fn model_select(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2c_b4a2 => {
            cpu.eax = stack(cpu, mem, pc, 8)?;
            let value = byte(cpu, mem, 0x2c_b4a6, cpu.eax)?;
            set_al(cpu, value);
            push_at(cpu, mem, 0x2c_b4a8, cpu.esi)?;
            set_byte(cpu, mem, 0x2c_b4a9, MODEL_PICK, value)?;
            push_at(cpu, mem, 0x2c_b4ae, cpu.edi)?;
            cpu.eax = MODEL_PICK;
            cpu.esi = cpu.ecx;
            call(cpu, mem, 0x2c_b4b6, 0x15_3850, 0x2c_b4bb)
        }
        0x2c_b4bb => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 == 0 {
                set_byte(cpu, mem, 0x2c_b4bf, MODEL_PICK, cpu.eax as u8)?;
            }
            return_to_previous(0x2c_b4c4, 0x2c_b4c4, cpu, mem)
        }
        _ => return_to_previous(0x2c_b4c4, pc, cpu, mem),
    }
}

pub(super) fn model_update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == 0x2c_b4e2 {
        push_at(cpu, mem, pc, cpu.esi)?;
        zero_flags(cpu);
        cpu.esi = cpu.ecx;
        let flags = byte(cpu, mem, 0x2c_b4e7, cpu.esi.wrapping_add(0x42))?;
        cpu.eax = u32::from(flags >> 1);
        logic8(cpu, cpu.eax as u8 & 1);
        if cpu.eax & 1 == 0 {
            cpu.eax = cpu.esi.wrapping_add(0x7f8);
            return call(cpu, mem, 0x2c_b4f6, FOCUSED_ITEM, 0x2c_b4fb);
        }
    } else {
        set_byte(cpu, mem, pc, MODEL_PICK, cpu.eax as u8)?;
    }
    cpu.ecx = cpu.esi;
    cpu.esi = pop_at(cpu, mem, 0x2c_b502)?;
    jump(cpu, 0x2c_b503, POST_UPDATE)
}
