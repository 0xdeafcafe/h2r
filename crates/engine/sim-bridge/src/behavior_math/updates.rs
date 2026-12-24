//! Behaviour updates that call the guest and write an actor or its state.

use runtime::{CpuAbi, Guest, TransferAbi};

use super::cpu::*;

const ACTORS: u32 = 0x4f_55f0;
const PROPS: u32 = 0x50_2418;
const NONE: u32 = 0x46_fbe4;
const DONE: u32 = 0x46_fbe8;
const RECORD: u32 = 0x888;
/// The prop walk of `0x1b39e0`. A cycle never ends; the port hands the header
/// back to dispatch once a `0x1_0000` trips, as a lifted back-edge does.
const PROP_LOOP: u32 = 0x1b_3a14;

/// `0x1bc810(actor, state) -> al`; `ret 8`.
pub(super) fn start_search(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.esp, 0xc))?;
    set_low8(&mut c.ecx, u32::from(g.u8(at(c.esi, 0x14))?));
    test8(c, c.ecx as u8);
    set_low8(&mut c.eax, 1);
    if !equal(c) {
        return search_started(c, g);
    }
    c.xmm[0] = [0; 16];
    set_u8(g, at(c.esi, 0x15), c.eax)?;
    c.eax = g.u32(at(c.esp, 8))?;
    push(c, g, u32::MAX)?;
    push(c, g, c.eax)?;
    store_ss(c, g, 0, at(c.esi, 0xc))?;
    call(c, g, 0x1b_c5d0, 0x1b_c835)
}

fn search_started(c: &mut CpuAbi, g: &mut Guest) -> Step {
    set_u8(g, at(c.esi, 0x17), 0)?;
    c.esi = pop(c, g)?;
    ret(c, g, 8)
}

pub(super) fn start_search_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    cmp(c, c.eax, u32::MAX);
    g.set_u32(at(c.esi, 0x10), c.eax)?;
    set_u8(g, at(c.esi, 0x16), 1)?;
    set_u8(g, at(c.esi, 0x14), 1)?;
    let found = u32::from(!equal(c));
    set_low8(&mut c.eax, found);
    search_started(c, g)
}

/// `0x1b3600(actor, state) -> al`; `ret 8`.
pub(super) fn throw_at_point(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(ACTORS)?;
    c.edx = g.u32(at(c.eax, 0x44))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.esp, 8))?;
    push(c, g, c.esi)?;
    c.esi = c.ebx;
    c.esi = and(c, c.esi, 0xffff);
    c.esi = imul(c, c.esi, RECORD);
    set_low8(
        &mut c.ecx,
        u32::from(g.u8(at(c.esi, c.edx).wrapping_add(0x40))?),
    );
    c.esi = add(c, c.esi, c.edx);
    test8(c, c.ecx as u8);
    push(c, g, c.edi)?;
    c.edi = g.u32(at(c.esp, 0x14))?;
    set_low8(&mut c.eax, 1);
    if !equal(c) {
        set_low8(&mut c.ecx, u32::from(g.u8(at(c.edi, 0x17))?));
        test8(c, c.ecx as u8);
        if equal(c) {
            c.eax = g.u32(at(c.edi, 0x2c))?;
            cmp(c, c.eax, u32::MAX);
            if equal(c) {
                c.edi = pop(c, g)?;
                c.esi = pop(c, g)?;
                zero(c);
                set_low8(&mut c.eax, 0);
                c.ebx = pop(c, g)?;
                return ret(c, g, 8);
            }
            push(c, g, 0)?;
            push(c, g, u32::MAX)?;
            push(c, g, c.eax)?;
            c.ecx = at(c.edi, 0x1c);
            push(c, g, c.ecx)?;
            return call(c, g, 0x1f_4460, 0x1b_364a);
        }
    }
    thrown(c, g)
}

fn thrown(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    ret(c, g, 8)
}

pub(super) fn throw_at_point_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    test8(c, c.eax as u8);
    if !equal(c) {
        load_ss(c, 0, g.u32(0x45_dbc0)?);
        store_ss(c, g, 0, at(c.esi, 0x4cc))?;
        set_u8(g, at(c.edi, 0x17), 1)?;
    }
    thrown(c, g)
}

/// `0x1ae3b0(actor, _)`: keep the actor's range latch at `+0x449`; `ret 8`.
pub(super) fn range_latch(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(ACTORS)?;
    c.ecx = g.u32(at(c.eax, 0x44))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.esp, 8))?;
    push(c, g, c.esi)?;
    c.esi = c.ebx;
    c.esi = and(c, c.esi, 0xffff);
    c.esi = imul(c, c.esi, RECORD);
    c.esi = add(c, c.esi, c.ecx);
    call(c, g, 0x1e_4be0, 0x1a_e3d3)
}

/// The latch against the block's near and far edges, in `al`.
fn latched(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    set_low8(&mut c.eax, u32::from(g.u8(at(c.esi, 0x5d4))?));
    test8(c, c.eax as u8);
    load_ss(c, 0, g.u32(at(c.esi, 0x3d8))?);
    if equal(c) {
        comiss(c, 0x1a_e3eb, 0, g.u32(at(c.ecx, 4))?)?;
        if above(c) {
            set_low8(&mut c.eax, 1);
            test8(c, c.eax as u8);
            return Ok(());
        }
        test8(c, c.eax as u8);
        if equal(c) {
            test8(c, c.eax as u8);
            return Ok(());
        }
    }
    load_ss(c, 1, g.u32(at(c.ecx, 8))?);
    comiss(c, 0x1a_e3fe, 1, low_ss(c, 0))?;
    if above(c) {
        zero(c);
        set_low8(&mut c.eax, 0);
    }
    test8(c, c.eax as u8);
    Ok(())
}

fn range_leave(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    ret(c, g, 8)
}

pub(super) fn range_latch_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    if pc == 0x1a_e3d3 {
        c.ecx = c.eax;
        test(c, c.ecx);
        if !equal(c) {
            latched(c, g)?;
            set_u8(g, at(c.esi, 0x449), c.eax)?;
            set_u8(g, at(c.esi, 0x44a), c.eax)?;
            if !equal(c) {
                c.ecx = g.u32(at(c.esi, 0x54))?;
                return call(c, g, 0x1e_4a50, 0x1a_e41d);
            }
        }
        set_low16(&mut c.eax, u32::from(g.u16(NONE)?));
        return range_leave(c, g);
    }
    test8(c, g.u8(c.eax)? & 1);
    set_low16(&mut c.eax, u32::from(g.u16(NONE)?));
    if equal(c) {
        set_u8(g, at(c.esi, 0x480), 1)?;
    }
    range_leave(c, g)
}

/// `0x1b39e0(actor) -> eax`: `3` for a near prop of kind seven whose object
/// allows it; `ret 4`.
pub(super) fn near_prop(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 4))?;
    c.ecx = g.u32(ACTORS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    load_ss(c, 0, g.u32(0x44_5438)?);
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, RECORD);
    push(c, g, c.ebx)?;
    c.ebx = g.u32(PROPS)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(0x4e_0300)?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.edi = g.u32(at(c.eax, c.edx).wrapping_add(0x58))?;
    walk_props(c, g)
}

fn walk_props(c: &mut CpuAbi, g: &mut Guest) -> Step {
    for _ in 0..0x1_0000 {
        cmp(c, c.edi, u32::MAX);
        if equal(c) {
            c.edi = pop(c, g)?;
            c.esi = pop(c, g)?;
            c.ebp = pop(c, g)?;
            c.eax = zero(c);
            c.ebx = pop(c, g)?;
            return ret(c, g, 4);
        }
        c.ecx = g.u32(at(c.ebx, 0x44))?;
        c.esi = c.edi;
        c.esi = and(c, c.esi, 0xffff);
        c.esi = imul(c, c.esi, 0x3c);
        c.edi = g.u32(at(c.esi, c.ecx).wrapping_add(0x2c))?;
        c.esi = add(c, c.esi, c.ecx);
        cmp16(c, g.u16(at(c.esi, 0x18))?, 7);
        if !equal(c) {
            continue;
        }
        comiss(c, 0x1b_3a34, 0, g.u32(at(c.esi, 0x28))?)?;
        if !above(c) {
            continue;
        }
        c.ecx = c.esi;
        return call(c, g, 0x25_d690, 0x1b_3a41);
    }
    Ok(TransferAbi::resume(PROP_LOOP))
}

pub(super) fn near_prop_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    if pc != PROP_LOOP {
        cmp(c, g.u32(c.eax)?, u32::MAX);
        if !equal(c) {
            c.esi = g.u32(at(c.esi, 0x20))?;
            c.ecx = g.u32(at(c.ebp, 0x44))?;
            c.esi = and(c, c.esi, 0xffff);
            c.eax = c.esi.wrapping_mul(3);
            c.edx = g.u32(at(c.ecx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
            test8(c, g.u8(at(c.edx, 0xb2))? & 1);
            if equal(c) {
                c.edi = pop(c, g)?;
                c.esi = pop(c, g)?;
                c.ebp = pop(c, g)?;
                c.eax = 3;
                c.ebx = pop(c, g)?;
                return ret(c, g, 4);
            }
        }
    }
    walk_props(c, g)
}

/// `0x1a96b0(actor, _, _) -> ax`; `ret 0xc`.
pub(super) fn wait_timer(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ecx)?;
    c.eax = g.u32(at(c.esp, 8))?;
    c.edx = g.u32(ACTORS)?;
    c.edx = g.u32(at(c.edx, 0x44))?;
    c.ecx = c.eax;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = imul(c, c.ecx, RECORD);
    cmp16(c, g.u16(at(c.ecx, c.edx).wrapping_add(0x358))?, 0);
    push(c, g, c.esi)?;
    c.esi = g.u32(DONE)?;
    if equal(c) {
        set_low16(&mut c.eax, u32::from(g.u16(NONE)?));
        return timer_leave(c, g);
    }
    c.ecx = at(c.esp, 7);
    push(c, g, c.ecx)?;
    c.edx = at(c.esp, 0x10);
    push(c, g, c.edx)?;
    push(c, g, 0)?;
    push(c, g, 0x3f00_0000)?;
    call(c, g, 0x1a_8fa0, 0x1a_96ff)
}

fn timer_leave(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    c.ecx = pop(c, g)?;
    ret(c, g, 0xc)
}

pub(super) fn wait_timer_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    set_low8(&mut c.eax, u32::from(g.u8(at(c.esp, 0xc))?));
    test8(c, c.eax as u8);
    let mut reset = !equal(c);
    if !reset {
        set_low8(&mut c.eax, u32::from(g.u8(at(c.esp, 7))?));
        test8(c, c.eax as u8);
        reset = !equal(c);
    }
    if reset {
        c.eax = g.u32(at(c.esp, 0x10))?;
        set_u16(g, at(c.eax, 0xc), 0)?;
    } else {
        c.ecx = g.u32(at(c.esp, 0x10))?;
        set_low16(&mut c.eax, u32::from(g.u16(at(c.ecx, 0xc))?));
        c.edx = sx16(c.eax as u16);
        cvtsi2ss(c, 0x1a_971a, 0, c.edx)?;
        c.edx = g.u32(0x51_0c54)?;
        mulss(c, 0x1a_9724, 0, g.u32(at(c.edx, 4))?)?;
        comiss(c, 0x1a_9729, 0, g.u32(0x45_dbc0)?)?;
        if above(c) {
            c.eax = 0x54;
            return timer_leave(c, g);
        }
        c.eax = inc(c, c.eax);
        set_u16(g, at(c.ecx, 0xc), c.eax)?;
    }
    set_low16(&mut c.eax, c.esi);
    timer_leave(c, g)
}

/// `0x1a9e00(actor in ebx, range in xmm0, forced)`; `ret 4`.
pub(super) fn report_close(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ecx)?;
    c.eax = c.ebx;
    call(c, g, 0x1e_2030, 0x1a_9e08)
}

fn report_gates(c: &mut CpuAbi, g: &mut Guest) -> Step {
    test8(c, c.eax as u8);
    if equal(c) {
        return report_leave(c, g);
    }
    c.eax = g.u32(ACTORS)?;
    c.ecx = g.u32(at(c.eax, 0x44))?;
    push(c, g, c.esi)?;
    c.esi = c.ebx;
    c.esi = and(c, c.esi, 0xffff);
    c.esi = imul(c, c.esi, RECORD);
    set_low8(
        &mut c.eax,
        u32::from(g.u8(at(c.esi, c.ecx).wrapping_add(7))?),
    );
    c.esi = add(c, c.esi, c.ecx);
    test8(c, c.eax as u8);
    if equal(c) {
        set_low8(&mut c.eax, u32::from(g.u8(at(c.esi, 0x40))?));
        test8(c, c.eax as u8);
        if !equal(c) {
            push(c, g, c.edi)?;
            c.edi = g.u32(at(c.esi, 0x338))?;
            cmp(c, c.edi, u32::MAX);
            if !equal(c) {
                c.ecx = c.edi;
                return call(c, g, 0x25_d700, 0x1a_9e4b);
            }
            c.edi = pop(c, g)?;
        }
    }
    c.esi = pop(c, g)?;
    report_leave(c, g)
}

fn report_leave(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = pop(c, g)?;
    ret(c, g, 4)
}

fn report_done(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    report_leave(c, g)
}

fn report(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(c.esp, 8))?;
    push(c, g, c.ecx)?;
    push(c, g, c.ebx)?;
    c.ecx = c.edi;
    call(c, g, 0x26_5c30, 0x1a_9eab)
}

pub(super) fn report_close_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x1a_9e08 => report_gates(c, g),
        0x1a_9e4b => {
            test(c, c.eax);
            if equal(c) {
                return report_done(c, g);
            }
            cmp16(c, g.u16(c.eax)?, 6);
            if less(c) {
                return report_done(c, g);
            }
            c.edx = g.u32(PROPS)?;
            c.eax = g.u32(at(c.edx, 0x44))?;
            c.ecx = c.edi;
            c.ecx = and(c, c.ecx, 0xffff);
            c.ecx = imul(c, c.ecx, 0x3c);
            load_ss(c, 1, g.u32(at(c.ecx, c.eax).wrapping_add(0x28))?);
            comiss(c, 0x1a_9e6f, 1, low_ss(c, 0))?;
            set_u8(g, at(c.esp, 8), 0)?;
            if above(c) {
                set_low8(&mut c.eax, u32::from(g.u8(at(c.esp, 0x10))?));
                test8(c, c.eax as u8);
                if equal(c) {
                    c.eax = c.ebx;
                    return call(c, g, 0x1f_8640, 0x1a_9e88);
                }
                set_u8(g, at(c.esp, 8), 1)?;
            }
            report(c, g)
        }
        0x1a_9e88 => {
            test8(c, c.eax as u8);
            let mut close = equal(c);
            if !close {
                load_ss(c, 1, g.u32(at(c.esi, 0x524))?);
                comiss(c, 0x1a_9e94, 1, low_ss(c, 0))?;
                close = above(c);
            }
            if close {
                set_u8(g, at(c.esp, 8), 1)?;
            }
            report(c, g)
        }
        _ => report_done(c, g),
    }
}

/// `0x1c1670(actor, state, _) -> ax`; `ret 0xc`.
pub(super) fn target_watch(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(ACTORS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(DONE)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0xc))?;
    c.eax = c.ebp;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, RECORD);
    set_low8(
        &mut c.ecx,
        u32::from(g.u8(at(c.eax, c.edx).wrapping_add(0x223))?),
    );
    c.eax = add(c, c.eax, c.edx);
    test8(c, c.ecx as u8);
    if equal(c) {
        set_low16(&mut c.eax, u32::from(g.u16(NONE)?));
        c.ebp = pop(c, g)?;
        c.ebx = pop(c, g)?;
        return ret(c, g, 0xc);
    }
    c.ecx = g.u32(at(c.eax, 0x338))?;
    c.edx = g.u32(PROPS)?;
    push(c, g, c.esi)?;
    c.esi = c.ecx;
    c.esi = and(c, c.esi, 0xffff);
    c.esi = imul(c, c.esi, 0x3c);
    push(c, g, c.edi)?;
    c.esi = add(c, c.esi, g.u32(at(c.edx, 0x44))?);
    c.edi = g.u32(at(c.esp, 0x18))?;
    cmp(c, c.ecx, g.u32(at(c.edi, 0xc))?);
    if equal(c) {
        return watch(c, g);
    }
    c.eax = c.ecx;
    g.set_u32(at(c.edi, 0xc), c.eax)?;
    c.eax = c.ebp;
    set_u8(g, at(c.edi, 0x10), 0)?;
    set_u8(g, at(c.edi, 0x11), 0)?;
    call(c, g, 0x1f_86a0, 0x1c_16e3)
}

/// `0x1c16e3`: clear a latched watch once far, or announce a near one.
fn watch(c: &mut CpuAbi, g: &mut Guest) -> Step {
    set_low8(&mut c.eax, u32::from(g.u8(at(c.edi, 0x10))?));
    test8(c, c.eax as u8);
    if !equal(c) {
        load_ss(c, 0, g.u32(at(c.esi, 0x28))?);
        comiss(c, 0x1c_16ef, 0, g.u32(0x45_de14)?)?;
        if above(c) {
            c.eax = c.ebp;
            return call(c, g, 0x1f_86a0, 0x1c_16ff);
        }
    } else {
        load_ss(c, 0, g.u32(0x45_dbf4)?);
        comiss(c, 0x1c_1719, 0, g.u32(at(c.esi, 0x28))?)?;
        if above(c) {
            c.eax = c.ebp;
            return call(c, g, 0x1f_86a0, 0x1c_1726);
        }
    }
    watched(c, g)
}

fn watched(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    set_low16(&mut c.eax, c.ebx);
    c.ebx = pop(c, g)?;
    ret(c, g, 0xc)
}

pub(super) fn target_watch_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x1c_16e3 => watch(c, g),
        0x1c_16ff => {
            set_u8(g, at(c.edi, 0x10), 0)?;
            set_u8(g, at(c.edi, 0x11), 0)?;
            watched(c, g)
        }
        _ => watched(c, g),
    }
}

/// `0x1ab880(actor, order)`: face the order's vector, or act on its datum;
/// `ret 8`.
pub(super) fn obey_order(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 4))?;
    c.ecx = g.u32(ACTORS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.ecx = g.u32(at(c.esp, 8))?;
    push(c, g, c.esi)?;
    c.esi = c.eax;
    c.esi = and(c, c.esi, 0xffff);
    c.esi = imul(c, c.esi, RECORD);
    c.esi = add(c, c.esi, c.edx);
    cmp16(c, g.u16(at(c.ecx, 0x20))?, 0xffff);
    if !equal(c) {
        push(c, g, c.eax)?;
        return call(c, g, 0x1f_4280, 0x1a_b912);
    }
    load_ss(c, 0, g.u32(0x45_dc08)?);
    set_u8(g, at(c.esi, 0x456), 1)?;
    for (from, to, pc) in [
        (0x10, 0x458, 0x1a_b8bd),
        (0x14, 0x45c, 0x1a_b8ce),
        (0x18, 0x460, 0x1a_b8df),
    ] {
        load_ss(c, 1, g.u32(at(c.ecx, from))?);
        mulss(c, pc, 1, low_ss(c, 0))?;
        store_ss(c, g, 1, at(c.esi, to))?;
    }
    dec_word(c, g, at(c.ecx, 0xc))?;
    push(c, g, 1)?;
    call(c, g, 0x1e_4290, 0x1a_b8f6)
}

pub(super) fn obey_order_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    if pc == 0x1a_b8f6 {
        set_u16(g, at(c.esi, 0x41c), 4)?;
        set_u16(g, at(c.esi, 0x420), 0)?;
    } else {
        c.edx = at(c.esi, 0x290);
        c.eax = 4;
        set_u16(g, at(c.esi, 0x41c), c.eax)?;
        set_u16(g, at(c.esi, 0x420), c.eax)?;
        c.eax = g.u32(c.edx)?;
        c.ecx = g.u32(at(c.edx, 4))?;
        c.edx = g.u32(at(c.edx, 8))?;
        c.esi = add(c, c.esi, 0x424);
        g.set_u32(c.esi, c.eax)?;
        g.set_u32(at(c.esi, 4), c.ecx)?;
        g.set_u32(at(c.esi, 8), c.edx)?;
    }
    c.esi = pop(c, g)?;
    ret(c, g, 8)
}
