//! Submission state: dirty constants and externs, the
//! pixel shader's inputs, the stream and stage caches and their lookups.

use super::*;

// ---- 0x18d70 ----

/// `0x18d70(esi: context)`: push every dirty vertex constant.
pub(super) fn dirty_vn_constants(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x18);
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esi, 0x1730))?;
    test(c, c.ebp);
    g.set_u32(at(c.esp, 4), c.ebp)?;
    if equal(c) {
        return vn_end(c, g);
    }
    push(c, g, c.ebx)?;
    push(c, g, c.edi)?;
    vn_load(c, g)
}

fn vn_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebp = pop(c, g)?;
    c.esp = add(c, c.esp, 0x18);
    g.ret(c, 0)
}

fn vn_load(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let mask = g.u32(at(c.esp, 0xc))?;
    c.ecx = bsf(c, c.ecx, mask);
    g.set_u32(at(c.esp, 0x10), c.ecx)?;
    c.edi = g.u32(at(c.esp, 0x10))?;
    c.ebx = g.u32(0x40_7488)?;
    c.eax = c.edi;
    c.eax = shl(c, c.eax, 4);
    load_ss(c, g, 0, at(c.eax, c.esi).wrapping_add(0x153c))?;
    c.eax = add(c, c.eax, c.esi);
    store_ss(c, g, 0, at(c.esp, 0x20))?;
    load_ss(c, g, 0, at(c.eax, 0x1538))?;
    store_ss(c, g, 0, at(c.esp, 0x1c))?;
    load_ss(c, g, 0, at(c.eax, 0x1534))?;
    c.eax = g.u32(c.ebx)?;
    c.ecx = at(c.edi, 0x153);
    c.ecx = shl(c, c.ecx, 4);
    store_ss(c, g, 0, at(c.esp, 0x18))?;
    load_ss(c, g, 0, at(c.ecx, c.esi))?;
    cmp(c, c.eax, g.u32(at(c.ebx, 4))?);
    store_ss(c, g, 0, at(c.esp, 0x14))?;
    if c.eflags & CF == 0 {
        c.eax = g.u32(0x40_8648)?;
        c.edx = c.eax;
        c.edx = shr(c, c.edx, 1);
        push(c, g, c.edx)?;
        return g.call(c, 0x3f_aae0, 0x01_8dff);
    }
    vn_push(c, g)
}

fn vn_push(c: &mut CpuAbi, g: &mut Guest) -> Step {
    cmp(c, c.edi, u32::MAX);
    if equal(c) {
        c.ecx = 0x1518;
    } else {
        c.ecx = at(c.edi, 0x1a0);
        c.ecx = shl(c, c.ecx, 4);
    }
    for (from, to) in [(0x14, 4), (0x18, 8), (0x1c, 0xc)] {
        load_ss(c, g, 0, at(c.esp, from))?;
        store_ss(c, g, 0, at(c.eax, to))?;
    }
    load_ss(c, g, 0, at(c.esp, 0x20))?;
    c.ecx = add(c, c.ecx, 0x10_0000);
    g.set_u32(c.eax, c.ecx)?;
    store_ss(c, g, 0, at(c.eax, 0x10))?;
    c.eax = add(c, c.eax, 0x14);
    g.set_u32(c.ebx, c.eax)?;
    c.ecx = c.edi;
    c.eax = 1;
    c.eax = shl(c, c.eax, c.ecx);
    c.ecx = g.u32(at(c.esi, 0x1730))?;
    c.eax = !c.eax;
    c.ebp = and(c, c.ebp, c.eax);
    c.ecx = and(c, c.ecx, c.eax);
    test(c, c.ebp);
    g.set_u32(at(c.esp, 0xc), c.ebp)?;
    g.set_u32(at(c.esi, 0x1730), c.ecx)?;
    if !equal(c) {
        return vn_load(c, g);
    }
    c.edi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    vn_end(c, g)
}

pub(super) fn dirty_vn_resume(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    vn_push(c, g)
}

// ---- 0x1ae70 ----

const SHADER_VALUE: u32 = 0x03_36f0;
const SHADER_COLOR: u32 = 0x03_3980;
const SHADER_SWITCH: u32 = 0x03_4060;

/// `0x1ae70(edi: context)`: refresh the externs both dirty and used.
pub(super) fn dirty_externs(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x24);
    c.ecx = zero(c);
    g.set_u32(at(c.edi, 0x58), c.ecx)?;
    c.edx = g.u32(at(c.edi, 0x30))?;
    c.eax = g.u32(at(c.edi, 0x44))?;
    c.eax = and(c, c.eax, c.edx);
    c.edx = g.u32(at(c.edi, 0x48))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.edi, 0x38))?;
    push(c, g, c.ebp)?;
    let used = g.u32(at(c.edi, 0x34))?;
    c.edx = and(c, c.edx, used);
    g.set_u32(at(c.esp, 0x1c), c.eax)?;
    c.eax = g.u32(at(c.edi, 0x4c))?;
    g.set_u32(at(c.esp, 0x20), c.edx)?;
    c.edx = g.u32(at(c.edi, 0x50))?;
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.edi, 0x3c))?;
    c.eax = and(c, c.eax, c.ebx);
    c.edx = and(c, c.edx, c.esi);
    g.set_u32(at(c.esp, 0x28), c.eax)?;
    c.eax = g.u32(at(c.edi, 0x54))?;
    g.set_u32(at(c.esp, 0x2c), c.edx)?;
    let used = g.u32(at(c.edi, 0x40))?;
    c.eax = and(c, c.eax, used);
    g.set_u32(at(c.esp, 0x1c), c.eax)?;
    c.eax = at(c.esp, 0x20);
    g.set_u32(at(c.esp, 0x10), c.ecx)?;
    g.set_u32(at(c.esp, 0xc), c.eax)?;
    value_word(c, g)
}

/// Start the words of value externs from the one `[esp+0xc]` points at.
fn value_word(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        c.ecx = g.u32(at(c.esp, 0xc))?;
        c.ebp = g.u32(c.ecx)?;
        test(c, c.ebp);
        g.set_u32(at(c.esp, 0x14), c.ebp)?;
        if !equal(c) {
            return value_call(c, g);
        }
        if !next_value_word(c, g)? {
            return colors(c, g);
        }
    }
}

fn value_call(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let mask = g.u32(at(c.esp, 0x14))?;
    c.ecx = bsf(c, c.ecx, mask);
    g.set_u32(at(c.esp, 0x18), c.ecx)?;
    c.edx = g.u32(at(c.esp, 0x10))?;
    c.ebx = g.u32(at(c.esp, 0x18))?;
    c.esi = at(c.edx, c.ebx);
    c.eax = c.esi;
    g.call(c, SHADER_VALUE, 0x01_aeeb)
}

fn next_value_word(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.eax = g.u32(at(c.esp, 0x10))?;
    c.esi = g.u32(at(c.esp, 0xc))?;
    c.eax = add(c, c.eax, 0x20);
    c.esi = add(c, c.esi, 4);
    cmp(c, c.eax, 0x40);
    g.set_u32(at(c.esp, 0xc), c.esi)?;
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    Ok(less(c))
}

fn value_stored(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = c.ebx;
    c.eax = 1;
    c.eax = shl(c, c.eax, c.ecx);
    c.ecx = c.esi;
    c.ecx = sar(c, c.ecx, 5);
    c.edx = 1;
    c.eax = !c.eax;
    c.ebp = and(c, c.ebp, c.eax);
    c.eax = at(c.edi, times(c.ecx, 4)).wrapping_add(0x30);
    c.ecx = c.esi;
    c.ecx = and(c, c.ecx, 0x1f);
    c.edx = shl(c, c.edx, c.ecx);
    store_ss(c, g, 0, at(c.edi, times(c.esi, 4)).wrapping_add(0x5c))?;
    c.ecx = g.u32(c.eax)?;
    g.set_u32(at(c.esp, 0x14), c.ebp)?;
    c.edx = !c.edx;
    c.ecx = and(c, c.ecx, c.edx);
    test(c, c.ebp);
    g.set_u32(c.eax, c.ecx)?;
    if !equal(c) {
        return value_call(c, g);
    }
    if next_value_word(c, g)? {
        value_word(c, g)
    } else {
        colors(c, g)
    }
}

fn colors(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = at(c.esp, 0x28);
    g.set_u32(at(c.esp, 0xc), 0)?;
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    color_word(c, g)
}

fn color_word(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        c.ecx = g.u32(at(c.esp, 0x10))?;
        c.ebp = g.u32(c.ecx)?;
        test(c, c.ebp);
        g.set_u32(at(c.esp, 0x18), c.ebp)?;
        if !equal(c) {
            return color_call(c, g);
        }
        if !next_color_word(c, g)? {
            return switches(c, g);
        }
    }
}

fn color_call(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let mask = g.u32(at(c.esp, 0x18))?;
    c.ecx = bsf(c, c.ecx, mask);
    g.set_u32(at(c.esp, 0x14), c.ecx)?;
    c.edx = g.u32(at(c.esp, 0x14))?;
    c.eax = g.u32(at(c.esp, 0xc))?;
    c.ebx = at(c.eax, c.edx);
    c.ecx = at(c.ebx, times(c.ebx, 2)).wrapping_add(0x42);
    c.esi = at(c.edi, times(c.ecx, 4));
    c.eax = c.ebx;
    g.call(c, SHADER_COLOR, 0x01_af82)
}

fn next_color_word(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.eax = g.u32(at(c.esp, 0xc))?;
    c.esi = g.u32(at(c.esp, 0x10))?;
    c.eax = add(c, c.eax, 0x20);
    c.esi = add(c, c.esi, 4);
    cmp(c, c.eax, 0x40);
    g.set_u32(at(c.esp, 0x10), c.esi)?;
    g.set_u32(at(c.esp, 0xc), c.eax)?;
    Ok(less(c))
}

fn color_stored(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(c.esp, 0x14))?;
    c.edx = 1;
    c.edx = shl(c, c.edx, c.ecx);
    c.ecx = c.ebx;
    c.ecx = and(c, c.ecx, 0x1f);
    c.eax = c.ebx;
    c.edx = !c.edx;
    c.ebp = and(c, c.ebp, c.edx);
    c.edx = 1;
    c.edx = shl(c, c.edx, c.ecx);
    c.eax = sar(c, c.eax, 5);
    c.ecx = g.u32(at(c.edi, times(c.eax, 4)).wrapping_add(0x38))?;
    c.eax = at(c.edi, times(c.eax, 4)).wrapping_add(0x38);
    c.edx = !c.edx;
    c.ecx = and(c, c.ecx, c.edx);
    test(c, c.ebp);
    g.set_u32(at(c.esp, 0x18), c.ebp)?;
    g.set_u32(c.eax, c.ecx)?;
    if !equal(c) {
        return color_call(c, g);
    }
    if next_color_word(c, g)? {
        color_word(c, g)
    } else {
        switches(c, g)
    }
}

fn switches(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebx = g.u32(at(c.esp, 0x1c))?;
    test(c, c.ebx);
    g.set_u32(at(c.esp, 0x18), c.ebx)?;
    if !equal(c) {
        return switch_call(c, g);
    }
    externs_end(c, g)
}

fn switch_call(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let mask = g.u32(at(c.esp, 0x18))?;
    c.ecx = bsf(c, c.ecx, mask);
    g.set_u32(at(c.esp, 0x1c), c.ecx)?;
    c.eax = g.u32(at(c.edi, 0x14))?;
    c.ecx = g.u32(at(c.eax, 2))?;
    c.esi = g.u32(at(c.esp, 0x1c))?;
    push(c, g, c.ecx)?;
    c.eax = c.esi;
    g.call(c, SHADER_SWITCH, 0x01_affe)
}

fn switch_stored(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = c.esi;
    c.edx = 1;
    c.edx = shl(c, c.edx, c.ecx);
    c.ecx = and(c, c.ecx, 0x1f);
    g.set_u32(at(c.edi, times(c.esi, 4)).wrapping_add(0x300), c.eax)?;
    c.eax = c.esi;
    c.edx = !c.edx;
    c.ebx = and(c, c.ebx, c.edx);
    c.edx = 1;
    c.edx = shl(c, c.edx, c.ecx);
    c.eax = sar(c, c.eax, 5);
    let word = at(c.edi, times(c.eax, 4));
    c.esi = g.u32(at(word, 0x40))?;
    g.set_u32(at(c.esp, 0x18), c.ebx)?;
    c.ecx = c.edx;
    c.ecx = !c.ecx;
    c.esi = and(c, c.esi, c.ecx);
    g.set_u32(at(word, 0x40), c.esi)?;
    c.ecx = g.u32(at(word, 0x58))?;
    c.ecx = or(c, c.ecx, c.edx);
    test(c, c.ebx);
    g.set_u32(at(word, 0x58), c.ecx)?;
    if !equal(c) {
        return switch_call(c, g);
    }
    externs_end(c, g)
}

fn externs_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x24);
    g.ret(c, 0)
}

pub(super) fn dirty_externs_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x01_aeeb => value_stored(c, g),
        0x01_af82 => color_stored(c, g),
        _ => switch_stored(c, g),
    }
}

// ---- 0x1ba00 ----

/// `0x1ba00(esi: context)`: gather the pass's pixel shader inputs.
pub(super) fn build_pixel_shader(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x14);
    c.eax = g.u32(at(c.esi, 0x20))?;
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.eax, 0x2c))?;
    c.eax = g.u32(at(c.eax, 0x34))?;
    g.set_u32(at(c.esp, 0x18), c.eax)?;
    c.eax = g.u32(at(c.esi, 0x24))?;
    c.ecx = g.u32(at(c.eax, 0xde))?;
    g.set_u32(at(c.esi, 0x14fc), c.ecx)?;
    c.edx = g.u32(at(c.eax, 0xe6))?;
    g.set_u32(at(c.esi, 0x1504), c.edx)?;
    c.ecx = g.u32(at(c.eax, 0xe2))?;
    g.set_u32(at(c.esi, 0x1500), c.ecx)?;
    c.edx = zero(c);
    let count = half(g, at(c.eax, 0xf6))?;
    low16(&mut c.edx, count);
    c.ebx = zero(c);
    c.ecx = zero(c);
    g.set_u32(at(c.esp, 0xc), c.ebx)?;
    g.set_u32(at(c.esp, 0x14), c.ebp)?;
    set_byte(g, at(c.esp, 0xb), c.ebx)?;
    g.set_u32(at(c.esp, 0x10), c.ecx)?;
    test(c, c.edx & 0xfe00);
    let mut fallback = true;
    if !equal(c) {
        push(c, g, c.edi)?;
        loop {
            shader_input(c, g)?;
            c.eax = g.u32(at(c.esi, 0x24))?;
            c.edx = half(g, at(c.eax, 0xf6))?;
            c.ecx = g.u32(at(c.esp, 0x14))?;
            c.ebx = g.u32(at(c.esp, 0x10))?;
            c.ecx = inc(c, c.ecx);
            c.edx = shr(c, c.edx, 9);
            cmp(c, c.ecx, c.edx);
            g.set_u32(at(c.esp, 0x14), c.ecx)?;
            if !less(c) {
                break;
            }
            c.ebp = g.u32(at(c.esp, 0x18))?;
        }
        let found = byte(g, at(c.esp, 0xf))?;
        low8(&mut c.eax, found);
        test8(c, c.eax);
        c.edi = pop(c, g)?;
        fallback = equal(c);
    }
    if fallback {
        g.set_u32(at(c.esi, 0x1444), 0xc)?;
        g.set_u32(at(c.esi, 0x1448), 0x2000)?;
    }
    cmp(c, c.ebx, 1);
    c.eax = 1;
    if c.eflags & CF == 0 {
        c.eax = c.ebx;
    }
    c.eax = or(c, c.eax, 0x1_1100);
    c.ebp = pop(c, g)?;
    g.set_u32(at(c.esi, 0x14f8), c.eax)?;
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x14);
    g.ret(c, 0)
}

fn shader_input(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.eax = g.u32(at(c.esi, 0x24))?;
    c.edx = zero(c);
    let count = half(g, at(c.eax, 0xf6))?;
    low16(&mut c.edx, count);
    c.eax = g.u32(at(c.esi, 0x20))?;
    c.eax = g.u32(at(c.eax, 0x24))?;
    set_byte(g, at(c.esi, c.ecx).wrapping_add(0x1520), c.ebx)?;
    c.edx = and(c, c.edx, 0x1ff);
    c.edx = add(c, c.edx, c.ecx);
    let constant = half(g, at(c.eax, times(c.edx, 4)))?;
    low16(&mut c.ecx, constant);
    c.eax = at(c.eax, times(c.edx, 4));
    c.eax = half(g, at(c.eax, 2))?;
    c.eax = and(c, c.eax, 0x1ff);
    cmp16(c, c.ecx & 0xffff, 0xffff);
    if equal(c) {
        c.ecx = at(c.eax, times(c.eax, 2));
        c.ebp = at(c.ebp, times(c.ecx, 2));
    } else {
        c.edx = c.ecx as u16 as i16 as u32;
        let selected = g.u32(at(c.esi, times(c.edx, 4)).wrapping_add(0x300))?;
        c.eax = add(c, c.eax, selected);
        c.eax = times(c.eax, 3);
        c.ebp = at(c.ebp, times(c.eax, 2));
    }
    c.edx = half(g, at(c.ebp, 4))?;
    c.edi = g.u32(at(c.esp, 0x1c))?;
    c.eax = c.edx;
    c.eax = and(c, c.eax, 0x1ff);
    c.eax = shl(c, c.eax, 5);
    c.eax = add(c, c.eax, c.edi);
    c.edx = shr(c, c.edx, 9);
    c.edi = zero(c);
    test(c, c.edx);
    if less_or_equal(c) {
        return Ok(());
    }
    c.ecx = at(c.esi, times(c.ebx, 4)).wrapping_add(0x14d8);
    loop {
        let flag = byte(g, at(c.ebp, 2))?;
        test8(c, flag & 1);
        if !equal(c) {
            c.ebx = at(c.edi, 1);
            cmp(c, c.ebx, c.edx);
            if equal(c) {
                return last_input(c, g);
            }
        }
        c.edx = g.u32(c.eax)?;
        c.ebx = g.u32(at(c.esp, 0x10))?;
        g.set_u32(c.ecx.wrapping_sub(0x2c), c.edx)?;
        for (from, to) in [
            (4, 0),
            (8, -0xb4_i32),
            (0xc, -0x4c),
            (0x10, -0x8c),
            (0x14, -0x6c),
        ] {
            c.edx = g.u32(at(c.eax, from))?;
            g.set_u32(c.ecx.wrapping_add_signed(to), c.edx)?;
        }
        c.edx = half(g, at(c.ebp, 4))?;
        c.ebx = inc(c, c.ebx);
        c.ecx = add(c, c.ecx, 4);
        c.eax = add(c, c.eax, 0x20);
        c.edi = inc(c, c.edi);
        c.edx = shr(c, c.edx, 9);
        cmp(c, c.edi, c.edx);
        g.set_u32(at(c.esp, 0x10), c.ebx)?;
        if !less(c) {
            return Ok(());
        }
    }
}

/// The pass's final input, which feeds the final combiner instead.
fn last_input(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.ecx = g.u32(c.eax)?;
    g.set_u32(at(c.esi, 0x1444), c.ecx)?;
    c.edx = g.u32(at(c.eax, 8))?;
    g.set_u32(at(c.esi, 0x1448), c.edx)?;
    c.ecx = g.u32(at(c.eax, 0x10))?;
    g.set_u32(at(c.esi, 0x14d0), c.ecx)?;
    c.edx = g.u32(at(c.eax, 0x14))?;
    g.set_u32(at(c.esi, 0x14d4), c.edx)?;
    set_byte(g, at(c.esp, 0xf), 1)
}

// ---- 0x1c620 and 0x1c6b0 ----

/// `0x1c620(eax: buffer, ecx: cache, edi: offset; stride, declaration)`
/// `ret 8`: set the next stream, marking what changed.
pub(super) fn set_stream(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0xc))?;
    push(c, g, c.esi)?;
    c.esi = c.eax;
    c.eax = g.u32(at(c.ecx, 0x2d0))?;
    c.edx = times(c.eax, 3);
    c.ebx = g.u32(at(c.ecx, times(c.edx, 4)).wrapping_add(0x214))?;
    cmp(c, c.ebx, c.esi);
    c.edx = at(c.ecx, times(c.edx, 4));
    let mut same = false;
    if equal(c) {
        c.ebx = times(c.eax, 3).wrapping_add(0x84);
        cmp(c, g.u32(at(c.ecx, times(c.ebx, 4)))?, c.edi);
        if equal(c) {
            cmp(c, g.u32(at(c.edx, 0x218))?, c.ebp);
            same = equal(c);
        }
    }
    if !same {
        g.set_u32(at(c.edx, 0x218), c.ebp)?;
        g.set_u32(at(c.edx, 0x214), c.esi)?;
        c.edx = times(c.eax, 3).wrapping_add(0x84);
        g.set_u32(at(c.ecx, times(c.edx, 4)), c.edi)?;
        set_byte(g, at(c.ecx, 0x2d4), 1)?;
    }
    let slot = at(c.ecx, times(c.eax, 4));
    c.esi = g.u32(at(slot, 0xcc))?;
    c.edx = g.u32(at(c.esp, 0x14))?;
    cmp(c, c.esi, c.edx);
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    g.set_u32(at(slot, 0x8c), c.edx)?;
    c.eax = g.u32(at(c.ecx, 0x2d0))?;
    c.ebx = pop(c, g)?;
    if !equal(c) {
        set_byte(g, at(c.ecx, 0x20c), 1)?;
    }
    c.eax = inc(c, c.eax);
    g.set_u32(at(c.ecx, 0x2d0), c.eax)?;
    g.ret(c, 8)
}

/// `0x1c6b0(edx: cache)`: empty every stream and declaration slot.
pub(super) fn disable_streams(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.esi)?;
    c.esi = zero(c);
    push(c, g, c.edi)?;
    g.set_u32(at(c.edx, 0x2d0), c.esi)?;
    set_byte(g, at(c.edx, 0x2d4), 1)?;
    set_byte(g, at(c.edx, 0x20c), 1)?;
    c.eax = at(c.edx, 0x214);
    c.ecx = 0x10;
    while c.ecx != 0 {
        g.set_u32(at(c.eax, 4), c.esi)?;
        g.set_u32(c.eax, c.esi)?;
        g.set_u32(c.eax.wrapping_sub(4), c.esi)?;
        c.eax = add(c, c.eax, 0xc);
        c.ecx = dec(c, c.ecx);
    }
    c.eax = zero(c);
    set_byte(g, at(c.edx, 0x20c), 1)?;
    for base in [0xcc, 0x8c] {
        c.ecx = 0x10;
        c.edi = at(c.edx, base);
        fill(c, g)?;
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    g.ret(c, 0)
}

// ---- 0x224f0 ----

const STAGE_DIRTY: u32 = 0x40_7490;
const STAGE_VALUES: u32 = 0x40_4dd0;

/// `0x224f0(eax: stage, ecx: value, edx: state)`: cache a texture stage
/// state, or hand it to the device call that owns it.
pub(super) fn stage_state(c: &mut CpuAbi, g: &mut Guest) -> Step {
    cmp(c, c.edx, 0xc);
    push(c, g, c.ebx)?;
    push(c, g, c.esi)?;
    c.ebx = c.ecx;
    if less(c) {
        c.ecx = c.eax;
        c.esi = 1;
        c.esi = shl(c, c.esi, c.ecx);
        c.ecx = g.u32(STAGE_DIRTY)?;
        c.eax = shl(c, c.eax, 5);
        c.ecx = or(c, c.ecx, c.esi);
        c.eax = add(c, c.eax, c.edx);
        c.esi = pop(c, g)?;
        g.set_u32(at(STAGE_VALUES, times(c.eax, 4)), c.ebx)?;
        g.set_u32(STAGE_DIRTY, c.ecx)?;
        c.ebx = pop(c, g)?;
        return g.ret(c, 0);
    }
    cmp(c, c.edx, 0x16);
    if less(c) {
        c.esi = g.u32(STAGE_DIRTY)?;
        c.ecx = g.u32(at(0x43_e5e8, times(c.edx, 4)))?;
        c.esi = or(c, c.esi, c.ecx);
        c.eax = shl(c, c.eax, 5);
        g.set_u32(STAGE_DIRTY, c.esi)?;
        c.eax = add(c, c.eax, c.edx);
        c.esi = pop(c, g)?;
        g.set_u32(at(STAGE_VALUES, times(c.eax, 4)), c.ebx)?;
        c.ebx = pop(c, g)?;
        return g.ret(c, 0);
    }
    cmp(c, c.edx, 0x1c);
    if equal(c) {
        push(c, g, c.ebx)?;
        c.esi = c.eax;
        return g.call(c, 0x3f_5d20, 0x02_2555);
    }
    cmp(c, c.edx, 0x1d);
    if equal(c) {
        return g.call(c, 0x3f_5ea0, 0x02_2562);
    }
    cmp(c, c.edx, 0x1e);
    if equal(c) {
        return g.call(c, 0x3f_5ef0, 0x02_256f);
    }
    cmp(c, c.edx, 0x1b);
    if equal(c) || less(c) {
        push(c, g, c.ebx)?;
        push(c, g, c.edx)?;
        return g.call(c, 0x3f_5e30, 0x02_257e);
    }
    stage_end(c, g)
}

fn stage_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 0)
}

pub(super) fn stage_state_resume(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    stage_end(c, g)
}

// ---- 0x33670 ----

/// `0x33670(eax: object) -> xmm0`: the camo amount of the unit carrying it.
pub(super) fn active_camo(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.esi)?;
    push(c, g, u32::MAX)?;
    c.esi = c.eax;
    g.call(c, 0x0b_adc0, 0x03_367a)
}

pub(super) fn active_camo_resume(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    test(c, c.eax);
    c.xmm[1] = [0; 16];
    c.xmm[0] = c.xmm[1];
    if !equal(c) {
        c.ecx = g.u32(0x4e_0300)?;
        loop {
            let kind = byte(g, at(c.eax, 0xaa))?;
            low8(&mut c.edx, kind);
            test8(c, c.edx);
            if equal(c) {
                c.ecx = g.u32(at(c.ecx, 0x44))?;
                c.esi = and(c, c.esi, 0xffff);
                c.eax = times(c.esi, 3);
                c.edx = g.u32(at(c.ecx, times(c.eax, 4)).wrapping_add(8))?;
                load_ss(c, g, 0, at(c.edx, 0x2b0))?;
                let (floor, amount) = (low_ss(c, 1), low_ss(c, 0));
                comiss(c, 0x03_36d1, floor, amount)?;
                let mut clamp = above(c);
                if !clamp {
                    load_ss(c, g, 1, 0x45_dbc0)?;
                    let ceiling = low_ss(c, 1);
                    comiss(c, 0x03_36de, amount, ceiling)?;
                    clamp = above(c);
                }
                if clamp {
                    c.xmm[0] = c.xmm[1];
                }
                break;
            }
            c.eax = g.u32(at(c.eax, 0x14))?;
            cmp(c, c.eax, u32::MAX);
            if equal(c) {
                break;
            }
            c.edx = g.u32(at(c.ecx, 0x44))?;
            c.esi = c.eax;
            c.eax = and(c, c.eax, 0xffff);
            c.eax = times(c.eax, 3);
            c.eax = g.u32(at(c.edx, times(c.eax, 4)).wrapping_add(8))?;
            test(c, c.eax);
            if equal(c) {
                break;
            }
        }
    }
    c.esi = pop(c, g)?;
    g.ret(c, 0)
}

// ---- 0x34060 and 0x35510 ----

/// `0x34060(eax: extern; flags) -> eax` `ret 4`: an extern switch's value.
pub(super) fn switch_extern(c: &mut CpuAbi, g: &mut Guest) -> Step {
    const PASS: u32 = 0x48_58c4;
    let target = g.u32(at(0x3_40e0, times(c.eax, 4)))?;
    match target {
        0x3_4067 => c.eax = g.u32(0x48_5a2c)?,
        0x3_406f => {
            c.ecx = g.u32(PASS)?;
            c.eax = signed_half(g, at(c.ecx, 0x8a))?;
        }
        0x3_407f => {
            c.edx = g.u32(PASS)?;
            c.eax = signed_half(g, at(c.edx, 0x80))?;
        }
        0x3_408f => c.eax = g.u32(0x48_5a64)?,
        0x3_4097 => c.eax = g.u32(0x48_5a68)?,
        0x3_409f => {
            c.eax = g.u32(PASS)?;
            let flag = byte(g, c.eax)?;
            test8(c, flag & 2);
            let mut enabled = false;
            if equal(c) {
                c.ecx = g.u32(0x4b_a014)?;
                c.ecx = shr(c, c.ecx, 1);
                test8(c, c.ecx & 1);
                if !equal(c) {
                    c.eax = g.u32(at(c.esp, 4))?;
                    test8(c, (c.eax >> 8) & 0x20);
                    enabled = !equal(c);
                }
            }
            if enabled {
                c.eax = 1;
            } else {
                c.eax = zero(c);
            }
        }
        0x3_40cc => {
            c.edx = g.u32(PASS)?;
            c.eax = g.u32(c.edx)?;
            c.eax = shr(c, c.eax, 1);
            c.eax = !c.eax;
            c.eax = and(c, c.eax, 1);
        }
        _ => return Ok(TransferAbi::jump(target)),
    }
    g.ret(c, 4)
}

/// `0x35510(eax: layer) -> eax`: the render layer of a postprocess layer.
pub(super) fn postprocess_layer(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let target = g.u32(at(0x3_558c, times(c.eax, 4)))?;
    // Each arm is a `mov eax, layer; ret` of six bytes.
    const LAYERS: [u32; 19] = [
        1, 8, 7, 2, 15, 3, 5, 6, 12, 13, 14, 10, 11, 17, 16, 18, 19, 20, 21,
    ];
    let offset = target.wrapping_sub(0x3_5517);
    match LAYERS.get((offset / 6) as usize) {
        Some(&layer) if offset % 6 == 0 => c.eax = layer,
        _ => return Ok(TransferAbi::jump(target)),
    }
    g.ret(c, 0)
}
