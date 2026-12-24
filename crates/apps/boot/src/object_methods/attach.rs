//! What hangs off an object: its simulation entity, predicted definitions,
//! child objects, attachments and region states.

use super::*;

const PREDICT: u32 = 0x16e5e0;

/// `0x0bb780`, `eax` an object and its entity on the stack.
pub(super) fn simulation_entity(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0bb780 {
        cpu.ecx = mem.u32(OBJECTS)?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
        cpu.ecx = mem.u32(cpu.esp.wrapping_add(4))?;
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = cpu.eax;
        cpu.eax &= 0xffff;
        logic_flags(cpu, cpu.eax);
        cpu.eax = mem.u32(header(cpu.edx, cpu.eax).wrapping_add(8))?;
        mem.set_u32(cpu.eax.wrapping_add(0xd4), cpu.ecx)?;
        return mem.call(cpu, 0x108e10, 0x0bb7a7);
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn clear_entity(mem: &mut Guest, object: u32, none: u32) -> Result<(), GuestFault> {
    mem.set_u32(object.wrapping_add(0xd4), none)?;
    mem.write(object.wrapping_add(0xd8), [0])
}

/// `0x0bb7b0`, `eax` an object.
pub(super) fn detach_simulation_entity(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0bb7b0 {
        cpu.ecx = mem.u32(OBJECTS)?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = cpu.eax;
        cpu.eax &= 0xffff;
        logic_flags(cpu, cpu.eax);
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(header(cpu.edx, cpu.eax).wrapping_add(8))?;
        return mem.call(cpu, 0x108e80, 0x0bb7ce);
    }
    clear_entity(mem, cpu.esi, u32::MAX)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x0bb7f0`: detach every object from the simulation.
pub(super) fn detach_all_from_simulation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0bb7f0 => {
            cpu.esp = cpu.esp.wrapping_sub(0x14);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.edi)?;
            cpu.eax = cpu.esp.wrapping_add(0xc);
            cpu.edi = u32::MAX;
            cpu.ebx = 0;
            logic_flags(cpu, 0);
            push(cpu, mem, cpu.eax)?;
            // The signature word sits past the iterator's twelve bytes.
            let at = cpu.eax;
            mem.set_u32(cpu.esp.wrapping_add(0x1c), 0x8686_8686)?;
            mem.set_u32(at, cpu.edi)?;
            mem.write(at.wrapping_add(4), [0])?;
            mem.write(at.wrapping_add(6), [0; 2])?;
            mem.set_u32(at.wrapping_add(8), cpu.edi)?;
            mem.call(cpu, ITERATOR_NEXT, 0x0bb81d)
        }
        0x0bb81d => {
            cmp(cpu, cpu.eax, cpu.ebx);
            mem.set_u32(cpu.esp.wrapping_add(8), cpu.eax)?;
            if cpu.eax == cpu.ebx {
                return detach_done(cpu, mem);
            }
            push(cpu, mem, cpu.esi)?;
            detach_one(cpu, mem)
        }
        0x0bb84e => {
            clear_entity(mem, cpu.esi, cpu.edi)?;
            next_to_detach(cpu, mem)
        }
        _ => {
            logic_flags(cpu, cpu.eax);
            mem.set_u32(cpu.esp.wrapping_add(0xc), cpu.eax)?;
            if cpu.eax != 0 {
                return detach_one(cpu, mem);
            }
            cpu.esi = pop(cpu, mem)?;
            detach_done(cpu, mem)
        }
    }
}

fn detach_one(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let entity = mem.u32(cpu.eax.wrapping_add(0xd4))?;
    cmp(cpu, entity, cpu.edi);
    if entity == cpu.edi {
        return next_to_detach(cpu, mem);
    }
    cpu.ebx = mem.u32(cpu.esp.wrapping_add(0x18))?;
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.eax = cpu.ebx & 0xffff;
    cpu.ecx = cpu.eax * 3;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0x44))?;
    logic_flags(cpu, cpu.ebx & 0xffff);
    cpu.esi = mem.u32(cpu.eax.wrapping_add(cpu.ecx * 4).wrapping_add(8))?;
    mem.call(cpu, 0x108e80, 0x0bb84e)
}

fn next_to_detach(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = cpu.esp.wrapping_add(0x10);
    push(cpu, mem, cpu.ecx)?;
    mem.call(cpu, ITERATOR_NEXT, 0x0bb865)
}

fn detach_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 0x14);
    mem.ret(cpu, 0)
}

/// `0x0bb8f0`: tell every object's owner record that a player left.
pub(super) fn deleted_player(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0bb8f0 => {
            cpu.esp = cpu.esp.wrapping_sub(0x14);
            cpu.eax = u32::MAX;
            push(cpu, mem, cpu.ebx)?;
            mem.set_u32(cpu.esp.wrapping_add(8), cpu.eax)?;
            mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.eax)?;
            cpu.eax = cpu.esp.wrapping_add(8);
            cpu.ebx = 0;
            logic_flags(cpu, 0);
            push(cpu, mem, cpu.eax)?;
            mem.set_u32(cpu.esp.wrapping_add(0x18), 0x8686_8686)?;
            mem.write(cpu.esp.wrapping_add(0x10), [0])?;
            mem.write(cpu.esp.wrapping_add(0x12), [0; 2])?;
            mem.call(cpu, ITERATOR_NEXT, 0x0bb91c)
        }
        0x0bb91c => {
            cmp(cpu, cpu.eax, cpu.ebx);
            mem.set_u32(cpu.esp.wrapping_add(4), cpu.eax)?;
            if cpu.eax == cpu.ebx {
                return player_done(cpu, mem);
            }
            forget_player(cpu, mem)
        }
        0x0bb92e => {
            cpu.ecx = cpu.esp.wrapping_add(8);
            push(cpu, mem, cpu.ecx)?;
            mem.call(cpu, ITERATOR_NEXT, 0x0bb938)
        }
        _ => {
            logic_flags(cpu, cpu.eax);
            mem.set_u32(cpu.esp.wrapping_add(4), cpu.eax)?;
            if cpu.eax != 0 {
                return forget_player(cpu, mem);
            }
            player_done(cpu, mem)
        }
    }
}

fn forget_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebx = mem.u32(cpu.esp.wrapping_add(0x10))?;
    push(cpu, mem, cpu.esi)?;
    mem.call(cpu, 0x108f60, 0x0bb92e)
}

fn player_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 0x14);
    mem.ret(cpu, 0)
}

/// `ecx = [ecx + table + 8] + 0xb4` for the definition index in `ecx`, then
/// predict its references with priority `edi`.
fn predict_call(cpu: &mut CpuAbi, mem: &mut Guest, tags: u32, priority: u32, resume: u32) -> Step {
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(tags).wrapping_add(8))?;
    add_flags(cpu, cpu.ecx, 0xb4);
    cpu.ecx = cpu.ecx.wrapping_add(0xb4);
    cpu.edi = priority;
    push(cpu, mem, cpu.ecx)?;
    mem.call(cpu, PREDICT, resume)
}

/// `0x0bbe00`, `ecx` a definition and whether it is needed now on the stack.
pub(super) fn predict_definition(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != 0x0bbe00 {
        cpu.edi = pop(cpu, mem)?;
        return mem.ret(cpu, 4);
    }
    cmp(cpu, cpu.ecx, u32::MAX);
    set_low(&mut cpu.eax, 1);
    if cpu.ecx == u32::MAX {
        return mem.ret(cpu, 4);
    }
    let now = mem.u8(cpu.esp.wrapping_add(4))?;
    set_low(&mut cpu.eax, now);
    cpu.ecx = (cpu.ecx & 0xffff) << 4;
    test8(cpu, now);
    push(cpu, mem, cpu.edi)?;
    if now != 0 {
        cpu.eax = mem.u32(TAGS)?;
        predict_call(cpu, mem, cpu.eax, 1, 0x0bbe33)
    } else {
        cpu.edx = mem.u32(TAGS)?;
        predict_call(cpu, mem, cpu.edx, 2, 0x0bbe52)
    }
}

fn predict_fixed(
    pc: u32,
    entry: u32,
    priority: u32,
    resume: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Step {
    if pc != entry {
        cpu.edi = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    cmp(cpu, cpu.ecx, u32::MAX);
    set_low(&mut cpu.eax, 1);
    if cpu.ecx == u32::MAX {
        return mem.ret(cpu, 0);
    }
    cpu.eax = mem.u32(TAGS)?;
    cpu.ecx = (cpu.ecx & 0xffff) << 4;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(cpu.eax).wrapping_add(8))?;
    push(cpu, mem, cpu.edi)?;
    add_flags(cpu, cpu.ecx, 0xb4);
    cpu.ecx = cpu.ecx.wrapping_add(0xb4);
    push(cpu, mem, cpu.ecx)?;
    cpu.edi = priority;
    mem.call(cpu, PREDICT, resume)
}

/// `0x0bbe60`, `ecx` a definition.
pub(super) fn predict_definition_all(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    predict_fixed(pc, 0x0bbe60, 2, 0x0bbe8b, cpu, mem)
}

/// `0x0bbe90`, `ecx` a definition.
pub(super) fn predict_definition_low(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    predict_fixed(pc, 0x0bbe90, 1, 0x0bbebb, cpu, mem)
}

/// `0x0bbec0`: predict an object's definition and its children's. `bl`
/// gathers whether everything was ready.
pub(super) fn predict_object(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0bbec0 => {
            cpu.ecx = mem.u32(cpu.esp.wrapping_add(4))?;
            cmp(cpu, cpu.ecx, u32::MAX);
            set_low(&mut cpu.eax, 1);
            if cpu.ecx == u32::MAX {
                return mem.ret(cpu, 8);
            }
            cpu.ecx &= 0xffff;
            logic_flags(cpu, cpu.ecx);
            push(cpu, mem, cpu.ebx)?;
            cpu.eax = cpu.ecx * 3;
            cpu.ecx = mem.u32(OBJECTS)?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
            cpu.ecx = mem.u32(cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.esp.wrapping_add(0x14))?;
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, 0x0bbe00, 0x0bbef0)
        }
        0x0bbef0 => {
            set_low(&mut cpu.ebx, cpu.eax as u8);
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x10))?;
            let ready = cpu.ebx as u8 & 1;
            set_low(&mut cpu.ebx, ready);
            test8(cpu, ready);
            predict_child(cpu, mem)
        }
        _ => {
            let ready = cpu.ebx as u8 & cpu.eax as u8;
            set_low(&mut cpu.ebx, ready);
            test8(cpu, ready);
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0xc))?;
            predict_child(cpu, mem)
        }
    }
}

fn predict_child(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax != u32::MAX {
        cpu.edx = mem.u32(OBJECTS)?;
        cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
        cpu.ecx = cpu.eax & 0xffff;
        logic_flags(cpu, cpu.ecx);
        push(cpu, mem, cpu.edi)?;
        cpu.ecx *= 3;
        cpu.esi = mem.u32(cpu.edx.wrapping_add(cpu.ecx * 4).wrapping_add(8))?;
        push(cpu, mem, cpu.eax)?;
        return mem.call(cpu, 0x0bbec0, 0x0bbf1f);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    set_low(&mut cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// `0x0be760`, a stored callback: create the child objects its variant
/// names. The frame's locals are addressed from the lowest `esp`.
pub(super) fn create_children(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0be760 => {
            cpu.esp = cpu.esp.wrapping_sub(0xdc);
            cpu.ecx = mem.u32(OBJECTS)?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(cpu.esp.wrapping_add(0xe4))?;
            cpu.eax = (cpu.ebp & 0xffff) * 12;
            cpu.ecx = mem.u32(cpu.edx.wrapping_add(cpu.eax).wrapping_add(8))?;
            let variant = mem.u8(cpu.ecx.wrapping_add(0xb1))?;
            set_low(&mut cpu.edx, variant);
            sub_flags(cpu, u32::from(variant), 0xff, 8);
            mem.set_u32(cpu.esp.wrapping_add(0xc), cpu.eax)?;
            if variant == 0xff {
                return children_done(cpu, mem);
            }
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.ecx)?;
            cpu.ecx = mem.u32(TAGS)?;
            cpu.esi = (cpu.esi & 0xffff) << 4;
            cpu.esi = mem.u32(cpu.esi.wrapping_add(cpu.ecx).wrapping_add(8))?;
            cpu.esi = mem.u32(cpu.esi.wrapping_add(0x38))?;
            cpu.ebx = (variant as i8 as u32).wrapping_mul(0x38);
            cpu.esi = (cpu.esi & 0xffff) << 4;
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(cpu.ecx).wrapping_add(8))?;
            cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x54))?;
            cpu.edx = mem.u32(cpu.ebx.wrapping_add(cpu.esi).wrapping_add(0x1c))?;
            cpu.ebx = cpu.ebx.wrapping_add(cpu.esi);
            cpu.ecx = 0;
            logic_flags(cpu, 0);
            cmp(cpu, cpu.edx, cpu.ecx);
            mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.ecx)?;
            if cpu.edx as i32 <= 0 {
                return children_end(cpu, mem);
            }
            mem.set_u32(cpu.esp.wrapping_add(0xc), cpu.ecx)?;
            push(cpu, mem, cpu.edi)?;
            next_child(cpu, mem)
        }
        0x0be837 => {
            cpu.esi = cpu.esp.wrapping_add(0x44);
            cpu.eax = cpu.ebp;
            mem.call(cpu, 0x0b9dd0, 0x0be842)
        }
        0x0be842 => {
            cpu.eax = cpu.esp.wrapping_add(0x28);
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, 0x0b7b40, 0x0be84c)
        }
        0x0be84c => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                cpu.eax = mem.u32(cpu.esp.wrapping_add(0x18))?;
                return after_child(cpu, mem);
            }
            cpu.edx = mem.u32(OBJECTS)?;
            cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = cpu.eax;
            cpu.eax = mem.u32(cpu.edi)?;
            cpu.ecx &= 0xffff;
            logic_flags(cpu, cpu.ecx);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = mem.u32(cpu.edi.wrapping_add(4))?;
            cpu.ecx *= 3;
            cpu.esi = mem.u32(cpu.edx.wrapping_add(cpu.ecx * 4).wrapping_add(8))?;
            push(cpu, mem, cpu.ebp)?;
            mem.call(cpu, 0x0b8ee0, 0x0be876)
        }
        _ => {
            let flags = mem.u32(cpu.esi.wrapping_add(4))? | 0x400_0000;
            logic_flags(cpu, flags);
            mem.set_u32(cpu.esi.wrapping_add(4), flags)?;
            cpu.eax = mem.u32(cpu.esp.wrapping_add(0x18))?;
            after_child(cpu, mem)
        }
    }
}

/// Fill the placement data for the next named child, or finish.
fn next_child(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        cpu.edi = mem.u32(cpu.ebx.wrapping_add(0x20))?;
        cpu.esi = mem.u32(cpu.esp.wrapping_add(0x10))?;
        cpu.ecx = mem.u32(cpu.edi.wrapping_add(cpu.esi).wrapping_add(0xc))?;
        cpu.edi = cpu.edi.wrapping_add(cpu.esi);
        cmp(cpu, cpu.ecx, u32::MAX);
        if cpu.ecx != u32::MAX {
            break;
        }
        if !count_child(cpu, mem)? {
            cpu.edi = pop(cpu, mem)?;
            return children_end(cpu, mem);
        }
    }
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.eax).wrapping_add(8))?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0xc8))?;
    mem.set_u32(cpu.esp.wrapping_add(0x20), cpu.edx)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0xc4))?;
    let team = word(mem, cpu.eax.wrapping_add(0xc2))?;
    cpu.eax = (cpu.eax & !0xffff) | u32::from(team);
    mem.set_u32(cpu.esp.wrapping_add(0x1c), cpu.edx)?;
    cpu.edx = cpu.esp.wrapping_add(0x1c);
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.ecx)?;
    cpu.esi = cpu.esp.wrapping_add(0x34);
    mem.write(cpu.esp.wrapping_add(0x30), team.to_le_bytes())?;
    mem.call(cpu, 0x0b7930, 0x0be837)
}

/// Step the counter and record offset; whether another name remains.
fn count_child(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x14))?;
    cpu.esi = mem.u32(cpu.esp.wrapping_add(0x10))?;
    cpu.edx = mem.u32(cpu.ebx.wrapping_add(0x1c))?;
    cpu.ecx = inc(cpu, cpu.ecx);
    add_flags(cpu, cpu.esi, 0x10);
    cpu.esi = cpu.esi.wrapping_add(0x10);
    cmp(cpu, cpu.ecx, cpu.edx);
    mem.set_u32(cpu.esp.wrapping_add(0x14), cpu.ecx)?;
    mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.esi)?;
    Ok((cpu.ecx as i32) < cpu.edx as i32)
}

fn after_child(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if count_child(cpu, mem)? {
        return next_child(cpu, mem);
    }
    cpu.edi = pop(cpu, mem)?;
    children_end(cpu, mem)
}

fn children_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    children_done(cpu, mem)
}

fn children_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebp = pop(cpu, mem)?;
    release(cpu, 0xdc);
    mem.ret(cpu, 4)
}

/// `0x0beca0`: make the definition's attachments (lights, looping sounds,
/// effects, contrails and particles), recording each one's kind and datum.
pub(super) fn new_attachments(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0beca0 => {
            cpu.esp = cpu.esp.wrapping_sub(0x14);
            cpu.eax = mem.u32(cpu.esp.wrapping_add(0x18))?;
            cpu.ecx = mem.u32(OBJECTS)?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            cpu.eax &= 0xffff;
            cpu.ecx = mem.u32(header(cpu.edx, cpu.eax).wrapping_add(8))?;
            cpu.eax = mem.u32(cpu.ecx)?;
            cpu.edx = mem.u32(TAGS)?;
            cpu.eax = (cpu.eax & 0xffff) << 4;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = mem.u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(8))?;
            cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x94))?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = 0;
            logic_flags(cpu, 0);
            cmp(cpu, cpu.eax, cpu.ebp);
            mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.ecx)?;
            mem.set_u32(cpu.esp.wrapping_add(0x14), cpu.ebx)?;
            if cpu.eax as i32 <= 0 {
                return attachments_done(cpu, mem);
            }
            cpu.edx = word(mem, cpu.ecx.wrapping_add(0x11e))? as i16 as u32;
            add_flags(cpu, cpu.edx, cpu.ecx);
            cpu.edx = cpu.edx.wrapping_add(cpu.ecx);
            cmp(cpu, cpu.eax, cpu.ebp);
            mem.set_u32(cpu.esp.wrapping_add(0x18), cpu.edx)?;
            push(cpu, mem, cpu.esi)?;
            mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.ebp)?;
            push(cpu, mem, cpu.edi)?;
            next_attachment(cpu, mem)
        }
        0x0bedbe => mark_object(cpu, mem, 0x10),
        0x0beddb => mark_object(cpu, mem, 0x20),
        0x0bee11 => {
            cpu.ebx = mem.u32(cpu.esp.wrapping_add(0x1c))?;
            store_attachment(cpu, mem)
        }
        _ => store_attachment(cpu, mem),
    }
}

/// The object's flag for having a light or a looping sound.
fn mark_object(cpu: &mut CpuAbi, mem: &mut Guest, flag: u32) -> Step {
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax != u32::MAX {
        cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x18))?;
        let flags = mem.u32(cpu.ecx.wrapping_add(4))? | flag;
        logic_flags(cpu, flags);
        mem.set_u32(cpu.ecx.wrapping_add(4), flags)?;
    }
    store_attachment(cpu, mem)
}

fn next_attachment(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        cpu.esi = mem.u32(cpu.esp.wrapping_add(0x14))?;
        cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x98))?;
        cpu.ecx = cpu.ecx.wrapping_add(cpu.esi);
        cpu.esi = mem.u32(cpu.ecx.wrapping_add(4))?;
        cpu.eax = u32::MAX;
        let kind = cpu.esp.wrapping_add(0x10);
        mem.set_u32(kind, cpu.eax)?;
        if cpu.esi != cpu.eax {
            cpu.edx = mem.u32(cpu.ecx)?;
            let found = match &cpu.edx.to_be_bytes() {
                b"ligh" => Some(0),
                b"lsnd" => Some(1),
                b"effe" => Some(2),
                b"cont" => Some(3),
                b"lens" | b"MGS2" | b"tdtl" => Some(5),
                _ => None,
            };
            if let Some(value) = found {
                mem.set_u32(kind, value)?;
            }
        }
        cpu.edx = word(mem, kind)? as i16 as u32;
        cmp(cpu, cpu.edx, 3);
        match cpu.edx {
            0 => {
                cpu.edx = mem.u32(cpu.esp.wrapping_add(0x28))?;
                cpu.eax = 0;
                logic_flags(cpu, 0);
                cpu.eax = u32::from(word(mem, cpu.ecx.wrapping_add(0xc))?);
                cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x10))?;
                push(cpu, mem, cpu.eax)?;
                push(cpu, mem, cpu.ecx)?;
                push(cpu, mem, cpu.ebp)?;
                push(cpu, mem, cpu.edx)?;
                push(cpu, mem, cpu.esi)?;
                return mem.call(cpu, 0x0c0230, 0x0bedbe);
            }
            1 => {
                cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x10))?;
                cpu.edi = mem.u32(cpu.esp.wrapping_add(0x28))?;
                push(cpu, mem, cpu.eax)?;
                push(cpu, mem, cpu.ebp)?;
                return mem.call(cpu, 0x188f90, 0x0beddb);
            }
            2 => {
                cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x14))?;
                cpu.edx = 0;
                logic_flags(cpu, 0);
                cpu.edx = u32::from(word(mem, cpu.ecx.wrapping_add(0xc))?);
                cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x10))?;
                push(cpu, mem, cpu.edx)?;
                cpu.edx = mem.u32(cpu.esp.wrapping_add(0x2c))?;
                push(cpu, mem, cpu.eax)?;
                push(cpu, mem, cpu.ecx)?;
                push(cpu, mem, cpu.esi)?;
                return mem.call(cpu, 0x1766b0, 0x0bee03);
            }
            3 => {
                cpu.ebx = mem.u32(cpu.esp.wrapping_add(0x28))?;
                push(cpu, mem, cpu.esi)?;
                cpu.edi = cpu.ebp;
                return mem.call(cpu, 0x17bab0, 0x0bee11);
            }
            _ => {
                if !record_attachment(cpu, mem)? {
                    break;
                }
            }
        }
    }
    attachments_end(cpu, mem)
}

/// Record the kind and datum, and step; whether another attachment remains.
fn record_attachment(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.esi = mem.u32(cpu.esp.wrapping_add(0x20))?;
    let kind = mem.u8(cpu.esp.wrapping_add(0x10))?;
    set_low(&mut cpu.edx, kind);
    cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x14))?;
    let slot = cpu.esi.wrapping_add(cpu.ebp.wrapping_mul(8));
    mem.write(slot, [kind])?;
    mem.set_u32(slot.wrapping_add(4), cpu.eax)?;
    cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x94))?;
    cpu.ebp = inc(cpu, cpu.ebp);
    add_flags(cpu, cpu.ecx, 0x18);
    cpu.ecx = cpu.ecx.wrapping_add(0x18);
    cmp(cpu, cpu.ebp, cpu.eax);
    mem.set_u32(cpu.esp.wrapping_add(0x14), cpu.ecx)?;
    Ok((cpu.ebp as i32) < cpu.eax as i32)
}

fn store_attachment(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if record_attachment(cpu, mem)? {
        return next_attachment(cpu, mem);
    }
    attachments_end(cpu, mem)
}

fn attachments_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    attachments_done(cpu, mem)
}

fn attachments_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 0x14);
    mem.ret(cpu, 4)
}

/// `0x0bf890`, `ebx` an object and one state per region on the stack.
pub(super) fn set_region_states(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0bf890 {
        cpu.ecx = mem.u32(OBJECTS)?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
        cpu.eax = cpu.ebx & 0xffff;
        cpu.eax = mem.u32(header(cpu.edx, cpu.eax).wrapping_add(8))?;
        cpu.ecx = word(mem, cpu.eax.wrapping_add(0x118))? as i16 as u32;
        // The block's size over ten, by reciprocal.
        let product = i64::from(cpu.ecx as i32) * 0x6666_6667;
        cpu.eax = product as u32;
        cpu.edx = (product >> 32) as u32;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = mem.u32(cpu.esp.wrapping_add(8))?;
        push(cpu, mem, cpu.esi)?;
        cpu.edx = (cpu.edx as i32 >> 2) as u32;
        cpu.esi = cpu.edx >> 0x1f;
        push(cpu, mem, cpu.edi)?;
        add_flags(cpu, cpu.esi, cpu.edx);
        cpu.esi = cpu.esi.wrapping_add(cpu.edx);
        cpu.edi = 0;
        logic_flags(cpu, 0);
        logic_flags(cpu, cpu.esi);
        if cpu.esi as i32 > 0 {
            return set_region_state(cpu, mem);
        }
    } else {
        cpu.edi = inc(cpu, cpu.edi);
        cmp(cpu, cpu.edi, cpu.esi);
        if (cpu.edi as i32) < cpu.esi as i32 {
            return set_region_state(cpu, mem);
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn set_region_state(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = u32::from(mem.u8(cpu.edi.wrapping_add(cpu.ebp))?);
    push(cpu, mem, 0)?;
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, cpu.ebx)?;
    mem.call(cpu, 0x0ba6f0, 0x0bf8de)
}

/// `0x0bf8f0`: add the matching objects under a first child to a list:
/// object, definition (or -1) and list on the stack.
pub(super) fn add_children_to_list(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0bf8f0 => {
            cpu.ecx = mem.u32(cpu.esp.wrapping_add(4))?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = mem.u32(cpu.esp.wrapping_add(0x10))?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.esp.wrapping_add(0x14))?;
            visit_child(cpu, mem)
        }
        0x0bf928 => {
            if has_child(cpu, mem)? {
                call_children(cpu, mem)
            } else if next_sibling(cpu, mem)? {
                visit_child(cpu, mem)
            } else {
                children_listed(cpu, mem)
            }
        }
        _ => {
            if next_sibling(cpu, mem)? {
                visit_child(cpu, mem)
            } else {
                children_listed(cpu, mem)
            }
        }
    }
}

/// Walk the object `ecx` and its siblings until one needs a call.
fn visit_child(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    for _ in 0..MAX_OBJECTS {
        cpu.edx = mem.u32(OBJECTS)?;
        cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
        cpu.eax = cpu.ecx & 0xffff;
        logic_flags(cpu, cpu.eax);
        cpu.esi = mem.u32(header(cpu.edx, cpu.eax).wrapping_add(8))?;
        cpu.eax *= 3;
        let definition = mem.u32(cpu.esi)?;
        cmp(cpu, definition, cpu.edi);
        let mut wanted = definition == cpu.edi;
        if !wanted {
            cmp(cpu, cpu.edi, u32::MAX);
            wanted = cpu.edi == u32::MAX;
        }
        if wanted {
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = cpu.ebx;
            return mem.call(cpu, 0x1dedb0, 0x0bf928);
        }
        if has_child(cpu, mem)? {
            return call_children(cpu, mem);
        }
        if !next_sibling(cpu, mem)? {
            return children_listed(cpu, mem);
        }
    }
    // More siblings than there are handles: the list is a cycle.
    Err(GuestFault {
        addr: cpu.esi.wrapping_add(0x10),
        len: 4,
        access: Access::Read,
        reason: FaultReason::InvalidOperation,
    })
}

fn has_child(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.eax = mem.u32(cpu.esi.wrapping_add(0xc))?;
    cmp(cpu, cpu.eax, u32::MAX);
    Ok(cpu.eax != u32::MAX)
}

fn call_children(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, 0x0bf8f0, 0x0bf938)
}

fn next_sibling(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x10))?;
    cmp(cpu, cpu.ecx, u32::MAX);
    Ok(cpu.ecx != u32::MAX)
}

fn children_listed(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

/// `0x0bf950`, `eax` an object and a definition on the stack: a new object
/// list of its matching descendants.
pub(super) fn list_children(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0bf950 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            cpu.eax = u32::MAX;
            logic_flags(cpu, cpu.eax);
            cmp(cpu, cpu.esi, u32::MAX);
            if cpu.esi != u32::MAX {
                push(cpu, mem, cpu.edi)?;
                return mem.call(cpu, 0x1ded60, 0x0bf961);
            }
        }
        0x0bf961 => {
            cpu.edi = cpu.eax;
            cmp(cpu, cpu.edi, u32::MAX);
            if cpu.edi != u32::MAX {
                cpu.ecx = mem.u32(OBJECTS)?;
                cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
                cpu.esi &= 0xffff;
                logic_flags(cpu, cpu.esi);
                cpu.eax = cpu.esi * 3;
                cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
                cpu.eax = mem.u32(cpu.eax.wrapping_add(0x10))?;
                cmp(cpu, cpu.eax, u32::MAX);
                if cpu.eax != u32::MAX {
                    cpu.ecx = mem.u32(cpu.esp.wrapping_add(0xc))?;
                    push(cpu, mem, cpu.edi)?;
                    push(cpu, mem, cpu.ecx)?;
                    push(cpu, mem, cpu.eax)?;
                    return mem.call(cpu, 0x0bf8f0, 0x0bf992);
                }
            }
            cpu.eax = cpu.edi;
            cpu.edi = pop(cpu, mem)?;
        }
        _ => {
            cpu.eax = cpu.edi;
            cpu.edi = pop(cpu, mem)?;
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}
