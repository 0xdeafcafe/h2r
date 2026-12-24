//! A pass's constants into the shader constant cache.

use super::*;

const COLOR_TO_PIXEL: u32 = 0x13_1e50;
const EVALUATE: u32 = 0x01_b230;

// ---- 0x17000 ----

/// `0x17000(eax: context; pass)`: copy a pass's vertex constants into the
/// bank its registers name, marking them dirty.
pub(super) fn vertex_constants(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x14);
    c.ecx = at(c.eax, 0x1530);
    c.edx = at(c.eax, 0x1630);
    g.set_u32(at(c.esp, 4), c.ecx)?;
    g.set_u32(at(c.esp, 8), c.edx)?;
    c.ecx = at(c.eax, 0x1730);
    c.edx = at(c.eax, 0x1734);
    g.set_u32(at(c.esp, 0xc), c.ecx)?;
    c.ecx = g.u32(at(c.eax, 0xc))?;
    c.eax = g.u32(at(c.eax, 0x10))?;
    c.eax = g.u32(at(c.eax, 0x24))?;
    g.set_u32(at(c.esp, 0x10), c.edx)?;
    c.edx = g.u32(at(c.esp, 0x18))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.ecx, 0x18))?;
    c.ecx = half(g, c.edx)?;
    c.edx = c.ecx;
    c.edx = and(c, c.edx, 0x1ff);
    c.ecx = shr(c, c.ecx, 9);
    test(c, c.ecx);
    push(c, g, c.edi)?;
    c.edi = at(c.eax, times(c.edx, 4));
    g.set_u32(at(c.esp, 8), 0)?;
    if !less_or_equal(c) {
        push(c, g, c.ebp)?;
        push(c, g, c.esi)?;
        loop {
            copy_constant(c, g)?;
            c.edx = g.u32(at(c.esp, 0x28))?;
            c.ecx = half(g, c.edx)?;
            c.eax = g.u32(at(c.esp, 0x10))?;
            c.edi = add(c, c.edi, 4);
            c.eax = inc(c, c.eax);
            c.ecx = shr(c, c.ecx, 9);
            cmp(c, c.eax, c.ecx);
            g.set_u32(at(c.esp, 0x10), c.eax)?;
            if !less(c) {
                break;
            }
        }
        c.esi = pop(c, g)?;
        c.ebp = pop(c, g)?;
    }
    c.edi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x14);
    g.ret(c, 4)
}

fn copy_constant(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.ecx = half(g, c.edi)?;
    c.eax = c.ecx;
    c.eax = shr(c, c.eax, 4);
    c.eax = and(c, c.eax, 1);
    c.eax = shl(c, c.eax, 2);
    c.esi = g.u32(at(c.esp, 0x14).wrapping_add(c.eax))?;
    c.eax = g.u32(at(c.esp, 0x1c).wrapping_add(c.eax))?;
    c.ecx = and(c, c.ecx, 0xf);
    c.ebp = 1;
    c.ebp = shl(c, c.ebp, c.ecx);
    c.edx = c.ecx;
    c.ecx = g.u32(c.eax)?;
    c.edx = shl(c, c.edx, 4);
    c.edx = add(c, c.edx, c.esi);
    c.esi = byte(g, at(c.edi, 3))?;
    c.ecx = or(c, c.ecx, c.ebp);
    g.set_u32(c.eax, c.ecx)?;
    c.eax = zero(c);
    let source = half(g, c.edi)?;
    low16(&mut c.eax, source);
    c.esi = shl(c, c.esi, 4);
    c.esi = add(c, c.esi, c.ebx);
    c.eax = shr(c, c.eax, 5);
    c.eax = and(c, c.eax, 0x1f);
    cmp(c, c.eax, 0x14);
    if c.eflags & (CF | ZF) == 0 {
        return Ok(());
    }
    c.ecx = byte(g, at(c.eax, 0x17154))?;
    // The dwords each arm of retail's switch moves, alternating EAX and ECX.
    let (offsets, eax_first): (&[u32], bool) = match g.u32(at(0x17130, times(c.ecx, 4)))? {
        0x170b4 => (&[0], true),
        0x170ba => (&[4], false),
        // Three table entries start in the middle of a longer copy.
        0x170cc => (&[8], true),
        0x17102 => (&[0xc], false),
        0x170ea => (&[8, 0xc], false),
        0x170c2 => (&[0, 4, 8], true),
        0x170d4 => (&[0, 4], false),
        0x170e0 => (&[0, 4, 8, 0xc], false),
        0x170f8 => (&[0, 4, 0xc], false),
        _ => (&[], true),
    };
    for (i, &offset) in offsets.iter().enumerate() {
        let value = g.u32(at(c.esi, offset))?;
        if (i % 2 == 0) == eax_first {
            c.eax = value;
        } else {
            c.ecx = value;
        }
        g.set_u32(at(c.edx, offset), value)?;
    }
    Ok(())
}

/// Clamp `xmm0` to `[0, 1]` by the parameter's range into a lerp of its
/// bounds, unless the parameter's flags say to keep the raw value.
fn ranged(c: &mut CpuAbi, g: &Guest, block: u32, pcs: [u32; 5]) -> Fault {
    let flag = byte(g, at(block, 1))?;
    test8(c, flag & 0xf0);
    if !equal(c) {
        return Ok(());
    }
    c.xmm[3] = [0; 16];
    let (one, value) = (low_ss(c, 3), low_ss(c, 0));
    comiss(c, pcs[0], one, value)?;
    load_ss(c, g, 2, at(block, 4))?;
    load_ss(c, g, 1, at(block, 8))?;
    let mut clamp = above(c);
    if !clamp {
        load_ss(c, g, 3, 0x45_dbc0)?;
        let one = low_ss(c, 3);
        comiss(c, pcs[1], value, one)?;
        clamp = above(c);
    }
    if clamp {
        c.xmm[0] = c.xmm[3];
    }
    let (base, amount) = (low_ss(c, 2), low_ss(c, 0));
    sse(c, pcs[2], SseOp::SubSs, 1, base)?;
    sse(c, pcs[3], SseOp::MulSs, 1, amount)?;
    sse(c, pcs[4], SseOp::AddSs, 1, base)?;
    c.xmm[0] = c.xmm[1];
    Ok(())
}

// ---- 0x17550 ----

/// `0x17550(ebx: context; pass)`: evaluate the pass's animated bitmap
/// parameters into the context.
pub(super) fn volatile_bitmaps(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 4))?;
    c.eax = half(g, c.eax)?;
    c.esp = sub(c, c.esp, 0x10);
    test(c, c.eax & 0xfe00);
    if !equal(c) {
        c.edx = g.u32(at(c.ebx, 0xc))?;
        c.edx = g.u32(at(c.edx, 0x58))?;
        c.eax &= 0xffff;
        c.ecx = c.eax;
        c.ecx = and(c, c.ecx, 0x1ff);
        c.eax = shr(c, c.eax, 9);
        test(c, c.eax);
        c.ecx = at(c.edx, times(c.ecx, 4));
        g.set_u32(c.esp, c.ecx)?;
        g.set_u32(at(c.esp, 8), 0)?;
        if !less_or_equal(c) {
            push(c, g, c.ebp)?;
            push(c, g, c.esi)?;
            push(c, g, c.edi)?;
            return bitmap_passes(c, g);
        }
    }
    bitmaps_end(c, g)
}

fn bitmaps_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = add(c, c.esp, 0x10);
    g.ret(c, 4)
}

fn bitmap_passes(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        c.edx = g.u32(at(c.esp, 0xc))?;
        c.eax = byte(g, at(c.edx, 3))?;
        c.ecx = g.u32(at(c.ebx, 0xc))?;
        c.edx = g.u32(at(c.ecx, 0x50))?;
        c.ecx = g.u32(at(c.ecx, 0x48))?;
        c.eax = at(c.edx, times(c.eax, 2));
        g.set_u32(at(c.esp, 0x18), c.eax)?;
        c.eax = half(g, c.eax)?;
        c.edx = c.eax;
        c.edx = and(c, c.edx, 0x1ff);
        c.eax = shr(c, c.eax, 9);
        test(c, c.eax);
        c.edi = at(c.ecx, times(c.edx, 4));
        g.set_u32(at(c.esp, 0x10), 0)?;
        if !less_or_equal(c) {
            return bitmap_call(c, g);
        }
        if !next_bitmap_pass(c, g)? {
            return bitmaps_done(c, g);
        }
    }
}

fn bitmap_call(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = signed_half(g, c.edi)?;
    c.edx = times(c.eax, 5);
    c.eax = g.u32(at(c.ebx, 0xc))?;
    c.ecx = g.u32(at(c.eax, 0x40))?;
    c.esi = g.u32(at(c.ecx, times(c.edx, 4)))?;
    c.eax = at(c.ecx, times(c.edx, 4));
    c.edx = g.u32(at(c.eax, 8))?;
    c.ecx = g.u32(at(c.eax, 4))?;
    c.ebp = at(c.eax, 0xc);
    push(c, g, c.edx)?;
    push(c, g, c.ecx)?;
    c.eax = c.ebp;
    g.call(c, EVALUATE, 0x01_75f4)
}

/// The next pass entry; false when the outer count is reached.
fn next_bitmap_pass(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.edx = g.u32(at(c.esp, 0x20))?;
    c.ebp = g.u32(at(c.esp, 0xc))?;
    c.ecx = half(g, c.edx)?;
    c.eax = g.u32(at(c.esp, 0x14))?;
    c.ebp = add(c, c.ebp, 4);
    c.eax = inc(c, c.eax);
    c.ecx = shr(c, c.ecx, 9);
    cmp(c, c.eax, c.ecx);
    g.set_u32(at(c.esp, 0xc), c.ebp)?;
    g.set_u32(at(c.esp, 0x14), c.eax)?;
    Ok(less(c))
}

fn bitmaps_done(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    bitmaps_end(c, g)
}

pub(super) fn volatile_bitmaps_resume(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebp = g.u32(at(c.ebp, 4))?;
    ranged(
        c,
        g,
        c.ebp,
        [0x01_7600, 0x01_7617, 0x01_761f, 0x01_7623, 0x01_7627],
    )?;
    c.edx = g.u32(at(c.esp, 0xc))?;
    c.eax = byte(g, c.edx)?;
    c.ecx = signed_half(g, at(c.edi, 2))?;
    c.edx = g.u32(at(c.esp, 0x18))?;
    c.eax = shl(c, c.eax, 4);
    c.eax = add(c, c.eax, c.ecx);
    store_ss(c, g, 0, at(c.ebx, times(c.eax, 4)).wrapping_add(0x338))?;
    c.ecx = half(g, c.edx)?;
    c.eax = g.u32(at(c.esp, 0x10))?;
    c.edi = add(c, c.edi, 4);
    c.eax = inc(c, c.eax);
    c.ecx = shr(c, c.ecx, 9);
    cmp(c, c.eax, c.ecx);
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    if less(c) {
        return bitmap_call(c, g);
    }
    if next_bitmap_pass(c, g)? {
        bitmap_passes(c, g)
    } else {
        bitmaps_done(c, g)
    }
}

// ---- 0x176a0 ----

/// `0x176a0(esi: context; pass)`: build each animated pixel constant, convert
/// its colour and write it under its mask.
pub(super) fn volatile_pixel(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 4))?;
    c.eax = half(g, c.eax)?;
    c.esp = sub(c, c.esp, 0x2c);
    test(c, c.eax & 0xfe00);
    if !equal(c) {
        c.edx = g.u32(at(c.esi, 0xc))?;
        c.edx = g.u32(at(c.edx, 0x58))?;
        c.eax &= 0xffff;
        c.ecx = c.eax;
        c.ecx = and(c, c.ecx, 0x1ff);
        push(c, g, c.ebp)?;
        c.eax = shr(c, c.eax, 9);
        test(c, c.eax);
        c.ebp = at(c.edx, times(c.ecx, 4));
        g.set_u32(at(c.esp, 8), c.ebp)?;
        g.set_u32(at(c.esp, 0xc), 0)?;
        if !less_or_equal(c) {
            push(c, g, c.ebx)?;
            push(c, g, c.edi)?;
            return pixel_build(c, g);
        }
        c.ebp = pop(c, g)?;
    }
    c.esp = add(c, c.esp, 0x2c);
    g.ret(c, 4)
}

fn pixel_build(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebx = byte(g, at(c.ebp, 2))?;
    c.eax = g.u32(at(c.esi, 0xc))?;
    c.xmm[0] = [0; 16];
    c.edx = c.ebx;
    c.edx = shr(c, c.edx, 3);
    c.edx = and(c, c.edx, 7);
    c.ecx = at(c.esp, 0x18);
    push(c, g, c.ecx)?;
    c.ecx = byte(g, at(c.ebp, 3))?;
    push(c, g, c.edx)?;
    c.edx = g.u32(at(c.eax, 0x50))?;
    c.ecx = half(g, at(c.edx, times(c.ecx, 2)))?;
    c.edx = g.u32(at(c.eax, 0x48))?;
    c.ecx = and(c, c.ecx, 0x1ff);
    c.ecx = signed_half(g, at(c.edx, times(c.ecx, 4)))?;
    c.edx = g.u32(at(c.eax, 0x40))?;
    c.ecx = times(c.ecx, 5);
    c.ebx = and(c, c.ebx, 7);
    c.eax = at(c.edx, times(c.ecx, 4));
    push(c, g, c.esi)?;
    for offset in [0x24, 0x28, 0x2c, 0x30] {
        store_ss(c, g, 0, at(c.esp, offset))?;
    }
    g.call(c, 0x01_b580, 0x01_773d)
}

/// `[0, 1]` clamp of `xmm{r}` with 0 in `xmm1` and 1 in `xmm2`.
fn saturate(c: &mut CpuAbi, r: usize, pcs: [u32; 2]) -> Fault {
    let (floor, value, ceiling) = (low_ss(c, 1), low_ss(c, r), low_ss(c, 2));
    comiss(c, pcs[0], floor, value)?;
    if above(c) {
        c.xmm[r] = c.xmm[1];
        return Ok(());
    }
    comiss(c, pcs[1], value, ceiling)?;
    if above(c) {
        c.xmm[r] = c.xmm[2];
    }
    Ok(())
}

fn pixel_convert(c: &mut CpuAbi, g: &mut Guest) -> Step {
    load_ss(c, g, 5, at(c.esp, 0x18))?;
    c.xmm[1] = [0; 16];
    // `xmm2` is loaded between the first compare and its branch.
    let (floor, value) = (low_ss(c, 1), low_ss(c, 5));
    comiss(c, 0x01_7746, floor, value)?;
    load_ss(c, g, 2, 0x45_dbc0)?;
    if above(c) {
        c.xmm[5] = c.xmm[1];
    } else {
        let ceiling = low_ss(c, 2);
        comiss(c, 0x01_7758, value, ceiling)?;
        if above(c) {
            c.xmm[5] = c.xmm[2];
        }
    }
    load_ss(c, g, 4, at(c.esp, 0x1c))?;
    saturate(c, 4, [0x01_7766, 0x01_7770])?;
    load_ss(c, g, 3, at(c.esp, 0x20))?;
    saturate(c, 3, [0x01_777e, 0x01_7788])?;
    load_ss(c, g, 0, at(c.esp, 0x24))?;
    saturate(c, 0, [0x01_7796, 0x01_77a0])?;
    c.eax = at(c.esp, 0x28);
    push(c, g, c.eax)?;
    store_ss(c, g, 5, at(c.esp, 0x30))?;
    store_ss(c, g, 4, at(c.esp, 0x34))?;
    store_ss(c, g, 3, at(c.esp, 0x38))?;
    store_ss(c, g, 0, at(c.esp, 0x2c))?;
    g.call(c, COLOR_TO_PIXEL, 0x01_77ca)
}

fn pixel_store(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let source = half(g, c.ebp)?;
    low16(&mut c.ebx, source);
    c.ebp = g.u32(at(c.esi, 0x20))?;
    c.ebp = g.u32(at(c.ebp, 0x24))?;
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    c.eax = g.u32(at(c.esi, 0x24))?;
    c.edx = zero(c);
    let count = half(g, at(c.eax, 0xf6))?;
    low16(&mut c.edx, count);
    c.ecx = c.ebx & 0xffff;
    c.edi = c.ecx;
    c.edi = and(c, c.edi, 7);
    c.esp = add(c, c.esp, 4);
    c.eax = c.edx;
    c.eax = and(c, c.eax, 0x1ff);
    c.eax = add(c, c.eax, c.edi);
    test8(c, (c.edx >> 8) & 0xfe);
    c.eax = at(c.ebp, times(c.eax, 4));
    let mut write = true;
    if !equal(c) {
        let source = half(g, c.eax)?;
        low16(&mut c.eax, source);
        cmp16(c, c.eax & 0xffff, 0xffff);
        if !equal(c) {
            c.edx = c.eax as u16 as i16 as u32;
            c.ebp = g.u32(at(c.esi, times(c.edx, 4)).wrapping_add(0x300))?;
            c.eax = c.ecx;
            c.eax = shr(c, c.eax, 3);
            c.eax = and(c, c.eax, 7);
            cmp(c, c.eax, c.ebp);
            write = equal(c);
        }
    }
    if write {
        write_constant(c, g)?;
    } else {
        c.ebp = g.u32(at(c.esp, 0x10))?;
    }
    c.edx = g.u32(at(c.esp, 0x3c))?;
    c.ecx = half(g, c.edx)?;
    c.eax = g.u32(at(c.esp, 0x14))?;
    c.ebp = add(c, c.ebp, 4);
    c.eax = inc(c, c.eax);
    c.ecx = shr(c, c.ecx, 9);
    cmp(c, c.eax, c.ecx);
    g.set_u32(at(c.esp, 0x10), c.ebp)?;
    g.set_u32(at(c.esp, 0x14), c.eax)?;
    if less(c) {
        return pixel_build(c, g);
    }
    c.edi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.esp = add(c, c.esp, 0x2c);
    g.ret(c, 4)
}

/// Merge the converted colour into the constant the entry names.
fn write_constant(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.ebp = g.u32(at(c.esp, 0x10))?;
    c.edx = zero(c);
    let mask = byte(g, at(c.ebp, 2))?;
    low8(&mut c.edx, mask);
    c.eax = c.ebx;
    c.eax = and(c, c.eax, 0x3c0);
    c.edx = and(c, c.edx, 7);
    cmp(c, c.eax, 0x200);
    c.edx = g.u32(at(0x46_7068, times(c.edx, 4)))?;
    let bh = (c.ebx >> 8) & 0xff;
    if !equal(c) {
        c.eax = g.u32(at(c.esi, 0x24))?;
        c.eax = half(g, at(c.eax, 0xf6))?;
        c.ecx = shr(c, c.ecx, 6);
        c.ecx = and(c, c.ecx, 0xf);
        test(c, c.eax & 0xfe00);
        if !equal(c) {
            c.eax = byte(g, at(c.edi, c.esi).wrapping_add(0x1520))? as u8 as i8 as u32;
            c.ecx = add(c, c.ecx, c.eax);
        }
        c.edi = g.u32(at(c.esp, 0xc))?;
        c.eax = c.edx;
        c.edx = and(c, c.edx, c.edi);
        test8(c, bh & 4);
        c.eax = !c.eax;
        let (bank, dirty) = if equal(c) {
            (0x144c, 0x1518)
        } else {
            (0x146c, 0x151c)
        };
        let constant = at(c.esi, times(c.ecx, 4)).wrapping_add(bank);
        c.eax = and(c, c.eax, g.u32(constant)?);
        c.eax = or(c, c.eax, c.edx);
        c.edx = 1;
        g.set_u32(constant, c.eax)?;
        c.eax = g.u32(at(c.esi, dirty))?;
        c.edx = shl(c, c.edx, c.ecx);
        c.eax = or(c, c.eax, c.edx);
        return g.set_u32(at(c.esi, dirty), c.eax);
    }
    test8(c, bh & 4);
    if equal(c) {
        c.ebx = g.u32(at(c.esi, 0x14d0))?;
        c.edi = g.u32(at(c.esp, 0xc))?;
        c.eax = c.edx;
        c.eax = !c.eax;
        c.eax = and(c, c.eax, c.ebx);
        c.edx = and(c, c.edx, c.edi);
        c.eax = or(c, c.eax, c.edx);
        g.set_u32(at(c.esi, 0x14d0), c.eax)?;
        let dirty = g.u32(at(c.esi, 0x1518))?;
        let dirty = or(c, dirty, 0x100);
        g.set_u32(at(c.esi, 0x1518), dirty)
    } else {
        c.eax = g.u32(at(c.esi, 0x14d4))?;
        c.ebx = g.u32(at(c.esp, 0xc))?;
        c.ecx = c.edx;
        c.ecx = !c.ecx;
        c.ecx = and(c, c.ecx, c.eax);
        c.eax = g.u32(at(c.esi, 0x151c))?;
        c.edx = and(c, c.edx, c.ebx);
        c.ecx = or(c, c.ecx, c.edx);
        c.eax = or(c, c.eax, 0x100);
        g.set_u32(at(c.esi, 0x14d4), c.ecx)?;
        g.set_u32(at(c.esi, 0x151c), c.eax)
    }
}

pub(super) fn volatile_pixel_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x01_773d => pixel_convert(c, g),
        _ => pixel_store(c, g),
    }
}

// ---- 0x17960 ----

/// `0x17960(context, pass)` `ret 8`: evaluate the pass's animated vertex
/// constants into their banks.
pub(super) fn volatile_vertex(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 8))?;
    c.eax = half(g, c.eax)?;
    c.esp = sub(c, c.esp, 0x28);
    test(c, c.eax & 0xfe00);
    if !equal(c) {
        push(c, g, c.ebp)?;
        c.eax &= 0xffff;
        push(c, g, c.esi)?;
        c.esi = g.u32(at(c.esp, 0x34))?;
        c.edx = g.u32(at(c.esi, 0xc))?;
        c.edx = g.u32(at(c.edx, 0x58))?;
        c.ecx = c.eax;
        c.ecx = and(c, c.ecx, 0x1ff);
        c.ebp = at(c.edx, times(c.ecx, 4));
        c.ecx = at(c.esi, 0x1530);
        c.edx = at(c.esi, 0x1630);
        g.set_u32(at(c.esp, 0x14), c.ecx)?;
        g.set_u32(at(c.esp, 0x18), c.edx)?;
        c.eax = shr(c, c.eax, 9);
        test(c, c.eax);
        c.ecx = at(c.esi, 0x1730);
        c.edx = at(c.esi, 0x1734);
        g.set_u32(at(c.esp, 0x1c), c.ecx)?;
        g.set_u32(at(c.esp, 0x20), c.edx)?;
        g.set_u32(at(c.esp, 8), 0)?;
        if !less_or_equal(c) {
            push(c, g, c.ebx)?;
            push(c, g, c.edi)?;
            return vertex_entry(c, g);
        }
        c.esi = pop(c, g)?;
        c.ebp = pop(c, g)?;
    }
    c.esp = add(c, c.esp, 0x28);
    g.ret(c, 8)
}

fn vertex_entry(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esi, 0xc))?;
    c.ecx = byte(g, at(c.ebp, 3))?;
    c.edx = g.u32(at(c.eax, 0x50))?;
    c.ecx = half(g, at(c.edx, times(c.ecx, 2)))?;
    c.edx = g.u32(at(c.eax, 0x48))?;
    c.ecx = and(c, c.ecx, 0x1ff);
    c.ecx = signed_half(g, at(c.edx, times(c.ecx, 4)))?;
    c.edx = g.u32(at(c.eax, 0x40))?;
    c.ecx = times(c.ecx, 5);
    c.edx = at(c.edx, times(c.ecx, 4));
    let source = half(g, c.ebp)?;
    low16(&mut c.ecx, source);
    c.eax = c.ecx & 0xffff;
    c.ebx = c.eax;
    c.edi = c.eax;
    c.edi = and(c, c.edi, 0xf);
    c.ebx = shr(c, c.ebx, 4);
    c.ebx = and(c, c.ebx, 1);
    c.edi = shl(c, c.edi, 4);
    let bank = g.u32(at(c.esp, 0x1c).wrapping_add(times(c.ebx, 4)))?;
    c.edi = add(c, c.edi, bank);
    c.ecx = and(c, c.ecx, 0x3e0);
    cmp(c, c.ecx, 0xa0);
    if c.eflags & CF == 0 {
        c.ecx = c.eax;
        c.ecx = shr(c, c.ecx, 5);
        c.ecx = and(c, c.ecx, 0x1f);
        c.eax = shr(c, c.eax, 0xa);
        push(c, g, c.ecx)?;
        c.eax = and(c, c.eax, 7);
        c.edx = c.edi;
        c.ecx = c.esi;
        return g.call(c, 0x01_b790, 0x01_7b12);
    }
    c.ecx = g.u32(at(c.edx, 4))?;
    c.esi = g.u32(c.edx)?;
    c.eax = shr(c, c.eax, 5);
    c.eax = and(c, c.eax, 0x1f);
    g.set_u32(at(c.esp, 0x14), c.eax)?;
    c.eax = g.u32(at(c.edx, 8))?;
    push(c, g, c.eax)?;
    c.ebx = at(c.edx, 0xc);
    push(c, g, c.ecx)?;
    c.eax = c.ebx;
    g.call(c, EVALUATE, 0x01_7a3f)
}

fn vertex_evaluated(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 0x14))?;
    cmp(c, c.eax, 4);
    store_ss(c, g, 0, at(c.esp, 0x18))?;
    if !equal(c) {
        c.ebx = g.u32(at(c.ebx, 4))?;
        ranged(
            c,
            g,
            c.ebx,
            [0x01_7a5a, 0x01_7a71, 0x01_7a79, 0x01_7a7d, 0x01_7a81],
        )?;
        c.esi = g.u32(at(c.esp, 0x3c))?;
        store_ss(c, g, 0, at(c.edi, times(c.eax, 4)))?;
        return vertex_next(c, g);
    }
    c.eax = g.u32(at(c.ebx, 4))?;
    test(c, c.eax);
    if !equal(c) {
        let count = g.u32(c.ebx)?;
        cmp(c, count, 0);
        if !less_or_equal(c) {
            c.edx = g.u32(at(c.esp, 0x18))?;
            push(c, g, c.edx)?;
            c.ecx = c.ebx;
            return g.call(c, 0x13_bc00, 0x01_7aab);
        }
    }
    c.eax = g.u32(0x46_86cc)?;
    c.eax = add(c, c.eax, 4);
    c.ecx = g.u32(c.eax)?;
    c.edx = g.u32(at(c.eax, 4))?;
    c.eax = g.u32(at(c.eax, 8))?;
    g.set_u32(at(c.esp, 0x2c), c.ecx)?;
    g.set_u32(at(c.esp, 0x30), c.edx)?;
    g.set_u32(at(c.esp, 0x34), c.eax)?;
    vertex_vector(c, g)
}

fn vertex_vector(c: &mut CpuAbi, g: &mut Guest) -> Step {
    load_ss(c, g, 0, at(c.esp, 0x2c))?;
    c.esi = g.u32(at(c.esp, 0x3c))?;
    store_ss(c, g, 0, c.edi)?;
    load_ss(c, g, 0, at(c.esp, 0x30))?;
    store_ss(c, g, 0, at(c.edi, 4))?;
    load_ss(c, g, 0, at(c.esp, 0x34))?;
    store_ss(c, g, 0, at(c.edi, 8))?;
    vertex_next(c, g)
}

fn vertex_next(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = half(g, c.ebp)?;
    c.edx = c.ecx;
    c.edx = shr(c, c.edx, 4);
    c.edx = and(c, c.edx, 1);
    c.eax = g.u32(at(c.esp, 0x24).wrapping_add(times(c.edx, 4)))?;
    c.ecx = and(c, c.ecx, 0xf);
    c.edx = 1;
    c.edx = shl(c, c.edx, c.ecx);
    c.ecx = g.u32(c.eax)?;
    c.ebp = add(c, c.ebp, 4);
    c.ecx = or(c, c.ecx, c.edx);
    g.set_u32(c.eax, c.ecx)?;
    c.ecx = g.u32(at(c.esp, 0x40))?;
    c.edx = half(g, c.ecx)?;
    c.eax = g.u32(at(c.esp, 0x10))?;
    c.eax = inc(c, c.eax);
    c.edx = shr(c, c.edx, 9);
    cmp(c, c.eax, c.edx);
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    if less(c) {
        return vertex_entry(c, g);
    }
    c.edi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.esp = add(c, c.esp, 0x28);
    g.ret(c, 8)
}

pub(super) fn volatile_vertex_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x01_7a3f => vertex_evaluated(c, g),
        0x01_7aab => {
            c.ecx = c.eax;
            c.eax = at(c.esp, 0x2c);
            g.call(c, 0x13_1bb0, 0x01_7ab6)
        }
        0x01_7ab6 => vertex_vector(c, g),
        _ => vertex_next(c, g),
    }
}
