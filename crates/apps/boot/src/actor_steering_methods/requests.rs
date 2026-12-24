use super::*;

/// The speed bounds and tolerances are reset together whenever a movement
/// request replaces the current one.
pub(super) fn clear_limits(m: &mut Guest, actor: u32) -> Fault {
    for offset in [0x4b0, 0x4b4, 0x4cc, 0x4d0] {
        put(m, actor, offset, 0)?
    }
    Ok(())
}

fn clear_flags(m: &mut Guest, actor: u32) -> Fault {
    put16(m, actor, 0x4ac, 0)?;
    for offset in [0x4ae, 0x4d4, 0x4d5, 0x4e8] {
        put8(m, actor, offset, 0)?
    }
    Ok(())
}

fn halt_return(c: &mut CpuAbi, m: &Guest, saved_edi: bool) -> Step {
    if saved_edi {
        c.edi = pop(c, m)?;
    }
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 16);
    m.ret(c, 4)
}

pub(super) fn halt(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_4280 => {
            c.ecx = m.u32(ACTORS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.esp = sub(c, c.esp, 16);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x1c)?;
            c.eax = actor_offset(c.ebp);
            push(c, m, c.esi)?;
            c.esi = at(c.eax, c.edx);
            c.ebx = 0;
            let mode = get16(m, c.esi, 0x270)?;
            cmp16(c, mode, 4);
            if mode == 4 {
                cmp8(c, get8(m, c.esi, 0x5d0)?, 0)
            }
            if mode == 4 && c.eflags & 0x40 == 0 {
                // In this movement mode, halt by targeting our current point.
                c.ecx = get(m, c.esi, 0x238)?;
                c.edx = get(m, c.esi, 0x23c)?;
                c.eax = get(m, c.esi, 0x240)?;
                put(m, c.esp, 0x14, c.eax)?;
                low8(&mut c.eax, get8(m, c.esi, 0x229)?);
                push(c, m, c.edi)?;
                c.edi = NONE;
                cmp8(c, c.eax as u8, 0);
                put(m, c.esp, 0x10, c.ecx)?;
                put(m, c.esp, 0x14, c.edx)?;
                put16(m, c.esp, 0x1c, 0xffff)?;
                put8(m, c.esp, 0x24, 1)?;
                if c.eax as u8 == 0 {
                    c.eax = c.ebp;
                    return m.call(c, PATH_CLEAR, 0x1f_42f8);
                }
                c.ecx = m.u32(EMPTY_POSITION)?;
                return call(c, m, &[c.ecx, c.ebp], RELEASE_POSITION, 0x1f_4315);
            }
            c.edx = m.u32(EMPTY_POSITION)?;
            call(c, m, &[c.edx, c.ebp], RELEASE_POSITION, 0x1f_442d)
        }
        0x1f_442d => {
            c.eax = 1;
            let mode = get16(m, c.esi, 0x4ac)?;
            cmp16(c, mode, 1);
            if mode != 1 {
                put16(m, c.esi, 0x4ac, 1)?
            }
            call(c, m, &[c.ebx, c.ebp], PATH_REFRESH, 0x1f_4449)
        }
        0x1f_4449 => halt_return(c, m, false),
        0x1f_4315 => {
            let mode = get16(m, c.esi, 0x4ac)?;
            cmp16(c, mode, 2);
            if mode == 2 {
                let position = get(m, c.esi, 0x4c8)?;
                cmp(c, position, c.edi);
                if position == c.edi {
                    c.edi = at(c.esi, 0x4b8);
                    c.eax = at(c.esp, 0x10);
                    return m.call(c, POINT_DISTANCE, 0x1f_4336);
                }
            }
            c.eax = c.ebp;
            m.call(c, PATH_CLEAR, 0x1f_4373)
        }
        0x1f_4336 => {
            if compare(c, pc, SseOp::Comiss, m.u32(MOVE_TOLERANCE)?)? == 0 {
                c.edi = logic(c, NONE);
                c.eax = c.ebp;
                return m.call(c, PATH_CLEAR, 0x1f_4373);
            }
            if get8(m, c.esi, 0x40)? != c.ebx as u8 && get8(m, c.esi, 0x506)? == c.ebx as u8 {
                cmp8(c, c.ebx as u8, c.ebx as u8);
                return call(c, m, &[c.ebx, c.ebp], PATH_REFRESH, 0x1f_435b);
            }
            low8(&mut c.eax, get8(m, c.esp, 0x24)?);
            halt_return(c, m, true)
        }
        0x1f_4373 => {
            c.xmm[0] = [0; 16];
            c.eax = get(m, c.esp, 0x10)?;
            c.ecx = get(m, c.esp, 0x14)?;
            put16(m, c.esi, 0x4ac, c.ebx as u16)?;
            put8(m, c.esi, 0x4ae, c.ebx as u8)?;
            clear_limits(m, c.esi)?;
            put8(m, c.esi, 0x4d4, c.ebx as u8)?;
            put8(m, c.esi, 0x4d5, c.ebx as u8)?;
            put(m, c.esi, 0x4e4, c.edi)?;
            put8(m, c.esi, 0x4e8, c.ebx as u8)?;
            c.edx = at(c.esi, 0x4b8);
            put(m, c.edx, 0, c.eax)?;
            c.eax = get(m, c.esp, 0x18)?;
            put(m, c.edx, 4, c.ecx)?;
            c.ecx = get(m, c.esp, 0x1c)?;
            put(m, c.edx, 8, c.eax)?;
            let flying = get8(m, c.esi, 0x229)?;
            cmp8(c, flying, c.ebx as u8);
            put16(m, c.esi, 0x4ac, 2)?;
            put8(m, c.esi, 0x4ae, 1)?;
            put(m, c.edx, 12, c.ecx)?;
            put(m, c.esi, 0x4c8, c.edi)?;
            put(m, c.esi, 0x4e4, c.edi)?;
            if flying != c.ebx as u8 {
                put16(m, c.esi, 0x656, c.ebx as u16)?
            }
            call(c, m, &[c.ebx, c.ebp], PATH_REFRESH, 0x1f_440e)
        }
        _ => {
            if pc == 0x1f_42f8 {
                low8(&mut c.eax, c.ebx as u8)
            }
            put8(m, c.esp, 0x24, c.eax as u8)?;
            halt_return(c, m, true)
        }
    }
}

pub(super) fn move_to_point(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_4460 => {
            c.eax = m.u32(ACTORS)?;
            c.ecx = get(m, c.eax, 0x44)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 8)?;
            push(c, m, c.esi)?;
            c.esi = at(actor_offset(c.ebx), c.ecx);
            let flying = get8(m, c.esi, 0x229)?;
            low8(&mut c.eax, flying);
            test8(c, flying);
            if flying == 0 {
                let position = get(m, c.esp, 16)?;
                cmp(c, position, NONE);
                if position == NONE {
                    c.eax = c.ebx;
                    return m.call(c, PATH_CLEAR, 0x1f_4497);
                }
            }
            c.ecx = m.u32(EMPTY_POSITION)?;
            return call(c, m, &[c.ecx, c.ebx], RELEASE_POSITION, 0x1f_44ab);
        }
        0x1f_4497 => {
            low8(&mut c.eax, 0);
            test8(c, 0);
        }
        0x1f_44ab => {
            let mode = get16(m, c.esi, 0x4ac)?;
            cmp16(c, mode, 2);
            if mode == 2 {
                c.edx = get(m, c.esp, 16)?;
                let position = get(m, c.esi, 0x4c8)?;
                cmp(c, position, c.edx);
                if position == c.edx {
                    push(c, m, c.edi)?;
                    c.edi = at(c.esi, 0x4b8);
                    c.eax = c.ebp;
                    return m.call(c, POINT_DISTANCE, 0x1f_44cf);
                }
            }
            c.eax = c.ebx;
            return m.call(c, PATH_CLEAR, 0x1f_4506);
        }
        0x1f_44cf => {
            let far = compare(c, pc, SseOp::Comiss, m.u32(MOVE_TOLERANCE)?)? == 0;
            c.edi = pop(c, m)?;
            if far {
                c.eax = c.ebx;
                return m.call(c, PATH_CLEAR, 0x1f_4506);
            }
            let active = get8(m, c.esi, 0x40)?;
            test8(c, active);
            if active != 0 {
                let available = get8(m, c.esi, 0x506)?;
                low8(&mut c.eax, available);
                test8(c, available);
                if available == 0 {
                    return call(c, m, &[0, c.ebx], PATH_REFRESH, 0x1f_44fa);
                }
            }
            low8(&mut c.eax, 1)
        }
        0x1f_4506 => {
            c.xmm[0] = [0; 16];
            let flag = get8(m, c.esp, 0x18)?;
            clear_limits(m, c.esi)?;
            put(m, c.esi, 0x4e4, NONE)?;
            c.eax = 0;
            clear_flags(m, c.esi)?;
            put8(m, c.esi, 0x4ae, flag)?;
            put16(m, c.esi, 0x4ac, 2)?;
            copy_point(m, at(c.esi, 0x4b8), c.ebp)?;
            c.ecx = get(m, c.esp, 0x14)?;
            c.edx = get(m, c.esp, 0x10)?;
            put(m, c.esi, 0x4e4, c.ecx)?;
            let flying = get8(m, c.esi, 0x229)?;
            low8(&mut c.ecx, flying);
            test8(c, flying);
            put(m, c.esi, 0x4c8, c.edx)?;
            if flying != 0 {
                put16(m, c.esi, 0x656, 0)?
            }
            return call(c, m, &[0, c.ebx], PATH_REFRESH, 0x1f_45b0);
        }
        _ => {}
    }
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 16)
}

pub(super) fn fly_to_point(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_45c0 => {
            c.ecx = m.u32(EMPTY_POSITION)?;
            c.eax = m.u32(ACTORS)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 8)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = get(m, c.eax, 0x44)?;
            c.esi = add(c, actor_offset(c.ebx), c.edi);
            return call(c, m, &[c.ecx, c.ebx], RELEASE_POSITION, 0x1f_45ec);
        }
        0x1f_45ec => {
            let mode = get16(m, c.esi, 0x4ac)?;
            cmp16(c, mode, 3);
            if mode == 3 {
                c.edi = at(c.esi, 0x4b8);
                c.eax = c.ebp;
                return m.call(c, POINT_DISTANCE, 0x1f_4603);
            }
            c.eax = c.ebx;
            return m.call(c, PATH_CLEAR, 0x1f_4639);
        }
        0x1f_4603 => {
            if compare(c, pc, SseOp::Comiss, m.u32(MOVE_TOLERANCE)?)? == 0 {
                c.eax = c.ebx;
                return m.call(c, PATH_CLEAR, 0x1f_4639);
            }
            let active = get8(m, c.esi, 0x40)?;
            low8(&mut c.ecx, active);
            c.eax = 0;
            cmp8(c, active, 0);
            if active != 0 {
                let available = get8(m, c.esi, 0x506)?;
                cmp8(c, available, 0);
                if available == 0 {
                    return call(c, m, &[0, c.ebx], PATH_REFRESH, 0x1f_462c);
                }
            }
            c.eax = 1;
        }
        0x1f_4639 => {
            c.xmm[0] = [0; 16];
            let flag = get8(m, c.esp, 0x18)?;
            clear_limits(m, c.esi)?;
            c.eax = 0;
            clear_flags(m, c.esi)?;
            c.edi = logic(c, NONE);
            put(m, c.esi, 0x4e4, c.edi)?;
            put16(m, c.esi, 0x4ac, 3)?;
            put8(m, c.esi, 0x4ae, flag)?;
            c.edx = copy_point(m, at(c.esi, 0x4b8), c.ebp)?;
            c.ecx = get(m, c.esp, 0x14)?;
            push(c, m, 0)?;
            push(c, m, c.ebx)?;
            put(m, c.esi, 0x4c8, c.edi)?;
            put(m, c.esi, 0x4e4, c.ecx)?;
            put16(m, c.esi, 0x656, 0)?;
            return m.call(c, PATH_REFRESH, 0x1f_46d4);
        }
        _ => {}
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 12)
}

pub(super) fn firing_position(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1f_46f0 {
        c.ecx = m.u32(ACTORS)?;
        c.edx = get(m, c.ecx, 0x44)?;
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.ebp = get(m, c.esp, 12)?;
        c.ebx = at(actor_offset(c.ebp), c.edx);
        let mode = get16(m, c.ebx, 0x4ac)?;
        low16(&mut c.edx, mode);
        let requested = get16(m, c.esp, 16)?;
        cmp16(c, mode, requested);
        low8(&mut c.eax, 1);
        let changed = if mode == requested {
            c.ecx = get(m, c.ebx, 0x4b8)?;
            let target = get(m, c.esp, 0x14)?;
            cmp(c, c.ecx, target);
            c.ecx != target
        } else {
            true
        };
        if changed {
            c.eax = c.ebp;
            return m.call(c, PATH_CLEAR, 0x1f_4763);
        }
        let active = get8(m, c.ebx, 0x40)?;
        low8(&mut c.ecx, active);
        c.edx = 0;
        cmp8(c, active, 0);
        if active != 0 {
            let available = get8(m, c.ebx, 0x506)?;
            cmp8(c, available, 0);
            if available == 0 {
                let left = get16(m, c.ebx, 0x5b4)?;
                cmp16(c, left, 0);
                if left as i16 <= 0 {
                    c.edx = get(m, c.esp, 0x18)?
                }
                return call(c, m, &[c.edx, c.ebp], PATH_REFRESH, 0x1f_4757);
            }
        }
    } else if pc == 0x1f_4763 {
        c.eax = get(m, c.esp, 0x18)?;
        c.edx = 0;
        cmp(c, c.eax, 0);
        if c.eax != 0 {
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.esi = at(c.eax, 0x70);
            c.edi = at(c.ebx, 0x5b4);
            c.ecx = 7;
            while c.ecx != 0 {
                let word = m.u32(c.esi)?;
                m.set_u32(c.edi, word)?;
                c.edi = at(c.edi, stride(c));
                c.esi = at(c.esi, stride(c));
                c.ecx -= 1;
            }
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
        }
        c.xmm[0] = [0; 16];
        let mode = get16(m, c.esp, 16)?;
        clear_flags(m, c.ebx)?;
        clear_limits(m, c.ebx)?;
        put(m, c.ebx, 0x4e4, NONE)?;
        put16(m, c.ebx, 0x4ac, mode)?;
        c.ecx = get(m, c.esp, 0x14)?;
        put8(m, c.ebx, 0x4bc, 0)?;
        put8(m, c.ebx, 0x3f1, 0)?;
        c.edx = get8(m, c.esp, 0x1c)?.into();
        push(c, m, c.eax)?;
        push(c, m, c.ebp)?;
        put(m, c.ebx, 0x4b8, c.ecx)?;
        put8(m, c.ebx, 0x4ae, c.edx as u8)?;
        return m.call(c, PATH_REFRESH, 0x1f_4800);
    }
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 20)
}

const DEFAULT: u32 = 0x0600_0086;
const SPECIAL: u32 = 0x0400_0089;
const ALTERNATE: u32 = 0x0700_002c;
pub(super) const MOVEMENT_CASES: [u32; 5] = [0x1f_6040, 0x1f_606a, 0x1f_604a, 0x1f_6065, 0x1f_5ff4];

fn answer(c: &mut CpuAbi, m: &Guest, value: u32) -> Step {
    c.eax = value;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

fn special(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let forced = get8(m, c.esi, 0x5d0)?;
    test8(c, forced);
    if forced != 0 {
        return answer(c, m, SPECIAL);
    }
    let team = get16(m, c.esi, 0x24)?;
    low16(&mut c.esi, team);
    cmp16(c, team, 1);
    if team == 1 {
        return answer(c, m, SPECIAL);
    }
    cmp16(c, team, 0xffff);
    if team == 0xffff {
        return answer(c, m, DEFAULT);
    }
    c.ecx = m.u32(0x4e_6948)?;
    c.eax = get(m, c.ecx, 8)?;
    cmp(c, c.eax, 1);
    if c.eax == 1 {
        test16(c, team);
        if (team as i16) < 0 {
            return answer(c, m, DEFAULT);
        }
        cmp16(c, team, 16);
        if team >= 16 {
            return answer(c, m, DEFAULT);
        }
        c.edx = u32::from(team) << 4;
        c.eax = add(c, m.u32(0x4f_55ec)?, 0xc4);
        inc_flags(c, c.edx);
        c.edx += 1;
        return call(c, m, &[c.eax], 0x0b_fe60, 0x1f_5fc6);
    }
    cmp(c, c.eax, 2);
    if c.eax == 2 {
        return call(c, m, &[1, c.esi], 0x15_e020, 0x1f_6061);
    }
    answer(c, m, DEFAULT)
}

pub(super) fn movement_type(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1f_5f30 {
        c.eax = m.u32(ACTORS)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.edi = get(m, c.eax, 0x44)?;
        c.esi = at(actor_offset(c.ecx), c.edi);
        c.eax = get(m, c.esi, 0x450)?;
        if c.eax != NONE {
            c.edi = c.eax;
            cmp(c, c.edi, SPECIAL);
            if c.edi != SPECIAL {
                return answer(c, m, c.edi);
            }
            return special(c, m);
        }
        c.edi = DEFAULT;
        let forced = get8(m, c.esi, 0x44c)?;
        test8(c, forced);
        if forced != 0 {
            return answer(c, m, 0x0700_0039);
        }
        if get8(m, c.esi, 0x44b)? != 0 {
            c.edi = SPECIAL;
            return special(c, m);
        }
        let alternate = get8(m, c.esi, 0x225)?;
        low8(&mut c.eax, alternate);
        if alternate != 0 {
            let current = get(m, c.esi, 0x7fc)?;
            cmp(c, current, ALTERNATE);
            if current == ALTERNATE {
                return answer(c, m, ALTERNATE);
            }
            return call(c, m, &[ALTERNATE], 0x1f_5ef0, 0x1f_601e);
        }
    } else if pc == 0x1f_601e {
        test8(c, c.eax as u8);
        if c.eax as u8 != 0 {
            return answer(c, m, ALTERNATE);
        }
    } else {
        let use_default = if pc == 0x1f_5fc6 {
            u8::from(c.eax as u8 == 0)
        } else {
            c.eax as u8
        };
        test8(c, use_default);
        return answer(c, m, if use_default != 0 { DEFAULT } else { c.edi });
    }
    let slot = sx(get16(m, c.esi, 0x84)?).wrapping_sub(1);
    cmp(c, slot, 4);
    match slot {
        0 => answer(c, m, 0x0600_0084),
        2 => answer(c, m, 0x0600_0085),
        4 => {
            c.edi = SPECIAL;
            special(c, m)
        }
        _ => answer(c, m, DEFAULT),
    }
}
