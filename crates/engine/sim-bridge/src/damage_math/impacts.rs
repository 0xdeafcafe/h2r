//! Impact globals, marker updates and the nearest-listener distance.

use super::cpu::*;
use runtime::{CpuAbi, Guest, TransferAbi};

const OBJECTS: u32 = 0x4e_0300;
const ALLOCATOR: u32 = 0x46_8758;
const FIRST: u32 = 0x51_ebfc;
const SECOND: u32 = 0x51_ec00;
const EFFECTS: u32 = 0x4e_d28c;

/// Call slot `offset` of the table the object at `ecx` begins with.
fn virtual_call(c: &mut CpuAbi, g: &mut Guest, table: u32, offset: u32, resume: u32) -> Step {
    let target = g.u32(at(table, offset))?;
    g.call(c, target, resume).map_err(Into::into)
}

pub(super) fn allocate(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(ALLOCATOR)?;
    c.eax = g.u32(c.ecx)?;
    push(c, g, c.ebx)?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    push(c, g, 0x1450)?;
    c.edi = c.ecx;
    virtual_call(c, g, c.eax, 0, 0x22_63d4)
}

fn initialise(c: &mut CpuAbi, g: &mut Guest, name: u32, count: u32, resume: u32) -> Step {
    push(c, g, c.edi)?;
    push(c, g, name)?;
    push(c, g, c.esi)?;
    c.ecx = zero(c);
    c.edx = count;
    c.ebx = 0x20;
    g.call(c, 0x16_b5f0, resume).map_err(Into::into)
}

fn mark(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    let flags = byte(g, at(c.esi, 0x2a))? | 4;
    set_byte(g, at(c.esi, 0x2a), flags)?;
    test8(c, flags);
    Ok(())
}

fn allocate_second(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(ALLOCATOR)?;
    c.edx = g.u32(c.ecx)?;
    push(c, g, 0x850)?;
    g.set_u32(FIRST, c.esi)?;
    c.edi = c.ecx;
    virtual_call(c, g, c.edx, 0, 0x22_640d)
}

fn allocate_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    g.set_u32(SECOND, c.esi)?;
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 0).map_err(Into::into)
}

pub(super) fn allocate_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x22_63d4 => {
            c.esi = c.eax;
            test(c, c.esi);
            if equal(c) {
                allocate_second(c, g)
            } else {
                initialise(c, g, 0x45_760c, 0xa0, 0x22_63f2)
            }
        }
        0x22_63f2 => {
            mark(c, g)?;
            allocate_second(c, g)
        }
        0x22_640d => {
            c.esi = c.eax;
            test(c, c.esi);
            if equal(c) {
                allocate_end(c, g)
            } else {
                initialise(c, g, 0x45_75fc, 0x40, 0x22_642b)
            }
        }
        _ => {
            mark(c, g)?;
            allocate_end(c, g)
        }
    }
}

/// Clear the pool `esi` names, keeping the flags of its owner test.
fn clear_pool(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.edx = g.u32(at(c.esi, 0x30))?;
    c.eax = zero(c);
    cmp(c, c.edx, c.ebx);
    c.ecx = 0x13;
    c.edi = c.esi;
    fill(c, g)
}

fn release(c: &mut CpuAbi, g: &mut Guest, resume: u32) -> Step {
    c.eax = g.u32(c.edx)?;
    push(c, g, c.esi)?;
    c.ecx = c.edx;
    virtual_call(c, g, c.eax, 4, resume)
}

pub(super) fn dispose(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ebx)?;
    push(c, g, c.esi)?;
    c.esi = g.u32(FIRST)?;
    c.edx = g.u32(at(c.esi, 0x30))?;
    push(c, g, c.edi)?;
    c.eax = zero(c);
    c.ebx = zero(c);
    cmp(c, c.edx, c.ebx);
    c.ecx = 0x13;
    c.edi = c.esi;
    fill(c, g)?;
    if !equal(c) {
        return release(c, g, 0x22_6465);
    }
    dispose_second(c, g)
}

fn dispose_second(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = g.u32(SECOND)?;
    clear_pool(c, g)?;
    if !equal(c) {
        return release(c, g, 0x22_6485);
    }
    dispose_end(c, g)
}

fn dispose_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    g.set_u32(FIRST, c.ebx)?;
    g.set_u32(SECOND, c.ebx)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 0).map_err(Into::into)
}

pub(super) fn dispose_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    if pc == 0x22_6465 {
        dispose_second(c, g)
    } else {
        dispose_end(c, g)
    }
}

pub(super) fn expire(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 8);
    push(c, g, c.ebx)?;
    c.ebx = c.eax;
    c.ecx = 1;
    let count = half(g, at(c.ebx, 8))?;
    cmp16(c, count, c.ecx);
    if !equal(c) {
        return expire_end(c, g);
    }
    let kind = byte(g, at(c.ebx, 0x10))?;
    set_low8(&mut c.eax, kind);
    cmp8(c, c.eax, c.ecx);
    if equal(c) {
        c.ecx = sx8(c.eax);
    }
    c.eax = sx8(c.eax);
    cmp(c, c.ecx, c.eax);
    if !equal(c) {
        return expire_end(c, g);
    }
    c.ecx = at(c.esp, 4);
    push(c, g, c.ecx)?;
    c.edx = at(c.esp, 0xc);
    push(c, g, c.edx)?;
    push(c, g, c.esi)?;
    push(c, g, c.ebx)?;
    g.call(c, 0x22_7990, 0x22_77e5).map_err(Into::into)
}

fn expire_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let count = half(g, at(c.ebx, 8))?;
    set_half(g, at(c.ebx, 8), count.wrapping_sub(1))?;
    dec(c, count, 16);
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 8);
    g.ret(c, 0).map_err(Into::into)
}

pub(super) fn expire_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x22_77e5 => {
            load_ss(c, g, 0, at(c.ebx, 0x14))?;
            c.ecx = c.ebx;
            g.call(c, 0x22_9430, 0x22_77f1).map_err(Into::into)
        }
        0x22_77f1 => {
            c.eax = g.u32(at(c.esp, 4))?;
            c.ecx = g.u32(at(c.esp, 8))?;
            push(c, g, c.eax)?;
            push(c, g, c.ecx)?;
            push(c, g, c.esi)?;
            g.call(c, 0x22_94a0, 0x22_7801).map_err(Into::into)
        }
        _ => expire_end(c, g),
    }
}

/// Flag the effect datum `eax` names in the pool at `data` for release.
fn retire(c: &mut CpuAbi, g: &mut Guest, data: u32) -> Fault {
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    let entry = at(data, c.eax.wrapping_mul(8).wrapping_add(4));
    let flags = byte(g, entry)? | 2;
    set_byte(g, entry, flags)?;
    test8(c, flags);
    c.eax = entry;
    Ok(())
}

pub(super) fn stop(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ebx)?;
    c.ebx = or(c, c.ebx, u32::MAX);
    test8(c, c.eax);
    if !equal(c) {
        c.eax = g.u32(at(c.esi, 0x30))?;
        cmp(c, c.eax, c.ebx);
        c.ecx = g.u32(EFFECTS)?;
        if !equal(c) {
            c.edx = g.u32(at(c.ecx, 0x44))?;
            retire(c, g, c.edx)?;
            g.set_u32(at(c.esi, 0x30), c.ebx)?;
        }
        c.eax = g.u32(at(c.esi, 0x34))?;
        cmp(c, c.eax, c.ebx);
        if !equal(c) {
            let pool = c.ecx;
            c.ecx = g.u32(at(pool, 0x44))?;
            retire(c, g, c.ecx)?;
            g.set_u32(at(c.esi, 0x34), c.ebx)?;
        }
    }
    let release = byte(g, at(c.esp, 8))?;
    set_low8(&mut c.eax, release);
    test8(c, release);
    if equal(c) {
        return stop_end(c, g);
    }
    push(c, g, c.edi)?;
    c.edi = g.u32(at(c.esi, 0x38))?;
    cmp(c, c.edi, c.ebx);
    if !equal(c) {
        push(c, g, 1)?;
        return g.call(c, 0x17_7260, 0x22_a0c1).map_err(Into::into);
    }
    stop_second(c, g)
}

fn stop_second(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = g.u32(at(c.esi, 0x3c))?;
    cmp(c, c.edi, c.ebx);
    if !equal(c) {
        push(c, g, 1)?;
        return g.call(c, 0x17_7260, 0x22_a0d2).map_err(Into::into);
    }
    stop_tail(c, g)
}

fn stop_tail(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    stop_end(c, g)
}

fn stop_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebx = pop(c, g)?;
    g.ret(c, 4).map_err(Into::into)
}

pub(super) fn stop_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    if pc == 0x22_a0c1 {
        g.set_u32(at(c.esi, 0x38), c.ebx)?;
        stop_second(c, g)
    } else {
        g.set_u32(at(c.esi, 0x3c), c.ebx)?;
        stop_tail(c, g)
    }
}

fn copy3(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.edx = g.u32(c.eax)?;
    c.ecx = c.esi;
    g.set_u32(c.ecx, c.edx)?;
    c.edx = g.u32(at(c.eax, 4))?;
    g.set_u32(at(c.ecx, 4), c.edx)?;
    c.eax = g.u32(at(c.eax, 8))?;
    g.set_u32(at(c.ecx, 8), c.eax).map_err(Into::into)
}

pub(super) fn follow(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.edi, 0x24))?;
    c.ecx = g.u32(0x51_e9b8)?;
    c.eax = and(c, c.eax, 0xffff);
    push(c, g, c.ebx)?;
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.ecx, 0x44))?;
    c.eax = c.eax.wrapping_mul(5);
    c.eax = shl(c, c.eax, 5);
    c.ecx = g.u32(at(at(c.eax, c.esi), 8))?;
    c.eax = add(c, c.eax, c.esi);
    c.ecx = and(c, c.ecx, 0xffff);
    c.edx = c.ecx.wrapping_mul(3);
    c.ecx = g.u32(OBJECTS)?;
    c.ecx = g.u32(at(c.ecx, 0x44))?;
    c.ebx = g.u32(at(c.ecx, c.edx.wrapping_mul(4).wrapping_add(8)))?;
    c.edx = at(c.ebx, 0x7c);
    c.esi = g.u32(c.edx)?;
    c.ecx = at(c.edi, 0x5c);
    g.set_u32(c.ecx, c.esi)?;
    c.esi = g.u32(at(c.edx, 4))?;
    g.set_u32(at(c.ecx, 4), c.esi)?;
    c.edx = g.u32(at(c.edx, 8))?;
    g.set_u32(at(c.ecx, 8), c.edx)?;
    c.eax = g.u32(at(c.eax, 8))?;
    c.esi = at(c.edi, 0x68);
    g.call(c, 0x0b_9dd0, 0x22_a506).map_err(Into::into)
}

pub(super) fn follow_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    if pc == 0x22_a506 {
        clear(c, 0);
        store_ss(c, g, 0, at(c.edi, 0x40))?;
        store_ss(c, g, 0, at(c.edi, 0x44))?;
        c.esi = at(c.edi, 0x50);
        c.eax = at(c.ebx, 0x88);
        copy3(c, g)?;
        c.eax = c.esi;
        return g.call(c, 0x03_0bf0, 0x22_a535).map_err(Into::into);
    }
    let empty = g.u32(0x45_dbd8)?;
    ucomiss(c, 0x22a535, 0, empty)?;
    let ah = lahf(c);
    test8(c, ah & 0x44);
    if !parity(c) {
        c.ebx = add(c, c.ebx, 0x70);
        c.ecx = g.u32(c.ebx)?;
        g.set_u32(c.esi, c.ecx)?;
        c.edx = g.u32(at(c.ebx, 4))?;
        g.set_u32(at(c.esi, 4), c.edx)?;
        c.eax = g.u32(at(c.ebx, 8))?;
        g.set_u32(at(c.esi, 8), c.eax)?;
    }
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 0).map_err(Into::into)
}

/// The least squared distance from the point at `ebx` to a player's camera.
pub(super) fn nearest_listener(c: &mut CpuAbi, g: &mut Guest) -> Step {
    load_ss(c, g, 0, 0x44_a36c)?;
    push(c, g, c.ebp)?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.edi = g.u32(0x4e_8c24)?;
    c.eax = or(c, c.eax, u32::MAX);
    'next: loop {
        c.eax = inc(c, c.eax);
        if sign(c) {
            break;
        }
        c.esi = g.u32(at(c.edi, 0x38))?;
        cmp(c, c.eax, c.esi);
        if !less(c) {
            break;
        }
        c.edx = g.u32(at(c.edi, 0x48))?;
        loop {
            c.ecx = c.eax;
            c.ecx = and(c, c.ecx, 0x1f);
            c.ebp = 1;
            c.ebp = shl(c, c.ebp, c.ecx);
            c.ecx = c.eax;
            c.ecx = sar(c, c.ecx, 5);
            let used = g.u32(at(c.edx, c.ecx.wrapping_mul(4)))?;
            test(c, used & c.ebp);
            if !equal(c) {
                break;
            }
            c.eax = inc(c, c.eax);
            cmp(c, c.eax, c.esi);
            if !less(c) {
                break 'next;
            }
        }
        cmp(c, c.eax, u32::MAX);
        if equal(c) {
            break;
        }
        c.ecx = g.u32(at(c.edi, 0x24))?;
        c.edx = g.u32(at(c.edi, 0x44))?;
        c.ecx = imul(c, c.ecx, c.eax);
        c.ecx = add(c, c.ecx, c.edx);
        if equal(c) {
            break;
        }
        let user = half(g, at(c.ecx, 0x28))?;
        set_low16(&mut c.ecx, user);
        cmp16(c, user, 0xffff);
        if equal(c) {
            continue;
        }
        c.ecx = sx16(c.ecx);
        c.edx = zero(c);
        cmp(c, c.ecx, u32::MAX);
        if !equal(c) {
            let team = half(g, 0x46_86c4)?;
            cmp16(c, team, 0xffff);
            if !equal(c) {
                c.ecx = imul(c, c.ecx, 0x358);
                c.ecx = add(c, c.ecx, 0x4e_9bd4);
                c.edx = at(c.ecx, 0xb8);
            }
        }
        load_ss(c, g, 2, c.edx)?;
        load_ss(c, g, 3, at(c.edx, 4))?;
        load_ss(c, g, 1, at(c.edx, 8))?;
        for (r, offset, pc) in [(2, 0, 0x22a5f2), (3, 4, 0x22a5f6), (1, 8, 0x22a5fb)] {
            let point = g.u32(at(c.ebx, offset))?;
            subss(c, pc, r, point)?;
        }
        c.edx = g.u32(at(c.esp, 0x10))?;
        let target = g.u32(at(0x22_a638, c.edx.wrapping_mul(4)))?;
        if target != 0x22_a60b {
            return Ok(TransferAbi::jump(target));
        }
        movaps(c, 4, 2);
        between(c, 0x22a60e, mulss, 4, 2)?;
        between(c, 0x22a612, mulss, 1, 1)?;
        movaps(c, 2, 3);
        between(c, 0x22a619, addss, 1, 4)?;
        between(c, 0x22a61d, mulss, 2, 3)?;
        between(c, 0x22a621, addss, 1, 2)?;
        between(c, 0x22a625, comiss, 1, 0)?;
        if !above(c) {
            movaps(c, 0, 1);
        }
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    g.ret(c, 4).map_err(Into::into)
}
