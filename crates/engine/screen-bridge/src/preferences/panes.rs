use super::*;

pub(super) fn pane_construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == 0x2b_727d {
        write(cpu, mem, pc, cpu.edi, 0x45_bc60)?;
        cpu.eax = cpu.edi;
        cpu.edi = pop_at(cpu, mem, 0x2b_7285)?;
        return ret(cpu, mem, 0x2b_7286, 8);
    }
    push_at(cpu, mem, pc, cpu.edi)?;
    push_at(cpu, mem, 0x2b_726a, 0)?;
    push_stack(cpu, mem, 0x2b_726c, 0x10)?;
    cpu.edi = cpu.eax;
    push_stack(cpu, mem, 0x2b_7272, 0x10)?;
    push_at(cpu, mem, 0x2b_7276, 5)?;
    call(cpu, mem, 0x2b_7278, 0x22_f5ca, 0x2b_727d)
}

/// Initializes the pane, closes what is under it and marks its widgets.
pub(super) fn pane_initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let ebp = cpu.ebp;
    match pc {
        0x2b_7289 => {
            frame(cpu, mem, pc, 0x6c)?;
            push_at(cpu, mem, 0x2b_728f, cpu.ebx)?;
            push_at(cpu, mem, 0x2b_7290, cpu.esi)?;
            cpu.ebx = cpu.ecx;
            cpu.esi = read(cpu, mem, 0x2b_7293, cpu.ebx.wrapping_add(0x70))?;
            push_at(cpu, mem, 0x2b_7296, cpu.edi)?;
            call(cpu, mem, 0x2b_7297, 0x14_80ff, 0x2b_729c)
        }
        0x2b_729c => {
            write(cpu, mem, pc, ebp.wrapping_sub(4), cpu.eax)?;
            cpu.eax = 0;
            zero_flags(cpu);
            push_at(cpu, mem, 0x2b_72a1, 0x14)?;
            for (at, down) in [
                (0x2b_72a3, 0x6c),
                (0x2b_72a6, 0x64),
                (0x2b_72a9, 0x60),
                (0x2b_72ac, 0x5c),
                (0x2b_72af, 0x58),
            ] {
                write(cpu, mem, at, ebp.wrapping_sub(down), 0)?;
            }
            cpu.ecx = pop_at(cpu, mem, 0x2b_72b2)?;
            write(cpu, mem, 0x2b_72b3, ebp.wrapping_sub(0x68), 1)?;
            cpu.edi = ebp.wrapping_sub(0x54);
            fill(cpu, mem, 0x2b_72bd)?;
            cpu.eax = ebp.wrapping_sub(0x6c);
            cpu.ecx = cpu.ebx;
            call(cpu, mem, 0x2b_72c4, 0x22_f8df, 0x2b_72c9)
        }
        0x2b_72c9 => {
            cpu.ecx = cpu.ebx;
            call(cpu, mem, 0x2b_72cb, 0x22_e315, 0x2b_72d0)
        }
        0x2b_72d0 => {
            push_at(cpu, mem, pc, 4)?;
            cpu.ecx = cpu.ebx;
            call(cpu, mem, 0x2b_72d4, CLOSE, 0x2b_72d9)
        }
        0x2b_72d9 => {
            push_at(cpu, mem, pc, cpu.ebx)?;
            call(cpu, mem, 0x2b_72da, 0x2b_730e, 0x2b_72df)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x2b_72df)?;
            cpu.esi = pop_at(cpu, mem, 0x2b_72e0)?;
            cpu.ebx = pop_at(cpu, mem, 0x2b_72e1)?;
            leave_ret(cpu, mem, 0x2b_72e2, 4)
        }
    }
}

pub(super) fn pane_load(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_72e6 => {
            push_at(cpu, mem, pc, 0x610)?;
            call(cpu, mem, 0x2b_72eb, ALLOCATE, 0x2b_72f0)
        }
        0x2b_72f0 => {
            logic_flags(cpu, cpu.eax);
            if cpu.eax != 0 {
                cpu.ecx = stack(cpu, mem, 0x2b_72f4, 4)?;
                for (at, field) in [(0x2b_72f8, 8), (0x2b_72fb, 4)] {
                    let value = read(cpu, mem, at, cpu.ecx.wrapping_add(field))?;
                    push_at(cpu, mem, at, value)?;
                }
                return call(cpu, mem, 0x2b_72fe, 0x2b_7269, 0x2b_7303);
            }
            cpu.eax = 0;
            zero_flags(cpu);
            pane_shown(cpu, mem)
        }
        _ => pane_shown(cpu, mem),
    }
}

/// From `0x2b7307`.
fn pane_shown(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    set_byte(cpu, mem, 0x2b_7307, cpu.eax.wrapping_add(0x6c), 1)?;
    ret(cpu, mem, 0x2b_730b, 4)
}

/// Sets bit 3 of the flags of a widget and everything below it.
pub(super) fn pane_mark(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == 0x2b_730e {
        cpu.eax = stack(cpu, mem, pc, 4)?;
        let at = cpu.eax.wrapping_add(0x42);
        let flags = byte(cpu, mem, 0x2b_7312, at)? | 8;
        set_byte(cpu, mem, 0x2b_7312, at, flags)?;
        logic8(cpu, flags);
        push_at(cpu, mem, 0x2b_7316, cpu.esi)?;
        cpu.esi = read(cpu, mem, 0x2b_7317, cpu.eax.wrapping_add(0x14))?;
    } else {
        cpu.esi = read(cpu, mem, 0x2b_7322, cpu.esi.wrapping_add(0x18))?;
    }
    logic_flags(cpu, cpu.esi);
    if cpu.esi != 0 {
        push_at(cpu, mem, 0x2b_731c, cpu.esi)?;
        return call(cpu, mem, 0x2b_731d, 0x2b_730e, 0x2b_7322);
    }
    cpu.esi = pop_at(cpu, mem, 0x2b_7329)?;
    ret(cpu, mem, 0x2b_732a, 4)
}

/// Opens the browser screen and closes the settings.
pub(super) fn squad_browse(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_ba8c => {
            cpu.eax = read(cpu, mem, pc, cpu.eax)?;
            cpu.ecx = read(cpu, mem, 0x2b_ba8e, cpu.eax.wrapping_add(4))?;
            push_at(cpu, mem, 0x2b_ba91, 1)?;
            call(cpu, mem, 0x2b_ba93, 0x2b_bf06, 0x2b_ba98)
        }
        0x2b_ba98 => {
            cpu.edx = stack(cpu, mem, pc, 4)?;
            push_at(cpu, mem, 0x2b_ba9c, 3)?;
            call(cpu, mem, 0x2b_ba9e, PARENT, 0x2b_baa3)
        }
        0x2b_baa3 => {
            cpu.ecx = cpu.eax;
            call(cpu, mem, 0x2b_baa5, CLOSE, 0x2b_baaa)
        }
        _ => ret(cpu, mem, 0x2b_baaa, 4),
    }
}

/// Focuses the saved row, `push word [global]` style, after the base.
pub(super) fn focus_saved(
    entry: u32,
    global: u32,
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Out {
    match pc - entry {
        0 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = cpu.ecx;
            call(cpu, mem, entry + 3, INITIALIZE_LIST, entry + 8)
        }
        8 => {
            cpu.eax = 0;
            zero_flags(cpu);
            cpu.eax = word(cpu, mem, entry + 0xa, global)?.into();
            push_at(cpu, mem, entry + 0x10, cpu.eax)?;
            cpu.eax = cpu.esi;
            call(cpu, mem, entry + 0x13, FOCUS_ITEM, entry + 0x18)
        }
        _ => {
            cpu.esi = pop_at(cpu, mem, entry + 0x18)?;
            ret(cpu, mem, entry + 0x19, 0)
        }
    }
}
