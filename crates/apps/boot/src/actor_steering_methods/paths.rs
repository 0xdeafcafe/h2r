use super::*;

fn zero_words(c: &mut CpuAbi, m: &mut Guest, to: u32, count: u32) -> Fault {
    c.edi = to;
    c.ecx = count;
    while c.ecx != 0 {
        m.set_u32(c.edi, 0)?;
        c.edi = at(c.edi, stride(c));
        c.ecx -= 1;
    }
    Ok(())
}

/// Construct the twenty-word path input at EBX. A positive vehicle
/// clearance overrides the actor's movement property.
pub(super) fn input(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1f_90f0 {
        c.eax = m.u32(ACTORS)?;
        c.ecx = get(m, c.eax, 0x44)?;
        c.esp = sub(c, c.esp, 16);
        push(c, m, c.ebp)?;
        c.ebp = get(m, c.esp, 0x18)?;
        push(c, m, c.esi)?;
        c.esi = add(c, actor_offset(c.ebp), c.ecx);
        c.ecx = get(m, c.esi, 0x54)?;
        push(c, m, c.edi)?;
        return m.call(c, 0x1e_4a50, 0x1f_911a);
    }
    if pc == 0x1f_9205 {
        c.eax = get(m, c.esi, 0x28c)?;
        c.esi = at(c.esi, 0x27c);
        put8(m, c.ebx, 16, 1)?;
        c.ecx = at(c.ebx, 0x14);
        c.edx = copy_point(m, c.ecx, c.esi)?;
        put(m, c.ebx, 0x24, c.eax)?;
    } else {
        if pc == 0x1f_911a {
            load_ss(c, 1, get(m, c.eax, 4)?);
            let vehicle = get8(m, c.esi, 0x266)?;
            c.edx = get(m, c.esi, 0x18)?;
            if vehicle != 0 {
                c.edi = get(m, c.esi, 0x26c)?;
                c.edx = m.u32(OBJECTS)?;
                c.eax = get(m, c.edx, 0x44)?;
                c.ecx = get(m, c.eax, (c.edi & 0xffff) * 12 + 8)?;
                c.edx = m.u32(c.ecx)?;
                c.ecx = c.ebp;
                logic(c, c.edi & 0xffff);
                return call(c, m, &[c.edx], 0x1e_5450, 0x1f_9153);
            }
        } else {
            c.edx = c.edi;
            if c.eax != 0 {
                load_ss(c, 0, get(m, c.eax, 0x14)?);
                if compare(c, 0x1f_915e, SseOp::Comiss, m.u32(0x45_dbd8)?)? == 0 {
                    c.xmm[1] = c.xmm[0];
                }
            }
        }
        let alert = get16(m, c.esi, 0x86)? as i16 >= 3 && get16(m, c.esi, 0x328)? as i16 >= 3;
        load_ss(c, 0, m.u32(if alert { 0x45_dbc0 } else { 0x45_dbf0 })?);
        let mode = get8(m, c.esi, 0x3e4)?;
        put8(m, c.esp, 0x20, mode)?;
        c.eax = 0;
        zero_words(c, m, c.ebx, 20)?;
        c.ecx = get8(m, c.esp, 0x20)?.into();
        c.edi = NONE;
        put(m, c.ebx, 0, lane(c, 1))?;
        put8(m, c.ebx, 4, c.ecx as u8)?;
        put(m, c.ebx, 8, c.edx)?;
        put(m, c.ebx, 12, NONE)?;
        put(m, c.ebx, 0x4c, lane(c, 0))?;
        c.eax = get8(m, c.esi, 0x229)?.into();
        test8(c, c.eax as u8);
        if c.eax == 0 {
            c.edx = c.ebp;
            return m.call(c, UPDATE_LOCATION, 0x1f_9205);
        }
        c.eax = get(m, c.esi, 0x238)?;
        c.ecx = get(m, c.esi, 0x23c)?;
        c.edx = get(m, c.esi, 0x240)?;
        c.esi = at(c.ebx, 0x14);
        put(m, c.esi, 0, c.eax)?;
        put(m, c.esi, 4, c.ecx)?;
        put(m, c.esi, 8, c.edx)?;
        put16(m, c.esp, 0x18, 0xffff)?;
        c.edx = get(m, c.esp, 0x18)?;
        put(m, c.ebx, 0x24, NONE)?;
        put(m, c.esi, 12, c.edx)?;
        put8(m, c.ebx, 16, 1)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 16);
    m.ret(c, 4)
}

/// Build a one-step path to a perch, retaining the source and both copies
/// of the destination (path and first step).
pub(super) fn perch_jump(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_9490 => {
            c.ecx = get(m, c.esp, 4)?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.eax = m.u32(ACTORS)?;
            c.ebx = get(m, c.eax, 0x44)?;
            c.ebp = add(c, actor_offset(c.edi), c.ebx);
            return call(c, m, &[c.ecx], FIRING_POSITION, 0x1f_94b7);
        }
        0x1f_94b7 => {
            c.ebx = c.eax;
            low8(&mut c.eax, 0);
            logic(c, c.ebx);
            if c.ebx != 0 {
                c.edx = c.edi;
                return m.call(c, UPDATE_LOCATION, 0x1f_94ca);
            }
        }
        _ => {
            c.eax = 0;
            c.ebp = at(c.ebp, 0x27c);
            c.xmm[0] = [0; 16];
            zero_words(c, m, c.esi, 0x31)?;
            copy_point(m, at(c.esi, 0x1c), c.ebp)?;
            c.eax = copy_point(m, at(c.esi, 4), c.ebx)?;
            c.ecx = get(m, c.ebx, 0x14)?;
            put(m, c.esi, 0x14, c.ecx)?;
            put(m, c.esi, 0x18, 0)?;
            low8(&mut c.eax, 1);
            put8(m, c.esi, 0x2c, 1)?;
            put8(m, c.esi, 0x2d, 1)?;
            put8(m, c.esi, 0x2e, 0)?;
            put16(m, c.esi, 0x32, 0)?;
            c.ecx = logic(c, NONE);
            put16(m, c.esi, 0x38, 0xffff)?;
            copy_point(m, at(c.esi, 0x3c), c.ebx)?;
            c.edx = get(m, c.ebx, 0x14)?;
            put(m, c.esi, 0x34, c.edx)?;
            put16(m, c.esi, 0x30, 6)?;
            put(m, c.esi, 0xa0, NONE)?;
            put16(m, c.esi, 0xa4, 0xffff)?;
            put8(m, c.esi, 0, 1)?;
        }
    }
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

/// The actor reached the end of the path. Some destinations require a
/// final unit action before the approach is counted as complete.
pub(super) fn finish_path(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_8780 => {
            c.esp = sub(c, c.esp, 0x24);
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.eax = m.u32(ACTORS)?;
            c.ecx = get(m, c.eax, 0x44)?;
            c.esi = at(actor_offset(c.edi), c.ecx);
            let reached = get8(m, c.esi, 0x227)?;
            low8(&mut c.eax, reached);
            c.ebp = 0;
            put8(m, c.esi, 0x50c, 1)?;
            put16(m, c.esi, 0x504, 2)?;
            if reached == 0 {
                let mode = get16(m, c.esi, 0x4ac)?;
                low16(&mut c.eax, mode);
                if matches!(mode, 4..=6) {
                    cmp16(c, mode, mode);
                    c.ecx = get(m, c.esi, 0x4b8)?;
                    c.eax = c.edi;
                    return call(c, m, &[0, c.ecx], 0x26_2590, 0x1f_87e6);
                }
                check_goal(c, m)?;
            }
        }
        0x1f_87e6 => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.ecx = c.edi;
                return m.call(c, 0x1e_3920, 0x1f_87f1);
            }
            check_goal(c, m)?;
        }
        0x1f_87f1 => {
            c.edx = get(m, c.esi, 0x4b8)?;
            push(c, m, c.edx)?;
            put(m, c.esp, 16, lane(c, 0))?;
            return m.call(c, FIRING_POSITION, 0x1f_8803);
        }
        0x1f_8803 => {
            c.edi = at(c.esi, 0x238);
            return m.call(c, 0x21_0ac0, 0x1f_880e);
        }
        0x1f_880e => {
            x87(c, m, pc, &[0xd9, 0x44, 0x24, 0x0c], Some(at(c.esp, 12)))?;
            x87(
                c,
                m,
                0x1f_8812,
                &[0xdc, 5, 0xa8, 0xe1, 0x45, 0],
                Some(0x45_e1a8),
            )?;
            x87(c, m, 0x1f_8818, &[0xdf, 0xf1], None)?;
            x87(c, m, 0x1f_881a, &[0xdd, 0xd8], None)?;
            if c.eflags & 1 == 0 {
                put8(m, c.esi, 0x227, 1)?
            }
        }
        0x1f_88c6 => {
            logic(c, c.eax);
            if c.eax == 0 {
                return done(c, m);
            }
            let blocked = m.u8(c.eax)? & 2;
            test8(c, blocked);
            if blocked != 0 {
                return done(c, m);
            }
            c.ecx = get(m, c.esi, 0x4b8)?;
            return call(c, m, &[c.ecx], FIRING_POSITION, 0x1f_88db);
        }
        0x1f_88db => {
            let action = get8(m, c.eax, 14)? & 0x40;
            test8(c, action);
            if action == 0 {
                return done(c, m);
            }
            c.eax = get(m, c.esi, 0x4b8)?;
            c.edx = at(c.esp, 0x14);
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            c.edi = at(c.esp, 0x28);
            put(m, c.esp, 0x18, 0x2f)?;
            return m.call(c, 0x26_2af0, 0x1f_88fe);
        }
        0x1f_889b | 0x1f_88fe => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return failed(c, m);
            }
            if pc == 0x1f_88fe {
                c.edx = get(m, c.esi, 0x290)?;
                c.eax = get(m, c.esi, 0x294)?;
                c.ecx = get(m, c.esi, 0x298)?;
                put(m, c.esp, 0x20, c.edx)?;
                put(m, c.esp, 0x24, c.eax)?;
                put(m, c.esp, 0x28, c.ecx)?;
            }
            c.eax = get(m, c.esi, 0x18)?;
            c.edi = at(c.esp, 16);
            return m.call(c, 0x0e_6900, 0x1f_8928);
        }
        _ => {
            if c.eax as u8 == 0 {
                return failed(c, m);
            }
            put8(m, c.esi, 0x227, 1)?;
            return done(c, m);
        }
    }
    let final_action = get8(m, c.esp, 0x34)?;
    low8(&mut c.eax, final_action);
    if final_action == 0 {
        return done(c, m);
    }
    c.eax = get(m, c.esi, 0x18)?;
    c.ecx = m.u32(OBJECTS)?;
    c.edx = get(m, c.ecx, 0x44)?;
    c.eax = at(c.edx, (c.eax & 0xffff) * 12);
    low8(&mut c.ecx, get8(m, c.eax, 3)?);
    if c.ecx as u8 == 0 {
        c.eax = get(m, c.eax, 8)?;
        c.ebp = get8(m, c.eax, 0x3dc)?.into();
    }
    c.eax = c.ebp.wrapping_sub(2);
    if c.eax != 0 {
        return done(c, m);
    }
    c.eax = get16(m, c.esi, 0x4ac)?.into();
    if c.eax == 6 {
        cmp16(c, 6, 6);
        c.eax = get(m, c.esi, 0x4b8)?;
        c.ecx = at(c.esp, 0x24);
        push(c, m, c.ecx)?;
        c.edx = at(c.esp, 0x1c);
        push(c, m, c.edx)?;
        push(c, m, c.eax)?;
        put(m, c.esp, 0x1c, 0x2d)?;
        put16(m, c.esp, 0x20, 0)?;
        return m.call(c, 0x26_2a90, 0x1f_889b);
    }
    if c.eax == 4 {
        cmp16(c, 4, 4);
        c.ecx = get(m, c.esi, 0x54)?;
        return m.call(c, 0x1e_4990, 0x1f_88c6);
    }
    done(c, m)
}

fn check_goal(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    let mark = get8(m, c.esi, 0x4e8)?;
    low8(&mut c.eax, mark);
    if mark != 0 {
        put8(m, c.esi, 0x227, 1)?
    }
    Ok(())
}

fn failed(c: &mut CpuAbi, m: &mut Guest) -> Step {
    put8(m, c.esi, 0x50c, 0)?;
    put16(m, c.esi, 0x504, 3)?;
    done(c, m)
}

fn done(c: &mut CpuAbi, m: &Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0x24);
    m.ret(c, 4)
}
