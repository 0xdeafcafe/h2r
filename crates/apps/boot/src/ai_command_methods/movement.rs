//! Movement orders and point selection. Distances use the guest's scalar
//! SSE arithmetic and rounding, including exception state and operand order.

use super::*;
use ir::SseOp;

fn lane(c: &CpuAbi, r: usize) -> u32 {
    u128::from_le_bytes(c.xmm[r]) as u32
}

fn scalar(c: &mut CpuAbi, pc: u32, op: SseOp, r: usize, value: u32) -> bool {
    let operands = [u128::from_le_bytes(c.xmm[r]), value.into()];
    let Ok(result) = ir::interp::sse_op(&mut c.mxcsr, op, &operands) else {
        c.eip = pc;
        return false;
    };
    if matches!(op, SseOp::Comiss) {
        c.eflags = (c.eflags & !0x8d5) | (result as u32 & 0x8d5);
        c.eflags_defined |= 0x8d5;
    } else {
        c.xmm[r] = result.to_le_bytes();
    }
    true
}

fn load(c: &mut CpuAbi, m: &Guest, r: usize, address: u32) -> Result<(), GuestFault> {
    c.xmm[r] = u128::from(m.u32(address)?).to_le_bytes();
    Ok(())
}

pub(super) fn mode(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = m.u32(CURRENT)?;
    if !missing(c, c.eax) {
        c.edx = m.u32(SCRIPTS)?;
        c.eax = script_offset(c, c.eax);
        c.eax = add(c, c.eax, records(m, c.edx)?);
        let mode = c.ecx as i16;
        logic_flags(c, mode as u32);
        if mode >= 0 {
            sub_flags(c, c.ecx, 7, 16);
        }
        if (0..7).contains(&mode) {
            c.ecx = mode as u32;
            c.edx = m.u32(MODES + c.ecx * 4)?;
            m.set_u32(at(c.eax, 0x94), c.edx)?;
        } else {
            m.set_u32(at(c.eax, 0x94), NONE)?;
        }
    }
    m.ret(c, 0)
}

pub(super) fn go_to(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = m.u32(CURRENT)?;
    if !missing(c, c.eax) {
        c.ecx = m.u32(SCRIPTS)?;
        c.edx = records(m, c.ecx)?;
        c.xmm[0] = [0; 16];
        c.eax = script_offset(c, c.eax);
        c.eax = add(c, c.eax, c.edx);
        c.edx = m.u32(at(c.esp, 4))?;
        m.set_u16(at(c.eax, 4), 1)?;
        m.set_u32(at(c.eax, 0x28), c.edx)?;
        m.set_u32(at(c.eax, 8), 0)?;
    }
    m.ret(c, 4)
}

fn finish_search(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esp = add(c, c.esp, 0x18);
    m.ret(c, 0)
}
fn finish_set(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.esi = pop(c, m)?;
    finish_search(c, m)
}

fn begin_search(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = m.u32(ACTOR)?;
    reserve(c, 0x18);
    if missing(c, c.eax) {
        return finish_search(c, m);
    }
    c.edx = m.u32(SCENARIO)?;
    push(c, m, c.esi)?;
    c.esi = m.u32(at(c.edx, 0x1d8))?;
    logic_flags(c, c.esi);
    if c.esi as i32 <= 0 {
        c.esi = pop(c, m)?;
        return finish_search(c, m);
    }
    c.esi = m.u32(ACTORS)?;
    c.eax = imul(c, c.eax & 0xffff, 0x888);
    push(c, m, c.ebp)?;
    push(c, m, c.edi)?;
    c.eax = add(c, c.eax, records(m, c.esi)?);
    c.ecx = ((c.ecx as i32) >> 16) as u32;
    logic_flags(c, c.ecx);
    c.ebp = c.eax;
    if (c.ecx as i32) < 0 {
        return finish_set(c, m);
    }
    c.eax = m.u32(at(c.edx, 0x1dc))?;
    c.esi = m.u32(c.eax)?;
    sub_flags(c, c.ecx, c.esi, 32);
    m.set_u32(at(c.esp, 0x14), c.ecx)?;
    if c.ecx as i32 >= c.esi as i32 {
        return finish_set(c, m);
    }
    load(c, m, 0, 0x44aed4)?;
    c.edx = c.eax;
    c.esi = m.u32(at(c.edx, 4))?;
    c.edi = c.ecx * 48;
    logic_flags(c, c.edi);
    c.eflags_defined &= !0x800;
    c.eax = m.u32(at(at(c.edi, c.esi), 0x20))?;
    c.edi = add(c, c.edi, c.esi);
    push(c, m, c.ebx)?;
    c.ebx = 0;
    logic_flags(c, c.eax);
    m.set_u32(at(c.esp, 0x10), lane(c, 0))?;
    m.set_u32(at(c.esp, 0x14), NONE)?;
    if c.eax as i32 <= 0 {
        c.ebx = pop(c, m)?;
        return finish_set(c, m);
    }
    c.eax = 0;
    logic_flags(c, 0);
    nearest(0x276a70, c, m)
}

/// Points attached to a reference frame are resolved before measuring.
/// The two paths add squared components in different orders, which matters
/// when two candidate distances are close.
pub(super) fn nearest(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if pc == 0x2769d0 {
        return begin_search(c, m);
    }
    if pc == 0x276b37 {
        c.ebx = pop(c, m)?;
        return finish_set(c, m);
    }
    let mut resolved = pc == 0x276ab3;
    for _ in 0..256 {
        if !resolved {
            c.edx = m.u32(at(c.edi, 0x24))?;
            c.eax = imul(c, c.eax, 0x3c);
            let point = at(c.eax, c.edx);
            let frame = m.u16(at(point, 0x2c))?;
            sub_flags(c, frame.into(), NONE, 16);
            c.esi = at(point, 0x20);
            if frame != 0xffff {
                c.eax = at(c.esp, 0x1c);
                return m.call(c, RESOLVE, 0x276ab3);
            }
        }
        let (position, registers, pcs) = if resolved {
            (at(c.esp, 0x1c), [1, 2, 0], [0x276acb, 0x276ad1, 0x276ad7])
        } else {
            (c.esi, [0, 1, 2], [0x276a9a, 0x276a9e, 0x276aa3])
        };
        for (i, &r) in registers.iter().enumerate() {
            load(c, m, r, at(c.ebp, 0x238 + 4 * i as u32))?;
        }
        for (i, &r) in registers.iter().enumerate() {
            if !scalar(
                c,
                pcs[i],
                SseOp::SubSs,
                r,
                m.u32(at(position, 4 * i as u32))?,
            ) {
                return Ok(TransferAbi::fault(0));
            }
        }
        if resolved {
            c.ecx = m.u32(at(c.esp, 0x18))?;
            resolved = false;
        }
        c.xmm[3] = c.xmm[2];
        if !scalar(c, 0x276ae4, SseOp::MulSs, 3, lane(c, 2))
            || !scalar(c, 0x276ae8, SseOp::MulSs, 0, lane(c, 0))
        {
            return Ok(TransferAbi::fault(0));
        }
        c.xmm[2] = c.xmm[1];
        if !scalar(c, 0x276aef, SseOp::MulSs, 2, lane(c, 1)) {
            return Ok(TransferAbi::fault(0));
        }
        load(c, m, 1, at(c.esp, 0x10))?;
        if !scalar(c, 0x276af9, SseOp::AddSs, 0, lane(c, 3))
            || !scalar(c, 0x276afd, SseOp::AddSs, 0, lane(c, 2))
            || !scalar(c, 0x276b01, SseOp::Comiss, 1, lane(c, 0))
        {
            return Ok(TransferAbi::fault(0));
        }
        if c.eflags & 0x41 == 0 {
            m.set_u32(at(c.esp, 0x10), lane(c, 0))?;
            m.set_u32(at(c.esp, 0x14), c.ebx)?;
        }
        c.edx = m.u32(at(c.edi, 0x20))?;
        inc_flags(c, c.ebx);
        c.ebx = c.ebx.wrapping_add(1);
        c.eax = c.ebx as i16 as u32;
        sub_flags(c, c.eax, c.edx, 32);
        if c.eax as i32 >= c.edx as i32 {
            c.eax = m.u32(at(c.esp, 0x14))?;
            sub_flags(c, c.eax, NONE, 16);
            if c.eax as u16 == 0xffff {
                c.ebx = pop(c, m)?;
                return finish_set(c, m);
            }
            c.eax &= 0xffff;
            c.ecx = (c.ecx << 16) | c.eax;
            logic_flags(c, c.ecx);
            push(c, m, c.ecx)?;
            return m.call(c, GO_TO, 0x276b37);
        }
    }
    Ok(TransferAbi::resume(0x276a70))
}

fn square(c: &mut CpuAbi, pc: u32) -> bool {
    c.xmm[1] = c.xmm[0];
    scalar(c, pc, SseOp::MulSs, 1, lane(c, 0))
}

/// The synchronous variants first reset the running command. All four
/// store squared distances. A player approach has no explicit object.
pub(super) fn approach(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    let (script, target, args, squares) = match pc {
        0x276b40 => {
            c.eax = m.u32(CURRENT)?;
            if missing(c, c.eax) {
                return m.ret(c, 8);
            }
            push(c, m, c.ebp)?;
            c.ebp = m.u32(SCRIPTS)?;
            push(c, m, c.esi)?;
            c.esi = records(m, c.ebp)?;
            push(c, m, c.edi)?;
            c.edi = script_offset(c, c.eax);
            c.esi = add(c, c.esi, c.edi);
            return m.call(c, RESET, 0x276b6f);
        }
        0x276b6f => {
            missing(c, c.ebx);
            (c.esi, c.ebx, 16, [0x276b75, 0x276b8a, 0x276ba4])
        }
        0x276c00 => {
            c.ecx = m.u32(CURRENT)?;
            if missing(c, c.ecx) {
                return m.ret(c, 8);
            }
            c.ecx = script_offset(c, c.ecx);
            push(c, m, c.ebx)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(SCRIPTS)?;
            c.eax = records(m, c.edi)?;
            c.eax = add(c, c.eax, c.ecx);
            (c.eax, c.esi, 12, [0x276c2b, 0x276c40, 0x276c5f])
        }
        0x276cc0 => {
            c.eax = m.u32(CURRENT)?;
            if missing(c, c.eax) {
                return m.ret(c, 8);
            }
            c.ecx = m.u32(SCRIPTS)?;
            c.edx = records(m, c.ecx)?;
            push(c, m, c.esi)?;
            c.esi = script_offset(c, c.eax);
            c.esi = add(c, c.esi, c.edx);
            return m.call(c, RESET, 0x276ce9);
        }
        0x276ce9 => (c.esi, NONE, 8, [0x276cec, 0x276d01, 0x276d18]),
        _ => {
            c.eax = m.u32(CURRENT)?;
            if missing(c, c.eax) {
                return m.ret(c, 8);
            }
            c.ecx = m.u32(SCRIPTS)?;
            c.edx = records(m, c.ecx)?;
            c.eax = script_offset(c, c.eax);
            c.eax = add(c, c.eax, c.edx);
            (c.eax, NONE, 4, [0x276d73, 0x276d88, 0x276d9d])
        }
    };
    for (i, &pc) in squares[..2].iter().enumerate() {
        if !square(c, pc) {
            return Ok(TransferAbi::fault(0));
        }
        load(c, m, 0, at(c.esp, args + 4 * i as u32))?;
        m.set_u32(at(script, 0xb4 + 4 * i as u32), lane(c, 1))?;
    }
    match pc {
        0x276b6f => c.edx = 1,
        0x276c00 => {
            low(&mut c.edx, 0);
            missing(c, c.esi);
            c.ebx = 1;
        }
        0x276ce9 => low(&mut c.eax, 1),
        _ => {}
    }
    if !square(c, squares[2]) {
        return Ok(TransferAbi::fault(0));
    }
    m.set_u16(at(script, 4), 0x14)?;
    m.set_u8(at(script, 0xac), 1)?;
    m.set_u8(
        at(script, 0xd0),
        u8::from(matches!(pc, 0x276b6f | 0x276ce9)),
    )?;
    m.set_u32(at(script, 0xb0), target)?;
    m.set_u32(at(script, 0xbc), lane(c, 1))?;
    if target != NONE {
        let sync = pc == 0x276b6f;
        let (pool, offset) = if sync { (c.ebp, c.edi) } else { (c.edi, c.ecx) };
        c.eax = records(m, pool)?;
        c.eax = add(c, c.eax, offset);
        if sync {
            m.set_u8(at(c.eax, 0x52), 1)?;
            low(&mut c.ecx, 0);
            logic_flags(c, 0);
        }
        m.set_u8(at(c.eax, 0x46), 0)?;
        m.set_u8(at(c.eax, 0x51), 0)?;
        if !sync {
            m.set_u8(at(c.eax, 0x52), 1)?;
        }
        aim_at(m, c.eax, 1, target)?;
        let look = if sync {
            c.ecx = records(m, pool)?;
            c.ecx = add(c, c.ecx, offset);
            c.ecx
        } else {
            c.edx = records(m, pool)?;
            c.edx = add(c, c.edx, offset);
            c.edx
        };
        m.set_u8(at(look, 0x46), 1)?;
        look_at(m, look, 1, target)?;
        m.set_u8(at(c.eax, 0x50), 1)?;
        m.set_u8(at(c.eax, 0x51), 1)?;
    }
    match pc {
        0x276b6f => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
        }
        0x276c00 => {
            c.edi = pop(c, m)?;
            c.ebx = pop(c, m)?;
        }
        0x276ce9 => c.esi = pop(c, m)?,
        _ => {}
    }
    m.ret(c, 8)
}
