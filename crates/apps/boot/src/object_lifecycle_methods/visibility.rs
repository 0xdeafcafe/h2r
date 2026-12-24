//! Test the root object's cluster mask, then the original object's bounds
//! against the view of each player with a unit.
use super::*;

mod cone;
const PLAYERS: u32 = 0x4e8c24;

pub(super) fn object_visible_to_any_player(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xbba80 => begin(c, m),
        0xbbb1a | 0xbbb48 => cluster(c, m),
        0xbbbe6 | 0xbbdbd => player(c, m, pc == 0xbbbe6),
        0xbbc4a => eye_distance(c, m),
        0xbbcd3 => test_range(c, m),
        _ => {
            if cone::visible(c, m)? {
                return finish(c, m, true);
            }
            next_player(c, m, true)
        }
    }
}

fn begin(c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ebp)?;
    c.ebp = c.esp;
    c.esp &= !7;
    reserve(c, 0xb4);
    push(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    c.esi = c.eax;
    c.eax = NONE;
    cmp(c, c.esi, NONE);
    push(c, m, c.edi)?;
    m.set_u8(c.esp.wrapping_add(0x13), 0)?;
    c.ecx = c.esi;
    if c.esi != NONE {
        c.eax = m.u32(OBJECTS)?;
        c.edx = m.u32(c.eax.wrapping_add(0x44))?;
        let mut budget = 65536;
        while c.ecx != NONE {
            if budget == 0 {
                return Err(invalid(c.ecx));
            }
            budget -= 1;
            c.eax = c.ecx;
            c.ecx = index3(c, c.ecx);
            c.ecx = from_offset(m, c.edx, c.ecx)?;
            c.ecx = m.u32(c.ecx.wrapping_add(0x14))?;
            cmp(c, c.ecx, NONE);
        }
    }
    c.ecx = c.eax & 0xffff;
    c.edx = index3(c, c.eax);
    c.ecx = m.u32(OBJECTS)?;
    c.ecx = m.u32(c.ecx.wrapping_add(0x44))?;
    let root = header(c.ecx, c.eax);
    low(&mut c.ebx, m.u8(root.wrapping_add(2))?);
    test_byte(c, c.ebx as u8 & 1);
    c.ecx = root;
    c.edx = m.u32(c.ecx.wrapping_add(8))?;
    if c.ebx & 1 == 0 {
        return finish(c, m, false);
    }
    c.edx = m.u32(c.edx.wrapping_add(4))?;
    c.ecx = c.edx >> 8;
    test_byte(c, c.ecx as u8 & 1);
    if c.ecx & 1 == 0 {
        return finish(c, m, false);
    }
    c.edx >>= 18;
    test_byte(c, c.edx as u8 & 1);
    if c.edx & 1 != 0 {
        return finish(c, m, false);
    }
    c.edi = m.u32(0x4e6948)?;
    c.ebx = c.esp.wrapping_add(0x40);
    m.call(c, 0xb8a80, 0xbbb1a)
}

fn cluster(c: &mut CpuAbi, m: &mut Guest) -> Step {
    cmp16(c, c.eax as u16, 0xffff);
    if c.eax as u16 == 0xffff {
        return finish(c, m, false);
    }
    c.eax = c.eax as i16 as u32;
    c.ecx = c.eax & 31;
    c.edx = 1 << c.ecx;
    c.eax = sar(c, c.eax, 5);
    let active = m.u32(
        c.edi
            .wrapping_add(c.eax.wrapping_mul(4))
            .wrapping_add(0x1138),
    )? & c.edx;
    logic_flags(c, active);
    if active == 0 {
        c.ebx = c.esp.wrapping_add(0x40);
        return m.call(c, 0xb8b20, 0xbbb48);
    }

    pool(c, m)?;
    c.ecx = m.u32(TAGS)?;
    c.esi &= 0xffff;
    c.eax = index3(c, c.esi);
    c.edi = from_offset(m, c.edx, c.eax)?;
    c.eax = m.u32(c.edi)?;
    load(c, 0, m.u32(c.edi.wrapping_add(0x3c))?);
    tag(c, m)?;
    c.eax = m.u32(c.eax.wrapping_add(0x38))?;
    cmp(c, c.eax, NONE);
    sse(c, 0xbbb90, SseOp::MulSs, 0, scalar(c, 0))?;
    m.set_u32(c.esp.wrapping_add(0x3c), scalar(c, 0))?;
    if c.eax != NONE {
        tag(c, m)?;
        load(c, 0, m.u32(c.eax.wrapping_add(0x28))?);
        if above(c, 0xbbbad, 0, m.u32(0x45dbd8)?)? {
            sse(c, 0xbbbb6, SseOp::MulSs, 0, m.u32(0x45dce8)?)?;
            sse(c, 0xbbbbe, SseOp::MulSs, 0, scalar(c, 0))?;
        } else {
            load(c, 0, m.u32(0x45e370)?);
        }
    } else {
        c.xmm[0] = [0; 16];
    }
    c.ebx = m.u32(PLAYERS)?;
    c.edx = 0;
    logic_flags(c, 0);
    c.ecx = c.ebx;
    m.set_u32(c.esp.wrapping_add(0x18), scalar(c, 0))?;
    m.call(c, 0x16bc00, 0xbbbe6)
}

fn player(c: &mut CpuAbi, m: &mut Guest, first: bool) -> Step {
    c.ecx = NONE;
    cmp(c, c.eax, NONE);
    if c.eax != NONE {
        let stride = c.ebx.wrapping_add(0x24);
        let entries = c.ebx.wrapping_add(0x44);
        if first {
            c.ecx = m.u32(stride)?;
            c.edx = m.u32(entries)?;
            c.ecx = imul(c, c.ecx, c.eax);
        } else {
            c.edx = m.u32(stride)?;
            c.ecx = m.u32(entries)?;
            c.edx = imul(c, c.edx, c.eax);
        }
        let salt = signed_word(m, c.ecx.wrapping_add(c.edx))?;
        c.ecx = salt << 16 | c.eax;
    }
    cmp(c, c.ecx, NONE);
    m.set_u32(c.esp.wrapping_add(0x14), c.ecx)?;
    if c.ecx == NONE {
        return finish(c, m, false);
    }
    c.ecx = arg(c, m, 0x14)?;
    c.eax = m.u32(c.ebx.wrapping_add(0x44))?;
    c.ecx &= 0xffff;
    c.esi = imul(c, c.ecx, 0x21c);
    c.esi = add(c, c.esi, c.eax);
    c.eax = m.u32(c.esi.wrapping_add(0x2c))?;
    cmp(c, c.eax, NONE);
    m.set_u32(c.esp.wrapping_add(0x40), c.ecx)?;
    if c.eax == NONE {
        return next_player(c, m, false);
    }
    push(c, m, 1)?;
    push(c, m, 0x4000095)?;
    push(c, m, c.eax)?;
    low(&mut c.ecx, 0);
    logic_flags(c, 0);
    c.ebx = c.esp.wrapping_add(0x5c);
    m.call(c, 0xb8d30, 0xbbc4a)
}

fn eye_distance(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 0xb0)?;
    c.ecx = arg(c, m, 0xb4)?;
    c.edx = arg(c, m, 0xb8)?;
    load(c, 1, m.u32(c.edi.wrapping_add(0x34))?);
    load(c, 0, m.u32(c.edi.wrapping_add(0x30))?);
    load(c, 2, m.u32(c.edi.wrapping_add(0x38))?);
    m.set_u32(c.esp.wrapping_add(0x24), c.ecx)?;
    sse(c, 0xbbc72, SseOp::SubSs, 1, arg(c, m, 0x24)?)?;
    m.set_u32(c.esp.wrapping_add(0x20), c.eax)?;
    c.eax = m.u32(c.esi.wrapping_add(0x2c))?;
    sse(c, 0xbbc7f, SseOp::SubSs, 0, arg(c, m, 0x20)?)?;
    m.set_u32(c.esp.wrapping_add(0x28), c.edx)?;
    c.edx = m.u32(OBJECTS)?;
    c.edx = m.u32(c.edx.wrapping_add(0x44))?;
    sse(c, 0xbbc92, SseOp::SubSs, 2, arg(c, m, 0x28)?)?;
    c.ecx = index3(c, c.eax);
    c.xmm[3] = c.xmm[1];
    c.ecx = from_offset(m, c.edx, c.ecx)?;
    c.ebx = m.u8(c.ecx.wrapping_add(0x240))? as i8 as u32;
    sse(c, 0xbbcb1, SseOp::MulSs, 3, scalar(c, 1))?;
    sse(c, 0xbbcb5, SseOp::MulSs, 2, scalar(c, 2))?;
    c.xmm[1] = c.xmm[0];
    sse(c, 0xbbcbc, SseOp::AddSs, 2, scalar(c, 3))?;
    sse(c, 0xbbcc0, SseOp::MulSs, 1, scalar(c, 0))?;
    sse(c, 0xbbcc4, SseOp::AddSs, 2, scalar(c, 1))?;
    m.set_u32(c.esp.wrapping_add(0x1c), scalar(c, 2))?;
    m.call(c, 0xc8880, 0xbbcd3)
}

fn test_range(c: &mut CpuAbi, m: &mut Guest) -> Step {
    if above(c, 0xbbcd3, 0, m.u32(0x45dbdc)?)? {
        c.xmm[1] = c.xmm[0];
        sse(c, 0xbbcdf, SseOp::MulSs, 1, scalar(c, 0))?;
        load(c, 0, arg(c, m, 0x1c)?);
        sse(c, 0xbbce9, SseOp::DivSs, 0, scalar(c, 1))?;
    } else {
        load(c, 0, arg(c, m, 0x1c)?);
    }
    load(c, 1, arg(c, m, 0x3c)?);
    if above(c, 0xbbcfb, 1, scalar(c, 0))? {
        return finish(c, m, true);
    }
    load(c, 1, arg(c, m, 0x18)?);
    if !above(c, 0xbbd0a, 1, scalar(c, 0))? {
        return next_player(c, m, true);
    }
    cone::direction(c, m)
}

fn next_player(c: &mut CpuAbi, m: &mut Guest, reload: bool) -> Step {
    if reload {
        c.ecx = arg(c, m, 0x40)?;
        c.ebx = m.u32(PLAYERS)?;
    }
    let previous = arg(c, m, 0x14)?;
    cmp(c, previous, NONE);
    if previous == NONE {
        c.edx = 0;
        logic_flags(c, 0);
    } else {
        c.edx = c.ecx.wrapping_add(1);
    }
    c.ecx = c.ebx;
    m.call(c, 0x16bc00, 0xbbdbd)
}

fn finish(c: &mut CpuAbi, m: &mut Guest, visible: bool) -> Step {
    let flag = c.esp.wrapping_add(0x13);
    if visible {
        m.set_u8(flag, 1)?;
    }
    low(&mut c.eax, m.u8(flag)?);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = c.ebp;
    c.ebp = pop(c, m)?;
    m.ret(c, 0)
}
