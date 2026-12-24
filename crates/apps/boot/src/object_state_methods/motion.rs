//! Scalar SSE arithmetic retains the guest's rounding, exception masks and
//! upper lanes. A fault returns to invoke before any later store.
use super::*;
use ir::SseOp;

fn scalar(c: &CpuAbi, i: usize) -> u32 {
    u128::from_le_bytes(c.xmm[i]) as u32
}

fn load(c: &mut CpuAbi, i: usize, v: u32) {
    c.xmm[i] = u128::from(v).to_le_bytes();
}

fn operation(c: &mut CpuAbi, pc: u32, op: SseOp, dst: usize, rhs: u32) -> Option<u128> {
    let lhs = u128::from_le_bytes(c.xmm[dst]);
    ir::interp::sse_op(&mut c.mxcsr, op, &[lhs, rhs.into()])
        .map_err(|_| c.eip = pc)
        .ok()
}

fn arithmetic(c: &mut CpuAbi, pc: u32, op: SseOp, dst: usize, src: usize) -> Option<()> {
    let result = operation(c, pc, op, dst, scalar(c, src))?;
    c.xmm[dst] = result.to_le_bytes();
    Some(())
}

fn greater(c: &mut CpuAbi, pc: u32, dst: usize, rhs: u32) -> Option<bool> {
    let flags = operation(c, pc, SseOp::Comiss, dst, rhs)? as u32;
    c.eflags = (c.eflags & !0x8d5) | flags;
    c.eflags_defined |= 0x8d5;
    Some(flags & 0x41 == 0)
}

pub(super) fn set_scale(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xb7680 => {
            push(c, m, c.esi)?;
            c.esi = c.eax;
            cmp(c, c.esi, NONE);
            if c.esi == NONE {
                return finish_scale(c, m);
            }
            match greater(c, 0xb768c, 3, m.u32(0x45dbd8)?) {
                None => return Ok(TransferAbi::fault(0)),
                Some(false) => return finish_scale(c, m),
                Some(true) => {}
            }
            table(c, m)?;
            c.eax = (c.eax & 0xffff) * 12;
            logic_flags(c, c.eax);
            c.eflags_defined &= !0x800;
            push(c, m, c.edi)?;
            c.edi = m.u32(c.edx.wrapping_add(c.eax).wrapping_add(8))?;
            let scale = c.edi.wrapping_add(0xa0);
            load(c, 2, m.u32(scale)?);
            m.set_u32(scale, scalar(c, 3))?;
            c.ecx = m.u32(c.ecx.wrapping_add(0x44))?;
            c.edx = m.u32(c.ecx.wrapping_add(c.eax).wrapping_add(8))?;
            let interpolation = word(m, c.edx.wrapping_add(0x112))?;
            sub_flags(c, interpolation.into(), NONE, 16);
            if interpolation != 0xffff {
                c.eax = arg(c, m, 12)?;
                push(c, m, c.eax)?;
                return m.call(c, 0xba350, 0xb76dd);
            }
        }
        0xb76dd => {
            // The old-to-new scale ratio also scales the interpolated root translation.
            c.eax = signed_word(m, c.edi.wrapping_add(0x10e))?;
            let root = c.eax.wrapping_add(c.edi);
            load(c, 1, m.u32(root.wrapping_add(0x1c))?);
            add_flags(c, c.eax, c.edi);
            c.eax = root;
            if arithmetic(c, 0xb76ec, SseOp::DivSs, 2, 3).is_none() {
                return Ok(TransferAbi::fault(0));
            }
            c.xmm[0] = c.xmm[2];
            for (field, at) in [
                (0x1c, 0xb76f3),
                (0x10, 0xb7701),
                (0x14, 0xb770f),
                (0x18, 0xb771d),
            ] {
                let dst = root.wrapping_add(field);
                if field != 0x1c {
                    load(c, 1, m.u32(dst)?);
                }
                if arithmetic(c, at, SseOp::MulSs, 1, 0).is_none() {
                    return Ok(TransferAbi::fault(0));
                }
                m.set_u32(dst, scalar(c, 1))?;
            }
        }
        _ => {
            c.edi = pop(c, m)?;
            return finish_scale(c, m);
        }
    }
    push(c, m, c.esi)?;
    m.call(c, 0xbd020, 0xb772c)
}

fn finish_scale(c: &mut CpuAbi, m: &Guest) -> Step {
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

fn above_threshold(
    c: &mut CpuAbi,
    m: &Guest,
    vector: u32,
    start: u32,
) -> Result<Option<bool>, GuestFault> {
    logic_flags(c, vector);
    if vector == 0 {
        return Ok(Some(false));
    }
    load(c, 2, m.u32(vector)?);
    load(c, 1, m.u32(vector.wrapping_add(4))?);
    load(c, 0, m.u32(vector.wrapping_add(8))?);
    Ok(compare_magnitude(c, start))
}

fn compare_magnitude(c: &mut CpuAbi, start: u32) -> Option<bool> {
    c.xmm[4] = c.xmm[2];
    arithmetic(c, start, SseOp::MulSs, 4, 2)?;
    c.xmm[2] = c.xmm[1];
    arithmetic(c, start + 7, SseOp::MulSs, 2, 1)?;
    c.xmm[1] = c.xmm[0];
    arithmetic(c, start + 14, SseOp::AddSs, 4, 2)?;
    arithmetic(c, start + 18, SseOp::MulSs, 1, 0)?;
    arithmetic(c, start + 22, SseOp::AddSs, 4, 1)?;
    greater(c, start + 26, 4, scalar(c, 3))
}

pub(super) fn set_velocities(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xb77d0 => {
            push(c, m, c.ebx)?;
            c.ebx = arg(c, m, 8)?;
            push(c, m, c.edi)?;
            c.edi = c.eax;
            push(c, m, 0)?;
            c.ecx = c.ebx;
            c.eax = c.esi;
            return m.call(c, 0xb7740, 0xb77e3);
        }
        0xb77e3 => {
            push(c, m, 1)?;
            push(c, m, c.edi)?;
            c.eax = c.esi;
            return m.call(c, 0x1c4b00, 0xb77ed);
        }
        0xb77ed => {
            logic_flags(c, c.ebx);
            load(c, 3, m.u32(0x45dbdc)?);
            // Either velocity can wake the object. Skip the second vector
            // completely when the first is already significant.
            for (v, at) in [(c.ebx, 0xb780a), (c.edi, 0xb783e)] {
                match above_threshold(c, m, v, at)? {
                    None => return Ok(TransferAbi::fault(0)),
                    Some(true) => {
                        push(c, m, c.esi)?;
                        low(&mut c.edx, 0);
                        logic_flags(c, 0);
                        return m.call(c, 0xb9b90, 0xb7865);
                    }
                    Some(false) => {}
                }
            }
        }
        0xb7865 => {
            c.eax = c.esi;
            return m.call(c, 0xb7360, 0xb786c);
        }
        0xb786c => {
            c.eax = c.esi;
            return m.call(c, 0xbba20, 0xb7873);
        }
        _ => {}
    }
    c.edi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn apply_acceleration(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xb7880 => {
            // Physics returns the object handle through the last input slot
            // and two vectors through the local frame.
            reserve(c, 24);
            c.eax = c.esp.wrapping_add(12);
            push(c, m, c.eax)?;
            c.eax = arg(c, m, 0x30)?;
            c.ecx = c.esp.wrapping_add(4);
            push(c, m, c.ecx)?;
            c.ecx = arg(c, m, 0x30)?;
            c.edx = c.esp.wrapping_add(0x34);
            push(c, m, c.edx)?;
            c.edx = arg(c, m, 0x30)?;
            push(c, m, c.eax)?;
            c.eax = arg(c, m, 0x30)?;
            push(c, m, c.ecx)?;
            c.ecx = arg(c, m, 0x30)?;
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            push(c, m, c.ecx)?;
            return m.call(c, 0x1c4c50, 0xb78b0);
        }
        0xb78b0 => {
            test_byte(c, c.eax as u8);
            if c.eax as u8 != 0 {
                push(c, m, c.esi)?;
                push(c, m, c.edi)?;
                c.edi = arg(c, m, 0x34)?;
                c.eax = c.edi & 0xffff;
                logic_flags(c, c.eax);
                c.edx = c.eax * 3;
                c.eax = m.u32(OBJECTS)?;
                c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
                c.esi = body(m, c.ecx, c.edi)?;
                let flags = c.esi.wrapping_add(0xc1);
                let next = m.u8(flags)? & !1;
                test_byte(c, next);
                m.set_u8(flags, next)?;
                c.eax = c.edi;
                return m.call(c, 0xb7360, 0xb78de);
            }
        }
        0xb78de => {
            c.eax = c.edi;
            return m.call(c, 0xbba20, 0xb78e5);
        }
        _ => {
            c.eax = arg(c, m, 8)?;
            c.ecx = arg(c, m, 12)?;
            c.edx = c.esi.wrapping_add(0x88);
            m.set_u32(c.edx, c.eax)?;
            c.eax = arg(c, m, 16)?;
            m.set_u32(c.edx.wrapping_add(4), c.ecx)?;
            c.ecx = arg(c, m, 20)?;
            add_flags(c, c.esi, 0x94);
            c.esi = c.esi.wrapping_add(0x94);
            m.set_u32(c.edx.wrapping_add(8), c.eax)?;
            c.edx = arg(c, m, 24)?;
            c.eax = arg(c, m, 28)?;
            m.set_u32(c.esi, c.ecx)?;
            m.set_u32(c.esi.wrapping_add(4), c.edx)?;
            c.edi = pop(c, m)?;
            m.set_u32(c.esi.wrapping_add(8), c.eax)?;
            c.esi = pop(c, m)?;
        }
    }
    release(c, 24);
    m.ret(c, 20)
}

pub(super) fn world_matrix(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0xba160 {
        push(c, m, c.ebx)?;
        c.ebx = arg(c, m, 8)?;
        push(c, m, c.ebp)?;
        c.ebp = m.u32(OBJECTS)?;
        c.ecx = m.u32(c.ebp.wrapping_add(0x44))?;
        c.eax &= 0xffff;
        logic_flags(c, c.eax);
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.edi = body(m, c.ecx, c.eax)?;
        c.eax = c.edi.wrapping_add(0x7c);
        c.ecx = c.edi.wrapping_add(0x70);
        c.esi = c.edi.wrapping_add(0x64);
        c.edx = c.ebx;
        return m.call(c, 0x1420f0, 0xba18d);
    }
    if pc == 0xba18d {
        c.eax = m.u32(c.edi.wrapping_add(0x14))?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            let parent = c.eax;
            c.edx = (parent & 0xffff) * 3;
            c.eax = m.u32(c.ebp.wrapping_add(0x44))?;
            c.eax = body(m, c.eax, parent)?;
            c.edx = m.u8(c.edi.wrapping_add(0x18))? as i8 as u32;
            c.ecx = signed_word(m, c.eax.wrapping_add(0x116))?;
            c.edx = c.edx.wrapping_mul(0x34).wrapping_add(c.eax);
            add_flags(c, c.ecx, c.edx);
            c.ecx = c.ecx.wrapping_add(c.edx);
            push(c, m, c.ebx)?;
            c.edx = c.ebx;
            return m.call(c, 0x142a60, 0xba1be);
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.eax = c.ebx;
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}
