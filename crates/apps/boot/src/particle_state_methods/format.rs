//! Low-detail preload and bitmap load requests. The cache's device header
//! is built in guest memory. File and page operations stay in the caller's
//! dispatch graph.
use super::*;

pub(super) fn load_low_detail_textures(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x12c640 => {
            reserve(c, 24);
            push(c, m, c.edi)?;
            c.edi = c.esp.wrapping_add(8);
            w(m, c.esp, 20, 0)?;
            w(m, c.esp, 24, 0x6269746d)?;
            return m.call(c, 0x122c70, 0x12c65d);
        }
        0x12c65d | 0x12c691 => {
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.ecx = m.u32(TAGS)?;
                c.eax = tag_offset(c, c.eax);
                c.eax = r(m, c.eax.wrapping_add(c.ecx), 8)?;
                c.eax = r(m, c.eax, 0x44)?;
                c.ecx = 0;
                logic_flags(c, c.eax);
                // Only the signed short trip count is observable.
                if c.eax as i32 > 0 {
                    if c.eax > 0x7fff {
                        return Err(invalid(c.eax));
                    }
                    c.ecx = c.eax;
                    c.edx = c.eax;
                    cmp(c, c.edx, c.eax);
                }
                c.edi = c.esp.wrapping_add(8);
                return m.call(c, 0x122c70, 0x12c691);
            }
            c.eax = m.u32(0x547858)?;
            if test(c, c.eax) {
                c.eax = m.u32(0x54785c)?;
                if test(c, c.eax) {
                    return allocate_low(c, m);
                }
            }
            m.set_u8(0x4e6468, 0)?;
        }
        0x12c719 => return request_low(c, m),
        _ => {
            if pc == 0x12c73e {
                low(&mut c.eax, m.u8(c.esp.wrapping_add(15))?);
                test_byte(c, c.eax as u8);
                c.esi = pop(c, m)?;
                c.ebp = pop(c, m)?;
            }
            if pc == 0x12c755 || c.eax as u8 == 0 {
                low(&mut c.eax, m.u8(c.esp.wrapping_add(7))?);
                if !test8(c, c.eax as u8) {
                    return m.call(c, 0x2d2084, 0x12c755);
                }
            }
        }
    }
    c.edi = pop(c, m)?;
    release(c, 24);
    m.ret(c, 0)
}

fn allocate_low(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = c.eax.wrapping_add(4095);
    push(c, m, c.ebp)?;
    c.ecx &= !4095;
    logic_flags(c, c.eax & 511);
    push(c, m, c.esi)?;
    c.ebp = c.eax;
    if c.eax & 511 != 0 {
        c.eax = inc(c, c.eax | 511);
        c.ebp = c.eax;
    }
    c.edx = m.u32(0x4e6420)?;
    let table = c.edx.wrapping_mul(4);
    c.eax = r(m, 0x4e6440, table)?;
    c.ecx = c.ecx.wrapping_add(4095) & !4095;
    c.edi = table.wrapping_add(0x4e6440);
    c.eax = c.eax.wrapping_sub(c.ecx);
    c.esi = 0;
    logic_flags(c, 0);
    let floor = r(m, 0x4e642c, table)?;
    cmp(c, c.eax, floor);
    if c.eax as i32 >= floor as i32 {
        logic_flags(c, c.eax);
        m.set_u32(c.edi, c.eax)?;
        c.esi = c.eax;
        if c.eax != 0 {
            c.eax |= 0x80000000;
            logic_flags(c, c.eax);
            c.esi = c.eax;
            push(c, m, 0x404)?;
            push(c, m, c.ecx)?;
            push(c, m, c.esi)?;
            return m.call(c, 0x2d15da, 0x12c719);
        }
    }
    request_low(c, m)
}

fn request_low(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(0x547858)?;
    push(c, m, 7)?;
    push(c, m, 3)?;
    c.eax = c.esp.wrapping_add(23);
    push(c, m, c.eax)?;
    push(c, m, 0)?;
    push(c, m, c.esi)?;
    push(c, m, c.ebp)?;
    m.set_u32(0x4e646c, c.esi)?;
    m.set_u8(0x4e6468, 1)?;
    m.call(c, 0x213760, 0x12c73e)
}

pub(super) fn bitmap_get_low_detail_format(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x12c960 {
        low(&mut c.ecx, m.u8(0x4e6468)?);
        push(c, m, c.esi)?;
        c.esi = c.eax;
        c.eax = 0;
        if test8(c, c.ecx as u8) {
            c.ecx = r(m, c.esi, 0x5c)?;
            logic_flags(c, c.ecx);
            push(c, m, c.edi)?;
            c.edi = c.esi.wrapping_add(0x5c);
            if c.ecx == 0 {
                c.edx = r(m, c.esi, 0x64)?;
                logic_flags(c, c.edx);
                if c.edx as i32 <= 0 {
                    c.edi = pop(c, m)?;
                    c.esi = pop(c, m)?;
                    return m.ret(c, 0);
                }
                logic_flags(c, c.ecx);
            }
            if c.ecx as i32 <= 0 {
                return m.call(c, 0x12c820, 0x12c98a);
            }
            c.eax = c.edi;
            c.edi = pop(c, m)?;
        }
    } else {
        c.eax = c.edi;
        c.edi = pop(c, m)?;
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

fn lookup(m: &Guest, table: u32, format: u32) -> Result<u32, GuestFault> {
    r(m, table, format.wrapping_mul(4))
}

fn remap(c: &mut CpuAbi, m: &mut Guest, format: u16, off: u32) -> Result<(), GuestFault> {
    cmp16(c, format, 10);
    if format != 10 {
        cmp16(c, format, 11);
    }
    if matches!(format, 10 | 11) {
        w(m, c.esp, off, 0x33)?;
    }
    Ok(())
}

fn log_dimension(x: u32) -> u32 {
    x.checked_ilog2().unwrap_or(0)
}
fn dimensions(kind: u16) -> u32 {
    if kind == 1 { 3 } else { 2 }
}

pub(super) fn initialize_low_detail_hardware_format(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> Step {
    if pc == 0x12c820 {
        reserve(c, 8);
        c.eax = r(m, c.esi, 0x60)?;
        low_word(&mut c.ecx, word(m, c.esi.wrapping_add(0x68))?);
        push(c, m, c.edi)?;
        c.eax = add(c, c.eax, m.u32(0x4e646c)?);
        w(m, c.esp, 8, c.eax)?;
        c.eax = c.ecx as i16 as u32;
        c.edx = lookup(m, 0x450768, c.eax)?;
        low_word(&mut c.eax, word(m, c.esi.wrapping_add(14))?);
        test_byte(c, c.eax as u8 & 0x20);
        w(m, c.esp, 4, c.edx)?;
        if c.eax & 0x20 != 0 {
            remap(c, m, c.ecx as u16, 4)?;
        }
        low_word(&mut c.edi, word(m, c.esi.wrapping_add(0x6e))?);
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        let flags = c.eax as u8 >> 4;
        low(&mut c.eax, flags);
        c.ebx = 0;
        logic_flags(c, 0);
        c.ebx = word(m, c.esi.wrapping_add(0x6c))?.into();
        c.ebp = 0;
        c.ebp = word(m, c.esi.wrapping_add(0x6a))?.into();
        push(c, m, 0)?;
        c.eax &= 0xffffff01;
        logic_flags(c, c.eax);
        push(c, m, c.eax)?;
        push(c, m, c.ecx)?;
        push(c, m, c.ebx)?;
        c.eax = c.edi;
        c.ecx = c.ebp;
        return m.call(c, 0x359e0, 0x12c887);
    }
    c.edx = 0;
    logic_flags(c, 0);
    w(m, c.esi, 0x60, 0)?;
    w(m, c.esi, 0x64, 0)?;
    w(m, c.esi, 0x5c, 0x40001)?;
    w(m, c.esi, 0x68, 9)?;
    let kind = word(m, c.esi.wrapping_add(10))?;
    cmp16(c, kind, 2);
    c.eax = c.eax as i16 as u32;
    c.ecx = c.ebp as i16 as u32;
    c.ebx = c.ebx as i16 as u32;
    c.edi = c.edi as i16 as u32;
    if kind == 2 {
        w(m, c.esi, 0x68, 13)?;
    }
    low_word(&mut c.ebp, word(m, c.esi.wrapping_add(10))?);
    c.edx = arg(c, m, 12)?;
    c.ebp = dimensions(c.ebp as u16);
    c.edx <<= 4;
    c.eax = (c.eax << 16).wrapping_add(0x10000);
    c.ebp = (c.ebp | c.edx) << 4 | c.eax;
    logic_flags(c, c.ebp);
    c.eax = r(m, c.esi, 0x68)? | c.ebp;
    logic_flags(c, c.eax);
    w(m, c.esi, 0x68, c.eax)?;
    c.edx = c.eax;
    c.eax = log_dimension(c.ecx) << 20 | c.edx;
    c.ecx = 0;
    logic_flags(c, c.ebx);
    w(m, c.esi, 0x68, c.eax)?;
    if c.ebx != 0 {
        c.edx = 1;
    }
    c.ecx = log_dimension(c.ebx) << 24 | c.eax;
    c.eax = 0;
    logic_flags(c, c.edi);
    c.ebp = pop(c, m)?;
    w(m, c.esi, 0x68, c.ecx)?;
    c.ebx = pop(c, m)?;
    if c.edi != 0 {
        c.edx = 1;
    }
    c.eax = log_dimension(c.edi) << 28 | c.ecx;
    logic_flags(c, c.eax);
    w(m, c.esi, 0x68, c.eax)?;
    c.eax = arg(c, m, 8)? & 0xfffffff;
    logic_flags(c, c.eax);
    w(m, c.esi, 0x6c, 0)?;
    w(m, c.esi, 0x60, c.eax)?;
    c.edi = pop(c, m)?;
    release(c, 8);
    m.ret(c, 0)
}

pub(super) fn start_loading_bitmap(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x12d5a0 => {
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = arg(c, m, 12)?;
            low(&mut c.ebx, c.eax as u8);
            let priority = test8(c, c.ebx as u8);
            push(c, m, c.edi)?;
            c.edi = c.ecx;
            if !priority {
                low(&mut c.eax, m.u8(c.esp.wrapping_add(20))?);
                test_byte(c, c.eax as u8);
            }
            let urgent = c.eax as u8 != 0;
            low(&mut c.eax, u8::from(urgent));
            c.ecx = r(m, c.edi.wrapping_add(c.ebp.wrapping_mul(4)), 0x34)?;
            c.eax = add(c, if urgent { 0xfffffffd } else { 0 }, 5);
            push(c, m, c.eax)?;
            c.eax = m.u32(LRU)?;
            push(c, m, c.ecx)?;
            push(c, m, c.eax)?;
            m.call(c, 0x13d370, 0x12d5d8)
        }
        0x12d5d8 => {
            test_byte(c, c.ebx as u8);
            w(m, c.esp, 16, c.eax)?;
            if c.ebx as u8 != 0 {
                low(&mut c.ecx, m.u8(c.esp.wrapping_add(20))?);
                if !test8(c, c.ecx as u8) {
                    w(m, c.esp, 24, 7)?;
                }
            }
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                c.edi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                low(&mut c.eax, 0);
                logic_flags(c, 0);
                c.ebx = pop(c, m)?;
                return m.ret(c, 12);
            }
            c.ecx = m.u32(LRU)?;
            c.edx = r(m, c.ecx, 0x64)?;
            c.edx = r(m, c.edx, 0x44)?;
            c.ecx = r(m, c.ecx, 0x34)?;
            push(c, m, c.esi)?;
            c.esi = c.eax & 0xffff;
            logic_flags(c, c.esi);
            c.ebx = c.esi * 3;
            c.ebx = r(m, c.edx.wrapping_add(c.ebx * 8), 8)?;
            c.edx = m.u32(TEXTURES)?;
            c.ebx = shl(c, c.ebx, c.ecx);
            c.ebx = add(c, c.ebx, m.u32(0x4e6460)?);
            m.call(c, 0x16b910, 0x12d62b)
        }
        0x12d62b => {
            c.ecx = r(m, c.edx, 0x44)?;
            c.eax = c.esi.wrapping_mul(5);
            c.esi = c.ecx.wrapping_add(c.eax.wrapping_mul(8));
            m.set_u8(c.esi.wrapping_add(3), 0)?;
            let flags = m.u8(c.esi.wrapping_add(2))? & !1;
            m.set_u8(c.esi.wrapping_add(2), flags)?;
            test_byte(c, flags);
            w(m, c.esi, 4, c.ebp)?;
            w(m, c.esi, 16, c.edi)?;
            c.edx = 0;
            logic_flags(c, c.ebp);
            c.eax = c.esi.wrapping_add(20);
            c.ecx = c.eax;
            for off in [0, 4, 8, 12, 16] {
                w(m, c.ecx, off, 0)?;
            }
            c.edx = arg(c, m, 20)?;
            let level = c.edi.wrapping_add(c.ebp.wrapping_mul(4));
            w(m, level, 0x28, c.edx)?;
            w(m, level, 0x40, c.ebx)?;
            if c.ebp == 0 {
                w(m, c.edi, 0x54, c.ebx)?;
            }
            push(c, m, c.eax)?;
            push(c, m, c.ebp)?;
            c.eax = c.edi;
            m.call(c, 0x12d6d0, 0x12d673)
        }
        0x12d673 => {
            let level = c.edi.wrapping_add(c.ebp.wrapping_mul(4));
            c.eax = r(m, level, 0x34)?;
            if test(c, c.eax & 511) {
                c.eax = inc(c, c.eax | 511);
            }
            c.ecx = r(m, c.edi, 0x4c)?;
            c.ebp = r(m, level, 0x1c)?;
            c.edi = arg(c, m, 28)?;
            push(c, m, c.edi)?;
            push(c, m, 3)?;
            w(m, c.esp, 32, c.ecx)?;
            c.ecx = c.esi.wrapping_add(3);
            push(c, m, c.ecx)?;
            push(c, m, 0)?;
            push(c, m, c.ebx)?;
            push(c, m, c.eax)?;
            c.ecx = c.ebp;
            m.call(c, 0x213760, 0x12d6a5)
        }
        _ => {
            w(m, c.esi, 12, c.eax)?;
            c.eax = m.u32(0x4e6484)?;
            w(m, c.esi, 8, c.edi)?;
            c.esi = pop(c, m)?;
            c.edi = pop(c, m)?;
            c.eax = inc(c, c.eax);
            c.ebp = pop(c, m)?;
            m.set_u32(0x4e6484, c.eax)?;
            low(&mut c.eax, 1);
            c.ebx = pop(c, m)?;
            m.ret(c, 12)
        }
    }
}

pub(super) fn initialize_hardware_format(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x12d6d0 {
        reserve(c, 20);
        push(c, m, c.esi)?;
        c.esi = c.eax;
        c.eax = 0;
        logic_flags(c, 0);
        push(c, m, c.edi)?;
        c.edi = arg(c, m, 36)?;
        w(m, c.edi, 4, 0)?;
        w(m, c.edi, 8, 0)?;
        m.set_u32(c.edi, 0x40001)?;
        low_word(&mut c.ecx, word(m, c.esi.wrapping_add(14))?);
        if !test8(c, c.ecx as u8 & 0x10) {
            return measure_swizzled(c, m);
        }
        test_byte(c, c.ecx as u8 & 0x20);
        low_word(&mut c.edx, word(m, c.esi.wrapping_add(12))?);
        c.eax = c.edx as i16 as u32;
        c.eax = lookup(m, 0x4507c8, c.eax)?;
        if c.ecx & 0x20 != 0 && matches!(c.edx as u16, 10 | 11) {
            c.eax = 0x36;
        }
        c.eax = c.eax << 8 | 0x10029;
        c.ecx = 0;
        logic_flags(c, 0);
        w(m, c.edi, 12, c.eax)?;
        return m.call(c, 0x1365a0, 0x12d728);
    }
    if pc == 0x12d728 {
        c.ecx = signed_word(m, c.esi.wrapping_add(6))?;
        c.eax = c.eax.wrapping_sub(1);
        c.edx = ((c.eax as i32 >> 31) as u32) & 63;
        c.eax = add(c, c.eax, c.edx);
        c.edx = signed_word(m, c.esi.wrapping_add(4))?;
        c.eax = ((c.eax as i32 >> 6) as u32) << 12;
        c.ecx = c.ecx.wrapping_sub(1);
        c.edx = c.edx.wrapping_sub(1);
        c.eax = (c.eax | c.ecx) << 12 | c.edx;
        logic_flags(c, c.eax);
        w(m, c.edi, 16, c.eax)?;
    } else {
        pack_swizzled(c, m)?;
    }
    c.ecx = arg(c, m, 32)?;
    c.esi = r(m, c.esi.wrapping_add(c.ecx.wrapping_mul(4)), 0x40)? & 0xfffffff;
    logic_flags(c, c.esi);
    w(m, c.edi, 4, c.esi)?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    release(c, 20);
    m.ret(c, 8)
}

fn measure_swizzled(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.xmm[0] = [0; 16];
    c.eax = arg(c, m, 32)?;
    c.edi = signed_word(m, c.esi.wrapping_add(4))?;
    push(c, m, c.ebx)?;
    store(c, m, 20, 0)?;
    load(c, 0, m.u32(0x45dbc0)?);
    push(c, m, c.ebp)?;
    c.ebp = signed_word(m, c.esi.wrapping_add(6))?;
    store(c, m, 28, 0)?;
    load(c, 0, m.u32(0x45dc0c)?);
    store(c, m, 32, 0)?;
    let value = arg(c, m, c.eax.wrapping_mul(4).wrapping_add(24))?;
    c.eax = ir::interp::sse_op(&mut c.mxcsr, SseOp::Cvttss2si, &[value.into()]).map_err(|_| {
        GuestFault {
            addr: 0x12d781,
            len: 0,
            access: Access::Execute,
            reason: FaultReason::InvalidOperation,
        }
    })? as u32;
    c.ebx = c.eax as i16 as u32;
    low(&mut c.ecx, c.ebx as u8);
    c.ebx = m.u8(c.esi.wrapping_add(8))? as i8 as u32;
    c.ebp = sar(c, c.ebp, c.ecx);
    c.edx = 0;
    logic_flags(c, 0);
    c.edx = word(m, c.esi.wrapping_add(20))?.into();
    c.edi = sar(c, c.edi, c.ecx);
    low(&mut c.ecx, c.eax as u8);
    c.ebx = sar(c, c.ebx, c.ecx);
    c.edx = c.edx.wrapping_sub(c.eax) & 0xffff;
    c.ecx = 0;
    logic_flags(c, 0);
    c.ecx = word(m, c.esi.wrapping_add(12))?.into();
    c.eax = c.ebx;
    push(c, m, c.edx)?;
    push(c, m, 0)?;
    push(c, m, c.ecx)?;
    push(c, m, c.ebp)?;
    c.ecx = c.edi;
    m.call(c, 0x359e0, 0x12d7b5)
}

fn pack_swizzled(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.eax = c.eax as i16 as u32;
    w(m, c.esp, 20, c.eax)?;
    let format = word(m, c.esi.wrapping_add(12))?;
    low_word(&mut c.eax, format);
    c.ecx = c.eax as i16 as u32;
    c.edx = lookup(m, 0x450768, c.ecx)?;
    let special = test8(c, m.u8(c.esi.wrapping_add(14))? & 0x20);
    w(m, c.esp, 16, c.edx)?;
    if special {
        remap(c, m, format, 16)?;
    }
    c.edx = log_dimension(c.edi);
    c.edi = log_dimension(c.ebp);
    c.ebp = u32::from(c.ebp != 0);
    c.ecx = log_dimension(c.ebx);
    if c.ebx != 0 {
        c.ebx = 1;
        cmp(c, 1, 1);
    } else {
        logic_flags(c, 0);
    }
    let kind = word(m, c.esi.wrapping_add(10))?;
    low_word(&mut c.eax, kind);
    c.ecx = c.ecx << 4 | c.edi;
    logic_flags(c, c.ecx);
    c.edi = arg(c, m, 16)?;
    c.ecx = (((c.ecx << 4 | c.edx) << 12) | c.edi) << 4;
    c.edx = (1u16.wrapping_sub(kind)).into();
    cmp16(c, 0, kind.wrapping_sub(1));
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.ecx = (c.ecx | dimensions(kind)) << 4;
    c.edx = 0;
    cmp16(c, kind, 2);
    c.eax = arg(c, m, 12)?;
    c.edx = if kind == 2 { 4 } else { 0 };
    c.eax = c.eax.wrapping_add(1) << 16;
    c.ecx |= c.edx | c.eax;
    logic_flags(c, c.ecx);
    c.eax = arg(c, m, 36)?;
    c.ecx |= 9;
    logic_flags(c, c.ecx);
    w(m, c.eax, 12, c.ecx)?;
    w(m, c.eax, 16, 0)?;
    c.edi = c.eax;
    Ok(())
}
