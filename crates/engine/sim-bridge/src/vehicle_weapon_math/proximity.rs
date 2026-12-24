//! The two proximity searches: a vehicle near a fast object (`0x0f7a60`) and
//! near a driven marker (`0x0f7ca0`). Each collects the positions of the
//! scenario's listed objects, then walks an object iterator.

use runtime::{CpuAbi, Guest, TransferAbi};

use super::cpu::*;

const OBJECTS: u32 = 0x4e_0300;
const SCENARIO: u32 = 0x4e_8c24;
const RADIUS_SQUARED: u32 = 0x44_5420;
const ONE: u32 = 0x45_dbc0;
const NEXT_OBJECT: u32 = 0x0b_aeb0;
/// The object walks' loop headers. Each walk counts in 16 bits against a
/// 32-bit total, so a total past `0x7fff` never ends. As a lifted loop does
/// at its back-edge, the walk then hands the header back to dispatch, once a
/// wrap, where the thread can be interrupted or preempted.
const WALK_MOVING: u32 = 0x0f_7b20;
const WALK_DRIVEN: u32 = 0x0f_7d60;

fn object(g: &Guest, c: &mut CpuAbi, datum: u32, headers: u32) -> Fault<u32> {
    let index = and(c, datum, 0xffff).wrapping_mul(3);
    g.u32(at(headers, index.wrapping_mul(4).wrapping_add(8)))
}

/// The registers each search walks the placement mask with.
#[derive(Clone, Copy, PartialEq)]
enum Walk {
    /// `0x0f7a60`: the count in `esi`, the bit in `ebp`, which held the table.
    Moving,
    /// `0x0f7ca0`: the count in `edi`, the bit in `ebx`.
    Driven,
}

/// From a cursor in `eax`, stop at the next set bit of the scenario's
/// placement mask. `false` once the list is exhausted.
fn next_placement(c: &mut CpuAbi, g: &mut Guest, walk: Walk) -> Fault<bool> {
    test(c, c.eax);
    if less(c) {
        return Ok(false);
    }
    let table = c.ebp;
    let count = g.u32(at(table, 0x38))?;
    match walk {
        Walk::Moving => c.esi = count,
        Walk::Driven => c.edi = count,
    }
    cmp(c, c.eax, count);
    if !less(c) {
        return Ok(false);
    }
    c.edx = g.u32(at(table, 0x48))?;
    loop {
        c.ecx = c.eax;
        c.ecx = and(c, c.ecx, 0x1f);
        let bit = shl(c, 1, c.ecx);
        match walk {
            Walk::Moving => c.ebp = bit,
            Walk::Driven => c.ebx = bit,
        }
        c.ecx = c.eax;
        c.ecx = sar(c, c.ecx, 5);
        let word = g.u32(at(c.edx, c.ecx.wrapping_mul(4)))?;
        test(c, word & bit);
        if !equal(c) {
            return Ok(true);
        }
        c.eax = inc(c, c.eax);
        cmp(c, c.eax, count);
        if !less(c) {
            return Ok(false);
        }
    }
}

/// The `eax`th element of the placement block in `ecx`; `false` when null.
fn placement(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.ecx = g.u32(at(c.ebp, 0x24))?;
    c.edx = g.u32(at(c.ebp, 0x44))?;
    c.ecx = imul(c, c.ecx, c.eax);
    c.ecx = add(c, c.ecx, c.edx);
    Ok(!equal(c))
}

// ---- 0x0f7a60 ----

/// `0x0f7a60(stack: out datum) -> al`; `ret 4`.
pub(super) fn near_moving(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x114);
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(SCENARIO)?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.ebx = zero(c);
    c.esi = or(c, c.esi, u32::MAX);
    c.edi = at(c.esp, 0x64);
    collect_moving(c, g)
}

/// From `0x0f7a80`: gather up to sixteen unparented listed objects.
fn collect_moving(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        c.eax = at(c.esi, 1);
        if !next_placement(c, g, Walk::Moving)? {
            break;
        }
        cmp(c, c.eax, u32::MAX);
        if equal(c) {
            break;
        }
        c.ebp = g.u32(SCENARIO)?;
        let found = placement(c, g)?;
        c.esi = c.eax;
        if !found {
            break;
        }
        cmp(c, c.ebx, 0x10);
        if !less(c) {
            break;
        }
        c.eax = g.u32(at(c.ecx, 0x2c))?;
        cmp(c, c.eax, u32::MAX);
        if equal(c) {
            continue;
        }
        c.edx = g.u32(OBJECTS)?;
        c.edx = g.u32(at(c.edx, 0x44))?;
        c.eax = and(c, c.eax, 0xffff);
        c.eax = c.eax.wrapping_mul(3);
        c.eax = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
        let parent = g.u32(at(c.eax, 0x14))?;
        cmp(c, parent, u32::MAX);
        if !equal(c) {
            continue;
        }
        c.eax = g.u32(at(c.ecx, 0x2c))?;
        g.set_u32(at(c.esp, c.ebx.wrapping_mul(4).wrapping_add(0x24)), c.eax)?;
        c.eax = and(c, c.eax, 0xffff);
        c.ecx = c.eax.wrapping_mul(3);
        c.edx = g.u32(at(c.edx, c.ecx.wrapping_mul(4).wrapping_add(8)))?;
        c.edx = add(c, c.edx, 0x30);
        c.ecx = g.u32(c.edx)?;
        c.eax = c.edi;
        g.set_u32(c.eax, c.ecx)?;
        c.ecx = g.u32(at(c.edx, 4))?;
        c.edx = g.u32(at(c.edx, 8))?;
        g.set_u32(at(c.eax, 4), c.ecx)?;
        c.ebx = inc(c, c.ebx);
        g.set_u32(at(c.eax, 8), c.edx)?;
        c.edi = add(c, c.edi, 0xc);
    }
    test(c, c.ebx);
    if less_or_equal(c) {
        return leave_empty(c, g, 0x114);
    }
    c.eax = at(c.esp, 0x14);
    push(c, g, c.eax)?;
    g.set_u32(at(c.esp, 0x24), 0x8686_8686)?;
    g.set_u32(at(c.esp, 0x18), 2)?;
    g.set_u8(at(c.esp, 0x1c), 0)?;
    set_u16(g, at(c.esp, 0x1e), 0)?;
    g.set_u32(at(c.esp, 0x20), u32::MAX)?;
    g.call(c, NEXT_OBJECT, 0x0f_7ae6)
}

fn leave_empty(c: &mut CpuAbi, g: &mut Guest, frame: u32) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    set_low8(&mut c.eax, 0);
    test8(c, 0);
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, frame);
    g.ret(c, 4)
}

/// Squared length of `xmm2..xmm0` into `xmm[sum]`.
fn length_squared(c: &mut CpuAbi, sum: usize) -> Fault {
    movaps(c, sum, 2);
    mulss(c, sum, low_ss(c, 2))?;
    movaps(c, 2, 1);
    mulss(c, 2, low_ss(c, 1))?;
    movaps(c, 1, 0);
    addss(c, sum, low_ss(c, 2))?;
    mulss(c, 1, low_ss(c, 0))?;
    addss(c, sum, low_ss(c, 1))
}

/// Load the object's position less the `edx`th gathered one.
fn offset(c: &mut CpuAbi, g: &Guest, positions: u32) -> Fault {
    for (register, offset) in [(2, 0x38), (1, 0x34), (0, 0x30)] {
        let v = g.u32(at(c.eax, offset))?;
        load_ss(c, register, v);
    }
    c.ecx = c.edx.wrapping_mul(3);
    let base = at(c.esp, c.ecx.wrapping_mul(4).wrapping_add(positions));
    for (register, offset) in [(2, 8), (1, 4), (0, 0)] {
        let v = g.u32(at(base, offset))?;
        subss(c, register, v)?;
    }
    c.ecx = base;
    Ok(())
}

pub(super) fn near_moving_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    if pc == WALK_MOVING {
        return walk_moving(c, g);
    }
    test(c, c.eax);
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    if pc == 0x0f_7ae6 {
        if equal(c) {
            return leave_empty(c, g, 0x114);
        }
        let v = g.u32(RADIUS_SQUARED)?;
        load_ss(c, 3, v);
        let v = g.u32(ONE)?;
        load_ss(c, 4, v);
    } else if equal(c) {
        return leave_empty(c, g, 0x114);
    }
    c.ebp = zero(c);
    test(c, c.ebx);
    if !less_or_equal(c) {
        c.ecx = g.u32(OBJECTS)?;
        c.esi = g.u32(at(c.ecx, 0x44))?;
        c.edi = g.u32(at(c.esp, 0x1c))?;
        c.edx = zero(c);
        return walk_moving(c, g);
    }
    next_moving(c, g)
}

/// From `0x0f7b20`: the gathered objects against the iterated one.
fn walk_moving(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        c.ecx = g.u32(at(c.esp, c.edx.wrapping_mul(4).wrapping_add(0x24)))?;
        c.ecx = object(g, c, c.ecx, c.esi)?;
        let v = g.u32(at(c.ecx, 0x14))?;
        cmp(c, v, c.edi);
        if !equal(c) {
            offset(c, g, 0x64)?;
            length_squared(c, 5)?;
            comiss(c, 3, low_ss(c, 5))?;
            if above(c) {
                for (register, offset) in [(2, 0x88), (1, 0x8c), (0, 0x90)] {
                    let v = g.u32(at(c.eax, offset))?;
                    load_ss(c, register, v);
                }
                length_squared(c, 5)?;
                comiss(c, 5, low_ss(c, 4))?;
                if !below(c) {
                    return found_moving(c, g);
                }
            }
        }
        c.ebp = inc(c, c.ebp);
        c.edx = sx16(c.ebp);
        cmp(c, c.edx, c.ebx);
        if !less(c) {
            return next_moving(c, g);
        }
        if c.ebp as u16 == 0 {
            return Ok(TransferAbi::resume(WALK_MOVING));
        }
    }
}

/// From `0x0f7bce`: ask the iterator for the next object.
fn next_moving(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = at(c.esp, 0x14);
    push(c, g, c.edx)?;
    g.call(c, NEXT_OBJECT, 0x0f_7bd8)
}

fn found_moving(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 0x128))?;
    g.set_u32(c.eax, c.edi)?;
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    set_low8(&mut c.eax, 1);
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x114);
    g.ret(c, 4)
}

// ---- 0x0f7ca0 ----

/// `0x0f7ca0(stack: out datum) -> al`; `ret 4`.
pub(super) fn near_driven(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x118);
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(SCENARIO)?;
    push(c, g, c.esi)?;
    c.ebx = zero(c);
    push(c, g, c.edi)?;
    c.edx = or(c, c.edx, u32::MAX);
    c.esi = at(c.esp, 0x68);
    collect_driven(c, g)
}

/// From `0x0f7cb9`: gather every listed object, with no bound on the list.
fn collect_driven(c: &mut CpuAbi, g: &mut Guest) -> Step {
    'gather: loop {
        g.set_u32(at(c.esp, 0x10), c.ebx)?;
        loop {
            c.eax = at(c.edx, 1);
            if !next_placement(c, g, Walk::Driven)? {
                break;
            }
            cmp(c, c.eax, u32::MAX);
            if equal(c) {
                break;
            }
            let found = placement(c, g)?;
            c.edx = c.eax;
            if !found {
                break;
            }
            c.eax = g.u32(at(c.ecx, 0x2c))?;
            cmp(c, c.eax, u32::MAX);
            c.ebx = g.u32(at(c.esp, 0x10))?;
            if equal(c) {
                continue;
            }
            c.ecx = g.u32(OBJECTS)?;
            c.ecx = g.u32(at(c.ecx, 0x44))?;
            g.set_u32(at(c.esp, c.ebx.wrapping_mul(4).wrapping_add(0x28)), c.eax)?;
            c.eax = and(c, c.eax, 0xffff);
            c.eax = c.eax.wrapping_mul(3);
            c.eax = g.u32(at(c.ecx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
            c.eax = add(c, c.eax, 0x30);
            c.edi = g.u32(c.eax)?;
            c.ecx = c.esi;
            g.set_u32(c.ecx, c.edi)?;
            c.edi = g.u32(at(c.eax, 4))?;
            c.eax = g.u32(at(c.eax, 8))?;
            g.set_u32(at(c.ecx, 4), c.edi)?;
            c.ebx = inc(c, c.ebx);
            g.set_u32(at(c.ecx, 8), c.eax)?;
            c.esi = add(c, c.esi, 0xc);
            continue 'gather;
        }
        // Also where the walk ran out before a bit: `ebx` then already
        // holds the stored count.
        c.ebx = g.u32(at(c.esp, 0x10))?;
        break;
    }
    test(c, c.ebx);
    if less_or_equal(c) {
        return leave_empty(c, g, 0x118);
    }
    c.ecx = at(c.esp, 0x18);
    push(c, g, c.ecx)?;
    g.set_u32(at(c.esp, 0x28), 0x8686_8686)?;
    g.set_u32(at(c.esp, 0x1c), 2)?;
    g.set_u8(at(c.esp, 0x20), 0)?;
    set_u16(g, at(c.esp, 0x22), 0)?;
    g.set_u32(at(c.esp, 0x24), u32::MAX)?;
    g.call(c, NEXT_OBJECT, 0x0f_7d2a)
}

pub(super) fn near_driven_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    if pc == WALK_DRIVEN {
        return walk_driven(c, g);
    }
    test(c, c.eax);
    g.set_u32(at(c.esp, 0x14), c.eax)?;
    if equal(c) {
        return leave_empty(c, g, 0x118);
    }
    if pc == 0x0f_7d2a {
        let v = g.u32(RADIUS_SQUARED)?;
        load_ss(c, 3, v);
    }
    test(c, c.ebx);
    g.set_u32(at(c.esp, 0x10), 0)?;
    if !less_or_equal(c) {
        c.edx = g.u32(OBJECTS)?;
        c.edi = g.u32(at(c.edx, 0x44))?;
        c.edx = zero(c);
        return walk_driven(c, g);
    }
    next_driven(c, g)
}

/// From `0x0f7d60`: the gathered objects against the iterated one.
fn walk_driven(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        c.ecx = g.u32(at(c.esp, c.edx.wrapping_mul(4).wrapping_add(0x28)))?;
        c.esi = g.u32(at(c.esp, 0x20))?;
        c.ecx = object(g, c, c.ecx, c.edi)?;
        c.ecx = g.u32(at(c.ecx, 0x14))?;
        cmp(c, c.ecx, c.esi);
        if !equal(c) {
            offset(c, g, 0x68)?;
            length_squared(c, 4)?;
            comiss(c, 3, low_ss(c, 4))?;
            if above(c) && has_driver(c, g)? {
                return found_driven(c, g);
            }
        }
        c.ecx = g.u32(at(c.esp, 0x10))?;
        c.ecx = inc(c, c.ecx);
        c.edx = sx16(c.ecx);
        cmp(c, c.edx, c.ebx);
        g.set_u32(at(c.esp, 0x10), c.ecx)?;
        if !less(c) {
            return next_driven(c, g);
        }
        if c.ecx as u16 == 0 {
            return Ok(TransferAbi::resume(WALK_DRIVEN));
        }
    }
}

/// From `0x0f7e21`: ask the iterator for the next object.
fn next_driven(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = at(c.esp, 0x18);
    push(c, g, c.eax)?;
    g.call(c, NEXT_OBJECT, 0x0f_7e2b)
}

/// From `0x0f7dca`: whether the object's flag is set and one of its `+0x120`
/// elements holds a nonzero index above bit 2.
fn has_driver(c: &mut CpuAbi, g: &Guest) -> Fault<bool> {
    let flags = g.u8(at(c.eax, 0x10a))? >> 2;
    set_low8(&mut c.edx, u32::from(flags));
    test8(c, flags & 1);
    if equal(c) {
        return Ok(false);
    }
    c.ecx = sx16(u32::from(g.u16(at(c.eax, 0x120))?));
    c.esi = sx16(u32::from(g.u16(at(c.eax, 0x122))?));
    c.ecx = shr(c, c.ecx, 3);
    c.esi = add(c, c.esi, c.eax);
    c.edx = zero(c);
    test(c, c.ecx);
    if less_or_equal(c) {
        return Ok(false);
    }
    c.esi = add(c, c.esi, 4);
    loop {
        c.ebp = zero(c);
        let v = g.u16(c.esi)?;
        set_low16(&mut c.ebp, u32::from(v));
        test(c, c.ebp & 0xfff8);
        if !equal(c) {
            return Ok(true);
        }
        c.edx = inc(c, c.edx);
        c.esi = add(c, c.esi, 8);
        cmp(c, c.edx, c.ecx);
        if !less(c) {
            return Ok(false);
        }
    }
}

fn found_driven(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(c.esp, 0x12c))?;
    c.edx = g.u32(at(c.esp, 0x20))?;
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    g.set_u32(c.ecx, c.edx)?;
    set_low8(&mut c.eax, 1);
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x118);
    g.ret(c, 4)
}
