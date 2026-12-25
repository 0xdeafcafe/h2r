use super::*;

// ---- loaders, constructors, initializers ----

/// The loaders' one shape: allocate, construct, show.
fn loader(entry: u32, size: u32, ctor: u32, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc - entry {
        0 => {
            pushes(cpu, mem, entry, &[cpu.ebx, cpu.edi, size])?;
            return go(cpu, mem, ALLOCATE, entry + 0xc);
        }
        0xc => {
            let made = test(cpu, cpu.eax);
            cpu.ebx = stack(cpu, mem, entry + 0xe, 0xc)?;
            if made {
                cpu.ecx = zero(cpu);
                let user = word(cpu, mem, entry + 0x16, cpu.ebx.wrapping_add(2))?;
                low16(&mut cpu.ecx, user);
                push_at(cpu, mem, entry + 0x1a, cpu.ecx)?;
                for (at, field) in [(0x1b, 8), (0x1e, 4)] {
                    let value = read(cpu, mem, entry + at, cpu.ebx.wrapping_add(field))?;
                    push_at(cpu, mem, entry + at, value)?;
                }
                return go(cpu, mem, ctor, entry + 0x26);
            }
            cpu.edi = zero(cpu);
        }
        0x26 => cpu.edi = cpu.eax,
        _ => {
            cpu.eax = cpu.edi;
            cpu.edi = pop_at(cpu, mem, entry + 0x37)?;
            cpu.ebx = pop_at(cpu, mem, entry + 0x38)?;
            return ret(cpu, mem, entry + 0x39, 4);
        }
    }
    set_byte(cpu, mem, entry + 0x2c, cpu.edi.wrapping_add(0x6c), 1)?;
    go(cpu, mem, SHOW_SCREEN, entry + 0x35)
}

pub(super) fn load_join_progress(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loader(0x24_f8c6, 0x610, 0x24_f902, pc, cpu, mem)
}

pub(super) fn load_delegate(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loader(0x2b_8536, 0x8b4, 0x2b_8572, pc, cpu, mem)
}

/// The screen constructors' opening: EDI the screen, the loader's three
/// arguments again and the screen id.
fn base_screen(entry: u32, id: u32, resume: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push_at(cpu, mem, entry, cpu.edi)?;
    for at in 0..3 {
        let argument = stack(cpu, mem, entry + 1 + at * 4, 0x10)?;
        push_at(cpu, mem, entry + 1 + at * 4, argument)?;
        if at == 0 {
            cpu.edi = cpu.eax;
        }
    }
    push_at(cpu, mem, resume - 10, id)?;
    go(cpu, mem, SCREEN_CTOR, resume)
}

pub(super) fn join_progress_screen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x24_f902 {
        return base_screen(pc, 0xcc, 0x24_f91b, cpu, mem);
    }
    write(cpu, mem, pc, cpu.edi, 0x45_a250)?;
    cpu.eax = cpu.edi;
    cpu.edi = pop_at(cpu, mem, 0x24_f923)?;
    ret(cpu, mem, 0x24_f924, 0xc)
}

pub(super) fn delegate_screen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2b_8572 => base_screen(pc, 0xb1, 0x2b_858b, cpu, mem),
        0x2b_858b => {
            let owner = stack(cpu, mem, pc, 0x10)?;
            push_at(cpu, mem, pc, owner)?;
            cpu.eax = cpu.edi.wrapping_add(0x610);
            write(cpu, mem, 0x2b_8595, cpu.edi, 0x45_c0e0)?;
            go(cpu, mem, 0x2b_8323, 0x2b_85a0)
        }
        _ => {
            cpu.eax = cpu.edi;
            cpu.edi = pop_at(cpu, mem, 0x2b_85a2)?;
            ret(cpu, mem, 0x2b_85a3, 0xc)
        }
    }
}

/// The initializers' opening: saves, a frame and the local user.
fn begin_item(cpu: &mut CpuAbi, mem: &mut Guest, entry: u32, resume: u32) -> Step {
    enter(cpu, mem, entry, 0x6c)?;
    pushes(cpu, mem, entry + 6, &[cpu.ebx, cpu.esi])?;
    cpu.ebx = cpu.ecx;
    cpu.esi = read(cpu, mem, entry + 0xa, cpu.ebx.wrapping_add(0x70))?;
    push_at(cpu, mem, entry + 0xd, cpu.edi)?;
    go(cpu, mem, 0x14_80ff, resume)
}

/// Clears the screen's item description and adds it. `list` is the offset of
/// the list the item shows, stored at `[ebp-5Ch]`.
fn add_item(cpu: &mut CpuAbi, mem: &mut Guest, at: u32, list: u32, resume: u32) -> Step {
    write(cpu, mem, at, frame(cpu, -4), cpu.eax)?;
    cpu.eax = zero(cpu);
    cpu.ecx = cpu.ebx.wrapping_add(list);
    write(cpu, mem, at, frame(cpu, -0x5c), cpu.ecx)?;
    push_at(cpu, mem, at, 0x14)?;
    for offset in [-0x6c, -0x64, -0x60, -0x58] {
        write(cpu, mem, at, frame(cpu, offset), 0)?;
    }
    cpu.ecx = pop_at(cpu, mem, at)?;
    write(cpu, mem, at, frame(cpu, -0x68), 1)?;
    cpu.edi = frame(cpu, -0x54);
    fill(cpu, mem, at)?;
    cpu.eax = frame(cpu, -0x6c);
    cpu.ecx = cpu.ebx;
    go(cpu, mem, 0x22_f8df, resume)
}

fn end_item(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Step {
    cpu.edi = pop_at(cpu, mem, at)?;
    cpu.esi = pop_at(cpu, mem, at + 1)?;
    cpu.ebx = pop_at(cpu, mem, at + 2)?;
    leave_ret(cpu, mem, at + 3, 4)
}

pub(super) fn initialize_delegate(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2b_85d9 => begin_item(cpu, mem, pc, 0x2b_85ec),
        0x2b_85ec => add_item(cpu, mem, pc, 0x610, 0x2b_861f),
        0x2b_861f => {
            cpu.ecx = cpu.ebx;
            go(cpu, mem, INITIALIZE, 0x2b_8626)
        }
        _ => end_item(cpu, mem, 0x2b_8626),
    }
}
