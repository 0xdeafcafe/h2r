use super::*;

pub(super) fn sprinting(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(OBJECTS)?;
    c.edx = m.u32(at(c.edx, 0x44))?;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx *= 3;
    c.ecx = m.u32(header(c.edx, c.ecx))?;
    set_low(&mut c.edx, m.u8(at(c.ecx, 0xaa))?);
    clear_low(c, |c| &mut c.eax);
    logic8(c, c.edx as u8);
    if c.edx as u8 == 0 {
        let bit = m.u8(at(c.ecx, 0x348))? >> 4 & 1;
        set_low(&mut c.eax, bit);
        logic8(c, bit);
    }
    m.ret(c, 0)
}

pub(super) fn flying(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    c.esi = m.u32(OBJECTS)?;
    c.esi = m.u32(at(c.esi, 0x44))?;
    c.ecx = logic(c, c.eax & 0xffff);
    c.ecx *= 3;
    c.ecx = m.u32(header(c.esi, c.ecx))?;
    set_low(&mut c.ebx, m.u8(at(c.ecx, 0xaa))?);
    clear_low(c, |c| &mut c.edx);
    c.esi = pop(c, m)?;
    let kind = c.ebx as u8;
    logic8(c, kind);
    c.ebx = pop(c, m)?;
    if kind == 0 {
        return Ok(TransferAbi::jump(0x0e_4050));
    }
    set_low(&mut c.eax, c.edx as u8);
    m.ret(c, 0)
}

/// The control flags depend on all three controller handles and the unit's
/// disabled bit. Refresh each equipped weapon before refreshing the unit.
pub(super) fn active_control(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0c_c000 {
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        c.ebx = pop(c, m)?;
        return m.ret(c, 8);
    }
    if pc == 0x0c_bf60 {
        c.ecx = m.u32(OBJECTS)?;
        c.edx = m.u32(at(c.ecx, 0x44))?;
        push(c, m, c.ebx)?;
        c.ebx = stack(c, m, 8)?;
        c.eax = logic(c, c.ebx & 0xffff);
        c.eax *= 3;
        c.eax = m.u32(header(c.edx, c.eax))?;
        let mut controller = m.u32(at(c.eax, 0x12c))?;
        cmp(c, controller, NONE);
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        for off in [0x130, 0x13c] {
            if controller != NONE {
                break;
            }
            controller = m.u32(at(c.eax, off))?;
            cmp(c, controller, NONE);
        }
        let requested = if controller == NONE {
            m.u8(local(c, 0x14))?
        } else {
            1
        };
        set_low(&mut c.ecx, requested);
        let flags = m.u8(at(c.eax, 0x10a))? >> 2;
        set_low(&mut c.edx, flags);
        if flags & 1 != 0 {
            set_low(&mut c.ecx, 0)
        }
        let active = c.ecx as u8 != 0;
        logic8(c, c.ecx as u8);
        let state = at(c.eax, 0x134);
        c.edx = m.u32(state)?;
        c.edx = if active { c.edx | 2 } else { c.edx & !2 };
        logic8(c, c.ecx as u8);
        m.set_u32(state, c.edx)?;
        c.ecx = logic(c, if active { c.edx | 1 } else { c.edx & !1 });
        m.set_u32(state, c.ecx)?;
        c.esi = at(c.eax, 0x218);
        c.edi = 4;
    } else if advance_weapon(c) {
        push(c, m, c.ebx)?;
        return m.call(c, 0x0c_c810, 0x0c_c000);
    }
    loop {
        c.eax = m.u32(c.esi)?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            return m.call(c, 0x10_ccc0, 0x0c_bff4);
        }
        if advance_weapon(c) {
            break;
        }
    }
    push(c, m, c.ebx)?;
    m.call(c, 0x0c_c810, 0x0c_c000)
}

fn advance_weapon(c: &mut CpuAbi) -> bool {
    c.esi = add(c, c.esi, 4);
    c.edi = dec(c, c.edi);
    c.edi == 0
}

const CAMO_SCALE: u32 = 0x45_dc20;
const CAMO_UPDATE: u32 = 0x80_0000;

pub(super) fn disable_camouflage(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0d_0e00 {
        c.edx = m.u32(OBJECTS)?;
        scalar(c, 0x0d_0e06, SseOp::MulSs, 0, m.u32(CAMO_SCALE)?)?;
        c.eax = logic(c, c.eax & 0xffff);
        c.ecx = c.eax * 3;
        c.eax = m.u32(at(c.edx, 0x44))?;
        c.ecx = shl(c, c.ecx, 2);
        c.eax = m.u32(at(at(c.eax, c.ecx), 8))?;
        push(c, m, c.esi)?;
        let state = at(c.eax, 0x134);
        c.esi = m.u32(state)?;
        for mask in [8, 16] {
            c.esi = logic(c, c.esi & !mask);
            m.set_u32(state, c.esi)?;
        }
        store(c, m, at(c.eax, 0x2b8), 0)?;
        camouflage_owner(c, m, c.edx)?;
        c.esi = pop(c, m)?;
        if c.eax != NONE {
            push(c, m, CAMO_UPDATE)?;
            push(c, m, c.eax)?;
            return m.call(c, MARK_UPDATE, 0x0d_0e5f);
        }
    }
    m.ret(c, 0)
}

fn camouflage_owner(c: &mut CpuAbi, m: &Guest, table: u32) -> Fault {
    c.edx = m.u32(at(table, 0x44))?;
    c.ecx = m.u32(at(at(c.edx, c.ecx), 8))?;
    c.eax = m.u32(at(c.ecx, 0xd4))?;
    cmp(c, c.eax, NONE);
    Ok(())
}

pub(super) fn reduce_camouflage(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0d_0e60 {
        push(c, m, c.ebx)?;
        c.ecx = logic(c, c.eax & 0xffff);
        push(c, m, c.esi)?;
        c.esi = m.u32(OBJECTS)?;
        c.edx = m.u32(at(c.esi, 0x44))?;
        c.ecx = shl(c, c.ecx * 3, 2);
        c.edx = m.u32(at(at(c.edx, c.ecx), 8))?;
        set_low(&mut c.ebx, m.u8(at(c.edx, 0x2bc))?);
        logic8(c, c.ebx as u8);
        if c.ebx as u8 != 0 {
            push(c, m, 0)?;
            return m.call(c, 0x0c_5740, 0x0d_0e8e);
        }
        load(c, m, 0, local(c, 0x10))?;
        // UCOMISS / LAHF / TEST AH,44h distinguishes zero from unordered.
        let args = [low(c, 0).into(), m.u32(ZERO)?.into()];
        let flags = ir::interp::sse_op(&mut c.mxcsr, SseOp::Ucomiss, &args)
            .map_err(|_| simd_fault(0x0d_0e99))? as u32;
        c.eflags = c.eflags & !0x8d5 | flags;
        c.eflags_defined |= 0x8d5;
        c.eax = c.eax & !0xff00 | ((c.eflags & 0xd5 | 2) << 8);
        logic8(c, (c.eax >> 8) as u8 & 0x44);
        if c.eflags & 4 == 0 {
            load(c, m, 0, CAMO_SCALE)?
        }
        let rate = at(c.edx, 0x2b8);
        if above(c, 0x0d_0eae, 0, m.u32(rate)?)? {
            load(c, m, 0, rate)?
        }
        c.eax = m.u32(at(c.edx, 0x134))?;
        store(c, m, rate, 0)?;
        let strength = at(c.edx, 0x2b0);
        load(c, m, 0, strength)?;
        scalar(c, 0x0d_0ed5, SseOp::SubSs, 0, stack(c, m, 0xc)?)?;
        c.eax = shr(c, c.eax, 3);
        logic8(c, c.eax as u8 & 1);
        store(c, m, strength, 0)?;
        if c.eax & 1 != 0 {
            load(c, m, 1, 0x45_dc1c)?;
            if above(c, 0x0d_0ef2, 1, low(c, 0))? {
                store(c, m, strength, 1)?
            }
        }
        camouflage_owner(c, m, c.esi)?;
        if c.eax != NONE {
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            m.set_u32(local(c, 8), CAMO_UPDATE)?;
            m.set_u32(local(c, 4), c.eax)?;
            return Ok(TransferAbi::jump(MARK_UPDATE));
        }
    }
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}
