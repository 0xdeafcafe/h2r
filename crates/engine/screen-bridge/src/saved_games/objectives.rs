use super::*;

pub(super) fn new_objectives(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == 0x22_c033 {
        push_at(cpu, mem, pc, 0x14)?;
        cpu.eax = pop_at(cpu, mem, 0x22_c035)?;
        return call(cpu, mem, 0x22_c036, 0x12_3d40, 0x22_c03b);
    }
    write(cpu, mem, pc, OBJECTIVES, cpu.eax)?;
    ret(cpu, mem, 0x22_c040, 0)
}

/// `xor reg, reg` for a negative index, else the index if at most four.
/// `None` when out of range.
fn objective(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, index: u32) -> Result<u32, GuestFault> {
    logic_flags(cpu, index);
    if (index as i32) < 0 {
        return Ok(zero(cpu));
    }
    push_at(cpu, mem, pc, 4)?;
    let four = pop_at(cpu, mem, pc + 2)?;
    compare(cpu, four, index);
    Ok(if (index as i32) > 4 { four } else { index })
}

pub(super) fn show_objectives(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = objective(cpu, mem, 0x22_c049, cpu.edx)?;
    // The range exit leaves four in EAX and the flags of its compare.
    if (cpu.edx as i32) <= 4 {
        compare(cpu, cpu.eax, cpu.edx);
        if cpu.eax == cpu.edx {
            cpu.ecx = zero(cpu);
            logic_flags(cpu, cpu.edx);
            if (cpu.edx as i32) >= 0 {
                loop {
                    cpu.eax = read(cpu, mem, 0x22_c05c, OBJECTIVES)?;
                    cpu.eax = cpu.eax.wrapping_add(cpu.ecx.wrapping_mul(4));
                    let state = read(cpu, mem, 0x22_c064, cpu.eax)?;
                    compare(cpu, state, 0);
                    if state == 0 {
                        write(cpu, mem, 0x22_c069, cpu.eax, 1)?;
                    }
                    cpu.ecx = inc(cpu, cpu.ecx);
                    compare(cpu, cpu.ecx, cpu.edx);
                    if cpu.ecx as i32 > cpu.edx as i32 {
                        break;
                    }
                }
            }
        }
    }
    ret(cpu, mem, 0x22_c074, 0)
}

pub(super) fn objective_state(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = zero(cpu);
    cpu.edx = objective(cpu, mem, 0x22_c07f, cpu.ecx)?;
    if (cpu.ecx as i32) <= 4 {
        compare(cpu, cpu.edx, cpu.ecx);
        if cpu.edx == cpu.ecx {
            cpu.eax = read(cpu, mem, 0x22_c08c, OBJECTIVES)?;
            let at = cpu.eax.wrapping_add(cpu.ecx.wrapping_mul(4));
            cpu.eax = read(cpu, mem, 0x22_c091, at)?;
        }
    }
    ret(cpu, mem, 0x22_c094, 0)
}
