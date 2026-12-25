use super::*;

pub(super) fn privacy_list(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_51ee => list_base(cpu, mem, pc),
        0x2b_51fb => build_items(cpu, mem, pc, 3, 0x45_ba38),
        0x2b_5219 => {
            push_at(cpu, mem, pc, 4)?;
            cpu.edi = cpu.esi.wrapping_add(0x208);
            cpu.eax = 0;
            zero_flags(cpu);
            push_at(cpu, mem, 0x2b_5223, 0x45_ba90)?;
            for (at, field) in [(0x2b_5228, 8), (0x2b_522b, 4), (0x2b_522e, 0xc)] {
                write(cpu, mem, at, cpu.edi.wrapping_add(field), 0)?;
            }
            push_at(cpu, mem, 0x2b_5231, 3)?;
            cpu.eax = pop_at(cpu, mem, 0x2b_5233)?;
            write(cpu, mem, 0x2b_5234, cpu.edi, 0x45_bdb0)?;
            write(cpu, mem, 0x2b_523a, cpu.edi.wrapping_add(0x10), cpu.esi)?;
            write(cpu, mem, 0x2b_523d, cpu.edi.wrapping_add(0x14), 0x2b_5324)?;
            call(cpu, mem, 0x2b_5244, NEW_DATA, 0x2b_5249)
        }
        0x2b_5249 => {
            write(cpu, mem, pc, cpu.esi.wrapping_add(0x70), cpu.eax)?;
            call(cpu, mem, 0x2b_524c, VALIDATE, 0x2b_5251)
        }
        0x2b_5251 => add_row(cpu, mem, pc),
        0x2b_5259 => {
            cpu.ebx = 0xffff;
            set_row(cpu, mem, pc, 0x2b_5266, None)?;
            call(cpu, mem, 0x2b_526c, 0x6_c7e0, 0x2b_5271)
        }
        0x2b_5271 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                return add_row(cpu, mem, 0x2b_5275);
            }
            add_row(cpu, mem, 0x2b_528c)
        }
        0x2b_527d => {
            set_row(cpu, mem, pc, 0x2b_5285, Some(1))?;
            add_row(cpu, mem, 0x2b_528c)
        }
        0x2b_5294 => {
            set_row(cpu, mem, pc, 0x2b_529c, Some(2))?;
            add_list(cpu, mem, 0x2b_52ab, cpu.edi)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x2b_52b0)?;
            cpu.eax = cpu.esi;
            cpu.ebx = pop_at(cpu, mem, 0x2b_52b3)?;
            ret(cpu, mem, 0x2b_52b4, 4)
        }
    }
}

pub(super) fn privacy_initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_52d5 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = cpu.ecx;
            call(cpu, mem, 0x2b_52d8, INITIALIZE_LIST, 0x2b_52dd)
        }
        0x2b_52dd => call(cpu, mem, pc, 0x2b_5361, 0x2b_52e2),
        _ => {
            cpu.esi = pop_at(cpu, mem, 0x2b_52e2)?;
            ret(cpu, mem, 0x2b_52e3, 0)
        }
    }
}

/// Focuses the row of the session's current privacy.
pub(super) fn privacy_focus(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let ebp = cpu.ebp;
    match pc {
        0x2b_5361 => {
            frame(cpu, mem, pc, 0x10)?;
            push_at(cpu, mem, 0x2b_5367, cpu.ebx)?;
            push_at(cpu, mem, 0x2b_5368, cpu.edi)?;
            call(cpu, mem, 0x2b_5369, 0x19_a161, 0x2b_536e)
        }
        0x2b_536e => {
            for (at, down) in [(0x2b_536e, 4), (0x2b_5372, 8)] {
                let slot = ebp.wrapping_sub(down);
                read(cpu, mem, at, slot)?;
                write(cpu, mem, at, slot, u32::MAX)?;
                logic_flags(cpu, u32::MAX);
            }
            cpu.ebx = cpu.eax;
            cpu.eax = read(cpu, mem, 0x2b_5378, cpu.esi.wrapping_add(0x70))?;
            write(cpu, mem, 0x2b_537b, ebp.wrapping_sub(0xc), cpu.eax)?;
            next_privacy(cpu, mem)
        }
        0x2b_5393 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 == 0 {
                return privacy_done(cpu, mem);
            }
            cpu.eax = read(cpu, mem, 0x2b_5380, ebp.wrapping_sub(0x10))?;
            cpu.eax = word(cpu, mem, 0x2b_5383, cpu.eax.wrapping_add(2))? as i16 as u32;
            sub_flags(cpu, cpu.eax, cpu.ebx, 32);
            if cpu.eax != cpu.ebx {
                return next_privacy(cpu, mem);
            }
            let index = read(cpu, mem, 0x2b_5399, ebp.wrapping_sub(8))?;
            push_at(cpu, mem, 0x2b_5399, index)?;
            cpu.edi = cpu.esi;
            call(cpu, mem, 0x2b_539e, 0x24_c515, 0x2b_53a3)
        }
        _ => privacy_done(cpu, mem),
    }
}

/// From `0x2b538b`: the next list item.
fn next_privacy(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.edi = cpu.ebp.wrapping_sub(0x10);
    call(cpu, mem, 0x2b_538e, 0x2b_2327, 0x2b_5393)
}

/// From `0x2b53a3`.
fn privacy_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.edi = pop_at(cpu, mem, 0x2b_53a3)?;
    cpu.ebx = pop_at(cpu, mem, 0x2b_53a4)?;
    leave_ret(cpu, mem, 0x2b_53a5, 0)
}
