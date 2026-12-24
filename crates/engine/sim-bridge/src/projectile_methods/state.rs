//! Targeting data, deletion callbacks and material responses.

use super::cpu::*;
use runtime::{CpuAbi, Guest, TransferAbi};

const OBJECTS: u32 = 0x4e_0300;
/// The response a material without one of its own gets.
const DEFAULT_RESPONSE: u32 = 0x54_7660;

/// Point `eax` at the object data of the handle in it, through `ecx` and `edx`.
fn object(c: &mut CpuAbi, g: &Guest) -> Fault {
    c.ecx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    c.eax = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    Ok(())
}

pub(super) fn set_targeting(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.edx, 0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    c.eax = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    copy(g, &mut c.edx, c.ecx, at(c.eax, 0x144))?;
    c.ecx = g.u32(at(c.ecx, 4))?;
    g.set_u32(at(c.eax, 0x148), c.ecx)?;
    g.ret(c, 0).map_err(Into::into)
}

pub(super) fn dangerous_near_player(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x14);
    c.eax = at(c.esp, 4);
    push(c, g, c.eax)?;
    g.set_u32(at(c.esp, 0x14), 0x8686_8686)?;
    g.set_u32(at(c.esp, 8), 0x20)?;
    set_byte(g, at(c.esp, 0xc), 0)?;
    set_half(g, at(c.esp, 0xe), 0)?;
    g.set_u32(at(c.esp, 0x10), u32::MAX)?;
    g.call(c, 0x0b_aeb0, 0xfa9d1).map_err(Into::into)
}

pub(super) fn dangerous_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    test(c, c.eax);
    if equal(c) {
        let cleared = zero(c);
        set_low8(&mut c.eax, cleared);
    } else {
        c.ecx = g.u32(at(c.esp, 0xc))?;
        c.edx = g.u32(at(c.esp, 0x18))?;
        g.set_u32(c.edx, c.ecx)?;
        set_low8(&mut c.eax, 1);
    }
    c.esp = add(c, c.esp, 0x14);
    g.ret(c, 4).map_err(Into::into)
}

pub(super) fn deleted_target(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 4))?;
    object(c, g)?;
    c.ecx = g.u32(at(c.eax, 0x144))?;
    let deleted = g.u32(at(c.esp, 8))?;
    cmp(c, c.ecx, deleted);
    if equal(c) {
        c.ecx = or(c, c.ecx, u32::MAX);
        g.set_u32(at(c.eax, 0x144), c.ecx)?;
        set_half(g, at(c.eax, 0x148), c.ecx)?;
    }
    g.ret(c, 8).map_err(Into::into)
}

pub(super) fn parent_destroyed(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    load_ss(c, g, 0, 0x45_dbc0)?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.esp, 8))?;
    c.eax = c.ebx;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    c.eax = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    store_ss(c, g, 0, at(c.eax, 0x160))?;
    store_ss(c, g, 0, at(c.eax, 0x158))?;
    let flags = g.u32(at(c.eax, 0x12c))?;
    let flags = flags & !8;
    g.set_u32(at(c.eax, 0x12c), flags)?;
    test(c, flags);
    g.call(c, 0x0b_9a90, 0xfd400).map_err(Into::into)
}

pub(super) fn parent_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    set_low8(&mut c.eax, 1);
    c.ebx = pop(c, g)?;
    g.ret(c, 4).map_err(Into::into)
}

/// Walk the material's parents for the definition's response to one.
pub(super) fn material_response(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(c.esp, 4))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.ecx, 0x19c))?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(0x4e_034c)?;
    push(c, g, c.esi)?;
    let material = half(g, at(c.esp, 0x14))?;
    set_low16(&mut c.esi, material);
    push(c, g, c.edi)?;
    c.eax = zero(c);
    material_resume(c, g, 0xfd4e0)
}

/// The material chain and the response array both have guest-controlled
/// lengths. Resume at the next comparison without replaying either prologue.
pub(super) fn material_resume(c: &mut CpuAbi, g: &mut Guest, mut pc: u32) -> Step {
    let mut budget = 0..256;
    loop {
        if pc == 0xfd4e0 {
            if budget.next().is_none() {
                return Ok(TransferAbi::resume(pc));
            }
            cmp16(c, c.esi, 0xffff);
            if equal(c) {
                return default_response(c, g);
            }
            test16(c, c.esi);
            if less(c) {
                return default_response(c, g);
            }
            c.edx = g.u32(at(c.ebp, 0x150))?;
            c.ecx = sx16(c.esi);
            cmp(c, c.ecx, c.edx);
            if !less(c) {
                return default_response(c, g);
            }
            c.edx = g.u32(at(c.ebp, 0x154))?;
            c.ecx = imul(c, c.ecx, 0xb4);
            c.edi = at(c.ecx, c.edx);
            test(c, c.edi);
            if equal(c) {
                return default_response(c, g);
            }
            c.ecx = zero(c);
            test(c, c.ebx);
            if !less_or_equal(c) {
                c.edx = g.u32(at(c.esp, 0x14))?;
                c.edx = g.u32(at(c.edx, 0x1a0))?;
                pc = 0xfd520;
            }
        }
        if pc == 0xfd520 {
            loop {
                if budget.next().is_none() {
                    return Ok(TransferAbi::resume(pc));
                }
                let entry = half(g, at(c.edx, 0x10))?;
                cmp16(c, entry, c.esi);
                if equal(c) {
                    c.eax = c.edx;
                    break;
                }
                c.ecx = inc(c, c.ecx);
                c.edx = add(c, c.edx, 0x58);
                cmp(c, c.ecx, c.ebx);
                if !less(c) {
                    break;
                }
            }
        }
        test(c, c.eax);
        let parent = half(g, at(c.edi, 8))?;
        set_low16(&mut c.esi, parent);
        if !equal(c) {
            return response_end(c, g);
        }
        pc = 0xfd4e0;
    }
}

fn default_response(c: &mut CpuAbi, g: &mut Guest) -> Step {
    test(c, c.eax);
    if equal(c) {
        c.eax = DEFAULT_RESPONSE;
    }
    response_end(c, g)
}

fn response_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 8).map_err(Into::into)
}
