//! The object system's own walks: disposal, activation, reset and garbage.

use super::*;

/// The object types' callback records.
const TYPES: u32 = 0x4674ac;
const SYSTEMS: u32 = 0x4e0330;
const LIGHTS: [u32; 3] = [0x4e0310, 0x4e0318, 0x4e0314];
const MEMORY_VALID: u32 = 0x4de2f0;
const GARBAGE: u32 = 0x4de2ec;
const CLUSTERS: [u32; 6] = [0x4de2e8, 0x4de2e4, 0x4de2d4, 0x4de2dc, 0x4de2d8, 0x4de2e0];
const GAME_GLOBALS: u32 = 0x4e6948;

/// `0x0b68c0`: run the types' and systems' disposal and free the tables.
pub(super) fn dispose(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0b68c0 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.esi = TYPES;
            cpu.edi = 3;
            cpu.ebx = 0;
            logic_flags(cpu, 0);
            dispose_types(cpu, mem)
        }
        0x0b68d8 => {
            next_type(cpu);
            if cpu.edi != 0 {
                dispose_types(cpu, mem)
            } else {
                dispose_systems(cpu, mem)
            }
        }
        0x0b68f1 => {
            if next_system(cpu, mem)? {
                dispose_system(cpu, mem)
            } else {
                dispose_tables(cpu, mem)
            }
        }
        0x0b6949 => free_objects(cpu, mem),
        _ => clear_globals(cpu, mem),
    }
}

fn next_type(cpu: &mut CpuAbi) {
    add_flags(cpu, cpu.esi, 0x38);
    cpu.esi = cpu.esi.wrapping_add(0x38);
    cpu.edi = dec(cpu, cpu.edi);
}

fn dispose_types(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        cpu.eax = mem.u32(cpu.esi)?;
        cmp(cpu, cpu.eax, cpu.ebx);
        if cpu.eax != cpu.ebx {
            return mem.call(cpu, cpu.eax, 0x0b68d8);
        }
        next_type(cpu);
        if cpu.edi == 0 {
            return dispose_systems(cpu, mem);
        }
    }
}

fn next_system(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.esi = mem.u32(cpu.esi.wrapping_add(0xc4))?;
    cmp(cpu, cpu.esi, cpu.ebx);
    Ok(cpu.esi != cpu.ebx)
}

fn dispose_systems(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = mem.u32(SYSTEMS)?;
    cmp(cpu, cpu.esi, cpu.ebx);
    if cpu.esi == cpu.ebx {
        return dispose_tables(cpu, mem);
    }
    dispose_system(cpu, mem)
}

fn dispose_system(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        cpu.eax = mem.u32(cpu.esi.wrapping_add(0x14))?;
        cmp(cpu, cpu.eax, cpu.ebx);
        if cpu.eax != cpu.ebx {
            return mem.call(cpu, cpu.eax, 0x0b68f1);
        }
        if !next_system(cpu, mem)? {
            return dispose_tables(cpu, mem);
        }
    }
}

/// `cmp [global], ebx` and clear it unless equal.
fn clear(cpu: &mut CpuAbi, mem: &mut Guest, global: u32) -> Result<(), GuestFault> {
    let value = mem.u32(global)?;
    cmp(cpu, value, cpu.ebx);
    if value != cpu.ebx {
        mem.set_u32(global, cpu.ebx)?;
    }
    Ok(())
}

/// `rep stosd`, with the direction flag clear as the ABI has it.
fn fill(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(4);
        cpu.ecx -= 1;
    }
    Ok(())
}

fn dispose_tables(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    for global in LIGHTS {
        clear(cpu, mem, global)?;
    }
    let valid = mem.u8(MEMORY_VALID)?;
    sub_flags(cpu, u32::from(valid), cpu.ebx, 8);
    if valid == cpu.ebx as u8 {
        return clear_globals(cpu, mem);
    }
    cpu.edx = mem.u32(GARBAGE)?;
    cpu.esi = mem.u32(cpu.edx.wrapping_add(0x24))?;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    cpu.edi = cpu.edx;
    cpu.ecx = 0x10;
    fill(cpu, mem)?;
    cpu.eax = mem.u32(cpu.esi)?;
    push(cpu, mem, cpu.edx)?;
    cpu.ecx = cpu.esi;
    let free = mem.u32(cpu.eax.wrapping_add(4))?;
    mem.call(cpu, free, 0x0b6949)
}

fn free_objects(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.esi.wrapping_add(0x30))?;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    cmp(cpu, cpu.edx, cpu.ebx);
    cpu.ecx = 0x13;
    cpu.edi = cpu.esi;
    fill(cpu, mem)?;
    if cpu.edx == cpu.ebx {
        return clear_globals(cpu, mem);
    }
    cpu.eax = mem.u32(cpu.edx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.ecx = cpu.edx;
    let free = mem.u32(cpu.eax.wrapping_add(4))?;
    mem.call(cpu, free, 0x0b6969)
}

fn clear_globals(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let [rest @ .., noncollideable] = CLUSTERS;
    let value = mem.u32(noncollideable)?;
    cmp(cpu, value, cpu.ebx);
    mem.set_u32(OBJECTS, cpu.ebx)?;
    mem.set_u32(GARBAGE, cpu.ebx)?;
    if value != cpu.ebx {
        mem.set_u32(noncollideable, cpu.ebx)?;
    }
    for global in rest {
        clear(cpu, mem, global)?;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x0b6d60`, `eax` an object and the active cluster mask on the stack:
/// whether it should be active, in `al`.
pub(super) fn should_be_active(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0b6d60 {
        cpu.ecx = mem.u32(OBJECTS)?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = mem.u32(cpu.esp.wrapping_add(8))?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.eax;
        cpu.eax &= 0xffff;
        cpu.esi = header(cpu.edx, cpu.eax);
        cpu.eax = mem.u32(cpu.esi.wrapping_add(8))?;
        // The answer the callee may give lands in the argument's low byte.
        mem.write(cpu.esp.wrapping_add(0x10), [0])?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(4))? >> 1;
        let always = cpu.eax as u8 & 1;
        test8(cpu, always);
        if always != 0 {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            set_low(&mut cpu.eax, 1);
            cpu.ebp = pop(cpu, mem)?;
            return mem.ret(cpu, 4);
        }
        let kind = mem.u8(cpu.esi.wrapping_add(3))?;
        set_low(&mut cpu.ecx, kind);
        cpu.edx = 1u32.wrapping_shl(cpu.ecx);
        test8(cpu, cpu.edx as u8);
        if (cpu.edx as u8 as i8) < 0 {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebx = cpu.esp.wrapping_add(0x18);
            return mem.call(cpu, 0x108d30, 0x0b6daf);
        }
        return by_cluster(cpu, mem);
    }
    let decided = cpu.eax as u8;
    test8(cpu, decided);
    cpu.ebx = pop(cpu, mem)?;
    if decided != 0 {
        return stored_answer(cpu, mem);
    }
    by_cluster(cpu, mem)
}

fn by_cluster(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let cluster = word(mem, cpu.esi.wrapping_add(4))?;
    sub_flags(cpu, u32::from(cluster), 0xffff, 16);
    if cluster == 0xffff {
        return stored_answer(cpu, mem);
    }
    cpu.eax = word(mem, cpu.esi.wrapping_add(4))? as i16 as u32;
    cpu.ecx = cpu.eax & 0x1f;
    cpu.edx = 1u32.wrapping_shl(cpu.ecx);
    cpu.eax = (cpu.eax as i32 >> 5) as u32;
    cpu.ecx = mem.u32(cpu.ebp.wrapping_add(cpu.eax.wrapping_mul(4)))?;
    cpu.edi = pop(cpu, mem)?;
    logic_flags(cpu, cpu.ecx & cpu.edx);
    cpu.esi = pop(cpu, mem)?;
    let active = cpu.ecx & cpu.edx != 0;
    set_low(&mut cpu.eax, u8::from(active));
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn stored_answer(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let answer = mem.u8(cpu.esp.wrapping_add(0x10))?;
    set_low(&mut cpu.eax, answer);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x0b6df0`: activate or deactivate every object that can change. `ebp`
/// is the slot just visited and `edi` its handle.
pub(super) fn activation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0b6df0 => {
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = mem.u32(OBJECTS)?;
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.ebp = u32::MAX;
            logic_flags(cpu, cpu.ebp);
            next_object(cpu, mem)
        }
        0x0b6e5f => {
            let flags = mem.u8(cpu.esi.wrapping_add(2))?;
            test8(cpu, flags & 1);
            let active = cpu.eax as u8;
            if flags & 1 == 0 {
                test8(cpu, active);
                if active == 0 {
                    return next_object(cpu, mem);
                }
                cpu.eax = cpu.edi & 0xffff;
                logic_flags(cpu, cpu.eax);
                cpu.edx = cpu.eax * 3;
                cpu.eax = mem.u32(OBJECTS)?;
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x44))?;
                cpu.esi = mem.u32(cpu.ecx.wrapping_add(cpu.edx * 4).wrapping_add(8))?;
                return mem.call(cpu, 0x0b7290, 0x0b6ef9);
            }
            test8(cpu, active);
            if active != 0 {
                return next_object(cpu, mem);
            }
            cpu.ecx = mem.u32(OBJECTS)?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            cpu.eax = (cpu.edi & 0xffff) * 3;
            cpu.esi = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
            cpu.eax = mem.u32(GAME_GLOBALS)?;
            let mode = mem.u8(cpu.eax.wrapping_add(0xc))?;
            sub_flags(cpu, u32::from(mode), 4, 8);
            if mode == 4 {
                let entity = mem.u32(cpu.esi.wrapping_add(0xd4))?;
                cmp(cpu, entity, u32::MAX);
                let networked = entity != u32::MAX;
                set_low(&mut cpu.eax, u8::from(networked));
                test8(cpu, u8::from(networked));
                if networked {
                    return next_object(cpu, mem);
                }
            }
            cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
            cpu.ecx = cpu.eax >> 0x11;
            test8(cpu, cpu.ecx as u8 & 1);
            if cpu.ecx & 1 != 0 {
                push(cpu, mem, cpu.edi)?;
                return mem.call(cpu, 0x0b8540, 0x0b6eb0);
            }
            cpu.eax >>= 1;
            test8(cpu, cpu.eax as u8 & 1);
            if cpu.eax & 1 != 0 {
                return next_object(cpu, mem);
            }
            cpu.edx = cpu.edi;
            mem.call(cpu, 0x0b7300, 0x0b6ec6)
        }
        0x0b6ec6 => {
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0xb4))?;
            mem.call(cpu, 0x1c5040, 0x0b6ed1)
        }
        0x0b6ef9 => {
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0xb4))?;
            mem.call(cpu, 0x1c4fc0, 0x0b6f04)
        }
        _ => next_object(cpu, mem),
    }
}

/// Find the next live object that asks to be considered, or return.
fn next_object(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        cpu.eax = cpu.ebp.wrapping_add(1);
        logic_flags(cpu, cpu.eax);
        let mut found = false;
        if cpu.eax as i32 >= 0 {
            cpu.esi = mem.u32(cpu.ebx.wrapping_add(0x38))?;
            cmp(cpu, cpu.eax, cpu.esi);
            if (cpu.eax as i32) < cpu.esi as i32 {
                cpu.edx = mem.u32(cpu.ebx.wrapping_add(0x48))?;
                loop {
                    cpu.ecx = cpu.eax & 0x1f;
                    cpu.edi = 1u32.wrapping_shl(cpu.ecx);
                    cpu.ecx = (cpu.eax as i32 >> 5) as u32;
                    let bits = mem.u32(cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4)))?;
                    logic_flags(cpu, bits & cpu.edi);
                    if bits & cpu.edi != 0 {
                        cmp(cpu, cpu.eax, u32::MAX);
                        found = cpu.eax != u32::MAX;
                        break;
                    }
                    cpu.eax = inc(cpu, cpu.eax);
                    cmp(cpu, cpu.eax, cpu.esi);
                    if cpu.eax as i32 >= cpu.esi as i32 {
                        break;
                    }
                }
            }
        }
        if !found {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            return mem.ret(cpu, 0xc);
        }
        cpu.esi = mem.u32(cpu.ebx.wrapping_add(0x24))?;
        cpu.edi = mem.u32(cpu.ebx.wrapping_add(0x44))?;
        cpu.esi = cpu.esi.wrapping_mul(cpu.eax);
        cpu.esi = cpu.esi.wrapping_add(cpu.edi);
        cpu.edi = (word(mem, cpu.esi)? as i16 as u32) << 0x10;
        cpu.edi |= cpu.eax;
        cpu.ebp = cpu.eax;
        let flags = mem.u8(cpu.esi.wrapping_add(2))?;
        test8(cpu, flags & 0x40);
        if flags & 0x40 != 0 {
            cpu.edx = mem.u32(cpu.esp.wrapping_add(0x18))?;
            push(cpu, mem, cpu.edx)?;
            cpu.eax = cpu.edi;
            return mem.call(cpu, 0x0b6d60, 0x0b6e5f);
        }
    }
}

/// `0x0b73b0`, `eax` an object: put it back to its placed state.
pub(super) fn reset(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0b73b0 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            cpu.eax = mem.u32(0x4687a4)?;
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, 0x0b77d0, 0x0b73bf)
        }
        0x0b73bf => {
            push(cpu, mem, cpu.esi)?;
            set_low(&mut cpu.edx, 0);
            logic_flags(cpu, 0);
            mem.call(cpu, 0x0b9b90, 0x0b73c7)
        }
        0x0b73c7 => {
            cpu.ecx = mem.u32(OBJECTS)?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            cpu.eax = cpu.esi & 0xffff;
            cpu.eax = mem.u32(header(cpu.edx, cpu.eax).wrapping_add(8))?;
            let flags = mem.u8(cpu.eax.wrapping_add(0xc0))?;
            let held = (flags >> 6) & 1;
            set_low(&mut cpu.ebx, held);
            test8(cpu, held);
            if held != 0 {
                return mem.call(cpu, 0x146bf0, 0x0b73f1);
            }
            reset_physics(cpu, mem)
        }
        0x0b73f1 => reset_physics(cpu, mem),
        0x0b73f8 => {
            test8(cpu, cpu.ebx as u8);
            if cpu.ebx as u8 != 0 {
                return mem.call(cpu, 0x278f00, 0x0b7401);
            }
            reset_links(cpu, mem)
        }
        0x0b7401 => mem.call(cpu, 0x146bf0, 0x0b7406),
        0x0b7406 => reset_links(cpu, mem),
        0x0b740d => mem.call(cpu, 0x146bf0, 0x0b7412),
        0x0b7412 => {
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, 0x1c35f0, 0x0b7418)
        }
        0x0b7418 => mem.call(cpu, 0x278f00, 0x0b741d),
        _ => {
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            Ok(TransferAbi::jump(0x146bf0))
        }
    }
}

fn reset_physics(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.esi;
    mem.call(cpu, 0x1c37f0, 0x0b73f8)
}

fn reset_links(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebx = cpu.esi;
    mem.call(cpu, 0x1091b0, 0x0b740d)
}

/// `0x0bf2c0`, a stored callback: release the last object of the garbage
/// list if it has expired, or the mode asks. Six arguments.
pub(super) fn garbage_release(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0bf2c0 => {
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.esp.wrapping_add(0x10))?;
            cpu.eax = mem.u32(cpu.edi)?;
            cpu.ebp = 0;
            logic_flags(cpu, cpu.eax);
            if cpu.eax as i32 <= 0 {
                return garbage_done(cpu, mem);
            }
            cpu.ecx = mem.u32(OBJECTS)?;
            cpu.eax = dec(cpu, cpu.eax);
            mem.set_u32(cpu.edi, cpu.eax)?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(
                cpu.edi
                    .wrapping_add(cpu.eax.wrapping_mul(4))
                    .wrapping_add(4),
            )?;
            cpu.eax = (cpu.esi & 0xffff) * 3;
            cpu.ecx = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
            cpu.eax = cpu.edx.wrapping_add(cpu.eax * 4);
            cpu.edx = mem.u32(GAME_TIME)?;
            cpu.edx = mem.u32(cpu.edx.wrapping_add(8))?;
            let expiry = mem.u32(cpu.ecx.wrapping_add(0x20))?;
            cmp(cpu, cpu.edx, expiry);
            set_low(&mut cpu.ebx, u8::from(cpu.edx as i32 >= expiry as i32));
            cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x14))?;
            cmp(cpu, cpu.ecx, 2);
            let mut ask = true;
            if cpu.ecx == 2 {
                let flags = mem.u8(cpu.eax.wrapping_add(2))?;
                test8(cpu, flags & 1);
                if flags & 1 == 0 {
                    set_low(&mut cpu.ebx, 0);
                    logic_flags(cpu, 0);
                }
            } else {
                logic_flags(cpu, cpu.ecx);
                ask = cpu.ecx != 0;
            }
            if ask {
                cpu.eax = cpu.esi;
                return mem.call(cpu, 0x0bba80, 0x0bf321);
            }
            release_expired(cpu, mem)
        }
        0x0bf321 => {
            let kept = cpu.eax as u8;
            test8(cpu, kept);
            if kept != 0 {
                return garbage_next(cpu, mem);
            }
            release_expired(cpu, mem)
        }
        0x0bf334 => {
            push(cpu, mem, 1)?;
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, 0x0b83b0, 0x0bf33c)
        }
        0x0bf33c => {
            push(cpu, mem, 1)?;
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, 0x0b8460, 0x0bf344)
        }
        _ => {
            cpu.ebp = 1;
            garbage_next(cpu, mem)
        }
    }
}

/// Delete the object if `bl` says it has expired.
fn release_expired(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    test8(cpu, cpu.ebx as u8);
    if cpu.ebx as u8 == 0 {
        return garbage_next(cpu, mem);
    }
    push(cpu, mem, u32::MAX)?;
    push(cpu, mem, 0)?;
    cpu.eax = cpu.esi;
    mem.call(cpu, 0x0bb950, 0x0bf334)
}

fn garbage_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    garbage_done(cpu, mem)
}

fn garbage_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.edi)?;
    cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x18))?;
    logic_flags(cpu, cpu.eax);
    let more = cpu.eax as i32 > 0;
    set_low(&mut cpu.eax, u8::from(more));
    mem.write(cpu.ecx, [u8::from(more)])?;
    cpu.edi = pop(cpu, mem)?;
    cpu.eax = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0x18)
}

/// `0x0bf360`, a stored callback: compact the garbage list's memory.
pub(super) fn garbage_compact(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0bf360 {
        push(cpu, mem, cpu.edi)?;
        cpu.edi = mem.u32(GARBAGE)?;
        return mem.call(cpu, 0x18e470, 0x0bf36c);
    }
    cpu.eax = 0;
    logic_flags(cpu, 0);
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0x18)
}
