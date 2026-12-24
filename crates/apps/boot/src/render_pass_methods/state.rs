//! One-value render state sets, the bitmap extern setup and the light count
//! of an animated shader.

use super::*;

// ---- 0x222d0 ----

const SINGLE: [u32; 29] = [
    0x02_2349, 0x02_2358, 0x02_2367, 0x02_2376, 0x02_2385, 0x02_2394, 0x02_23a3, 0x02_23b2,
    0x02_23c1, 0x02_23d0, 0x02_23df, 0x02_23ee, 0x02_23fd, 0x02_240c, 0x02_241b, 0x02_242a,
    0x02_2439, 0x02_2448, 0x02_2457, 0x02_2466, 0x02_2475, 0x02_2484, 0x02_2493, 0x02_24a2,
    0x02_24b1, 0x02_24c0, 0x02_24cf, 0x02_24de, 0x02_24ed,
];

/// Set state ESI to EDI.
pub(super) fn set_state(c: &mut CpuAbi, g: &mut Guest) -> Step {
    cmp(c, c.esi, 0x5c);
    g.set_u32(at(0x4b_81fc, times(c.esi, 4)), c.edi)?;
    if less(c) {
        c.ecx = g.u32(at(0x43_e6f0, times(c.esi, 4)))?;
        c.edx = c.edi;
        return g.call(c, 0x3f_5cf0, 0x02_22ea);
    }
    cmp(c, c.esi, 0x88);
    if less(c) {
        c.ecx = g.u32(0x40_7490)?;
        c.eax = g.u32(at(0x43_e4d0, times(c.esi, 4)))?;
        c.ecx = or(c, c.ecx, c.eax);
        g.set_u32(0x40_7490, c.ecx)?;
        g.set_u32(at(0x40_7498, times(c.esi, 4)), c.edi)?;
        return g.ret(c, 0);
    }
    if equal(c) {
        c.eax = g.u32(0x40_7490)?;
        c.ecx = g.u32(0x40_7488)?;
        c.eax = or(c, c.eax, 0x4000);
        g.set_u32(at(c.ecx, 0x790), c.edi)?;
        g.set_u32(0x40_7490, c.eax)?;
        g.set_u32(0x40_76b8, c.edi)?;
        return g.ret(c, 0);
    }
    for (&(code, target), &resume) in CHAIN.iter().zip(&SINGLE) {
        cmp(c, c.esi, code);
        if equal(c) {
            push(c, g, c.edi)?;
            return g.call(c, target, resume);
        }
    }
    g.ret(c, 0)
}

pub(super) fn set_state_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    if pc == 0x02_22ea {
        g.set_u32(at(0x40_7498, times(c.esi, 4)), c.edi)?;
    } else if !SINGLE.contains(&pc) {
        return no_resume(pc, c, g);
    }
    g.ret(c, 0)
}

// ---- 0x1bbf0 ----

pub(super) fn extern_bitmap(c: &mut CpuAbi, g: &mut Guest) -> Step {
    low8(&mut c.eax, byte(g, 0x46_70bc)?);
    push(c, g, c.ebx)?;
    c.ebx = zero(c);
    cmp8(c, c.eax, c.ebx);
    if equal(c) {
        return extern_draw(c, g);
    }
    push(c, g, c.esi)?;
    c.esi = 0x48_5b48;
    g.call(c, 0x01_6b10, 0x01_bc0b)
}

pub(super) fn extern_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x01_bc0b => {
            push(c, g, c.ebx)?;
            g.call(c, 0x3f_5b40, 0x01_bc11)
        }
        0x01_bc11 => {
            push(c, g, 2)?;
            g.call(c, 0x3f_54f0, 0x01_bc18)
        }
        0x01_bc18 => {
            c.edx = 0x203;
            c.ecx = 0x4_0354;
            g.call(c, 0x3f_5cf0, 0x01_bc27)
        }
        0x01_bc27 => {
            push(c, g, c.ebx)?;
            g.set_u32(0x40_757c, 0x203)?;
            g.call(c, 0x3f_59b0, 0x01_bc37)
        }
        0x01_bc37 => {
            c.edx = zero(c);
            c.ecx = 0x4_0300;
            g.call(c, 0x3f_5cf0, 0x01_bc43)
        }
        0x01_bc43 => {
            push(c, g, c.ebx)?;
            g.set_u32(0x40_7588, c.ebx)?;
            g.call(c, 0x3f_5b20, 0x01_bc4f)
        }
        0x01_bc4f => {
            c.edx = zero(c);
            c.ecx = 0x4_0340;
            g.call(c, 0x3f_5cf0, 0x01_bc5b)
        }
        0x01_bc5b => {
            push(c, g, 0x900)?;
            g.set_u32(0x40_758c, c.ebx)?;
            g.call(c, 0x3f_53d0, 0x01_bc6b)
        }
        0x01_bc6b => {
            push(c, g, 0x900)?;
            g.call(c, 0x3f_5450, 0x01_bc75)
        }
        0x01_bc75 => {
            c.eax = g.u32(0x40_7490)?;
            c.eax = or(c, c.eax, 0xf);
            for address in [0x40_4df8, 0x40_4e78, 0x40_4ef8] {
                g.set_u32(address, c.ebx)?;
            }
            g.set_u32(0x40_7490, c.eax)?;
            for address in [0x40_4f78, 0x51_f3d8, 0x51_f3dc, 0x51_f3e0, 0x51_f3e4] {
                g.set_u32(address, c.ebx)?;
            }
            set_byte(g, 0x46_70bc, c.ebx)?;
            c.esi = pop(c, g)?;
            extern_draw(c, g)
        }
        0x01_bd4c => {
            c.ebx = pop(c, g)?;
            g.ret(c, 0x14)
        }
        _ => no_resume(pc, c, g),
    }
}

/// From 0x1bcb9: record the bitmap's size, then draw it.
fn extern_draw(c: &mut CpuAbi, g: &mut Guest) -> Step {
    cmp(c, c.edi, u32::MAX);
    let mut found = false;
    if !equal(c) {
        c.eax = g.u32(0x4e_3b44)?;
        c.ecx = c.edi as u16 as i16 as u32;
        c.ecx = shl(c, c.ecx, 4);
        let group = g.u32(at(c.ecx, c.eax))?;
        cmp(c, group, 0x7368_6164);
        found = equal(c);
    }
    if found {
        c.edx = c.edi;
        c.edx = and(c, c.edx, 0xffff);
        c.edx = shl(c, c.edx, 4);
        c.eax = g.u32(at(c.edx, c.eax).wrapping_add(8))?;
        c.ecx = half(g, at(c.eax, 0x3e))?;
        g.set_u32(0x48_5a64, c.ecx)?;
        c.edx = half(g, at(c.eax, 0x40))?;
        g.set_u32(0x48_5a68, c.edx)?;
        load_ss(c, g, 0, at(c.eax, 0x44))?;
        store_ss(c, g, 0, 0x48_5a6c)?;
        load_ss(c, g, 0, at(c.eax, 0x48))?;
    } else {
        c.xmm[0] = [0; 16];
        g.set_u32(0x48_5a64, c.ebx)?;
        g.set_u32(0x48_5a68, c.ebx)?;
        store_ss(c, g, 0, 0x48_5a6c)?;
    }
    c.eax = g.u32(at(c.esp, 0x18))?;
    c.ecx = g.u32(at(c.esp, 0x14))?;
    c.edx = g.u32(at(c.esp, 0x10))?;
    push(c, g, c.eax)?;
    c.eax = g.u32(at(c.esp, 0x10))?;
    push(c, g, c.ecx)?;
    c.ecx = g.u32(at(c.esp, 0x10))?;
    push(c, g, c.edx)?;
    push(c, g, c.eax)?;
    push(c, g, c.ecx)?;
    push(c, g, c.edi)?;
    push(c, g, 0x48_5b48)?;
    store_ss(c, g, 0, 0x48_5a70)?;
    g.call(c, 0x01_6b90, 0x01_bd4c)
}

// ---- 0x1bf50 ----

const PRTM: u32 = 0x5052_544d;
const PRT3: u32 = 0x7072_7433;

/// The definition of a plain (not `PRTM`/`prt3`) tag EBP, in EAX.
fn plain_definition(c: &mut CpuAbi) {
    c.eax = c.ebp;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
}

fn is_particle(c: &mut CpuAbi) -> bool {
    cmp(c, c.eax, PRTM);
    if equal(c) {
        return true;
    }
    cmp(c, c.eax, PRT3);
    equal(c)
}

pub(super) fn particle_count(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ecx)?;
    c.ecx = g.u32(0x4e_3b44)?;
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x10))?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.edi = c.ebp as u16 as i16 as u32;
    c.edi = shl(c, c.edi, 4);
    c.esi = c.eax;
    c.eax = g.u32(at(c.edi, c.ecx))?;
    c.ebx = zero(c);
    if is_particle(c) {
        c.edx = c.ebp;
        return g.call(c, 0x13_7bd0, 0x01_bf94);
    }
    plain_definition(c);
    c.edx = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    c.eax = g.u32(at(c.edx, 0x24))?;
    particle_prepare(c, g)
}

fn particle_prepare(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(c.eax)?;
    load_ss(c, g, 1, at(c.esp, 0x1c))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.edx = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    c.eax = g.u32(at(c.edx, 0x5c))?;
    c.edx = g.u32(c.eax)?;
    low8(&mut c.eax, byte(g, 0x4b_a019)?);
    test8(c, c.eax);
    let scaled = !equal(c);
    g.set_u32(at(c.esp, 0x10), c.edx)?;
    if scaled {
        sse_rm(c, g, 0x01_bfc7, SseOp::MulSs, 1, 0x45_dc0c)?;
    }
    cmp(c, c.esi, 5);
    if equal(c) {
        return particle_done(c, g);
    }
    load_ss(c, g, 0, at(0x48_5b28, times(c.esi, 4)))?;
    c.ebx = zero(c);
    cmp(c, c.edx, c.ebx);
    let empty = less_or_equal(c);
    sse_rr(c, 0x01_bfe5, SseOp::MulSs, 0, 1)?;
    store_ss(c, g, 0, at(c.esp, 0x18))?;
    if empty {
        return particle_done(c, g);
    }
    g.set_u32(at(c.esp, 0x1c), c.ebx)?;
    particle_entry(c, g)
}

fn particle_entry(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        c.eax = g.u32(at(c.edi, c.ecx))?;
        if is_particle(c) {
            break;
        }
        plain_definition(c);
        c.eax = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
        c.eax = g.u32(at(c.eax, 0x24))?;
        if !particle_test(c, g)? {
            return particle_done(c, g);
        }
    }
    c.esi = zero(c);
    cmp(c, c.eax, PRTM);
    if equal(c) {
        c.esi = 0x47_9874;
    } else {
        cmp(c, c.eax, PRT3);
        if !equal(c) {
            return particle_object(c, g);
        }
        c.esi = 0x47_9868;
    }
    c.edx = g.u32(c.esi)?;
    push(c, g, c.ebp)?;
    c.ecx = c.esi;
    let target = g.u32(at(c.edx, 0x50))?;
    g.call(c, target, 0x01_c048)
}

fn particle_object(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(c.esi)?;
    c.ecx = c.esi;
    let target = g.u32(at(c.eax, 0x28))?;
    g.call(c, target, 0x01_c04f)
}

/// From 0x1c05f: true to try the next threshold.
fn particle_test(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.eax = g.u32(c.eax)?;
    c.esi = g.u32(at(c.esp, 0x1c))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.eax = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    c.eax = g.u32(at(c.eax, 0x5c))?;
    c.eax = g.u32(at(c.eax, 4))?;
    let threshold = g.u32(at(c.eax, c.esi).wrapping_add(6))?;
    comiss(c, 0x01_c077, 0, threshold)?;
    // `jae`
    if c.eflags & CF == 0 {
        return Ok(false);
    }
    c.ebx = inc(c, c.ebx);
    c.esi = add(c, c.esi, 0xa);
    cmp(c, c.ebx, c.edx);
    g.set_u32(at(c.esp, 0x1c), c.esi)?;
    Ok(less(c))
}

fn particle_done(c: &mut CpuAbi, g: &mut Guest) -> Step {
    test(c, c.ebx);
    let negative = less(c);
    c.ecx = g.u32(at(c.esp, 0x20))?;
    g.set_u32(c.ecx, c.ebx)?;
    if negative {
        c.eax = zero(c);
        g.set_u32(c.ecx, c.eax)?;
    } else {
        c.eax = c.edx.wrapping_sub(1);
        cmp(c, c.ebx, c.eax);
        if !greater(c) {
            c.eax = c.ebx;
        }
        g.set_u32(c.ecx, c.eax)?;
    }
    c.edi = pop(c, g)?;
    c.ecx = zero(c);
    cmp(c, c.eax, c.edx);
    c.esi = pop(c, g)?;
    let under = u32::from(less(c));
    low8(&mut c.ecx, under);
    c.ebp = pop(c, g)?;
    low8(&mut c.eax, c.ecx);
    c.ebx = pop(c, g)?;
    c.ecx = pop(c, g)?;
    g.ret(c, 0xc)
}

pub(super) fn particle_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x01_bf94 => {
            c.edx = g.u32(c.eax)?;
            c.ecx = c.eax;
            let target = g.u32(at(c.edx, 0x28))?;
            g.call(c, target, 0x01_bf9b)
        }
        0x01_bf9b => {
            c.ecx = g.u32(0x4e_3b44)?;
            particle_prepare(c, g)
        }
        0x01_c048 => particle_object(c, g),
        0x01_c04f => {
            c.ecx = g.u32(0x4e_3b44)?;
            load_ss(c, g, 0, at(c.esp, 0x18))?;
            c.edx = g.u32(at(c.esp, 0x10))?;
            if particle_test(c, g)? {
                return particle_entry(c, g);
            }
            particle_done(c, g)
        }
        _ => no_resume(pc, c, g),
    }
}

// ---- 0x17170 ----

pub(super) fn sampler_bits(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x10);
    c.ecx = g.u32(at(c.eax, 0xc))?;
    c.edx = g.u32(at(c.esp, 0x14))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.ecx, 0x10))?;
    c.ecx = half(g, c.edx)?;
    push(c, g, c.ebp)?;
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.eax, 0x10))?;
    c.esi = g.u32(at(c.esi, 0x24))?;
    c.edx = c.ecx;
    c.edx = and(c, c.edx, 0x1ff);
    push(c, g, c.edi)?;
    c.edi = at(c.esi, times(c.edx, 4));
    c.edx = g.u32(at(c.eax, 0x24))?;
    let mode = half(g, at(c.edx, 0xf6))?;
    low16(&mut c.edx, mode);
    c.ecx = shr(c, c.ecx, 9);
    test8(c, (c.edx >> 8) & 0xfe);
    let shaded = !equal(c);
    g.set_u32(at(c.esp, 0x18), c.ebx)?;
    g.set_u32(at(c.esp, 0x10), 0)?;
    if shaded {
        c.esi = g.u32(at(c.eax, 0x20))?;
        c.esi = g.u32(at(c.esi, 0x24))?;
        c.edx = and(c, c.edx, 0x1ff);
        test(c, c.ecx);
        let empty = less_or_equal(c);
        c.edx = at(c.esi, times(c.edx, 4));
        g.set_u32(at(c.esp, 0x14), c.edx)?;
        if empty {
            return sampler_return(c, g);
        }
        shaded_loop(c, g)
    } else {
        test(c, c.ecx);
        if less_or_equal(c) {
            return sampler_return(c, g);
        }
        plain_loop(c, g)
    }
}

fn next_element(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.edx = g.u32(at(c.esp, 0x24))?;
    c.edx = half(g, c.edx)?;
    c.ecx = g.u32(at(c.esp, 0x10))?;
    c.edi = add(c, c.edi, 4);
    c.ecx = inc(c, c.ecx);
    c.edx = shr(c, c.edx, 9);
    cmp(c, c.ecx, c.edx);
    g.set_u32(at(c.esp, 0x10), c.ecx)?;
    Ok(less(c))
}

// The second sampler bank loads and merges in ECX before the store.
// The first uses a single memory OR.
fn mark_sampler(c: &mut CpuAbi, g: &mut Guest, offset: u32, mask: u32) -> Fault {
    let address = at(c.eax, offset);
    if offset == 0x151c {
        c.ecx = or(c, g.u32(address)?, mask);
        g.set_u32(address, c.ecx)
    } else {
        or_memory(c, g, address, mask)
    }
}

fn plain_loop(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        c.edx = byte(g, at(c.edi, 3))?;
        c.edx = g.u32(at(c.ebx, times(c.edx, 4)))?;
        c.ecx = zero(c);
        low8(&mut c.ecx, byte(g, at(c.edi, 2))?);
        c.ecx = and(c, c.ecx, 7);
        c.esi = g.u32(at(0x46_7068, times(c.ecx, 4)))?;
        c.ecx = zero(c);
        low16(&mut c.ecx, half(g, c.edi)?);
        c.edx = and(c, c.edx, c.esi);
        c.ebp = c.ecx;
        c.ebp = and(c, c.ebp, 0x3c0);
        cmp(c, c.ebp, 0x200);
        if equal(c) {
            test8(c, (c.ecx >> 8) & 4);
            let second = !equal(c);
            c.ecx = !c.esi;
            let (word, dirty) = if second {
                (0x14d4, 0x151c)
            } else {
                (0x14d0, 0x1518)
            };
            let old = g.u32(at(c.eax, word))?;
            c.ecx = and(c, c.ecx, old);
            c.ecx = or(c, c.ecx, c.edx);
            g.set_u32(at(c.eax, word), c.ecx)?;
            mark_sampler(c, g, dirty, 0x100)?;
        } else {
            test8(c, (c.ecx >> 8) & 4);
            let second = !equal(c);
            c.ebp = !c.esi;
            let (table, dirty) = if second {
                (0x146c, 0x151c)
            } else {
                (0x144c, 0x1518)
            };
            c.ecx = shr(c, c.ecx, 6);
            c.ecx = and(c, c.ecx, 0xf);
            let address = at(c.eax, times(c.ecx, 4)).wrapping_add(table);
            let old = g.u32(address)?;
            c.ebp = and(c, c.ebp, old);
            c.ecx = address;
            c.ebp = or(c, c.ebp, c.edx);
            g.set_u32(c.ecx, c.ebp)?;
            c.ecx = zero(c);
            low16(&mut c.ecx, half(g, c.edi)?);
            c.edx = 1;
            c.ecx = shr(c, c.ecx, 6);
            c.ecx = and(c, c.ecx, 0xf);
            c.edx = shl(c, c.edx, c.ecx);
            mark_sampler(c, g, dirty, c.edx)?;
        }
        if !next_element(c, g)? {
            return sampler_return(c, g);
        }
    }
}

fn shaded_loop(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        shaded_element(c, g)?;
        if !next_element(c, g)? {
            return sampler_return(c, g);
        }
    }
}

/// One element of the pass-limited walk, from 0x172e2.
fn shaded_element(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    let word = half(g, c.edi)?;
    low16(&mut c.ebp, word);
    c.edx = g.u32(at(c.esp, 0x14))?;
    c.esi = c.ebp & 0xffff;
    c.ecx = c.esi;
    c.ecx = and(c, c.ecx, 7);
    g.set_u32(at(c.esp, 0x1c), c.ecx)?;
    let limit = half(g, at(c.edx, times(c.ecx, 4)))?;
    low16(&mut c.ecx, limit);
    cmp16(c, c.ecx, 0xffff);
    if !equal(c) {
        c.ecx = c.ecx as u16 as i16 as u32;
        c.ebx = g.u32(at(c.eax, times(c.ecx, 4)).wrapping_add(0x300))?;
        c.edx = c.esi;
        c.edx = shr(c, c.edx, 3);
        c.edx = and(c, c.edx, 7);
        cmp(c, c.edx, c.ebx);
        if !equal(c) {
            return Ok(());
        }
    }
    c.edx = byte(g, at(c.edi, 3))?;
    c.ecx = byte(g, at(c.edi, 2))?;
    c.ecx = and(c, c.ecx, 7);
    c.ebx = g.u32(at(0x46_7068, times(c.ecx, 4)))?;
    c.ecx = g.u32(at(c.esp, 0x18))?;
    c.edx = g.u32(at(c.ecx, times(c.edx, 4)))?;
    c.ecx = c.ebp;
    c.ecx = and(c, c.ecx, 0x3c0);
    c.edx = and(c, c.edx, c.ebx);
    cmp(c, c.ecx, 0x200);
    if equal(c) {
        test(c, c.ebp & 0x400);
        let second = !equal(c);
        c.ecx = !c.ebx;
        let (bits, dirty) = if second {
            (0x14d4, 0x151c)
        } else {
            (0x14d0, 0x1518)
        };
        let old = g.u32(at(c.eax, bits))?;
        c.ecx = and(c, c.ecx, old);
        c.ecx = or(c, c.ecx, c.edx);
        g.set_u32(at(c.eax, bits), c.ecx)?;
        return mark_sampler(c, g, dirty, 0x100);
    }
    c.ecx = g.u32(at(c.esp, 0x1c))?;
    c.ecx = byte(g, at(c.ecx, c.eax).wrapping_add(0x1520))? as u8 as i8 as u32;
    c.esi = shr(c, c.esi, 6);
    c.esi = and(c, c.esi, 0xf);
    c.ecx = add(c, c.ecx, c.esi);
    test(c, c.ebp & 0x400);
    let second = !equal(c);
    c.esi = !c.ebx;
    let (table, dirty) = if second {
        (0x146c, 0x151c)
    } else {
        (0x144c, 0x1518)
    };
    let address = at(c.eax, times(c.ecx, 4)).wrapping_add(table);
    let old = g.u32(address)?;
    c.esi = and(c, c.esi, old);
    c.esi = or(c, c.esi, c.edx);
    c.edx = 1;
    c.edx = shl(c, c.edx, c.ecx);
    g.set_u32(address, c.esi)?;
    mark_sampler(c, g, dirty, c.edx)
}

fn sampler_return(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x10);
    g.ret(c, 4)
}
