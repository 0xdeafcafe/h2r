use super::*;

// ---- text ----

/// Look up string `[ebp + 8]` for the widget in EDI and hand it to the
/// widget's text interface.
pub(super) fn set_text(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let buffer = cpu.ebp.wrapping_sub(0x200);
    match pc {
        0x25_3b1a => {
            frame(cpu, mem, pc, 0x200)?;
            let id = read(cpu, mem, 0x25_3b23, cpu.ebp.wrapping_add(8))?;
            compare(cpu, id, u32::MAX);
            if id == u32::MAX {
                return leave_ret(cpu, mem, 0x25_3b61, 4);
            }
            cpu.edx = cpu.edi;
            call(cpu, mem, 0x25_3b2b, 0x22_eeee, 0x25_3b30)
        }
        0x25_3b30 => {
            if !test(cpu, cpu.eax) {
                return leave_ret(cpu, mem, 0x25_3b61, 4);
            }
            cpu.ecx = read(cpu, mem, 0x25_3b34, cpu.ebp.wrapping_add(8))?;
            word(cpu, mem, 0x25_3b37, buffer)?;
            set_word(cpu, mem, 0x25_3b37, buffer, 0)?;
            zero(cpu);
            push_at(cpu, mem, 0x25_3b3f, cpu.esi)?;
            cpu.esi = buffer;
            call(cpu, mem, 0x25_3b46, 0x23_0134, 0x25_3b4b)
        }
        0x25_3b4b => {
            cpu.eax = read(cpu, mem, pc, cpu.edi)?;
            cpu.ecx = cpu.edi;
            let method = read(cpu, mem, 0x25_3b4f, cpu.eax.wrapping_add(0x3c))?;
            call(cpu, mem, 0x25_3b4f, method, 0x25_3b52)
        }
        0x25_3b52 => {
            cpu.edx = read(cpu, mem, pc, cpu.eax)?;
            cpu.ecx = buffer;
            push_at(cpu, mem, 0x25_3b5a, cpu.ecx)?;
            cpu.ecx = cpu.eax;
            let method = read(cpu, mem, 0x25_3b5d, cpu.edx.wrapping_add(4))?;
            call(cpu, mem, 0x25_3b5d, method, 0x25_3b60)
        }
        _ => {
            cpu.esi = pop_at(cpu, mem, pc)?;
            leave_ret(cpu, mem, 0x25_3b61, 4)
        }
    }
}
