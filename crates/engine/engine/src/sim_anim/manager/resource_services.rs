//! Cache placement, read submission, retry and outstanding-read count.
//! These share the allocator's block table with the frame service.
use super::*;
use crate::sim_native::sub_flags;
use crate::sim_physics::{arithmetic, byte, logic};

const CACHE: u32 = 0x4e3b54;
const PLACED: u32 = 0x4e3b48;
// The page pool's allocate and renumber: Rust entries
// (`sim_bridge::sim_page_pool`, docs/engine/sim-effects/page-pool.md) the
// transfers reach; their callbacks below are guest calls from that Rust.
const ALLOCATE: u32 = 0x13d370;
const RENORMALISE: u32 = 0x13d230;
const ALLOCATE_DATUM: u32 = 0x16b910;
const SUBMIT: u32 = 0x213760;
const WAIT: u32 = 0x1237a0;

// The allocator invokes the callback pointers installed by ensure.
const BLOCK_CALLBACK: u32 = 0x1238f0;
const RETRY_COMPLETE_CALLBACK: u32 = 0x1238b0;

pub const GUEST_CALLS: &[u32] = &[
    ALLOCATE, RENORMALISE, ALLOCATE_DATUM, SUBMIT, WAIT, BLOCK_CALLBACK, RETRY_COMPLETE_CALLBACK,
];

pub(super) const BODIES: &[Body] = &[
    body!(0x1234a0, 0x123545, &[0x1234b6, 0x1234f7, 0x123525], ensure),
    body!(0x123550, 0x1235a6, &[0x12356f, 0x123581], place),
    body!(0x1235b0, 0x123671, &[0x12362e, 0x12363e], read),
    body!(0x123970, 0x1239cb, &[], started),
];

fn inc(c: &mut CpuAbi, value: u32) -> u32 {
    let cf = c.eflags & 1;
    let defined = c.eflags_defined & 1;
    let value = arithmetic(c, value, 1, false);
    c.eflags = (c.eflags & !1) | cf;
    c.eflags_defined = (c.eflags_defined & !1) | defined;
    value
}

fn ensure(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    match pc {
        0x1234a0 => {
            c.ecx = g.u32(CACHE)?;
            push(c, g, c.ebp)?;
            c.ebp = g.u32(at(c.esp, 8))?;
            c.eax = g.u32(at(c.ebp, 4))?;
            for v in [c.ebx, c.eax, c.ecx] {
                push(c, g, v)?;
            }
            return g.call(c, ALLOCATE, 0x1234b6);
        }
        0x1234b6 => {
            sub_flags(c, c.eax, u32::MAX, 32);
            if c.eax == u32::MAX {
                let retry = g.u8(at(c.esp, 12))?;
                c.ecx = byte(c.ecx, retry);
                logic(c, u32::from(retry), 0x80);
                if retry != 0 {
                    push(c, g, c.esi)?;
                    c.esi = g.u32(CACHE)?;
                    push(c, g, c.edi)?;
                    g.set_u32(at(c.esi, 0x20), BLOCK_CALLBACK)?;
                    g.set_u32(at(c.esi, 0x24), 0)?;
                    c.edi = 3;
                    return retry_allocate(c, g);
                }
            }
        }
        0x1234f7 => return reset_bounds(c, g),
        0x123525 => {
            c.esi = g.u32(CACHE)?;
            c.edi = c.edi.wrapping_sub(1);
            sub_flags(c, c.eax, u32::MAX, 32);
            if c.eax == u32::MAX {
                return retry_allocate(c, g);
            }
            restore_callbacks(c, g)?;
        }
        _ => return Err(bad(pc)),
    }
    c.ebp = pop(c, g)?;
    g.ret(c, 8)
}

fn restore_callbacks(c: &mut CpuAbi, g: &mut Bus<'_>) -> Result<(), GuestFault> {
    c.edi = pop(c, g)?;
    g.set_u32(at(c.esi, 0x20), BLOCK_CALLBACK)?;
    g.set_u32(at(c.esi, 0x24), RETRY_COMPLETE_CALLBACK)?;
    c.esi = pop(c, g)?;
    Ok(())
}

fn retry_allocate(c: &mut CpuAbi, g: &mut Bus<'_>) -> sim_native::Result {
    logic(c, c.edi, 1 << 31);
    if (c.edi as i32) <= 0 {
        restore_callbacks(c, g)?;
        c.ebp = pop(c, g)?;
        return g.ret(c, 8);
    }
    c.eax = g.u32(at(c.esi, 0x38))?;
    sub_flags(c, c.eax, 0x7fff_ffff, 32);
    if c.eax == 0x7fff_ffff {
        c.eax = c.esi;
        return g.call(c, RENORMALISE, 0x1234f7);
    }
    c.eax = inc(c, c.eax);
    g.set_u32(at(c.esi, 0x38), c.eax)?;
    reset_bounds(c, g)
}

fn reset_bounds(c: &mut CpuAbi, g: &mut Bus<'_>) -> sim_native::Result {
    c.edx = 0x7fff_ffff;
    for i in 0..8 {
        g.set_u32(at(c.esi, 0x44 + i * 4), c.edx)?;
    }
    c.eax = g.u32(at(c.ebp, 4))?;
    for value in [c.ebx, c.eax, c.esi] {
        push(c, g, value)?;
    }
    g.call(c, ALLOCATE, 0x123525)
}

fn place(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    match pc {
        0x123550 => {
            c.ecx = g.u32(at(c.edi, 4))?;
            c.edx = g.u32(CACHE)?;
            push(c, g, c.ebx)?;
            push(c, g, c.esi)?;
            c.eax = g.u32(at(0x468818, c.eax.wrapping_mul(12)))?;
            for value in [c.eax, c.ecx, c.edx] {
                push(c, g, value)?;
            }
            c.ebx = 0;
            logic(c, 0, 1 << 31);
            return g.call(c, ALLOCATE, 0x12356f);
        }
        0x12356f => {
            c.esi = c.eax;
            sub_flags(c, c.esi, u32::MAX, 32);
            if c.esi != u32::MAX {
                c.edx = g.u32(PLACED)?;
                return g.call(c, ALLOCATE_DATUM, 0x123581);
            }
            c.esi = pop(c, g)?;
            c.eax = c.ebx;
        }
        0x123581 => {
            c.ecx = g.u32(at(c.edx, 0x44))?;
            c.eax = arithmetic(c, (c.eax & 0xffff) << 4, c.ecx, false);
            g.set_u8(at(c.eax, 4), c.ebx as u8)?;
            g.set_u32(at(c.eax, 8), u32::MAX)?;
            g.set_u32(at(c.eax, 12), c.edi)?;
            g.set_u32(at(c.edi, 12), c.esi)?;
            c.esi = pop(c, g)?;
        }
        _ => return Err(bad(pc)),
    }
    c.ebx = pop(c, g)?;
    g.ret(c, 0)
}

fn read(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    match pc {
        0x1235b0 => {
            c.ecx = g.u32(CACHE)?;
            c.esp = c.esp.wrapping_sub(8);
            for value in [c.ebx, c.ebp, c.esi] {
                push(c, g, value)?;
            }
            c.esi = g.u32(at(c.esp, 0x1c))?;
            push(c, g, c.edi)?;
            c.edi = c.eax;
            c.edx = g.u32(at(c.edi, 12))?;
            g.set_u8(at(c.edi, 4), 0)?;
            c.ebp = g.u32(at(c.ecx, 0x64))?;
            c.eax = g.u32(at(c.edx, 12))? & 0xffff;
            c.ebp = g.u32(at(c.ebp, 0x44))?;
            c.ecx = g.u32(at(c.ecx, 0x34))?;
            c.ebx = at(c.edi, 4);
            let block = g.u32(at(c.ebp, c.eax * 24 + 8))?;
            c.eax = block.wrapping_shl(c.ecx).wrapping_add(g.u32(0x4e3b50)?);
            c.ecx = g.u32(at(c.edx, 4))?.wrapping_add(0x1ff) & !0x1ff;
            g.set_u8(c.ebx, 0)?;
            let triple = c.esi.wrapping_mul(3);
            c.esi = triple << 2;
            logic(c, c.esi, 1 << 31);
            c.eflags |= (triple >> 30) & 1;
            c.eflags_defined &= !0x800;
            c.ebp = g.u32(at(0x468810, c.esi))?;
            g.set_u32(at(c.esp, 0x10), c.ebp)?;
            c.ebp = g.u32(at(c.edx, 8))?;
            c.edx = g.u32(c.edx)?;
            g.set_u32(at(c.esp, 0x14), c.edx)?;
            c.edx = g.u32(at(c.esp, 0x10))?;
            for value in [c.edx, 6, c.ebx, 0, c.eax, c.ecx] {
                push(c, g, value)?;
            }
            c.ecx = c.ebp;
            return g.call(c, SUBMIT, 0x12362e);
        }
        0x12362e => {
            g.set_u32(at(c.edi, 8), c.eax)?;
            c.eax = g.u32(at(c.esp, 0x20))?;
            logic(c, c.eax, 1 << 31);
            if c.eax == 0 {
                return g.call(c, WAIT, 0x12363e);
            }
        }
        0x12363e => {}
        _ => return Err(bad(pc)),
    }
    c.ecx = g.u32(CACHE)?;
    c.edx = g.u32(at(c.ecx, 0x38))?;
    c.ebx = g.u32(at(0x468814, c.esi))?;
    c.eax = g.u32(at(c.edi, 12))?;
    c.eax = g.u32(at(c.eax, 12))?;
    c.ecx = g.u32(at(c.ecx, 0x64))?;
    c.ecx = g.u32(at(c.ecx, 0x44))?;
    c.edi = pop(c, g)?;
    c.edx = c.edx.wrapping_sub(c.ebx);
    c.esi = pop(c, g)?;
    c.eax = (c.eax & 0xffff) * 3;
    c.ebp = pop(c, g)?;
    g.set_u32(at(c.ecx, c.eax * 8 + 0x14), c.edx)?;
    c.ebx = pop(c, g)?;
    c.esp = arithmetic(c, c.esp, 8, false);
    g.ret(c, 8)
}

fn started(c: &mut CpuAbi, g: &mut Bus<'_>, _: u32) -> sim_native::Result {
    push(c, g, c.ebx)?;
    c.ebx = g.u32(PLACED)?;
    for value in [c.ebp, c.esi] {
        push(c, g, value)?;
    }
    c.eax = 0;
    push(c, g, c.edi)?;
    c.edx = u32::MAX;
    logic(c, c.edx, 1 << 31);
    'scan: loop {
        c.edx = inc(c, c.edx);
        if (c.edx as i32) < 0 {
            break;
        }
        c.edi = g.u32(at(c.ebx, 0x38))?;
        sub_flags(c, c.edx, c.edi, 32);
        if (c.edx as i32) >= c.edi as i32 {
            break;
        }
        c.esi = g.u32(at(c.ebx, 0x48))?;
        loop {
            c.ebp = 1u32 << (c.edx & 31);
            c.ecx = ((c.edx as i32) >> 5) as u32;
            let set = g.u32(at(c.esi, c.ecx.wrapping_mul(4)))? & c.ebp;
            logic(c, set, 1 << 31);
            if set != 0 {
                break;
            }
            c.edx = inc(c, c.edx);
            sub_flags(c, c.edx, c.edi, 32);
            if c.edx as i32 >= c.edi as i32 {
                break 'scan;
            }
        }
        sub_flags(c, c.edx, u32::MAX, 32);
        if c.edx == u32::MAX {
            break;
        }
        c.ecx = g.u32(at(c.ebx, 0x24))?.wrapping_mul(c.edx);
        c.esi = g.u32(at(c.ebx, 0x44))?;
        c.ecx = arithmetic(c, c.ecx, c.esi, false);
        if c.ecx == 0 {
            break;
        }
        let complete = g.u8(at(c.ecx, 4))?;
        sub_flags(c, u32::from(complete), 0, 8);
        if complete == 0 {
            c.eax = inc(c, c.eax);
        }
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 0)
}
