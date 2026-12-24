//! Path transitions and impulse requests. Destination update tail-calls
//! path_step_update with the caller's frame restored.
use super::*;

pub(super) fn path_step_update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1f2fe0 {
        reserve(c, 24);
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.edi = c.eax;
        c.eax = m.u32(ACTORS)?;
        c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
        c.edi = offset(c, c.edi);
        low(
            &mut c.eax,
            m.u8(c.edi.wrapping_add(c.ecx).wrapping_add(0x229))?,
        );
        c.edi = c.edi.wrapping_add(c.ecx);
        test_byte(c, c.eax as u8);
        m.set_u8(c.edi.wrapping_add(0x5d2), 0)?;
        m.set_u8(c.edi.wrapping_add(0x5d0), 1)?;
        if c.eax as u8 != 0 {
            c.eax = m.u32(c.edi.wrapping_add(0x26c))?;
            cmp(c, c.eax, NONE);
            c.esi = c.esp.wrapping_add(8);
            if c.eax == NONE {
                c.eax = m.u32(c.edi.wrapping_add(24))?;
                return m.call(c, 0x1caa40, 0x1f3034);
            }
            return m.call(c, 0x1caa40, 0x1f302a);
        }
        c.ecx = c.edi.wrapping_add(0x238);
        c.edx = m.u32(c.ecx)?;
        c.eax = m.u32(c.ecx.wrapping_add(4))?;
        c.ecx = m.u32(c.ecx.wrapping_add(8))?;
        m.set_u32(c.esp.wrapping_add(8), c.edx)?;
        m.set_u32(c.esp.wrapping_add(12), c.eax)?;
        m.set_u32(c.esp.wrapping_add(16), c.ecx)?;
    }
    let (point, pcs) = if pc == 0x1f30b3 {
        (c.esp.wrapping_add(20), [0x1f30b9, 0x1f30cd, 0x1f30e1])
    } else {
        c.edx = m.u8(c.edi.wrapping_add(0x53a))? as i8 as u32;
        c.edx = imul(c, c.edx, 28);
        let point = c.edi.wrapping_add(c.edx).wrapping_add(0x548);
        let frame = word(m, point.wrapping_add(12))?;
        cmp16(c, frame, 0xffff);
        c.esi = point;
        if frame != 0xffff {
            c.eax = c.esp.wrapping_add(20);
            return m.call(c, 0x210850, 0x1f30b3);
        }
        (point, [0x1f3070, 0x1f3083, 0x1f3096])
    };
    for (delta, at) in [0, 4, 8].into_iter().zip(pcs) {
        load(c, 0, m.u32(point.wrapping_add(delta))?);
        sse(c, at, SseOp::SubSs, 0, arg(c, m, 8 + delta)?)?;
        m.set_u32(c.edi.wrapping_add(0x5ec + delta), scalar(c, 0))?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    release(c, 24);
    m.ret(c, 0)
}

pub(super) fn advance_path(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1f3100 {
        pool(c, m)?;
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.esi = offset(c, c.eax);
        c.esi = c.esi.wrapping_add(c.edx);
        low(&mut c.ebx, 0);
        logic_flags(c, 0);
        let state = word(m, c.esi.wrapping_add(0x504))?;
        cmp16(c, state, 1);
        if state == 1 {
            let active = m.u8(c.esi.wrapping_add(0x50c))?;
            cmp8(c, active, 0);
            if active != 0 {
                low(&mut c.ecx, m.u8(c.esi.wrapping_add(0x53a))?);
                c.edx = m.u8(c.esi.wrapping_add(0x539))? as i8 as u32;
                push(c, m, c.edi)?;
                c.edi = c.ecx as i8 as u32;
                c.edx = c.edx.wrapping_sub(1);
                cmp(c, c.edi, c.edx);
                let advance = (c.edi as i32) < c.edx as i32;
                c.edi = pop(c, m)?;
                if advance {
                    let old = c.ecx as u8;
                    let new = old.wrapping_add(1);
                    low(&mut c.ecx, new);
                    let carry = c.eflags & 1;
                    test_byte(c, new);
                    c.eflags |=
                        carry | u32::from((old ^ new) & 0x10) | (u32::from(old == 0x7f) << 11);
                    c.eflags_defined |= 0x10;
                    m.set_u8(c.esi.wrapping_add(0x53a), new)?;
                    return m.call(c, 0x1f2fe0, 0x1f3153);
                }
                let complete = m.u8(c.esi.wrapping_add(0x538))?;
                cmp8(c, complete, c.ebx as u8);
                if complete != c.ebx as u8 {
                    push(c, m, 1)?;
                    return m.call(c, 0x1f8780, 0x1f3167);
                }
                set_word(m, c.esi.wrapping_add(0x504), 4)?;
                m.set_u8(c.esi.wrapping_add(0x5d0), c.ebx as u8)?;
            }
        }
    } else if pc == 0x1f3167 {
        m.set_u8(c.esi.wrapping_add(0x5d0), c.ebx as u8)?;
    }
    c.esi = pop(c, m)?;
    low(&mut c.eax, if pc == 0x1f3153 { 1 } else { c.ebx as u8 });
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn destination_update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f3190 => {
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = c.eax;
            c.eax = m.u32(ACTORS)?;
            c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
            push(c, m, c.edi)?;
            c.edi = offset(c, c.esi);
            low(
                &mut c.eax,
                m.u8(c.ecx.wrapping_add(c.edi).wrapping_add(0x40))?,
            );
            test_byte(c, c.eax as u8);
            c.ebp = c.ecx.wrapping_add(c.edi);
            if c.eax as u8 != 0 {
                low(&mut c.eax, m.u8(c.ebp.wrapping_add(0x506))?);
                test_byte(c, c.eax as u8);
                if c.eax as u8 == 0 {
                    c.ecx = c.esi;
                    return m.call(c, 0x1f8660, 0x1f31c7);
                }
            }
        }
        0x1f31c7 => {
            test_byte(c, c.eax as u8);
            let mut refresh = c.eax as u8 != 0;
            if !refresh {
                let state = word(m, c.ebp.wrapping_add(0x504))?;
                cmp16(c, state, 3);
                refresh = state == 3;
            }
            if refresh {
                push(c, m, 0)?;
                push(c, m, c.esi)?;
                return m.call(c, 0x1f8a70, 0x1f31dd);
            }
        }
        0x1f31dd => {}
        _ => {
            c.edx = m.u32(ACTORS)?;
            c.eax = m.u32(c.edx.wrapping_add(0x44))?;
            low(
                &mut c.ecx,
                m.u8(c.eax.wrapping_add(c.edi).wrapping_add(0x50c))?,
            );
            c.eax = c.eax.wrapping_add(c.edi);
            test_byte(c, c.ecx as u8);
            if c.ecx as u8 != 0 {
                let state = word(m, c.eax.wrapping_add(0x504))?;
                cmp16(c, state, 1);
                if state == 1 {
                    c.edi = pop(c, m)?;
                    c.eax = c.esi;
                    c.esi = pop(c, m)?;
                    c.ebp = pop(c, m)?;
                    return Ok(TransferAbi::jump(0x1f2fe0));
                }
            }
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            for field in [0x5d0, 0x5d2, 0x50c] {
                m.set_u8(c.ebp.wrapping_add(field), 0)?;
            }
            c.ebp = pop(c, m)?;
            return m.ret(c, 0);
        }
    }
    m.call(c, 0x1f3430, 0x1f31e2)
}

pub(super) fn test_destination(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f3430 => {
            push(c, m, c.ecx)?;
            pool(c, m)?;
            c.eax = offset(c, c.esi);
            c.ecx = c.eax.wrapping_add(c.edx);
            low(&mut c.edx, m.u8(c.ecx.wrapping_add(0x50c))?);
            low(&mut c.eax, 0);
            test_byte(c, c.edx as u8);
            if c.edx as u8 != 0 {
                let state = word(m, c.ecx.wrapping_add(0x504))?;
                cmp16(c, state, 1);
                if state == 1 {
                    low(&mut c.eax, m.u8(c.ecx.wrapping_add(0x53a))?);
                    let count = m.u8(c.ecx.wrapping_add(0x539))?;
                    cmp8(c, c.eax as u8, count);
                    push(c, m, c.ebx)?;
                    if c.eax as i8 >= count as i8 {
                        push(c, m, 1)?;
                        c.eax = c.esi;
                        low(&mut c.ebx, 1);
                        return m.call(c, 0x1f8780, 0x1f347a);
                    }
                    c.ecx = c.esi;
                    return m.call(c, 0x1e3920, 0x1f3486);
                }
            }
            c.ecx = pop(c, m)?;
            return m.ret(c, 0);
        }
        0x1f3486 => {
            m.set_u32(c.esp.wrapping_add(4), scalar(c, 0))?;
            c.ecx = arg(c, m, 4)?;
            push(c, m, c.ecx)?;
            c.eax = c.esi;
            return m.call(c, 0x1f3230, 0x1f3498);
        }
        0x1f3498 => {
            low(&mut c.ebx, c.eax as u8);
            test_byte(c, c.ebx as u8);
            if c.ebx as u8 != 0 {
                push(c, m, 1)?;
                c.eax = c.esi;
                return m.call(c, 0x1f8780, 0x1f34a7);
            }
        }
        _ => {}
    }
    low(&mut c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

// Compare the actor's position with the override plane in z, y, x order.
pub(super) fn persistent_override_get_movement(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(ACTORS)?;
    c.ecx = offset(c, c.ecx);
    push(c, m, c.esi)?;
    c.ecx = add(c, c.ecx, m.u32(c.eax.wrapping_add(0x44))?);
    low(&mut c.eax, 0);
    logic_flags(c, 0);
    let at = c.ecx;
    let active = m.u8(at.wrapping_add(0x605))?;
    cmp8(c, active, 0);
    if active != 0 {
        load(c, 0, m.u32(at.wrapping_add(0x610))?);
        sse(c, 0x1f3567, SseOp::MulSs, 0, m.u32(at.wrapping_add(0x240))?)?;
        for (off, mul, sum) in [(4, 0x1f3577, 0x1f357f), (0, 0x1f358b, 0x1f3593)] {
            load(c, 1, m.u32(at.wrapping_add(0x608 + off))?);
            sse(
                c,
                mul,
                SseOp::MulSs,
                1,
                m.u32(at.wrapping_add(0x238 + off))?,
            )?;
            sse(c, sum, SseOp::AddSs, 0, scalar(c, 1))?;
        }
        sse(c, 0x1f3597, SseOp::SubSs, 0, m.u32(at.wrapping_add(0x614))?)?;
        let past = above(c, 0x1f359f, 0, m.u32(at.wrapping_add(0x618))?)?;
        low(&mut c.eax, 1);
        let timer = at.wrapping_add(0x61c);
        if past || word(m, timer)? == 0 || m.u8(at.wrapping_add(0x5d8))? != 0 {
            low(&mut c.eax, 0);
            logic_flags(c, 0);
            m.set_u8(at.wrapping_add(0x605), 0)?;
            set_word(m, timer, 0)?;
        } else {
            cmp8(c, 0, 0);
            for off in [0, 4, 8] {
                c.esi = m.u32(at.wrapping_add(0x608 + off))?;
                m.set_u32(c.edx.wrapping_add(off), c.esi)?;
            }
            c.edx = 0;
            logic_flags(c, 0);
            c.edx = word(m, timer)?.into();
            logic_flags(c, c.edx as i16 as u32);
            if c.edx as i16 > 0 {
                sub_flags(c, c.edx, 1, 32);
                c.edx -= 1;
                set_word(m, timer, c.edx as u16)?;
            }
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn move_animation_busy(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1f50e0 {
        actor(c, m)?;
        c.eax = m.u32(c.eax.wrapping_add(24))?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            push(c, m, c.eax)?;
            return m.call(c, 0x110ab0, 0x1f5104);
        }
    } else {
        test_byte(c, c.eax as u8);
        if c.eax as u8 != 0 {
            low(&mut c.eax, 1);
            return m.ret(c, 0);
        }
    }
    low(&mut c.eax, 0);
    logic_flags(c, 0);
    m.ret(c, 0)
}

pub(super) fn impulse_available(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1f57a0 {
        c.ecx = m.u32(ACTORS)?;
        c.eax = offset(c, c.eax);
        push(c, m, c.edi)?;
        c.edi = m.u32(c.ecx.wrapping_add(0x44))?;
        c.edx = m.u32(c.eax.wrapping_add(c.edi).wrapping_add(0x26c))?;
        c.eax = c.eax.wrapping_add(c.edi);
        low(&mut c.ecx, 0);
        cmp(c, c.edx, NONE);
        if c.edx == NONE {
            c.edx = arg(c, m, 8)?;
            c.edi = m.u32(c.eax.wrapping_add(24))?;
            push(c, m, c.ebx)?;
            push(c, m, c.edx)?;
            c.ebx = c.esp.wrapping_add(16);
            return m.call(c, 0xe7020, 0x1f57d7);
        }
        low(&mut c.eax, c.ecx as u8);
    } else {
        c.ebx = pop(c, m)?;
    }
    c.edi = pop(c, m)?;
    m.ret(c, 4)
}

fn impulse_kind(c: &mut CpuAbi) -> bool {
    cmp(c, c.ecx, 0xa000013);
    if c.ecx == 0xa000013 {
        return true;
    }
    if (c.ecx as i32) > 0xa000013 {
        cmp(c, c.ecx, 0xd00002b);
        if c.ecx == 0xd00002b {
            return true;
        }
        cmp(c, c.ecx, 0xe00002a);
        return c.ecx == 0xe00002a;
    }
    cmp(c, c.ecx, 0x9000011);
    if (c.ecx as i32) < 0x9000011 {
        return false;
    }
    cmp(c, c.ecx, 0x9000012);
    if c.ecx <= 0x9000012 {
        return true;
    }
    cmp(c, c.ecx, 0xa000010);
    c.ecx == 0xa000010
}

pub(super) fn impulse_submit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1f57f0 {
        c.eax = offset(c, c.eax);
        reserve(c, 32);
        push(c, m, c.esi)?;
        c.esi = m.u32(ACTORS)?;
        push(c, m, c.edi)?;
        c.eax = add(c, c.eax, m.u32(c.esi.wrapping_add(0x44))?);
        c.esi = c.eax;
        c.edi = m.u32(c.esi.wrapping_add(0x26c))?;
        low(&mut c.eax, 0);
        cmp(c, c.edi, NONE);
        if c.edi == NONE {
            c.eax = 0;
            logic_flags(c, c.edx);
            let action = c.esp.wrapping_add(8);
            for i in 0..8 {
                m.set_u32(action.wrapping_add(i * 4), 0)?;
            }
            m.set_u32(action, 0x19)?;
            m.set_u32(action.wrapping_add(8), c.ecx)?;
            c.eax = 1;
            if c.edx != 0 {
                c.edi = m.u32(c.edx)?;
                c.edx = m.u32(c.edx.wrapping_add(4))?;
                m.set_u32(action.wrapping_add(16), c.edi)?;
                m.set_u32(action.wrapping_add(20), c.edx)?;
                m.set_u8(action.wrapping_add(12), 1)?;
            }
            let primary = impulse_kind(c);
            if primary {
                m.set_u8(action.wrapping_add(4), 1)?;
            }
            c.eax = m.u32(c.esi.wrapping_add(24))?;
            c.edi = action;
            if !primary {
                m.set_u8(action.wrapping_add(4), 2)?;
            }
            return m.call(c, 0xe6900, if primary { 0x1f58ba } else { 0x1f58a4 });
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    release(c, 32);
    m.ret(c, 0)
}

pub(super) fn climbing_finish_distance(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1f5a60 {
        reserve(c, 56);
        load(c, 0, m.u32(0x45dd68)?);
        c.eax = c.esp.wrapping_add(4);
        for v in [c.eax, 3, 0x60000cd, 0x50000cb] {
            push(c, m, v)?;
        }
        low(&mut c.eax, 0);
        logic_flags(c, 0);
        m.set_u32(c.esp.wrapping_add(16), scalar(c, 0))?;
        return m.call(c, 0x10f9b0, 0x1f5a89);
    }
    test_byte(c, c.eax as u8);
    if c.eax as u8 != 0 {
        c.xmm[0] = [0; 16];
        sse(c, 0x1f5a90, SseOp::SubSs, 0, arg(c, m, 0x34)?)?;
    } else {
        load(c, 0, m.u32(c.esp)?);
    }
    release(c, 56);
    m.ret(c, 0)
}

pub(super) fn test_movement_type(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1f5ef0 {
        c.eax = m.u32(ACTORS)?;
        c.ecx = offset(c, c.ecx);
        push(c, m, c.esi)?;
        c.esi = m.u32(c.eax.wrapping_add(0x44))?;
        c.eax = m.u32(c.ecx.wrapping_add(c.esi).wrapping_add(24))?;
        c.ecx = c.ecx.wrapping_add(c.esi);
        low(&mut c.edx, 0);
        cmp(c, c.eax, NONE);
        c.esi = pop(c, m)?;
        if c.eax != NONE {
            c.ecx = arg(c, m, 4)?;
            push(c, m, 0x400000c)?;
            push(c, m, c.ecx)?;
            return m.call(c, 0x10f340, 0x1f5f22);
        }
        low(&mut c.eax, c.edx as u8);
    }
    m.ret(c, 4)
}

pub(super) fn test_jump(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1f8100 {
        reserve(c, 20);
        push(c, m, c.edi)?;
        c.edi = c.esp.wrapping_add(7);
        return m.call(c, 0x1f8050, 0x1f810d);
    }
    if pc == 0x1f810d {
        low(&mut c.eax, m.u8(c.esp.wrapping_add(7))?);
        test_byte(c, c.eax as u8);
        m.set_u32(c.esp.wrapping_add(8), scalar(c, 0))?;
        c.edi = pop(c, m)?;
        if c.eax as u8 != 0 {
            low(&mut c.eax, 1);
        } else {
            c.eax = arg(c, m, 4)?;
            push(c, m, c.esi)?;
            c.ecx = arg(c, m, 28)?;
            for _ in 0..9 {
                push(c, m, 0)?;
            }
            push(c, m, 0x3f800000)?;
            push(c, m, c.eax)?;
            c.eax = arg(c, m, 76)?;
            c.esi = c.esp.wrapping_add(56);
            return m.call(c, 0xfa1a0, 0x1f8152);
        }
    } else {
        c.esi = pop(c, m)?;
    }
    release(c, 20);
    m.ret(c, 8)
}

pub(super) fn path_failed(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    pool(c, m)?;
    c.eax = offset(c, c.eax);
    c.ecx = 0;
    logic_flags(c, 0);
    let state = word(m, c.eax.wrapping_add(c.edx).wrapping_add(0x504))?;
    cmp16(c, state, 3);
    c.ecx = u32::from(state == 3);
    low(&mut c.eax, c.ecx as u8);
    m.ret(c, 0)
}

pub(super) fn ignored_obstacle_register(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    pool(c, m)?;
    c.ecx = m.u32(TIME)?;
    c.eax = offset(c, c.eax);
    c.eax = add(c, c.eax, c.edx);
    c.edx = arg(c, m, 4)?;
    m.set_u32(c.eax.wrapping_add(0x300), c.edx)?;
    let rate = word(m, c.ecx.wrapping_add(2))?;
    let ticks = i32::from(rate as i16) * 5;
    low_word(&mut c.edx, ticks as u16);
    let overflow = ticks != ticks as i16 as i32;
    c.eflags = (c.eflags & !0x8d5) | if overflow { 0x801 } else { 0 };
    c.eflags_defined = (c.eflags_defined & !0x8d5) | 0x801;
    set_word(m, c.eax.wrapping_add(0x304), ticks as u16)?;
    m.ret(c, 4)
}
