//! The ports that call other guest bodies: a location in world space
//! (`0x178bc0`), a beam's points (`0x179e80`), a particle system's creation
//! (`0x178eb0`) and pulse (`0x178c80`), the effect's lighting samples
//! (`0x17b5d0`) and the ping from an impact (`0x17b030`).

use runtime::{CpuAbi, Guest, TransferAbi};

use super::cpu::*;
use super::math::{movss, store_ss};

const TAGS: u32 = 0x4e_3b44;
const EVENTS: u32 = 0x4e_a938;
const ONE: u32 = 0x45_dbc0;

const NODE_MATRIX: u32 = 0x17_aec0;
const TRANSFORM: u32 = 0x14_2a60;
const NEXT_LOCATION: u32 = 0x17_ae50;

/// The resume addresses are fixed by the calls, so an unknown one is a
/// wiring error.
fn unknown(pc: u32) -> ! {
    unreachable!("no effect resume at {pc:#x}")
}

// ---- 0x178bc0 ----

/// `0x178bc0(ebx: location, esi: effect, edi: out; stack: local) -> eax`:
/// the location's point in world space; `ret 4`.
pub(super) fn location_point(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = zero(c);
    let node = g.u16(at(c.ebx, 2))?;
    set_low16(&mut c.eax, u32::from(node));
    c.esp = sub(c, c.esp, 0x40);
    cmp16(c, node, 0xffff);
    if !equal(c) {
        let owner = g.u32(at(c.esi, 0x48))?;
        cmp(c, owner, u32::MAX);
        if !equal(c) {
            push(c, g, c.eax)?;
            let local = g.u8(at(c.esp, 0x48))?;
            set_low8(&mut c.eax, u32::from(local));
            c.ecx = at(c.esp, 0x10);
            c.edx = c.esi;
            return g.call(c, 0x17_af30, 0x17_8bed);
        }
    }
    c.eax = at(c.ebx, 8);
    c.esp = add(c, c.esp, 0x40);
    g.ret(c, 4)
}

pub(super) fn location_point_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x17_8bed => {
            push(c, g, c.edi)?;
            c.edx = at(c.ebx, 8);
            c.ecx = at(c.esp, 0x10);
            g.call(c, TRANSFORM, 0x17_8bfa)
        }
        0x17_8bfa => {
            c.edx = sx16(u32::from(g.u16(at(c.esi, 0x20))?));
            g.call(c, 0x03_eb20, 0x17_8c03)
        }
        0x17_8c03 => {
            test8(c, c.eax as u8);
            if !equal(c) {
                c.eax = g.u32(at(c.esi, 0x48))?;
                cmp(c, c.eax, u32::MAX);
                if !equal(c) {
                    return offset_from_origin(c, g);
                }
            }
            location_point_done(c, g)
        }
        0x17_8c69 => location_point_done(c, g),
        _ => unknown(pc),
    }
}

fn offset_from_origin(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(0x4e_0300)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.ecx = g.u32(0x46_8788)?;
    movss(c, g, 0, c.ecx)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = at(c.eax, c.eax.wrapping_mul(2));
    c.eax = g.u32(at(c.eax.wrapping_mul(4), c.edx).wrapping_add(8))?;
    let v = g.u32(at(c.eax, 0x64))?;
    subss(c, 0, v)?;
    c.eax = add(c, c.eax, 0x64);
    store_ss(c, g, c.esp, 0)?;
    movss(c, g, 0, at(c.ecx, 4))?;
    let v = g.u32(at(c.eax, 4))?;
    subss(c, 0, v)?;
    push(c, g, 1)?;
    store_ss(c, g, at(c.esp, 8), 0)?;
    movss(c, g, 0, at(c.ecx, 8))?;
    let v = g.u32(at(c.eax, 8))?;
    subss(c, 0, v)?;
    push(c, g, c.edi)?;
    push(c, g, c.edi)?;
    c.eax = at(c.esp, 0xc);
    push(c, g, c.eax)?;
    store_ss(c, g, at(c.esp, 0x18), 0)?;
    g.call(c, 0x03_ebd0, 0x17_8c69)
}

fn location_point_done(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = c.edi;
    c.esp = add(c, c.esp, 0x40);
    g.ret(c, 4)
}

// ---- 0x179e80 ----

const BEAM_RECORD_LOOP: u32 = 0x17_9ed0;

/// `0x179e80(stack: effect)`: hand every location of every beam record to
/// `0x156b60`, in world space when it follows a node; `ret 4`.
pub(super) fn beam_points(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x7c);
    c.ecx = g.u32(TAGS)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x84))?;
    c.eax = g.u32(at(c.ebp, 4))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.edx = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    c.ecx = sx16(u32::from(g.u16(at(c.ebp, 0x5c))?));
    c.ecx = imul(c, c.ecx, 0x38);
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.edx, 0x18))?;
    c.edx = g.u32(at(c.ecx, c.esi).wrapping_add(0x20))?;
    c.ecx = add(c, c.ecx, c.esi);
    c.eax = zero(c);
    cmp(c, c.edx, c.eax);
    g.set_u32(at(c.esp, 0x14), c.ecx)?;
    g.set_u32(at(c.esp, 0x18), c.eax)?;
    if less_or_equal(c) {
        return beam_leave(c, g);
    }
    push(c, g, c.ebx)?;
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    push(c, g, c.edi)?;
    beam_record(c, g)?;
    beam_walk(c, g)
}

fn beam_record(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.edi = g.u32(at(c.ecx, 0x24))?;
    c.eax = g.u32(at(c.esp, 0x14))?;
    movss(c, g, 1, at(c.ebp, 0x64))?;
    clear(c, 0);
    c.edi = add(c, c.edi, c.eax);
    comiss(c, 1, 0)?;
    if above(c) {
        movss(c, g, 0, at(c.ebp, 0x60))?;
        divss(c, 0, low_ss(c, 1))?;
    }
    c.eax = sx16(u32::from(g.u16(at(c.edi, 8))?));
    c.eax = g.u32(at(c.ebp, c.eax.wrapping_mul(4)).wrapping_add(0x7c))?;
    store_ss(c, g, at(c.esp, 0x18), 0)?;
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    c.ebx = g.u32(at(c.esp, 0x18))?;
    Ok(())
}

/// From `0x179f05`, with `eax` the next location's datum.
fn beam_walk(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let mut records = 0u16;
    loop {
        cmp(c, c.eax, u32::MAX);
        if !equal(c) {
            break;
        }
        c.eax = g.u32(at(c.esp, 0x20))?;
        c.esi = g.u32(at(c.esp, 0x14))?;
        c.edx = g.u32(at(c.ecx, 0x20))?;
        c.eax = inc(c, c.eax);
        c.esi = add(c, c.esi, 0x3c);
        cmp(c, c.eax, c.edx);
        g.set_u32(at(c.esp, 0x20), c.eax)?;
        g.set_u32(at(c.esp, 0x14), c.esi)?;
        if !less(c) {
            c.edi = pop(c, g)?;
            c.ebx = pop(c, g)?;
            return beam_leave(c, g);
        }
        // A 32-bit count of empty records can run for a long time.
        records = records.wrapping_add(1);
        if records == 0 {
            return Ok(TransferAbi::resume(BEAM_RECORD_LOOP));
        }
        beam_record(c, g)?;
    }
    c.ecx = g.u32(EVENTS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, 0x3c);
    c.eax = add(c, c.eax, c.edx);
    c.esi = c.eax;
    c.edx = g.u32(at(c.esi, 4))?;
    c.eax = zero(c);
    g.set_u32(at(c.esp, 0x10), c.edx)?;
    let node = g.u16(at(c.esi, 2))?;
    set_low16(&mut c.eax, u32::from(node));
    cmp16(c, node, 0xffff);
    if equal(c) {
        c.esi = add(c, c.esi, 8);
        push(c, g, c.esi)?;
        push(c, g, c.ebx)?;
        push(c, g, c.edi)?;
        return g.call(c, 0x15_6b60, 0x17_9f6f);
    }
    c.ecx = at(c.esp, 0x24);
    c.edx = c.ebp;
    g.call(c, NODE_MATRIX, 0x17_9f3d)
}

pub(super) fn beam_points_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x17_9f3d => {
            c.eax = at(c.esp, 0x58);
            push(c, g, c.eax)?;
            c.edx = at(c.esi, 8);
            c.ecx = at(c.esp, 0x28);
            g.call(c, TRANSFORM, 0x17_9f4e)
        }
        0x17_9f4e => {
            c.ecx = at(c.esp, 0x58);
            push(c, g, c.ecx)?;
            push(c, g, c.ebx)?;
            push(c, g, c.edi)?;
            g.call(c, 0x15_6b60, 0x17_9f5a)
        }
        0x17_9f5a | 0x17_9f6f => {
            c.eax = g.u32(at(c.esp, 0x10))?;
            c.ecx = g.u32(at(c.esp, 0x1c))?;
            beam_walk(c, g)
        }
        BEAM_RECORD_LOOP => {
            beam_record(c, g)?;
            beam_walk(c, g)
        }
        _ => unknown(pc),
    }
}

fn beam_leave(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.esp = add(c, c.esp, 0x7c);
    g.ret(c, 4)
}

// ---- 0x178eb0 ----

/// `0x178eb0(eax: index; stack: effect datum) -> eax`: create the effect's
/// particle system `index` and pulse it once; `ret 4`.
pub(super) fn create_system(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(TAGS)?;
    c.esp = sub(c, c.esp, 8);
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x14))?;
    c.ebp = and(c, c.ebp, 0xffff);
    c.ebp = imul(c, c.ebp, 0x190);
    c.ebx = c.eax;
    c.eax = g.u32(0x4e_a93c)?;
    let base = g.u32(at(c.eax, 0x44))?;
    c.ebp = add(c, c.ebp, base);
    c.ecx = g.u32(at(c.ebp, 4))?;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    c.eax = g.u32(at(c.ecx, c.edx).wrapping_add(8))?;
    c.ecx = sx16(u32::from(g.u16(at(c.ebp, 0x5c))?));
    c.edx = g.u32(at(c.eax, 0x18))?;
    c.ecx = imul(c, c.ecx, 0x38);
    c.eax = g.u32(at(c.ebp, 0x58))?;
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.edx, c.ecx).wrapping_add(0x34))?;
    push(c, g, c.edi)?;
    c.edi = c.ebx;
    c.edi = imul(c, c.edi, 0x38);
    c.edi = add(c, c.edi, c.esi);
    c.esi = zero(c);
    cmp(c, c.eax, u32::MAX);
    if !equal(c) {
        return g.call(c, 0x15_5760, 0x17_8f0b);
    }
    system_allowed(c, g)
}

fn system_allowed(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = c.edi;
    c.edx = c.ebp;
    g.call(c, 0x17_b270, 0x17_8f1d)
}

pub(super) fn create_system_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x17_8f0b => {
            test(c, c.eax);
            if equal(c) {
                c.esi = 1;
            }
            system_allowed(c, g)
        }
        0x17_8f1d => {
            test8(c, c.eax as u8);
            if equal(c) {
                return no_system(c, g);
            }
            c.eax = g.u32(at(c.edi, 8))?;
            cmp(c, c.eax, u32::MAX);
            g.set_u32(at(c.esp, 0x14), c.eax)?;
            if equal(c) {
                return no_system(c, g);
            }
            c.eax = g.u32(at(c.ebp, c.eax.wrapping_mul(4)).wrapping_add(0x7c))?;
            g.set_u32(at(c.esp, 0x10), c.eax)?;
            c.eax = zero(c);
            let marker = g.u16(at(c.edi, 0x12))?;
            set_low16(&mut c.eax, u32::from(marker));
            c.ecx = at(c.esp, 0x10);
            push(c, g, c.eax)?;
            push(c, g, c.ecx)?;
            push(c, g, c.ebp)?;
            g.call(c, NEXT_LOCATION, 0x17_8f4f)
        }
        0x17_8f4f => {
            test(c, c.eax);
            if equal(c) {
                return no_system(c, g);
            }
            c.esi = zero(c);
            let environment = g.u16(at(c.edi, 0xe))?;
            set_low16(&mut c.esi, u32::from(environment));
            c.edx = at(c.eax, 0x30);
            c.ecx = at(c.ebp, 0x1c);
            c.eax = c.esi;
            g.call(c, 0x17_8020, 0x17_8f6a)
        }
        0x17_8f6a => {
            test8(c, c.eax as u8);
            if equal(c) {
                return no_system(c, g);
            }
            c.edx = sx16(u32::from(g.u16(at(c.ebp, 0x5c))?));
            c.eax = g.u32(at(c.ebp, 4))?;
            c.ecx = g.u32(at(c.esp, 0x1c))?;
            push(c, g, c.edx)?;
            push(c, g, c.ebx)?;
            push(c, g, c.eax)?;
            push(c, g, c.ecx)?;
            g.call(c, 0x17_3fd0, 0x17_8f86)
        }
        0x17_8f86 => {
            cmp(c, c.eax, u32::MAX);
            if equal(c) {
                return no_system(c, g);
            }
            start_system(c, g)
        }
        0x17_8fec => {
            c.ecx = g.u32(at(c.esp, 0x14))?;
            g.set_u32(at(c.esi, 0x24), c.ecx)?;
            let v = g.u16(at(c.edi, 0xc))?;
            cmp16(c, v, 0);
            let set = u32::from(!equal(c));
            set_low8(&mut c.edx, set);
            push(c, g, c.edx)?;
            push(c, g, 0)?;
            push(c, g, c.edi)?;
            push(c, g, c.esi)?;
            push(c, g, c.ebp)?;
            g.call(c, 0x17_8c80, 0x17_9006)
        }
        0x17_9006 => {
            c.edi = pop(c, g)?;
            c.eax = c.esi;
            c.esi = pop(c, g)?;
            c.ebp = pop(c, g)?;
            c.ebx = pop(c, g)?;
            c.esp = add(c, c.esp, 8);
            g.ret(c, 4)
        }
        _ => unknown(pc),
    }
}

/// Set up the new system's timing and hand it to `0x175070`.
fn start_system(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(0x51_0c74)?;
    c.ecx = g.u32(at(c.edx, 0x44))?;
    movss(c, g, 1, at(c.ebp, 0x64))?;
    clear(c, 0);
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, 0x54);
    c.eax = add(c, c.eax, c.ecx);
    c.esi = c.eax;
    let flags = g.u8(at(c.esi, 0xc))? | 1;
    test8(c, flags);
    g.set_u8(at(c.esi, 0xc), flags)?;
    comiss(c, 1, low_ss(c, 0))?;
    store_ss(c, g, at(c.esi, 4), 0)?;
    if above(c) {
        movss(c, g, 2, ONE)?;
        divss(c, 2, low_ss(c, 1))?;
        store_ss(c, g, at(c.esi, 8), 2)?;
    } else {
        movss(c, g, 1, ONE)?;
        store_ss(c, g, at(c.esi, 8), 1)?;
    }
    c.eax = at(c.ebp, 0xfc);
    c.ebx = at(c.ebp, 0x100);
    push(c, g, c.eax)?;
    g.call(c, 0x17_5070, 0x17_8fec)
}

fn no_system(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.eax = zero(c);
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 8);
    g.ret(c, 4)
}

// ---- 0x178c80 ----

/// Where `0x178d34` jumps for each environment rule.
const PULSE_CASES: u32 = 0x17_8e98;

/// `0x178c80(stack: effect, system, definition, dt, first)`: pulse the
/// particle system at each of its locations; `ret 0x14`.
pub(super) fn pulse_system(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x44);
    c.eax = g.u32(at(c.esp, 0x50))?;
    c.eax = g.u32(at(c.eax, 8))?;
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x50))?;
    let parent = g.u16(at(c.ebp, 0x20))?;
    cmp16(c, parent, 0xffff);
    c.ecx = g.u32(at(c.ebp, c.eax.wrapping_mul(4)).wrapping_add(0x7c))?;
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.esp, 0x58))?;
    push(c, g, c.edi)?;
    g.set_u32(at(c.esp, 0x58), c.ecx)?;
    if !equal(c) {
        c.edx = at(c.ebp, 0x1c);
        push(c, g, c.edx)?;
        c.ecx = c.esi;
        return g.call(c, 0x17_5180, 0x17_8cb0);
    }
    pulse_context(c, g)
}

fn pulse_context(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(c.esi, 0x30))?;
    c.eax = g.u32(at(c.ebp, 0x104))?;
    c.edi = g.u32(at(c.ebp, 0x108))?;
    store_ss(c, g, at(c.esp, 0x14), 0)?;
    movss(c, g, 0, at(c.esp, 0x64))?;
    g.set_u32(at(c.esp, 0x1c), c.ecx)?;
    c.ecx = c.esi;
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    store_ss(c, g, at(c.esp, 0x18), 0)?;
    g.call(c, 0x17_51d0, 0x17_8ce0)
}

/// From `0x178d30`: the next location's environment rule.
fn pulse_dispatch(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = sx16(u32::from(g.u16(at(c.edi, 0xe))?));
    let target = g.u32(at(PULSE_CASES, c.edx.wrapping_mul(4)))?;
    match target {
        0x17_8e32 => pulse_here(c, g),
        // Above water only.
        0x17_8d3b => {
            let under = underwater(c, g)?;
            test8(c, under);
            set_low8(&mut c.eax, u32::from(under == 0));
            pulse_if(c, g)
        }
        // Under water only.
        0x17_8db7 => {
            let under = underwater(c, g)?;
            set_low8(&mut c.eax, u32::from(under));
            pulse_if(c, g)
        }
        0x17_8e6c => pulse_next(c, g),
        _ => Ok(TransferAbi::jump(target)),
    }
}

/// Whether the location at `ebx` is under the water plane of the effect's
/// cluster, in `dl`.
fn underwater(c: &mut CpuAbi, g: &mut Guest) -> Fault<u8> {
    let cluster = g.u16(at(c.ebp, 0x20))?;
    set_low16(&mut c.eax, u32::from(cluster));
    set_low8(&mut c.edx, 0);
    test8(c, 0);
    cmp16(c, cluster, 0xffff);
    if equal(c) {
        return Ok(0);
    }
    c.edi = g.u32(at(c.esi, 0xa0))?;
    c.eax = sx16(c.eax);
    c.eax = imul(c, c.eax, 0xb0);
    c.eax = add(c, c.eax, c.edi);
    let fog = g.u8(at(c.eax, 0x70))?;
    set_low8(&mut c.eax, u32::from(fog));
    cmp8(c, fog, 0xff);
    if equal(c) {
        return Ok(0);
    }
    c.edi = g.u32(at(c.esi, 0x68))?;
    c.ecx = zero(c);
    set_low8(&mut c.ecx, u32::from(fog));
    c.ecx = and(c, c.ecx, 0x7f);
    c.ecx = at(c.ecx, c.ecx.wrapping_mul(2));
    let plane = at(c.edi, c.ecx.wrapping_mul(8));
    let v = g.u16(at(plane, 2))?;
    cmp16(c, v, 0xffff);
    c.ecx = plane;
    if equal(c) {
        return Ok(0);
    }
    test8(c, fog);
    if fog & 0x80 != 0 {
        movss(c, g, 0, at(c.ecx, 0xc))?;
        let v = g.u32(at(c.ebx, 0x38))?;
        mulss(c, 0, v)?;
        movss(c, g, 1, at(c.ecx, 8))?;
        let v = g.u32(at(c.ebx, 0x34))?;
        mulss(c, 1, v)?;
        addss(c, 0, low_ss(c, 1))?;
        movss(c, g, 1, at(c.ecx, 4))?;
        let v = g.u32(at(c.ebx, 0x30))?;
        mulss(c, 1, v)?;
        addss(c, 0, low_ss(c, 1))?;
        let v = g.u32(at(c.ecx, 0x10))?;
        subss(c, 0, v)?;
        clear(c, 1);
        comiss(c, 1, low_ss(c, 0))?;
        if !above(c) {
            return Ok(0);
        }
    }
    set_low8(&mut c.edx, 1);
    Ok(1)
}

fn pulse_if(c: &mut CpuAbi, g: &mut Guest) -> Step {
    test8(c, c.eax as u8);
    if equal(c) {
        return pulse_next(c, g);
    }
    pulse_here(c, g)
}

fn pulse_here(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(at(c.esp, 0x68))?;
    push(c, g, c.edx)?;
    c.edi = at(c.esp, 0x24);
    c.esi = c.ebp;
    g.call(c, 0x17_8bc0, 0x17_8e42)
}

/// From `0x178e6c`: ask for the next location.
fn pulse_next(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = g.u32(at(c.esp, 0x60))?;
    next_location(c, g, 0x17_8e82)
}

fn next_location(c: &mut CpuAbi, g: &mut Guest, resume: u32) -> Step {
    c.eax = zero(c);
    let marker = g.u16(at(c.edi, 0x12))?;
    set_low16(&mut c.eax, u32::from(marker));
    c.ecx = at(c.esp, 0x58);
    push(c, g, c.eax)?;
    push(c, g, c.ecx)?;
    push(c, g, c.ebp)?;
    g.call(c, NEXT_LOCATION, resume)
}

pub(super) fn pulse_system_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x17_8cb0 => pulse_context(c, g),
        0x17_8ce0 => {
            c.edx = g.u32(at(c.eax, 4))?;
            g.call(c, 0x13_7bd0, 0x17_8ce8)
        }
        0x17_8ce8 => {
            c.esi = c.eax;
            c.edx = g.u32(c.esi)?;
            c.ecx = c.esi;
            let target = g.u32(at(c.edx, 0x48))?;
            g.call(c, target, 0x17_8cf1)
        }
        0x17_8cf1 => {
            set_low8(&mut c.ebx, c.eax);
            c.eax = g.u32(c.esi)?;
            c.ecx = c.esi;
            let target = g.u32(at(c.eax, 0x44))?;
            g.call(c, target, 0x17_8cfa)
        }
        0x17_8cfa => {
            c.ecx = g.u32(at(c.esp, 0x10))?;
            c.esi = g.u32(at(c.esp, 0x5c))?;
            push(c, g, c.eax)?;
            set_low8(&mut c.eax, c.ebx);
            g.call(c, 0x17_5a80, 0x17_8d0a)
        }
        0x17_8d0a => {
            c.edi = g.u32(at(c.esp, 0x60))?;
            next_location(c, g, 0x17_8d20)
        }
        0x17_8d20 | 0x17_8e82 => {
            c.ebx = c.eax;
            test(c, c.ebx);
            if !equal(c) {
                if pc == 0x17_8d20 {
                    c.esi = g.u32(0x4e_0348)?;
                }
                return pulse_dispatch(c, g);
            }
            c.edi = pop(c, g)?;
            c.esi = pop(c, g)?;
            c.ebp = pop(c, g)?;
            c.ebx = pop(c, g)?;
            c.esp = add(c, c.esp, 0x44);
            g.ret(c, 0x14)
        }
        0x17_8e42 => {
            let node = g.u16(at(c.ebx, 2))?;
            set_low16(&mut c.ebx, u32::from(node));
            cmp16(c, node, 0xffff);
            let mut follows = false;
            if !equal(c) {
                test8(c, (node >> 8) as u8);
                follows = node & 0x8000 != 0;
            }
            if follows {
                set_low8(&mut c.ecx, 1);
            } else {
                set_low8(&mut c.ecx, 0);
                test8(c, 0);
            }
            c.ebx = g.u32(at(c.esp, 0x5c))?;
            push(c, g, c.ecx)?;
            push(c, g, c.eax)?;
            c.eax = at(c.esp, 0x1c);
            push(c, g, c.eax)?;
            g.call(c, 0x17_5270, 0x17_8e66)
        }
        0x17_8e66 => {
            c.esi = g.u32(0x4e_0348)?;
            pulse_next(c, g)
        }
        _ => unknown(pc),
    }
}

// ---- 0x17b5d0 ----

const LIGHTING_OBJECT: u32 = 0x17_b60e;

/// `0x17b5d0(eax: object, ecx: effect; stack: creation data, sample) `: fill
/// the effect's two lighting colours; `ret 8`.
pub(super) fn lighting_samples(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x48);
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x50))?;
    test(c, c.ebp);
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.edi = c.eax;
    c.esi = c.ecx;
    g.set_u8(at(c.esp, 0x58), 0)?;
    if !equal(c) {
        c.eax = g.u32(c.ebp)?;
        c.eax = shr(c, c.eax, 3);
        test8(c, c.eax as u8 & 1);
        if !equal(c) {
            c.ecx = g.u32(at(c.ebp, 0x54))?;
            g.set_u32(at(c.esi, 0x104), c.ecx)?;
            c.edx = g.u32(at(c.ebp, 0x58))?;
            g.set_u32(at(c.esi, 0x108), c.edx)?;
            g.set_u8(at(c.esp, 0x58), 1)?;
            return sample_scene(c, g);
        }
    }
    push(c, g, u32::MAX)?;
    c.eax = c.edi;
    g.call(c, 0x0b_adc0, LIGHTING_OBJECT)
}

pub(super) fn lighting_samples_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        LIGHTING_OBJECT => {
            test(c, c.eax);
            if equal(c) {
                return sample_scene(c, g);
            }
            c.ecx = c.edi;
            g.call(c, 0x0b_af80, 0x17_b619)
        }
        0x17_b619 => {
            push(c, g, c.eax)?;
            g.call(c, 0x03_ddd0, 0x17_b61f)
        }
        0x17_b61f => {
            object_colors(c, g)?;
            sample_scene(c, g)
        }
        0x17_b6b4 => {
            test(c, c.eax);
            if equal(c) {
                default_colors(c, g)?;
                return remember_colors(c, g);
            }
            first_location(c, g)
        }
        0x17_b6c5 => {
            test(c, c.eax);
            if equal(c) {
                return remember_colors(c, g);
            }
            push(c, g, c.ebx)?;
            push(c, g, 0)?;
            c.edi = at(c.esp, 0x28);
            c.ebx = c.eax;
            g.call(c, 0x17_8bc0, 0x17_b6d7)
        }
        0x17_b6d7 => {
            push(c, g, 0)?;
            c.ecx = at(c.esp, 0x14);
            push(c, g, c.ecx)?;
            push(c, g, 0)?;
            push(c, g, u32::MAX)?;
            c.ebx = at(c.eax, 0x28);
            push(c, g, 0)?;
            g.call(c, 0x0d_2a50, 0x17_b6ec)
        }
        0x17_b6ec => {
            test(c, c.eax);
            c.ebx = pop(c, g)?;
            if equal(c) {
                default_colors(c, g)?;
            }
            remember_colors(c, g)
        }
        _ => unknown(pc),
    }
}

/// Take both colours from the object's cached lighting, when it has one.
fn object_colors(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    cmp(c, c.eax, u32::MAX);
    if equal(c) {
        return Ok(());
    }
    c.ecx = g.u32(0x50_9434)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 8);
    let valid = g.u8(at(c.eax, c.edx).wrapping_add(2))?;
    set_low8(&mut c.ecx, u32::from(valid));
    c.eax = add(c, c.eax, c.edx);
    test8(c, valid);
    if equal(c) {
        return Ok(());
    }
    c.edx = g.u32(at(c.eax, 0x2c))?;
    g.set_u32(at(c.esi, 0x104), c.edx)?;
    c.eax = g.u32(at(c.eax, 0x28))?;
    g.set_u32(at(c.esi, 0x108), c.eax)?;
    g.set_u8(at(c.esp, 0x58), 1)
}

/// From `0x17b656`: sample the scene at the first location when asked to and
/// nothing has supplied colours.
fn sample_scene(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let wanted = g.u8(at(c.esp, 0x5c))?;
    set_low8(&mut c.eax, u32::from(wanted));
    test8(c, wanted);
    if equal(c) {
        return remember_colors(c, g);
    }
    let found = g.u8(at(c.esp, 0x58))?;
    set_low8(&mut c.eax, u32::from(found));
    test8(c, found);
    if !equal(c) {
        return remember_colors(c, g);
    }
    test(c, c.ebp);
    clear(c, 0);
    c.ecx = g.u32(at(c.esi, 0x7c))?;
    c.eax = 0xff40_4040;
    store_ss(c, g, at(c.esp, 0xc), 0)?;
    store_ss(c, g, at(c.esp, 0x10), 0)?;
    movss(c, g, 0, 0x45_dbcc)?;
    g.set_u32(at(c.esp, 0x5c), c.ecx)?;
    g.set_u32(at(c.esp, 0x18), c.eax)?;
    g.set_u32(at(c.esp, 0x1c), c.eax)?;
    store_ss(c, g, at(c.esp, 0x14), 0)?;
    if !equal(c) {
        c.eax = g.u32(at(c.ebp, 0x5c))?;
        test(c, c.eax);
        if !equal(c) {
            c.edx = at(c.esp, 0xc);
            push(c, g, c.edx)?;
            return g.call(c, 0x0d_2bb0, 0x17_b6b4);
        }
    }
    first_location(c, g)
}

fn first_location(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, 3)?;
    c.eax = at(c.esp, 0x60);
    push(c, g, c.eax)?;
    push(c, g, c.esi)?;
    g.call(c, NEXT_LOCATION, 0x17_b6c5)
}

fn default_colors(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.edx = g.u32(at(c.esp, 0x1c))?;
    c.eax = g.u32(at(c.esp, 0x18))?;
    g.set_u8(at(c.esp, 0x58), 1)?;
    g.set_u32(at(c.esi, 0x104), c.edx)?;
    g.set_u32(at(c.esi, 0x108), c.eax)
}

/// From `0x17b70a`: record the colours in the creation data.
fn remember_colors(c: &mut CpuAbi, g: &mut Guest) -> Step {
    test(c, c.ebp);
    if !equal(c) {
        c.eax = g.u32(c.ebp)?;
        c.ecx = c.eax;
        c.ecx = shr(c, c.ecx, 3);
        test8(c, c.ecx as u8 & 1);
        if equal(c) {
            let found = g.u8(at(c.esp, 0x58))?;
            set_low8(&mut c.ecx, u32::from(found));
            test8(c, found);
            if !equal(c) {
                c.eax = or(c, c.eax, 8);
                g.set_u32(c.ebp, c.eax)?;
                c.edx = g.u32(at(c.esi, 0x104))?;
                g.set_u32(at(c.ebp, 0x54), c.edx)?;
                c.eax = g.u32(at(c.esi, 0x108))?;
                g.set_u32(at(c.ebp, 0x58), c.eax)?;
            }
        }
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.esp = add(c, c.esp, 0x48);
    g.ret(c, 8)
}

// ---- 0x17b030 ----

const PING_LIST_LOOP: u32 = 0x17_b100;
const PING_EVENT_LOOP: u32 = 0x17_b110;

/// `0x17b030(ecx: effect datum, eax: point, xmm0: scale a; stack: marker
/// matrix, scale b, extra) -> al`: move a live effect to an impact and stamp
/// the matrix on every location; `ret 0xc`.
pub(super) fn ping(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ecx)?;
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x14))?;
    push(c, g, c.esi)?;
    c.esi = c.ecx;
    c.ecx = zero(c);
    cmp(c, c.esi, u32::MAX);
    push(c, g, c.edi)?;
    c.ebx = c.eax;
    if !equal(c) {
        find_effect(c, g)?;
    }
    set_low8(&mut c.eax, 0);
    test8(c, 0);
    test(c, c.ecx);
    if equal(c) {
        return ping_leave(c, g);
    }
    c.eax = g.u32(at(c.ecx, 4))?;
    c.edx = g.u32(TAGS)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.edx = g.u32(at(c.eax, c.edx).wrapping_add(8))?;
    let flags = g.u8(at(c.ecx, 3))? | 2;
    test8(c, flags);
    g.set_u8(at(c.ecx, 3), flags)?;
    test(c, c.ebx);
    g.set_u32(at(c.esp, 0x10), c.edx)?;
    if !equal(c) {
        c.esi = g.u32(c.ebx)?;
        c.eax = at(c.ecx, 0x30);
        g.set_u32(c.eax, c.esi)?;
        c.esi = g.u32(at(c.ebx, 4))?;
        g.set_u32(at(c.eax, 4), c.esi)?;
        c.esi = g.u32(at(c.ebx, 8))?;
        g.set_u32(at(c.eax, 8), c.esi)?;
    }
    c.eax = g.u32(at(c.esp, 0x20))?;
    test(c, c.eax);
    if !equal(c) {
        c.esi = g.u32(c.eax)?;
        g.set_u32(at(c.ecx, 0x74), c.esi)?;
        c.eax = g.u32(at(c.eax, 4))?;
        g.set_u32(at(c.ecx, 0x78), c.eax)?;
    }
    test(c, c.ebp);
    store_ss(c, g, at(c.ecx, 0x6c), 0)?;
    movss(c, g, 0, at(c.esp, 0x18))?;
    store_ss(c, g, at(c.ecx, 0x70), 0)?;
    if !equal(c) {
        c.eax = g.u32(at(c.edx, 0xc))?;
        test(c, c.eax);
        g.set_u32(at(c.esp, 0x1c), 0)?;
        if !less_or_equal(c) {
            c.ebx = g.u32(EVENTS)?;
            movss(c, g, 0, ONE)?;
            c.ecx = add(c, c.ecx, 0x7c);
            g.set_u32(at(c.esp, 0x20), c.ecx)?;
            return ping_lists(c, g);
        }
    }
    ping_done(c, g)
}

/// Resolve the datum in `esi` to its effect in `ecx`.
fn find_effect(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.edi = g.u32(0x4e_a93c)?;
    c.eax = g.u32(at(c.edi, 0x38))?;
    c.edx = c.esi;
    c.edx = and(c, c.edx, 0xffff);
    cmp(c, c.edx, c.eax);
    if !less(c) {
        return Ok(());
    }
    c.eax = g.u32(at(c.edi, 0x24))?;
    c.eax = imul(c, c.eax, c.edx);
    let base = g.u32(at(c.edi, 0x44))?;
    c.eax = add(c, c.eax, base);
    let salt = g.u16(c.eax)?;
    set_low16(&mut c.edx, u32::from(salt));
    test16(c, salt);
    if equal(c) {
        return Ok(());
    }
    c.edx = sx16(u32::from(salt));
    c.esi = sar(c, c.esi, 0x10);
    cmp(c, c.edx, c.esi);
    if equal(c) {
        c.ecx = c.eax;
    }
    Ok(())
}

/// From `0x17b100`: each location list of the effect.
fn ping_lists(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let mut lists = 0u16;
    loop {
        c.eax = g.u32(c.ecx)?;
        cmp(c, c.eax, u32::MAX);
        if !equal(c) {
            return ping_events(c, g);
        }
        if !ping_next_list(c, g)? {
            return ping_done(c, g);
        }
        lists = lists.wrapping_add(1);
        if lists == 0 {
            return Ok(TransferAbi::resume(PING_LIST_LOOP));
        }
    }
}

/// From `0x17b13b`: whether another list follows.
fn ping_next_list(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.eax = g.u32(at(c.esp, 0x1c))?;
    c.ecx = g.u32(at(c.esp, 0x20))?;
    c.esi = g.u32(at(c.edx, 0xc))?;
    c.eax = inc(c, c.eax);
    c.ecx = add(c, c.ecx, 4);
    cmp(c, c.eax, c.esi);
    g.set_u32(at(c.esp, 0x1c), c.eax)?;
    g.set_u32(at(c.esp, 0x20), c.ecx)?;
    Ok(less(c))
}

/// From `0x17b110`: copy the matrix into each event of one list, its scale
/// replaced by one. A cyclic list hands the header back once a wrap.
fn ping_events(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let mut events = 0u16;
    loop {
        c.edx = g.u32(at(c.ebx, 0x44))?;
        c.eax = and(c, c.eax, 0xffff);
        c.eax = imul(c, c.eax, 0x3c);
        c.eax = add(c, c.eax, c.edx);
        c.edx = at(c.eax, 8);
        c.eax = g.u32(at(c.eax, 4))?;
        cmp(c, c.eax, u32::MAX);
        c.ecx = 0xd;
        c.esi = c.ebp;
        c.edi = c.edx;
        rep_movsd(c, g)?;
        store_ss(c, g, c.edx, 0)?;
        if equal(c) {
            break;
        }
        events = events.wrapping_add(1);
        if events == 0 {
            return Ok(TransferAbi::resume(PING_EVENT_LOOP));
        }
    }
    c.edx = g.u32(at(c.esp, 0x10))?;
    if !ping_next_list(c, g)? {
        return ping_done(c, g);
    }
    ping_lists(c, g)
}

fn rep_movsd(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    const DF: u32 = 1 << 10;
    let step = if c.eflags & DF == 0 {
        4
    } else {
        4u32.wrapping_neg()
    };
    while c.ecx != 0 {
        let v = g.u32(c.esi)?;
        g.set_u32(c.edi, v)?;
        c.esi = c.esi.wrapping_add(step);
        c.edi = c.edi.wrapping_add(step);
        c.ecx -= 1;
    }
    Ok(())
}

pub(super) fn ping_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        PING_LIST_LOOP => ping_lists(c, g),
        PING_EVENT_LOOP => ping_events(c, g),
        _ => unknown(pc),
    }
}

fn ping_done(c: &mut CpuAbi, g: &mut Guest) -> Step {
    set_low8(&mut c.eax, 1);
    ping_leave(c, g)
}

fn ping_leave(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.ecx = pop(c, g)?;
    g.ret(c, 0xc)
}
