//! King of the Hill's geometry: the hill's spline control points, the
//! Bezier point between them, and the marker over the hill.

use super::cpu::*;
use runtime::{CpuAbi, Guest};

const USERS: u32 = 0x004e_8c20;
const PLAYERS: u32 = 0x004e_8c24;
const UNIT_CENTER: u32 = 0x000b_9dd0;
const HILL_COLOR: u32 = 0x002b_e3b0;
const ADD_NAV_POINT: u32 = 0x0024_e59f;
const ZERO_VECTOR: u32 = 0x0046_8788;
const HALF: u32 = 0x0045_dbbc;
const ONE: u32 = 0x0045_dbc0;
const FLOOR: u32 = 0x0045_dbd8;
const RAISE: u32 = 0x0045_dc68;

/// `movss xmm, [a]`.
fn load(c: &mut CpuAbi, g: &Guest, r: usize, addr: u32) -> Fault {
    load_ss(c, r, g.u32(addr)?);
    Ok(())
}

/// `[out + slot] = [a] + [b]` for the three coordinates through `r`.
fn sum_point(
    c: &mut CpuAbi,
    g: &mut Guest,
    r: usize,
    a: u32,
    b: u32,
    out: u32,
    pcs: [u32; 3],
) -> Fault {
    for (offset, pc) in [0, 4, 8].into_iter().zip(pcs) {
        load(c, g, r, at(a, offset))?;
        addss(c, pc, r, g.u32(at(b, offset))?)?;
        store_ss(c, g, at(out, offset), r)?;
    }
    Ok(())
}

pub(super) fn spline_points(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ebx)?;
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.esp, 0xc))?;
    c.edx = add(c, c.edx, c.edx);
    push(c, g, c.edi)?;
    c.edi = c.ecx;
    c.ecx = c.edx.wrapping_sub(1);
    test(c, c.ecx);
    c.ebx = c.edx.wrapping_add(2);
    if (c.ecx as i32) < 0 {
        c.ecx = add(c, c.ecx, g.u32(at(c.esi, 0x60))?);
    }
    c.esi = g.u32(at(c.esi, 0x60))?;
    cmp(c, c.ebx, c.esi);
    if !less(c) {
        c.ebx = sub(c, c.ebx, c.esi);
    }
    c.ecx = c.ecx.wrapping_mul(3);
    c.esi = at(c.edi, c.ecx.wrapping_mul(4));
    c.ecx = c.edx.wrapping_mul(3);
    let point = at(c.edi, c.ecx.wrapping_mul(4));

    // The first point: the midpoint of the pair, halved in place.
    load(c, g, 0, point)?;
    addss(c, 0x002b_dd9f, 0, g.u32(c.esi)?)?;
    store_ss(c, g, c.eax, 0)?;
    load(c, g, 0, at(point, 4))?;
    addss(c, 0x002b_ddad, 0, g.u32(at(c.esi, 4))?)?;
    load(c, g, 1, c.eax)?;
    store_ss(c, g, at(c.eax, 4), 0)?;
    load(c, g, 0, at(point, 8))?;
    addss(c, 0x002b_ddc1, 0, g.u32(at(c.esi, 8))?)?;
    store_ss(c, g, at(c.eax, 8), 0)?;
    load(c, g, 0, HALF)?;
    c.ecx = point;
    mulss(c, 0x002b_ddd6, 1, low_ss(c, 0))?;
    store_ss(c, g, c.eax, 1)?;
    for (offset, pc) in [(4, 0x002b_dde3), (8, 0x002b_ddf1)] {
        load(c, g, 1, at(c.eax, offset))?;
        mulss(c, pc, 1, low_ss(c, 0))?;
        store_ss(c, g, at(c.eax, offset), 1)?;
    }

    c.ebx = c.ebx.wrapping_mul(3);
    c.edx = c.edx.wrapping_mul(3).wrapping_add(3);
    c.edx = at(c.edi, c.edx.wrapping_mul(4));
    c.edi = at(c.edi, c.ebx.wrapping_mul(4));
    c.ebx = g.u32(c.ecx)?;
    c.esi = at(c.eax, 0xc);
    g.set_u32(c.esi, c.ebx)?;
    c.ebx = g.u32(at(c.ecx, 4))?;
    g.set_u32(at(c.esi, 4), c.ebx)?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    g.set_u32(at(c.esi, 8), c.ecx)?;
    c.esi = c.edx;
    c.ebx = g.u32(c.esi)?;
    c.ecx = at(c.eax, 0x18);
    g.set_u32(c.ecx, c.ebx)?;
    c.ebx = g.u32(at(c.esi, 4))?;
    g.set_u32(at(c.ecx, 4), c.ebx)?;
    c.esi = g.u32(at(c.esi, 8))?;
    g.set_u32(at(c.ecx, 8), c.esi)?;

    let pcs = [0x002b_de33, 0x002b_de41, 0x002b_de50];
    sum_point(c, g, 1, c.edi, c.edx, at(c.eax, 0x24), pcs)?;
    load(c, g, 1, at(c.eax, 0x24))?;
    mulss(c, 0x002b_de5f, 1, low_ss(c, 0))?;
    store_ss(c, g, at(c.eax, 0x24), 1)?;
    load(c, g, 1, at(c.eax, 0x28))?;
    mulss(c, 0x002b_de6d, 1, low_ss(c, 0))?;
    c.edi = pop(c, g)?;
    store_ss(c, g, at(c.eax, 0x28), 1)?;
    load(c, g, 1, at(c.eax, 0x2c))?;
    c.esi = pop(c, g)?;
    mulss(c, 0x002b_de7d, 1, low_ss(c, 0))?;
    store_ss(c, g, at(c.eax, 0x2c), 1)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 4)
}

/// The curve's point at `t` (XMM2) over the four points at EDX, into ESI.
pub(super) fn bezier(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x50);
    load(c, g, 1, 0x0045_dbd4)?;
    load(c, g, 4, 0x0045_dbd0)?;
    load(c, g, 5, ONE)?;
    movaps(c, 0, 2);
    mulss(c, 0x002b_deae, 0, low_ss(c, 2))?;
    movaps(c, 3, 0);
    movaps(c, 6, 0);
    load(c, g, 0, 0x0045_dbcc)?;
    store_ss(c, g, at(c.esp, 0x10), 0)?;
    load(c, g, 0, 0x0045_dbc8)?;
    store_ss(c, g, at(c.esp, 0x24), 0)?;
    clear(c, 0);
    mulss(c, 0x002b_ded7, 3, low_ss(c, 2))?;
    for (offset, r) in [
        (0x14, 1),
        (0x18, 4),
        (0x1c, 5),
        (0x20, 1),
        (0x28, 1),
        (0x2c, 0),
        (0x30, 4),
        (0x34, 1),
        (0x38, 0),
        (0x3c, 0),
        (0x40, 5),
        (0x44, 0),
        (0x48, 0),
        (0x4c, 0),
    ] {
        store_ss(c, g, at(c.esp, offset), r)?;
    }
    c.ecx = zero(c);
    c.eax = at(c.esp, 0x14);
    loop {
        load(c, g, 0, c.eax.wrapping_sub(4))?;
        load(c, g, 1, at(c.eax, 4))?;
        mulss(c, 0x002b_df4a, 0, low_ss(c, 3))?;
        mulss(c, 0x002b_df4e, 1, low_ss(c, 2))?;
        addss(c, 0x002b_df52, 0, low_ss(c, 1))?;
        movaps(c, 1, 6);
        mulss(c, 0x002b_df59, 1, g.u32(c.eax)?)?;
        addss(c, 0x002b_df5d, 0, low_ss(c, 1))?;
        addss(c, 0x002b_df61, 0, g.u32(at(c.eax, 8))?)?;
        store_ss(c, g, at(c.esp, c.ecx.wrapping_mul(4)), 0)?;
        c.ecx = inc(c, c.ecx);
        c.eax = add(c, c.eax, 0x10);
        cmp(c, c.ecx, 4);
        if !less(c) {
            break;
        }
    }
    c.eax = g.u32(ZERO_VECTOR)?;
    load(c, g, 0, at(c.esp, 0xc))?;
    load(c, g, 1, at(c.esp, 8))?;
    push(c, g, c.edi)?;
    c.edi = g.u32(c.eax)?;
    c.ecx = c.esi;
    g.set_u32(c.ecx, c.edi)?;
    c.edi = g.u32(at(c.eax, 4))?;
    g.set_u32(at(c.ecx, 4), c.edi)?;
    c.eax = g.u32(at(c.eax, 8))?;
    g.set_u32(at(c.ecx, 8), c.eax)?;

    // x: the weights are results 3 (XMM0), 2 (XMM1), 1 and 0.
    load(c, g, 4, at(c.edx, 0x24))?;
    load(c, g, 2, at(c.edx, 0x18))?;
    load(c, g, 3, at(c.edx, 0xc))?;
    load(c, g, 5, c.edx)?;
    mulss(c, 0x002b_dfab, 4, low_ss(c, 0))?;
    mulss(c, 0x002b_dfaf, 2, low_ss(c, 1))?;
    addss(c, 0x002b_dfb3, 4, low_ss(c, 2))?;
    load(c, g, 2, at(c.esp, 8))?;
    mulss(c, 0x002b_dfbd, 3, low_ss(c, 2))?;
    addss(c, 0x002b_dfc1, 4, low_ss(c, 3))?;
    load(c, g, 3, at(c.esp, 4))?;
    mulss(c, 0x002b_dfcb, 5, low_ss(c, 3))?;
    addss(c, 0x002b_dfcf, 4, low_ss(c, 5))?;
    store_ss(c, g, c.esi, 4)?;

    load(c, g, 4, at(c.edx, 0x28))?;
    load(c, g, 5, at(c.edx, 0x1c))?;
    mulss(c, 0x002b_dfe1, 4, low_ss(c, 0))?;
    mulss(c, 0x002b_dfe5, 5, low_ss(c, 1))?;
    addss(c, 0x002b_dfe9, 4, low_ss(c, 5))?;
    load(c, g, 5, at(c.edx, 0x10))?;
    mulss(c, 0x002b_dff2, 5, low_ss(c, 2))?;
    addss(c, 0x002b_dff6, 4, low_ss(c, 5))?;
    load(c, g, 5, at(c.edx, 4))?;
    mulss(c, 0x002b_dfff, 5, low_ss(c, 3))?;
    addss(c, 0x002b_e003, 4, low_ss(c, 5))?;
    store_ss(c, g, at(c.esi, 4), 4)?;

    load(c, g, 4, at(c.edx, 0x2c))?;
    mulss(c, 0x002b_e011, 4, low_ss(c, 0))?;
    load(c, g, 0, at(c.edx, 0x20))?;
    mulss(c, 0x002b_e01a, 0, low_ss(c, 1))?;
    addss(c, 0x002b_e01e, 4, low_ss(c, 0))?;
    load(c, g, 0, at(c.edx, 0x14))?;
    mulss(c, 0x002b_e027, 0, low_ss(c, 2))?;
    addss(c, 0x002b_e02b, 4, low_ss(c, 0))?;
    load(c, g, 0, at(c.edx, 8))?;
    mulss(c, 0x002b_e034, 0, low_ss(c, 3))?;
    addss(c, 0x002b_e038, 4, low_ss(c, 0))?;
    store_ss(c, g, at(c.esi, 8), 4)?;
    c.edi = pop(c, g)?;
    leave(c, g, 0x50, 0)
}

/// Draws the marker over a hill of four or more even points, faded by the
/// drawn player's distance from it.
pub(super) fn nav_point(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0xa0);
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0xa8))?;
    c.eax = g.u32(at(c.ebp, 0x60))?;
    cmp(c, c.eax, 4);
    if less(c) {
        return marker_done(c, g);
    }
    test8(c, c.eax as u8 & 1);
    if !equal(c) {
        return marker_done(c, g);
    }
    cmp(c, c.edi, u32::MAX);
    load(c, g, 5, ONE)?;
    clear(c, 6);
    push(c, g, c.esi)?;
    movaps(c, 0, 5);
    if c.edi != u32::MAX {
        c.eax = g.u32(USERS)?;
        c.eax = g.u32(at(c.eax, c.edi.wrapping_mul(4).wrapping_add(0xc)))?;
        cmp(c, c.eax, u32::MAX);
        if !equal(c) {
            c.ecx = g.u32(PLAYERS)?;
            c.edx = g.u32(at(c.ecx, 0x44))?;
            c.eax = and(c, c.eax, 0xffff);
            c.eax = imul(c, c.eax, 0x21c);
            c.eax = add(c, c.eax, c.edx);
            c.eax = g.u32(at(c.eax, 0x2c))?;
            cmp(c, c.eax, u32::MAX);
            if !equal(c) {
                c.esi = at(c.esp, 0xc);
                return g.call(c, UNIT_CENTER, 0x002b_e73f);
            }
        }
    }
    marker_color(c, g)
}

fn marker_color(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = or(c, c.eax, u32::MAX);
    cmp(c, c.edi, u32::MAX);
    if !equal(c) {
        c.edx = g.u32(USERS)?;
        c.eax = g.u32(at(c.edx, c.edi.wrapping_mul(4).wrapping_add(0xc)))?;
    }
    c.ecx = at(c.esp, 0xc);
    push(c, g, c.ecx)?;
    g.call(c, HILL_COLOR, 0x002b_e7ae)
}

fn marker_done(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebp = pop(c, g)?;
    leave(c, g, 0xa0, 4)
}

/// The fade: the distance from the hill over its radius, less one, in 0..=1.
fn fade(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    for (load_pc, sub_pc, center, point) in [
        (0x002b_e73f, 0x002b_e745, 0x164, 0xc),
        (0x002b_e749, 0x002b_e74f, 0x168, 0x10),
    ] {
        fld32(c, g, (load_pc, 0xd985), at(c.ebp, center))?;
        fsub32(c, g, (sub_pc, 0xd864), at(c.esp, point))?;
    }
    hypot(c, 0x002b_e753)?;
    fdiv32(c, g, (0x002b_e763, 0xd8b5), at(c.ebp, 0x170))?;
    fsub32(c, g, (0x002b_e769, 0xd825), ONE)?;
    fst32(c, g, (0x002b_e76f, 0xd954), at(c.esp, 8))?;
    fld32(c, g, (0x002b_e773, 0xd905), FLOOR)?;
    fcompi(c, (0x002b_e779, 0xdff1))?;
    fstp_st(c, (0x002b_e77b, 0xddd8), 0)?;
    // `jbe`: the floor is not above the distance.
    if above(c) {
        movaps(c, 0, 6);
        return Ok(());
    }
    load(c, g, 0, at(c.esp, 8))?;
    comiss(c, 0x002b_e78a, 0, low_ss(c, 5))?;
    if above(c) {
        movaps(c, 0, 5);
    }
    Ok(())
}

pub(super) fn nav_point_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x002b_e73f => {
            fade(c, g)?;
            marker_color(c, g)
        }
        0x002b_e7ae => build_marker(c, g),
        _ => {
            c.esi = pop(c, g)?;
            marker_done(c, g)
        }
    }
}

/// Stores `value` at `offset` from ESP.
fn set(g: &mut Guest, c: &CpuAbi, offset: u32, value: u32) -> Fault {
    g.set_u32(at(c.esp, offset), value)
}

fn build_marker(c: &mut CpuAbi, g: &mut Guest) -> Step {
    load(c, g, 1, RAISE)?;
    c.ebp = add(c, c.ebp, 0x164);
    c.edx = g.u32(c.ebp)?;
    c.eax = g.u32(at(c.ebp, 4))?;
    c.ecx = g.u32(at(c.ebp, 8))?;
    set(g, c, 0x20, c.edx)?;
    c.edx = g.u32(at(c.esp, 0x14))?;
    for offset in [0x44, 0x50, 0x6c, 0x78] {
        set(g, c, offset, c.edx)?;
    }
    set(g, c, 0x24, c.eax)?;
    c.eax = g.u32(at(c.esp, 0xc))?;
    set(g, c, 0x28, c.ecx)?;
    c.ecx = g.u32(at(c.esp, 0x10))?;
    c.edx = at(c.esp, 0x18);
    c.esi = 1;
    push(c, g, c.edx)?;
    g.write(at(c.esp, 0x1c), [1])?;
    g.write(at(c.esp, 0x1d), [0])?;
    set(g, c, 0x20, c.esi)?;
    store_ss(c, g, at(c.esp, 0x30), 6)?;
    store_ss(c, g, at(c.esp, 0x34), 1)?;
    store_ss(c, g, at(c.esp, 0x38), 6)?;
    set(g, c, 0x3c, u32::MAX)?;
    set(g, c, 0x40, c.eax)?;
    set(g, c, 0x44, c.ecx)?;
    set(g, c, 0x4c, c.eax)?;
    set(g, c, 0x50, c.ecx)?;
    store_ss(c, g, at(c.esp, 0x58), 0)?;
    store_ss(c, g, at(c.esp, 0x5c), 5)?;
    set(g, c, 0x60, c.esi)?;
    set(g, c, 0x64, 6)?;
    set(g, c, 0x68, c.eax)?;
    set(g, c, 0x6c, c.ecx)?;
    set(g, c, 0x74, c.eax)?;
    set(g, c, 0x78, c.ecx)?;
    store_ss(c, g, at(c.esp, 0x80), 5)?;
    set(g, c, 0x84, u32::MAX)?;
    g.call(c, ADD_NAV_POINT, 0x002b_e870)
}
