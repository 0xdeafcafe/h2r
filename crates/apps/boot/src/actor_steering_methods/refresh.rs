//! Rebuild a request for the actor's current destination. The local at
//! +0x14 selects a ground, flight or perch path until it is reused for the
//! allocated search record. The result byte stays at +0x12.
use super::*;

pub(super) const CASES: [u32; 6] = [
    0x1f_8bc0, 0x1f_8bf0, 0x1f_8c14, 0x1f_8c5c, 0x1f_8ce2, 0x1f_8d7c,
];

fn leave(c: &mut CpuAbi, m: &Guest, value: u8) -> Step {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low8(&mut c.eax, value);
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x80);
    m.ret(c, 8)
}

pub(super) fn refresh(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_8a70 => {
            c.eax = m.u32(ACTORS)?;
            c.ecx = get(m, c.eax, 0x44)?;
            c.esp = sub(c, c.esp, 0x80);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = get(m, c.esp, 0x90)?;
            c.ebx = actor_offset(c.esi);
            c.ebp = at(c.ebx, c.ecx);
            if get8(m, c.ebp, 0x267)? != 0 {
                c.eax = c.esi;
                low8(&mut c.ebx, 0);
                test8(c, 0);
                return m.call(c, PATH_CLEAR, 0x1f_8aad);
            }
            if get8(m, c.ebp, 0x480)? != 0 {
                return leave(c, m, 1);
            }
            low8(&mut c.eax, 0);
            let state = get16(m, c.ebp, 0x504)?;
            cmp16(c, state, 2);
            if state == 2 {
                c.ecx = c.esi;
                return m.call(c, 0x1e_3920, 0x1f_8ada);
            }
            begin(c, m)
        }
        0x1f_8aad => leave(c, m, c.ebx as u8),
        0x1f_8ada => {
            let args = [u128::from_le_bytes(c.xmm[0]), m.u32(0x45_dbd4)?.into()];
            c.xmm[0] = ir::interp::sse_op(&mut c.mxcsr, SseOp::MulSs, &args)
                .map_err(|_| simd_fault(pc))?
                .to_le_bytes();
            push(c, m, c.ecx)?;
            c.eax = c.esi;
            m.set_u32(c.esp, lane(c, 0))?;
            m.call(c, 0x1f_3230, 0x1f_8aef)
        }
        0x1f_8aef => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return begin(c, m);
            }
            c.eax = c.esi;
            call(c, m, &[0], 0x1f_8780, 0x1f_8afc)
        }
        0x1f_8afc | 0x1f_90bb => leave(c, m, 1),
        0x1f_8b42 => {
            let action = get16(m, c.eax, 0)?;
            if action == 5 {
                cmp16(c, action, 5);
                c.esi = get(m, c.ebp, 0x54)?;
                c.ecx = c.esi;
                return m.call(c, 0x1e_4990, 0x1f_8b52);
            }
            destination(c, m)
        }
        0x1f_8b52 => {
            c.ecx = c.esi;
            c.edi = c.eax;
            m.call(c, 0x1e_4a50, 0x1f_8b5b)
        }
        0x1f_8b5b => {
            if c.edi != 0 && m.u8(c.edi)? & 2 == 0 && c.eax != 0 && m.u8(c.eax)? & 0x20 != 0 {
                put(m, c.esp, 0x14, 1)?;
            }
            destination(c, m)
        }
        0x1f_8c20 | 0x1f_8c68 | 0x1f_8cee | 0x1f_8d00 | 0x1f_8d67 | 0x1f_8d9d | 0x1f_8da4 => {
            resolve(pc, c, m)
        }
        0x1f_8e42 => {
            let result = get8(m, c.esp, 0x12)?;
            c.edi = pop(c, m)?;
            leave(c, m, result)
        }
        0x1f_8ebd => {
            c.ebx = c.eax;
            flight_context(c, m)
        }
        0x1f_8eea => {
            c.eax = get(m, c.esp, 0x98)?;
            c.eax = if c.eax == 0 {
                logic(c, 0)
            } else {
                add(c, c.eax, 0x140d4)
            };
            c.edx = at(c.ebp, 0x50c);
            push(c, m, c.edx)?;
            c.edx = get(m, c.esp, 0x98)?;
            push(c, m, c.ebx)?;
            push(c, m, c.eax)?;
            push(c, m, c.edi)?;
            push(c, m, at(c.ebp, 0x4ec))?;
            c.ecx = at(c.esp, 0x2c);
            c.eax = at(c.ebp, 0x4ac);
            call(c, m, &[c.ecx, c.edx], 0x29_e730, 0x1f_8f27)
        }
        0x1f_8e6c | 0x1f_8f27 | 0x1f_8f6b => {
            put8(m, c.esp, 0x12, c.eax as u8)?;
            complete(c, m)
        }
        _ => ground(pc, c, m),
    }
}

fn begin(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let mode = get16(m, c.ebp, 0x4ac)?;
    test16(c, mode);
    if mode != 0 {
        cmp16(c, mode, 1)
    }
    if mode <= 1 {
        c.eax = c.esi;
        return m.call(c, PATH_CLEAR, 0x1f_90bb);
    }
    let flying = get8(m, c.ebp, 0x229)?;
    c.ecx = get(m, c.ebp, 0x18)?;
    c.edx = u32::from(flying != 0);
    test8(c, flying);
    push(c, m, c.edi)?;
    c.eax = at(c.esp, 0x12);
    put(m, c.esp, 0x14, c.edx)?;
    m.call(c, 0x0e_70b0, 0x1f_8b42)
}

fn destination(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = at(get(m, m.u32(ACTORS)?, 0x44)?, c.ebx);
    c.edi = NONE;
    put8(m, c.eax, 0x50c, 0)?;
    put(m, c.eax, 0x5ac, NONE)?;
    put16(m, c.eax, 0x5b0, 0xffff)?;
    c.eax = sx(get16(m, c.ebp, 0x4ac)?).wrapping_sub(2);
    cmp(c, c.eax, 5);
    put16(m, c.ebp, 0x504, 0)?;
    put8(m, c.ebp, 0x5d2, 0)?;
    let source = at(c.ebp, 0x4b8);
    let goal = at(c.ebp, 0x4ec);
    match c.eax {
        0 => {
            c.eax = copy_point(m, goal, source)?;
            c.edx = get(m, goal, 8)?;
            c.ecx = get(m, c.ebp, 0x4c8)?;
            put(m, c.ebp, 0x4fc, c.ecx)?;
            clear_radius(c, m)?;
            choose(c, m)
        }
        1 => {
            c.edx = goal;
            c.eax = copy_point(m, goal, source)?;
            force_flight(c, m)
        }
        2 | 4 => {
            c.ecx = m.u32(source)?;
            let resume = if c.eax == 2 { 0x1f_8c20 } else { 0x1f_8cee };
            call(c, m, &[c.ecx], FIRING_POSITION, resume)
        }
        3 => {
            c.eax = m.u32(source)?;
            call(c, m, &[c.eax], FIRING_POSITION, 0x1f_8c68)
        }
        5 => {
            c.eax = m.u32(source)?;
            c.ecx = m.u32(REFS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.ebx = add(c, (c.eax & 0xffff) * 0x3c, c.edx);
            m.call(c, 0x26_c2d0, 0x1f_8d9d)
        }
        _ => failed(c, m),
    }
}

fn force_flight(c: &mut CpuAbi, m: &mut Guest) -> Step {
    put(m, c.ebp, 0x4fc, c.edi)?;
    clear_radius(c, m)?;
    put(m, c.esp, 0x14, 1)?;
    choose(c, m)
}

fn clear_radius(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.xmm[0] = [0; 16];
    put(m, c.ebp, 0x500, 0)
}

fn resolve(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let goal = at(c.ebp, 0x4ec);
    match pc {
        0x1f_8c20 | 0x1f_8c68 | 0x1f_8cee => {
            if pc == 0x1f_8cee {
                c.esi = c.eax
            }
            logic(c, c.eax);
            if c.eax == 0 {
                return failed(c, m);
            }
            if pc == 0x1f_8cee {
                c.ecx = get(m, c.ebp, 0x54)?;
                return m.call(c, 0x1e_4a50, 0x1f_8d00);
            }
            if pc == 0x1f_8c68 {
                c.eax = copy_point(m, goal, c.eax)?;
                c.edx = get(m, goal, 8)?;
                return force_flight(c, m);
            }
            copy_point(m, goal, c.eax)?;
            c.esi = get(m, goal, 8)?;
            c.edx = get(m, c.eax, 0x14)?;
            put(m, c.ebp, 0x4fc, c.edx)?;
            clear_radius(c, m)?;
        }
        0x1f_8d00 => {
            logic(c, c.eax);
            if c.eax == 0 {
                return failed(c, m);
            }
            if m.u8(c.eax)? & 0x10 != 0 {
                c.ecx = copy_point(m, goal, c.esi)?;
                c.ebx = get(m, goal, 8)?;
                c.edx = get(m, c.esi, 0x14)?;
                put(m, c.ebp, 0x4fc, c.edx)?;
                clear_radius(c, m)?;
                if m.u8(c.eax)? & 0x20 != 0 {
                    put(m, c.esp, 0x14, 1)?;
                } else if get16(m, c.esp, 0x14)? == 0 {
                    cmp16(c, 0, 0);
                    c.eax = get(m, c.ebp, 0x4b8)?;
                    push(c, m, c.eax)?;
                    c.eax = get(m, c.esp, 0x98)?;
                    return m.call(c, 0x1f_9580, 0x1f_8d67);
                }
            }
        }
        0x1f_8d67 => {
            if c.eax as u8 != 0 {
                put(m, c.esp, 0x14, 2)?
            }
        }
        0x1f_8d9d => {
            c.ecx = c.ebx;
            return m.call(c, 0x25_d690, 0x1f_8da4);
        }
        _ => {
            if get16(m, c.esp, 0x14)? == 1 {
                c.esi = get(m, c.eax, 0x10)?;
                put(m, goal, 0, c.esi)?;
                c.esi = get(m, c.eax, 0x14)?;
                put(m, goal, 4, c.esi)?;
                c.edx = get(m, c.eax, 0x18)?;
                put(m, goal, 8, c.edx)?;
                put16(m, c.ebp, 0x4f8, c.edi as u16)?;
            } else {
                c.esi = get(m, c.eax, 0x50)?;
                copy_point(m, goal, at(c.eax, 0x48))?;
            }
            c.edx = get(m, c.eax, 0x44)?;
            c.eax = get(m, c.ebp, 0x4d0)?;
            put(m, c.ebp, 0x4fc, c.edx)?;
            put(m, c.ebp, 0x500, c.eax)?;
        }
    }
    choose(c, m)
}

fn choose(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = sx(get16(m, c.esp, 0x14)?);
    logic(c, c.ecx);
    match c.ecx {
        0 => {
            load_ss(c, 0, get(m, c.ebp, 0x500)?);
            let flags = compare(c, 0x1f_8e0f, SseOp::Ucomiss, m.u32(0x45_dbd8)?)?;
            c.eax = (c.eax & !0xff00) | ((flags | 2) << 8);
            if flags & 0x44 == 0x40 {
                let valid = u8::from(get(m, c.ebp, 0x4fc)? != c.edi);
                low8(&mut c.eax, valid);
                test8(c, valid);
                if valid == 0 {
                    return failed(c, m);
                }
            }
            c.ecx = get(m, c.esp, 0x98)?;
            logic(c, c.ecx);
            if c.ecx != 0 {
                c.eax = at(c.ebp, 0x4ec);
                load_ss(c, 0, get(m, c.ebp, 0x500)?);
                let reference = get(m, c.ebp, 0x4fc)?;
                return call(c, m, &[reference], 0x27_13c0, 0x1f_8f55);
            }
            c.esi = get(m, c.esp, 0x94)?;
            push(c, m, c.esi)?;
            c.ebx = at(c.esp, 0x44);
            put8(m, c.esp, 0x16, 0)?;
            m.call(c, 0x1f_90f0, 0x1f_8f8a)
        }
        1 => {
            c.ecx = 0;
            let mode = get16(m, c.ebp, 0x4ac)?;
            low16(&mut c.eax, mode);
            c.edi = m.u32(EMPTY_POSITION)?;
            c.ebx = NONE;
            if mode == 7 {
                c.edx = get(m, c.ebp, 0x4b8)?;
                c.eax = m.u32(REFS)?;
                c.ecx = get(m, c.eax, 0x44)?;
                c.edx = crate::callback_abi::imul(c, c.edx & 0xffff, 0x3c);
                c.ecx = get(m, at(c.edx, c.ecx), 0x20)?;
                return m.call(c, 0x0b_af80, 0x1f_8ebd);
            }
            if matches!(mode, 4..=6) {
                c.edi = get(m, c.ebp, 0x4b8)?
            }
            flight_context(c, m)
        }
        2 => {
            cmp(c, 1, 1);
            c.ecx = get(m, c.ebp, 0x4b8)?;
            c.eax = get(m, c.esp, 0x94)?;
            c.esi = at(c.ebp, 0x50c);
            call(c, m, &[c.ecx], 0x1f_9490, 0x1f_8e6c)
        }
        _ => {
            if c.ecx as i32 > 0 {
                cmp(c, c.ecx, 2)
            }
            failed(c, m)
        }
    }
}

fn flight_context(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.ebp, 0x4e4)?;
    if c.eax != NONE {
        c.ebx = c.eax
    }
    c.eax = get(m, c.ebp, 0x26c)?;
    cmp(c, c.eax, NONE);
    c.esi = at(c.esp, 0x18);
    if c.eax == NONE {
        c.eax = get(m, c.ebp, 0x18)?
    }
    m.call(c, 0x1c_aa40, 0x1f_8eea)
}

/// Reuse a supplied search, or acquire a temporary one and retain its
/// diagnostic words when it cannot produce a path.
fn ground(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_8f55 => {
            c.eax = get(m, c.esp, 0x94)?;
            c.edx = at(c.ebp, 0x50c);
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            c.eax = c.ecx;
            return m.call(c, 0x27_0930, 0x1f_8f6b);
        }
        0x1f_8f8a | 0x1f_8fd1 => {
            if pc == 0x1f_8f8a {
                c.eax = get(m, c.ebp, 0x4e4)?;
                if c.eax != c.edi {
                    put(m, c.esp, 0x4c, c.eax)?
                }
                let count = get16(m, c.ebp, 0x358)?;
                cmp16(c, count, 0);
                if count as i16 > 0 {
                    let skip = get8(m, c.ebp, 0x35e)?;
                    low8(&mut c.eax, skip);
                    test8(c, skip);
                    if skip == 0 {
                        c.ecx = get(m, c.ebp, 0x360)?;
                        load_ss(c, 0, get(m, c.ebp, 0x36c)?);
                        push(c, m, 1)?;
                        push(c, m, 0x4120_0000)?;
                        push(c, m, c.ecx)?;
                        c.ecx = at(c.ebp, 0x370);
                        c.eax = at(c.esp, 0x4c);
                        return m.call(c, 0x27_05c0, 0x1f_8fd1);
                    }
                }
            }
            push(c, m, c.esi)?;
            c.edi = at(c.esp, 0x28);
            return m.call(c, 0x1f_9240, 0x1f_8fdb);
        }
        0x1f_8fdb => return m.call(c, 0x1c_aae0, 0x1f_8fe0),
        0x1f_8fe0 => {
            push(c, m, 0)?;
            c.edx = at(c.esp, 0x44);
            c.edi = c.eax;
            c.ecx = at(c.ebp, 0x5b4);
            push(c, m, c.edx)?;
            c.ebx = at(c.esp, 0x2c);
            put(m, c.esp, 0x1c, c.edi)?;
            return m.call(c, 0x27_1300, 0x1f_8ffc);
        }
        0x1f_8ffc => {
            c.eax = get(m, c.ebp, 0x4fc)?;
            load_ss(c, 0, get(m, c.ebp, 0x500)?);
            push(c, m, c.eax)?;
            c.eax = at(c.ebp, 0x4ec);
            c.ecx = c.edi;
            return m.call(c, 0x27_13c0, 0x1f_9018);
        }
        0x1f_9018 => {
            c.eax = c.edi;
            return m.call(c, 0x27_15a0, 0x1f_901f);
        }
        0x1f_901f => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.esi = get(m, c.esp, 0x94)?;
                c.ecx = at(c.ebp, 0x50c);
                c.eax = c.edi;
                return call(c, m, &[c.ecx, c.esi], 0x27_0930, 0x1f_9039);
            }
            c.esi = at(c.edi, 0x70);
            c.ecx = 7;
            c.edi = at(c.ebp, 0x5b4);
            while c.ecx != 0 {
                let word = m.u32(c.esi)?;
                m.set_u32(c.edi, word)?;
                c.esi = at(c.esi, stride(c));
                c.edi = at(c.edi, stride(c));
                c.ecx -= 1;
            }
            c.edi = get(m, c.esp, 0x14)?;
        }
        0x1f_9039 => {
            test8(c, c.eax as u8);
            put8(m, c.esp, 0x12, c.eax as u8)?;
            if c.eax as u8 == 0 {
                let release = get8(m, c.ebp, 0x5b2)?;
                low8(&mut c.eax, release);
                test8(c, release);
                if release != 0 {
                    let mode = get16(m, c.ebp, 0x4ac)?;
                    cmp16(c, mode, 4);
                    if mode == 4 {
                        c.edx = get(m, c.ebp, 0x4b8)?;
                        push(c, m, c.edx)?;
                        low8(&mut c.ebx, 0);
                        test8(c, 0);
                        c.eax = c.esi;
                        return m.call(c, 0x26_2800, 0x1f_9065);
                    }
                }
            }
        }
        0x1f_9065 => {}
        _ => return complete(c, m),
    }
    c.edx = c.edi;
    m.call(c, 0x1c_ab80, 0x1f_9082)
}

fn failed(c: &mut CpuAbi, m: &mut Guest) -> Step {
    put8(m, c.esp, 0x12, 0)?;
    c.eax = get(m, c.esp, 0x94)?;
    m.call(c, 0x1f_8750, 0x1f_8e42)
}

fn complete(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let result = get8(m, c.esp, 0x12)?;
    low8(&mut c.eax, result);
    test8(c, result);
    put8(m, c.ebp, 0x506, 1)?;
    if result == 0 {
        c.eax = get(m, c.esp, 0x94)?;
        return m.call(c, 0x1f_8750, 0x1f_8e42);
    }
    c.edi = pop(c, m)?;
    put16(m, c.ebp, 0x504, 1)?;
    put16(m, c.ebp, 0x5e8, 0)?;
    leave(c, m, result)
}
