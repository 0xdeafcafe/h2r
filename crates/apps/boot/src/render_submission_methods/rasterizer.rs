//! Texture cache binding, render state toggles and the vblank counter.

use super::*;

const TAGS: u32 = 0x4e_3b44;
const RASTERIZER_GLOBALS: u32 = 0x48_5a80;
const DEVICE: u32 = 0x40_7488;
const SET_RENDER_STATE: u32 = 0x3f_5cf0;
const SET_STENCIL_STATE: u32 = 0x3f_5b20;
const BITMAP_DATA: u32 = 0x13_7550;
const CACHE_LOAD: u32 = 0x01_2360;
const BIND: u32 = 0x01_4390;

// ---- 0x12310 ----

pub(super) fn load_bitmap(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(0x4e_6488)?;
    push(c, g, c.esi)?;
    c.esi = c.eax;
    c.ecx = g.u32(at(c.esi, 0x70))?;
    c.eax = zero(c);
    cmp(c, c.ecx, c.edx);
    if !less_or_equal(c) {
        c.eax = g.u32(at(c.esi, 0x50))?;
    }
    test(c, c.eax);
    if !equal(c) {
        return bitmap_loaded(c, g);
    }
    c.eax = g.u32(at(c.esi, 0x50))?;
    c.edx = 3;
    c.xmm[1] = c.xmm[2];
    g.call(c, 0x01_2ccf0, 0x01_234c)
}

fn bitmap_loaded(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    g.ret(c, 0)
}

pub(super) fn load_bitmap_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    if pc == 0x01_234c {
        test(c, c.eax);
        if equal(c) {
            push(c, g, 3)?;
            push(c, g, c.esi)?;
            c.xmm[1] = c.xmm[2];
            return g.call(c, 0x01_2ce00, 0x01_235b);
        }
    }
    bitmap_loaded(c, g)
}

// ---- 0x14280 ----

pub(super) fn vblank(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(0x48_5ab0)?;
    push(c, g, c.esi)?;
    c.esi = g.u32(0x48_5ab4)?;
    c.eax = zero(c);
    let carry = u32::from(c.edx == u32::MAX);
    c.edx = add(c, c.edx, 1);
    // `adc esi, eax` with EAX zero.
    add_flags(c, c.esi, carry);
    c.esi = c.esi.wrapping_add(carry);
    g.set_u32(0x48_5ab0, c.edx)?;
    g.set_u32(0x48_5ab4, c.esi)?;
    c.edx = g.u32(at(c.ecx, 4))?;
    cmp(c, c.edx, g.u32(0x55_e6b8)?);
    if !equal(c) {
        c.eax = g.u32(0x48_5abc)?;
        c.edx = g.u32(0x48_5ab8)?;
        c.esi = g.u32(0x48_5ab4)?;
        c.eax = g.u32(0x48_5ab0)?;
        c.eax = sub(c, c.eax, c.edx);
        c.edx = g.u32(0x48_5ab0)?;
        c.esi = g.u32(0x48_5ab4)?;
        g.set_u32(0x48_5ab8, c.edx)?;
        g.set_u32(0x48_5abc, c.esi)?;
        c.ecx = g.u32(at(c.ecx, 4))?;
        g.set_u32(0x55_e6b8, c.ecx)?;
    }
    c.esi = pop(c, g)?;
    g.ret(c, 0)
}

// ---- 0x142f0 ----

pub(super) fn blend_function(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    low16(&mut c.edi, c.eax);
    c.eax = zero(c);
    cmp16(c, c.edi, 0xa);
    let unequal = u32::from(!equal(c));
    low8(&mut c.eax, unequal);
    c.ecx = 0x4_0304;
    c.esi = c.eax;
    c.edx = c.esi;
    g.set_u32(0x4b_82e8, c.esi)?;
    g.call(c, SET_RENDER_STATE, 0x01_4312)
}

pub(super) fn blend_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x01_4312 => {
            cmp16(c, c.edi, 0xa);
            g.set_u32(0x40_7584, c.esi)?;
            if equal(c) {
                return blend_end(c, g);
            }
            c.esi = c.edi as u16 as i16 as u32;
            c.esi = shl(c, c.esi, 2);
            c.edi = g.u32(at(c.esi, 0x45_0718))?;
            c.edx = c.edi;
            c.ecx = 0x4_0344;
            g.set_u32(0x4b_82f4, c.edi)?;
            g.call(c, SET_RENDER_STATE, 0x01_433c)
        }
        0x01_433c => {
            g.set_u32(0x40_7590, c.edi)?;
            c.edi = g.u32(at(c.esi, 0x45_06e8))?;
            c.edx = c.edi;
            c.ecx = 0x4_0348;
            g.set_u32(0x4b_82f8, c.edi)?;
            g.call(c, SET_RENDER_STATE, 0x01_435a)
        }
        0x01_435a => {
            c.esi = g.u32(at(c.esi, 0x45_06b8))?;
            c.edx = c.esi;
            c.ecx = 0x4_0350;
            g.set_u32(0x40_7594, c.edi)?;
            g.set_u32(0x4b_8324, c.esi)?;
            g.call(c, SET_RENDER_STATE, 0x01_4378)
        }
        _ => {
            g.set_u32(0x40_75c0, c.esi)?;
            blend_end(c, g)
        }
    }
}

fn blend_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    g.ret(c, 0)
}

// ---- 0x14390 ----

pub(super) fn bitmap_data(c: &mut CpuAbi, g: &mut Guest) -> Step {
    test(c, c.edi);
    if equal(c) {
        low8(&mut c.eax, 1);
        return g.ret(c, 0);
    }
    c.eax = c.edi;
    c.esi = c.esi as u16 as i16 as u32;
    g.call(c, 0x01_2310, 0x01_439e)
}

pub(super) fn bitmap_data_resume(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    g.set_u32(times(c.esi, 4).wrapping_add(0x51_f3d8), c.eax)?;
    c.ecx = signed_half(g, at(c.edi, 4))?;
    c.eax = signed_half(g, at(c.edi, 6))?;
    g.set_u32(times(c.esi, 4).wrapping_add(0x48_5af4), c.ecx)?;
    g.set_u32(times(c.esi, 4).wrapping_add(0x48_5b04), c.eax)?;
    low8(&mut c.eax, 1);
    g.ret(c, 0)
}

// ---- shared by 0x14480, 0x144f0 and 0x14560 ----

/// The bitmap tag's frame count into ECX; false if it has none.
fn frame_count(c: &mut CpuAbi, g: &Guest) -> Fault<bool> {
    c.ecx = g.u32(TAGS)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.eax = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    c.ecx = g.u32(at(c.eax, 0x44))?;
    test(c, c.ecx);
    Ok(!less_or_equal(c))
}

/// `cdq; idiv ecx` of the frame at `[esp + offset]` by a positive count.
fn wrap_frame(c: &mut CpuAbi, g: &Guest, offset: u32) -> Fault {
    let frame = signed_half(g, at(c.esp, offset))? as i32;
    let count = c.ecx as i32;
    c.eax = (frame / count) as u32;
    c.edx = (frame % count) as u32;
    flags(c, 0, 0, STATUS);
    Ok(())
}

// ---- 0x14480 ----

pub(super) fn direct_non_blocking(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ebx)?;
    push(c, g, c.esi)?;
    c.esi = c.eax;
    low8(&mut c.ebx, 0);
    logic_flags(c, 0);
    cmp(c, c.esi, u32::MAX);
    if !equal(c) && frame_count(c, g)? {
        wrap_frame(c, g, 0x10)?;
        push(c, g, c.edi)?;
        c.eax = c.esi;
        c.ecx = c.edx;
        return g.call(c, BITMAP_DATA, 0x01_44b6);
    }
    c.esi = pop(c, g)?;
    low8(&mut c.eax, c.ebx);
    c.ebx = pop(c, g)?;
    g.ret(c, 8)
}

pub(super) fn direct_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x01_44b6 => {
            c.edi = c.eax;
            test(c, c.edi);
            if !equal(c) {
                c.xmm[2] = [0; 16];
                return g.call(c, CACHE_LOAD, 0x01_44c4);
            }
        }
        0x01_44c4 => {
            test(c, c.eax);
            if equal(c) {
                c.edi = pop(c, g)?;
                c.esi = pop(c, g)?;
                low8(&mut c.eax, 1);
                c.ebx = pop(c, g)?;
                return g.ret(c, 8);
            }
            c.esi = g.u32(at(c.esp, 0x10))?;
            c.xmm[2] = [0; 16];
            return g.call(c, BIND, 0x01_44d4);
        }
        _ => {}
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    low8(&mut c.eax, c.ebx);
    c.ebx = pop(c, g)?;
    g.ret(c, 8)
}

// ---- 0x144f0 ----

pub(super) fn set_texture(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.edi = c.eax;
    cmp(c, c.edi, u32::MAX);
    c.esi = c.ecx;
    if !equal(c) && frame_count(c, g)? {
        wrap_frame(c, g, 0x10)?;
        c.eax = c.edi;
        c.ecx = c.edx;
        return g.call(c, BITMAP_DATA, 0x01_4525);
    }
    fallback_texture(c, g)
}

fn fallback_texture(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(RASTERIZER_GLOBALS)?;
    c.eax = g.u32(at(c.eax, times(c.ebx, 8)).wrapping_add(0x64))?;
    cmp(c, c.eax, u32::MAX);
    if equal(c) {
        return set_texture_end(c, g);
    }
    c.ecx = g.u32(at(c.esp, 0xc))?;
    g.call(c, BITMAP_DATA, 0x01_4544)
}

fn bind_texture(c: &mut CpuAbi, g: &mut Guest) -> Step {
    load_ss(c, g, 2, at(c.esp, 0x14))?;
    c.edi = c.eax;
    g.call(c, BIND, 0x01_4555)
}

fn set_texture_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    g.ret(c, 0xc)
}

pub(super) fn set_texture_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x01_4525 => {
            c.edx = signed_half(g, at(c.eax, 0xa))?;
            cmp(c, c.edx, c.ebx);
            if equal(c) {
                bind_texture(c, g)
            } else {
                fallback_texture(c, g)
            }
        }
        0x01_4544 => {
            test(c, c.eax);
            if equal(c) {
                set_texture_end(c, g)
            } else {
                bind_texture(c, g)
            }
        }
        _ => set_texture_end(c, g),
    }
}

// ---- 0x14560 ----

pub(super) fn non_blocking(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0xc))?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.edi = c.eax;
    low8(&mut c.ebx, 0);
    logic_flags(c, 0);
    cmp(c, c.edi, u32::MAX);
    c.esi = c.ecx;
    if !equal(c) && frame_count(c, g)? {
        wrap_frame(c, g, 0x1c)?;
        c.eax = c.edi;
        c.ecx = c.edx;
        return g.call(c, BITMAP_DATA, 0x01_459d);
    }
    fallback_non_blocking(c, g)
}

fn fallback_non_blocking(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(RASTERIZER_GLOBALS)?;
    c.eax = g.u32(at(c.edx, times(c.ebp, 8)).wrapping_add(0x64))?;
    cmp(c, c.eax, u32::MAX);
    if equal(c) {
        return non_blocking_end(c, g);
    }
    c.ecx = g.u32(at(c.esp, 0x18))?;
    g.call(c, BITMAP_DATA, 0x01_45cb)
}

fn bind_non_blocking(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.xmm[2] = [0; 16];
    g.call(c, BIND, 0x01_45d9)
}

fn non_blocking_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    low8(&mut c.eax, c.ebx);
    c.ebx = pop(c, g)?;
    g.ret(c, 0xc)
}

pub(super) fn non_blocking_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x01_459d => {
            c.xmm[2] = [0; 16];
            c.edi = c.eax;
            g.call(c, CACHE_LOAD, 0x01_45a7)
        }
        0x01_45a7 => {
            test(c, c.eax);
            if equal(c) {
                c.edi = pop(c, g)?;
                c.esi = pop(c, g)?;
                c.ebp = pop(c, g)?;
                low8(&mut c.eax, 1);
                c.ebx = pop(c, g)?;
                return g.ret(c, 0xc);
            }
            c.edx = signed_half(g, at(c.edi, 0xa))?;
            cmp(c, c.edx, c.ebp);
            if equal(c) {
                bind_non_blocking(c, g)
            } else {
                fallback_non_blocking(c, g)
            }
        }
        0x01_45cb => {
            c.edi = c.eax;
            test(c, c.edi);
            if equal(c) {
                non_blocking_end(c, g)
            } else {
                bind_non_blocking(c, g)
            }
        }
        _ => {
            let width = half(g, at(c.edi, 4))?;
            low16(&mut c.eax, width);
            let height = half(g, at(c.edi, 6))?;
            low16(&mut c.ecx, height);
            set_half(g, 0x55_ece0, c.eax)?;
            set_half(g, 0x55_ece2, c.ecx)?;
            non_blocking_end(c, g)
        }
    }
}

// ---- 0x15180 ----

pub(super) fn pixel_shader(c: &mut CpuAbi, g: &mut Guest) -> Step {
    test(c, c.edx);
    c.ecx = g.u32(DEVICE)?;
    if !equal(c) {
        c.eax = at(c.ecx, 0x924);
        g.set_u32(c.eax, 1)?;
        g.set_u32(at(c.ecx, 0x928), 0)?;
        g.set_u32(at(c.ecx, 0x92c), c.edx)?;
    } else {
        c.eax = zero(c);
    }
    Ok(TransferAbi::jump(0x3f_a3d0))
}

// ---- 0x152a0 ----

const CONSTANTS_ONE: u32 = 0x3f_7230;
const CONSTANTS_MANY: u32 = 0x3f_7330;

pub(super) fn model_skinning(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x30);
    c.eax = zero(c);
    cmp(c, c.esi, u32::MAX);
    if equal(c) {
        return identity_skinning(c, g);
    }
    cmp(c, c.ecx, u32::MAX);
    if !equal(c) {
        test(c, c.ecx);
        if !sign(c) {
            c.ecx = and(c, c.ecx, 0x0fff_ffff);
            c.ecx = add(c, c.ecx, 0x48_7b1c);
            c.eax = c.ecx;
        }
    }
    let record = at(c.eax, times(c.esi, 4));
    c.ecx = signed_half(g, at(record, 4))?;
    c.ecx = times(c.ecx, 3);
    c.ecx = shl(c, c.ecx, 4);
    c.edx = at(c.ecx, c.eax).wrapping_add(0x44);
    c.eax = half(g, at(record, 6))?;
    c.eax = times(c.eax, 3);
    cmp(c, c.eax, 1);
    c.ecx = 0x32;
    if equal(c) {
        return g.call(c, CONSTANTS_ONE, 0x01_52e7);
    }
    c.eax = shl(c, c.eax, 2);
    push(c, g, c.eax)?;
    g.call(c, CONSTANTS_MANY, 0x01_52fb)
}

/// The three rows of an identity transform, built on the stack.
fn identity_skinning(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.xmm[0] = [0; 16];
    load_ss(c, g, 1, 0x45_dbc0)?;
    push(c, g, 0xc)?;
    c.edx = at(c.esp, 4);
    c.ecx = 0x32;
    store_ss(c, g, 1, at(c.esp, 4))?;
    store_ss(c, g, 0, at(c.esp, 8))?;
    store_ss(c, g, 0, at(c.esp, 0xc))?;
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    store_ss(c, g, 0, at(c.esp, 0x14))?;
    store_ss(c, g, 1, at(c.esp, 0x18))?;
    store_ss(c, g, 0, at(c.esp, 0x1c))?;
    g.set_u32(at(c.esp, 0x20), c.eax)?;
    store_ss(c, g, 0, at(c.esp, 0x24))?;
    store_ss(c, g, 0, at(c.esp, 0x28))?;
    store_ss(c, g, 1, at(c.esp, 0x2c))?;
    g.set_u32(at(c.esp, 0x30), c.eax)?;
    g.call(c, CONSTANTS_MANY, 0x01_5363)
}

pub(super) fn skinning_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    if pc != 0x01_5363 {
        set_byte(g, 0x48_5af0, 1)?;
    }
    c.esp = add(c, c.esp, 0x30);
    g.ret(c, 0)
}

// ---- 0x15680 ----

pub(super) fn stipple_mode(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = c.eax as u16 as i16 as u32;
    push(c, g, c.esi)?;
    c.esi = zero(c);
    c.eax = sub(c, c.eax, c.esi);
    if equal(c) {
        c.edx = zero(c);
        c.ecx = 0x4_147c;
        g.set_u32(0x4b_8348, c.esi)?;
        return g.call(c, SET_RENDER_STATE, 0x01_5705);
    }
    c.eax = dec(c, c.eax);
    if equal(c) {
        c.edx = 1;
        c.ecx = 0x4_147c;
        g.set_u32(0x4b_8348, 1)?;
        return g.call(c, SET_RENDER_STATE, 0x01_56db);
    }
    c.eax = dec(c, c.eax);
    if equal(c) {
        c.edx = zero(c);
        c.ecx = 0x4_147c;
        g.set_u32(0x4b_8348, c.esi)?;
        return g.call(c, SET_RENDER_STATE, 0x01_56a6);
    }
    c.esi = pop(c, g)?;
    g.ret(c, 0)
}

pub(super) fn stipple_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x01_56a6 => {
            push(c, g, 0x110)?;
            g.set_u32(0x4b_8474, 0x110)?;
            g.set_u32(0x40_75e4, c.esi)?;
            g.call(c, SET_STENCIL_STATE, 0x01_56c0)
        }
        0x01_56db => {
            push(c, g, c.esi)?;
            g.set_u32(0x40_75e4, 1)?;
            g.set_u32(0x4b_8474, c.esi)?;
            g.call(c, SET_STENCIL_STATE, 0x01_56f1)
        }
        0x01_5705 => {
            push(c, g, c.esi)?;
            g.set_u32(0x4b_8474, c.esi)?;
            g.set_u32(0x40_75e4, c.esi)?;
            g.call(c, SET_STENCIL_STATE, 0x01_5717)
        }
        _ => {
            c.esi = pop(c, g)?;
            g.ret(c, 0)
        }
    }
}

// ---- 0x15cd0 ----

pub(super) fn hack_palette(c: &mut CpuAbi, g: &mut Guest) -> Step {
    test(c, c.ecx);
    c.eax = 0x00ff_4060;
    if !less(c) {
        cmp(c, c.ecx, g.u32(0x50_93ac)?);
        if less(c) {
            c.ecx = times(c.ecx, 3);
            c.ecx = g.u32(times(c.ecx, 4).wrapping_add(0x48_4dd4))?;
            c.ecx = or(c, c.ecx, 0x8000_0000);
            c.edx = and(c, c.edx, 0xff);
            c.eax = g.u32(at(c.ecx, times(c.edx, 4)))?;
        }
    }
    g.ret(c, 0)
}
