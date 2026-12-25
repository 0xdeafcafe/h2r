use super::*;

pub(super) fn save_variant(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let local = |cpu: &CpuAbi, at: i32| cpu.ebp.wrapping_add_signed(at);
    match pc {
        0x21_5367 => {
            enter(cpu, mem, pc)?;
            pushes(cpu, mem, &[(0x21_536a, cpu.ecx), (0x21_536b, cpu.ebx)])?;
            push_at(cpu, mem, 0x21_536c, 2)?;
            push_word(cpu, mem, 0x21_536e, local(cpu, 0x14))?;
            call(cpu, mem, 0x21_5371, BLOCK_SAVING, 0x21_5376)
        }
        0x21_5376 => {
            cpu.ebx = cpu.eax;
            test(cpu, cpu.ebx);
            write(cpu, mem, 0x21_537a, local(cpu, -4), cpu.ebx)?;
            if cpu.ebx == 0 {
                return fail_variant(cpu, mem);
            }
            push_at(cpu, mem, 0x21_537f, cpu.esi)?;
            cpu.esi = read(cpu, mem, 0x21_5380, local(cpu, 0x10))?;
            pushes(cpu, mem, &[(0x21_5383, cpu.edi), (0x21_5384, 0x4c)])?;
            cpu.eax = cpu.ebx.wrapping_add(0x114);
            cpu.ecx = pop_at(cpu, mem, 0x21_538c)?;
            cpu.edi = cpu.eax;
            copy(cpu, mem, 0x21_538f)?;
            cpu.ecx = read(cpu, mem, 0x21_5391, local(cpu, 0xc))?;
            push_at(cpu, mem, 0x21_5394, cpu.ebx)?;
            call(cpu, mem, 0x21_5395, 0x21_2f10, 0x21_539a)
        }
        0x21_539a => {
            let saved = cpu.eax as u8;
            logic8(cpu, saved);
            let flag = local(cpu, 0x14);
            let pc = if saved == 0 { 0x21_53b5 } else { 0x21_539e };
            let asynchronous = read(cpu, mem, pc, flag)?;
            compare(cpu, asynchronous, 0);
            if asynchronous != 0 {
                return end_variant(cpu, mem);
            }
            if saved == 0 {
                push_at(cpu, mem, 0x21_53bb, cpu.ebx)?;
                return call(cpu, mem, 0x21_53bc, RELEASE, 0x21_53c1);
            }
            cpu.esi = cpu.ebx;
            cpu.ebx = read(cpu, mem, 0x21_53a6, local(cpu, 8))?;
            push_at(cpu, mem, 0x21_53a9, 0x1300_0714)?;
            call(cpu, mem, 0x21_53ae, START_WORK, 0x21_53b3)
        }
        0x21_53b3 => end_variant(cpu, mem),
        0x21_53c1 => {
            clear(cpu, mem, pc, local(cpu, -4))?;
            end_variant(cpu, mem)
        }
        _ => leave_variant(cpu, mem),
    }
}

fn end_variant(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let work = read(cpu, mem, 0x21_53c5, cpu.ebp.wrapping_sub(4))?;
    compare(cpu, work, 0);
    cpu.edi = pop_at(cpu, mem, 0x21_53c9)?;
    cpu.esi = pop_at(cpu, mem, 0x21_53ca)?;
    if work != 0 {
        return leave_variant(cpu, mem);
    }
    fail_variant(cpu, mem)
}

fn fail_variant(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    push_word(cpu, mem, 0x21_53cd, cpu.ebp.wrapping_add(0xc))?;
    cpu.eax = read(cpu, mem, 0x21_53d0, cpu.ebp.wrapping_add(0x10))?;
    call(cpu, mem, 0x21_53d3, 0x21_2ec0, 0x21_53d8)
}

fn leave_variant(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.ebx = pop_at(cpu, mem, 0x21_53d8)?;
    leave_ret(cpu, mem, 0x21_53d9, 0x10)
}

pub(super) fn save_profile(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let local = |cpu: &CpuAbi, at: i32| cpu.ebp.wrapping_add_signed(at);
    match pc {
        0x21_53dd => {
            enter(cpu, mem, pc)?;
            pushes(cpu, mem, &[(0x21_53e0, cpu.ecx), (0x21_53e1, cpu.ebx)])?;
            push_at(cpu, mem, 0x21_53e2, 1)?;
            push_word(cpu, mem, 0x21_53e4, local(cpu, 0x14))?;
            call(cpu, mem, 0x21_53e7, BLOCK_SAVING, 0x21_53ec)
        }
        0x21_53ec => {
            cpu.ebx = cpu.eax;
            test(cpu, cpu.ebx);
            write(cpu, mem, 0x21_53f0, local(cpu, -4), cpu.ebx)?;
            if cpu.ebx == 0 {
                return fail_profile(cpu, mem);
            }
            cpu.edx = read(cpu, mem, 0x21_53f5, local(cpu, 0xc))?;
            push_at(cpu, mem, 0x21_53f8, cpu.esi)?;
            cpu.esi = read(cpu, mem, 0x21_53f9, local(cpu, 0x10))?;
            push_at(cpu, mem, 0x21_53fc, cpu.edi)?;
            cpu.eax = cpu.ebx.wrapping_add(0x114);
            push_at(cpu, mem, 0x21_5403, 0x78)?;
            cpu.ecx = pop_at(cpu, mem, 0x21_5405)?;
            cpu.edi = cpu.eax;
            copy(cpu, mem, 0x21_5408)?;
            cpu.ecx = cpu.ebx;
            call(cpu, mem, 0x21_540c, 0x1a_0680, 0x21_5411)
        }
        0x21_5411 => {
            let saved = cpu.eax as u8;
            logic8(cpu, saved);
            let pc = if saved == 0 { 0x21_542c } else { 0x21_5415 };
            let asynchronous = read(cpu, mem, pc, local(cpu, 0x14))?;
            compare(cpu, asynchronous, 0);
            if asynchronous != 0 {
                return end_profile(cpu, mem);
            }
            if saved == 0 {
                push_at(cpu, mem, 0x21_5432, cpu.ebx)?;
                return call(cpu, mem, 0x21_5433, RELEASE, 0x21_5438);
            }
            cpu.esi = cpu.ebx;
            cpu.ebx = read(cpu, mem, 0x21_541d, local(cpu, 8))?;
            push_at(cpu, mem, 0x21_5420, 0x1500_0715)?;
            call(cpu, mem, 0x21_5425, START_WORK, 0x21_542a)
        }
        0x21_542a => end_profile(cpu, mem),
        0x21_5438 => {
            clear(cpu, mem, pc, local(cpu, -4))?;
            end_profile(cpu, mem)
        }
        _ => leave_profile(cpu, mem),
    }
}

fn end_profile(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let work = read(cpu, mem, 0x21_543c, cpu.ebp.wrapping_sub(4))?;
    compare(cpu, work, 0);
    cpu.edi = pop_at(cpu, mem, 0x21_5440)?;
    cpu.esi = pop_at(cpu, mem, 0x21_5441)?;
    if work != 0 {
        return leave_profile(cpu, mem);
    }
    fail_profile(cpu, mem)
}

fn fail_profile(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.edx = read(cpu, mem, 0x21_5444, cpu.ebp.wrapping_add(0x10))?;
    cpu.eax = read(cpu, mem, 0x21_5447, cpu.ebp.wrapping_add(0xc))?;
    call(cpu, mem, 0x21_544a, 0x1a_0660, 0x21_544f)
}

fn leave_profile(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.ebx = pop_at(cpu, mem, 0x21_544f)?;
    leave_ret(cpu, mem, 0x21_5450, 0x10)
}
