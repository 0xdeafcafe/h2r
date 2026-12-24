//! Choosing between two interactions by rank and distance.

use ir::SseOp;
use runtime::{CpuAbi, Guest};

use super::ops::*;
use super::{PLAYERS, RECORD, Step};

/// `0x151320(player)`: replaces the action at EDI with the one at EBX when the
/// latter ranks higher, or ranks the same and is nearer.
pub(super) fn evaluate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x15_1361 => {
            c.eax = get(m, c.edi, 4)?;
            c.esi = at(c.esp, 0x20);
            m.call(c, 0x0b_9dd0, 0x15_136d)
        }
        0x15_136d => {
            c.eax = get(m, c.ebx, 4)?;
            c.esi = at(c.esp, 8);
            m.call(c, 0x0b_9dd0, 0x15_1379)
        }
        0x15_1379 => nearer(c, m),
        _ => {
            let offered = get16(m, c.ebx, 0)?;
            low16(&mut c.ecx, offered.into());
            let current = get16(m, c.edi, 0)?;
            low16(&mut c.edx, current.into());
            c.esp = sub(c, c.esp, 0x24);
            low8(&mut c.eax, 0);
            logic(c, 0);
            cmp16(c, offered.into(), current.into());
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x2c)?;
            if (offered as i16) > (current as i16) {
                return take(c, m);
            }
            if offered != current {
                return evaluated(c, m);
            }
            c.eax = m.u32(PLAYERS)?;
            c.ecx = get(m, c.eax, 0x44)?;
            c.ebp = logic(c, c.ebp & 0xffff);
            c.ebp = imul(c, c.ebp, RECORD);
            c.eax = get(m, at(c.ecx, c.ebp), 0x2c)?;
            push(c, m, c.esi)?;
            c.esi = at(c.esp, 0x14);
            m.call(c, 0x0b_9dd0, 0x15_1361)
        }
    }
}

/// `movss xmm, [esp + offset]`.
fn local(
    c: &mut CpuAbi,
    m: &Guest,
    register: usize,
    offset: u32,
) -> Result<(), runtime::GuestFault> {
    let address = at(c.esp, offset);
    load_ss(c, m, register, address)
}

/// A scalar `op` between two XMM registers.
fn scalar(
    c: &mut CpuAbi,
    pc: u32,
    op: SseOp,
    to: usize,
    from: usize,
) -> Result<(), runtime::GuestFault> {
    let source = low(c, from);
    sse(c, pc, op, to, source)
}

/// Compares the squared distances from the player's unit to both objects.
fn nearer(c: &mut CpuAbi, m: &mut Guest) -> Step {
    for (register, offset) in [
        (4, 0x14),
        (0, 8),
        (5, 0x18),
        (3, 0x20),
        (1, 0xc),
        (6, 0x1c),
        (2, 0x10),
    ] {
        local(c, m, register, offset)?;
    }
    scalar(c, 0x15_13a3, SseOp::SubSs, 0, 4)?;
    scalar(c, 0x15_13a7, SseOp::SubSs, 1, 5)?;
    scalar(c, 0x15_13ab, SseOp::SubSs, 3, 4)?;
    local(c, m, 4, 0x24)?;
    scalar(c, 0x15_13b5, SseOp::SubSs, 2, 6)?;
    scalar(c, 0x15_13b9, SseOp::SubSs, 4, 5)?;
    local(c, m, 5, 0x28)?;
    scalar(c, 0x15_13c3, SseOp::SubSs, 5, 6)?;
    c.xmm[6] = c.xmm[2];
    scalar(c, 0x15_13ca, SseOp::MulSs, 6, 2)?;
    c.xmm[2] = c.xmm[0];
    scalar(c, 0x15_13d1, SseOp::MulSs, 2, 0)?;
    c.xmm[0] = c.xmm[1];
    scalar(c, 0x15_13d8, SseOp::MulSs, 0, 1)?;
    scalar(c, 0x15_13dc, SseOp::AddSs, 6, 2)?;
    scalar(c, 0x15_13e0, SseOp::AddSs, 6, 0)?;
    c.xmm[0] = c.xmm[5];
    scalar(c, 0x15_13e7, SseOp::MulSs, 0, 5)?;
    c.xmm[1] = c.xmm[4];
    scalar(c, 0x15_13ee, SseOp::MulSs, 1, 4)?;
    scalar(c, 0x15_13f2, SseOp::AddSs, 0, 1)?;
    c.xmm[1] = c.xmm[3];
    scalar(c, 0x15_13f9, SseOp::MulSs, 1, 3)?;
    scalar(c, 0x15_13fd, SseOp::AddSs, 0, 1)?;
    let (current, offered) = (low(c, 0), low(c, 6));
    comiss(c, 0x15_1401, current, offered)?;
    let closer = c.eflags & (CF | ZF) == 0;
    c.esi = pop(c, m)?;
    if closer {
        return take(c, m);
    }
    low8(&mut c.eax, 0);
    logic(c, 0);
    evaluated(c, m)
}

fn take(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(c.ebx)?;
    put(m, c.edi, 0, c.edx)?;
    c.ecx = get(m, c.ebx, 4)?;
    low8(&mut c.eax, 1);
    put(m, c.edi, 4, c.ecx)?;
    evaluated(c, m)
}

fn evaluated(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0x24);
    m.ret(c, 4)
}
