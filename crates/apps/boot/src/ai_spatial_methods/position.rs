//! Candidate ordering, flight distance and perch entry.
use super::*;

pub(super) fn compare(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 4)?;
    c.ecx = get(m, c.esp, 8)?;
    c.edx = m.u32(0x51eca0)?;
    c.ecx = at(c.ecx.wrapping_mul(CANDIDATE_STRIDE), c.edx);
    c.eax = add(c, c.eax.wrapping_mul(CANDIDATE_STRIDE), c.edx);
    for offset in [0x4c, 0x4d] {
        let a = get8(m, c.eax, offset)?;
        low8(&mut c.edx, a);
        let b = get8(m, c.ecx, offset)?;
        cmp8(c, a, b);
        if a != b {
            let after = (a == 0) == (offset == 0x4c);
            c.ecx = u32::from(after);
            c.eax = logic(c, if after { 1 } else { NONE });
            low8(&mut c.eax, c.ecx as u8);
            return m.ret(c, 12);
        }
    }
    load_ss(c, 0, get(m, c.eax, 0x54)?);
    if !greater(c, 0x26013b, 0, get(m, c.ecx, 0x54)?)? {
        load_ss(c, 0, get(m, c.ecx, 0x54)?);
        if greater(c, 0x260146, 0, get(m, c.eax, 0x54)?)? {
            low8(&mut c.eax, 1);
            return m.ret(c, 12);
        }
    }
    low8(&mut c.eax, 0);
    test8(c, 0);
    m.ret(c, 12)
}

pub(super) fn flying_distance(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x260530 {
        c.esp = sub(c, c.esp, 12);
        push(c, m, c.esi)?;
        c.esi = c.eax;
        for (i, site) in [(2, 0x26053b), (1, 0x260548), (0, 0x260555)] {
            let offset = 4 * i as u32;
            load_ss(c, i, get(m, c.esi, 12 + offset)?);
            sse(c, site, SubSs, i, get(m, c.edi, 0x620 + offset)?)?;
        }
        for (i, site) in [(2, 0x260560), (1, 0x26056d), (0, 0x26057a)] {
            c.xmm[i + 1] = c.xmm[i];
            sse(c, site, MulSs, i + 1, lane(c, i))?;
            put(m, c.esp, 4 + 4 * i as u32, lane(c, i))?;
        }
        load_ss(c, 0, m.u32(0x45e17c)?);
        sse(c, 0x26058c, AddSs, 3, lane(c, 2))?;
        sse(c, 0x260590, AddSs, 3, lane(c, 1))?;
        if greater(c, 0x260594, 0, lane(c, 3))? {
            c.eax = at(c.esp, 4);
            return m.call(c, 0x030bf0, 0x2605a2);
        }
    } else {
        put(m, c.esi, 0x28, lane(c, 0))?;
        let direction = get8(m, c.edi, 0x54)?;
        low8(&mut c.eax, direction);
        test8(c, direction);
        if direction != 0 {
            c.eax = get(m, c.esp, 4)?;
            c.ecx = get(m, c.esp, 8)?;
            c.edx = get(m, c.esp, 12)?;
            c.esi = add(c, c.esi, 0x34);
            m.set_u32(c.esi, c.eax)?;
            put(m, c.esi, 4, c.ecx)?;
            put(m, c.esi, 8, c.edx)?;
        }
    }
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 12);
    m.ret(c, 0)
}

pub(super) fn perch(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let success = match pc {
        0x262a90 => {
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x14)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = get(m, c.esp, 0x14)?;
            push(c, m, c.edi)?;
            low8(&mut c.ebx, 0);
            test8(c, 0);
            return m.call(c, DEFINITION, 0x262aa4);
        }
        0x262aa4 => {
            c.esi = logic(c, c.eax);
            if c.esi != 0 {
                c.eax = get(m, c.esp, 0x18)?;
                return m.call(c, 0x210850, 0x262ab3);
            }
            false
        }
        0x262ab3 => {
            push(c, m, c.edi)?;
            c.eax = c.ebp;
            return m.call(c, 0x29d6c0, 0x262abb);
        }
        0x262abb => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.xmm[0] = [0; 16];
                c.eax = c.ebp;
                put(m, c.ebp, 8, 0)?;
                return m.call(c, 0x030bf0, 0x262ace);
            }
            false
        }
        _ => greater(c, 0x262ace, 0, m.u32(0x45dbd8)?)?,
    };
    low8(&mut c.eax, if success { 1 } else { c.ebx as u8 });
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 12)
}

const EMPTY: u32 = 0x470fa0;
const LOAD: u32 = 0x2624d0;
const CONSIDER: u32 = 0x2623a0;
const SCRIPTED: u32 = 0x51eca4;
const SQUADS: u32 = 0x51e9d8;
const SCENARIO: u32 = 0x4e0350;

/// When the selector cannot find a replacement the current position may
/// still be usable. Resolve it and check the target distance and sight line.
pub(super) fn active(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x261280 => {
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 16)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = get(m, c.esp, 20)?;
            c.ebx = c.eax;
            c.esi = at(actor_offset(c.edi), get(m, m.u32(ACTORS)?, 0x44)?);
            c.eax = m.u32(EMPTY)?;
            c.ecx = get(m, c.esi, 0x418)?;
            cmp(c, c.ecx, c.eax);
            let current = if c.ecx != c.eax {
                let active = get8(m, c.esi, 0x3f0)?;
                test8(c, active);
                active != 0
            } else {
                false
            };
            put8(m, c.ebx, 0x15, u8::from(!current))?;
            c.edx = get(m, c.esp, 0x24)?;
            c.eax = get(m, c.esp, 0x20)?;
            c.ecx = get(m, c.esp, 0x1c)?;
            return call(c, m, &[c.edx, c.eax, c.ecx, c.ebp], 0x2605d0, 0x2612de);
        }
        0x2612de => {
            c.ecx = m.u32(EMPTY)?;
            cmp(c, c.eax, c.ecx);
            if c.eax != c.ecx {
                return active_result(c, m);
            }
            c.edx = get(m, c.esi, 0x418)?;
            cmp(c, c.edx, c.ecx);
            if c.edx == c.ecx {
                return active_result(c, m);
            }
            let active = get8(m, c.esi, 0x3f0)?;
            low8(&mut c.ecx, active);
            test8(c, active);
            if active == 0 {
                return active_result(c, m);
            }
            logic(c, c.ebp);
            c.esi = c.edx;
            put(m, c.esp, 0x18, c.esi)?;
            if c.ebp != 0 {
                return call(c, m, &[c.esi], DEFINITION, 0x26131c);
            }
        }
        0x26131c => {
            logic(c, c.eax);
            if c.eax != 0 {
                push(c, m, c.esi)?;
                c.edi = c.ebp;
                return m.call(c, LOAD, 0x26132c);
            }
        }
        0x26132c => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                let active = get8(m, c.ebx, 0x618)?;
                test8(c, active);
                if active != 0 {
                    for (i, site) in [(2, 0x26133f), (0, 0x26134c), (1, 0x261359)] {
                        let offset = 4 * i as u32;
                        load_ss(c, i, get(m, c.ebp, 12 + offset)?);
                        sse(c, site, SubSs, i, get(m, c.ebx, 0x620 + offset)?)?;
                    }
                    c.xmm[3] = c.xmm[2];
                    sse(c, 0x261364, MulSs, 3, lane(c, 2))?;
                    c.xmm[2] = c.xmm[0];
                    sse(c, 0x26136b, MulSs, 2, lane(c, 0))?;
                    c.xmm[0] = c.xmm[1];
                    sse(c, 0x261372, AddSs, 3, lane(c, 2))?;
                    sse(c, 0x261376, MulSs, 0, lane(c, 1))?;
                    sse(c, 0x26137a, AddSs, 3, lane(c, 0))?;
                    put(m, c.ebp, 0x30, lane(c, 3))?;
                } else {
                    c.xmm[0] = [0; 16];
                    put(m, c.ebp, 0x30, 0)?
                }
                c.esi = get(m, c.esp, 0x14)?;
                c.eax = c.ebp;
                c.ecx = c.ebx;
                return m.call(c, 0x260160, 0x26139a);
            }
        }
        0x26139a => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                c.edx = m.u32(EMPTY)?;
                put(m, c.esp, 0x18, c.edx)?
            }
            c.esi = get(m, c.esp, 0x18)?;
        }
        _ => unreachable!(),
    }
    c.eax = get(m, c.esp, 0x1c)?;
    c.ecx = get(m, c.esp, 0x24)?;
    m.set_u32(c.eax, NONE)?;
    m.set_u8(c.ecx, 0)?;
    c.eax = c.esi;
    active_result(c, m)
}
fn active_result(c: &mut CpuAbi, m: &Guest) -> Step {
    clump::restore(c, m)?;
    m.ret(c, 20)
}

pub(super) fn force(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x2613d0 => {
            c.esp = sub(c, c.esp, 0xf8);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.ebx = c.eax;
            c.eax = m.u32(ACTORS)?;
            c.ebp = get(m, c.eax, 0x44)?;
            c.esi = add(c, actor_offset(c.ebx), c.ebp);
            c.ebp = get(m, c.esp, 0x108)?;
            return call(c, m, &[c.ebp], DEFINITION, 0x261400);
        }
        0x261400 => {
            low8(&mut c.ecx, 0);
            logic(c, c.eax);
            put(m, c.esp, 16, c.eax)?;
            put8(m, c.esp, 14, 0)?;
            if c.eax != 0 {
                push(c, m, c.edi)?;
                c.edi = get(m, c.esp, 0x110)?;
                return call(c, m, &[c.edi, c.ebx], 0x261510, 0x261421);
            }
        }
        0x261421 => {
            c.eax = c.edi;
            return call(c, m, &[c.ebp, c.esi, c.ebx], CONSIDER, 0x26142b);
        }
        0x26142b | 0x26143d => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                if pc == 0x26142b {
                    push(c, m, c.ebp)?;
                    c.edi = at(c.esp, 0x1c);
                    return m.call(c, LOAD, 0x26143d);
                }
                c.eax = get(m, c.esp, 0x10e)?;
                if c.eax & 0x8000 != 0 {
                    c.edx = m.u32(SCRIPTED)?;
                    c.ecx = sx(c.ebp as u16);
                    c.eax = add(c, (c.eax & 0x7fff) * 0x242, c.ecx);
                    c.ecx = get(m, c.edx, 0x44)?;
                    low16(
                        &mut c.edx,
                        get16(m, at(c.ecx, c.eax.wrapping_mul(2)), 0x444)?,
                    );
                    put16(m, c.esp, 0x74, c.edx as u16)?;
                } else {
                    let flags = sx(get16(m, get(m, c.esp, 20)?, 14)?);
                    c.ecx = (flags >> 5) & 0xffffff01;
                    c.eax = (flags >> 6) ^ 0xff;
                    c.eax &= 0xffffff01;
                    test8(c, c.eax as u8);
                    put8(m, c.esp, 0x72, 1)?;
                    put8(m, c.esp, 0x70, c.ecx as u8)?;
                    put8(m, c.esp, 0x71, c.eax as u8)?;
                }
                return m.call(c, 0x1caae0, 0x2614a1);
            }
            low8(&mut c.eax, get8(m, c.esp, 0x12)?);
            c.edi = pop(c, m)?;
        }
        0x2614a1 => {
            c.esi = c.eax;
            c.edx = at(c.esp, 0x13);
            push(c, m, c.edx)?;
            push(c, m, c.esi)?;
            c.eax = at(c.esp, 0x1c);
            push(c, m, c.eax)?;
            c.eax = get(m, c.esp, 0x11c)?;
            c.ecx = at(c.esp, 0x9c);
            push(c, m, c.ecx)?;
            push(c, m, 1)?;
            c.edx = at(c.esp, 0x2c);
            return call(c, m, &[c.edx, c.eax, c.ebx], 0x260670, 0x2614cb);
        }
        0x2614cb => {
            cmp(c, c.eax, c.ebp);
            low8(
                &mut c.ebx,
                if c.eax == c.ebp {
                    1
                } else {
                    get8(m, c.esp, 0x12)?
                },
            );
            c.edx = c.esi;
            return m.call(c, 0x1cab80, 0x2614dc);
        }
        _ => {
            c.edi = pop(c, m)?;
            low8(&mut c.eax, c.ebx as u8)
        }
    }
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0xf8);
    m.ret(c, 8)
}

/// A reservation for a teammate can be displaced only if the requesting
/// actor is sufficiently closer. The two distances are x87 return values.
pub(super) fn consider(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x2623a0 => {
            c.esp = sub(c, c.esp, 12);
            push(c, m, c.edi)?;
            c.edi = logic(c, c.eax);
            low8(&mut c.eax, 1);
            if c.edi == 0 {
                return considered(c, m);
            }
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 32)?;
            push(c, m, c.esi)?;
            return call(c, m, &[c.ebp], DEFINITION, 0x2623bc);
        }
        0x2623bc => {
            c.esi = c.eax;
            if c.esi == 0
                || get8(m, c.edi, 0x56)? == 0
                    && get8(m, c.edi, 0x58)? == 0
                    && (get(m, c.esi, 20)? == NONE || get8(m, c.esi, 14)? & 0x60 == 0)
            {
                c.esi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                low8(&mut c.eax, 0);
                return considered(c, m);
            }
            let special = get8(m, c.edi, 0x57)?;
            low8(&mut c.ecx, special);
            c.eax = get8(m, c.esi, 14)?.into();
            push(c, m, c.ebx)?;
            c.eax = (c.eax >> 5) & 1;
            let valid = if special != 0 {
                test8(c, c.eax as u8);
                c.eax as u8
            } else {
                let any = get8(m, c.edi, 0x59)?;
                low8(&mut c.ecx, any);
                if any != 0 {
                    test8(c, any);
                    1
                } else {
                    let v = u8::from(c.eax == 0);
                    test8(c, v);
                    v
                }
            };
            low8(&mut c.ebx, valid);
            if valid != 0 {
                return call(c, m, &[c.ebp], 0x262a30, 0x26240e);
            }
        }
        0x26240e => {
            if c.eax != get(m, c.esp, 0x20)? && c.eax != NONE {
                c.ecx = m.u32(ACTORS)?;
                c.edx = get(m, c.ecx, 0x44)?;
                c.ebp = get(m, c.esp, 0x24)?;
                c.edi = at(actor_offset(c.eax), c.edx);
                let team = get16(m, c.edi, 0x24)?;
                low16(&mut c.edx, team);
                let other = get16(m, c.ebp, 0x24)?;
                cmp16(c, team, other);
                if team == other {
                    c.eax = at(c.esp, 16);
                    return m.call(c, 0x210850, 0x262450);
                }
                low8(&mut c.ebx, 0)
            }
        }
        0x262450 => {
            c.ecx = at(c.edi, 0x238);
            c.eax = at(c.esp, 16);
            return m.call(c, 0x03ea30, 0x26245f);
        }
        0x26245f => {
            x87(
                c,
                m,
                0x0026245f,
                &[0xd9, 0x54, 0x24, 0x28],
                Some(at(c.esp, 0x28)),
            )?;
            x87(
                c,
                m,
                0x00262463,
                &[0xd9, 0x05, 0xc0, 0xdb, 0x45, 0x00],
                Some(0x45dbc0),
            )?;
            x87(c, m, 0x00262469, &[0xdf, 0xf1], None)?;
            x87(c, m, 0x0026246b, &[0xdd, 0xd8], None)?;

            if c.eflags & 0x41 != 0 {
                c.ecx = at(c.ebp, 0x238);
                c.eax = at(c.esp, 16);
                return m.call(c, 0x03ea30, 0x26247e);
            }
            low8(&mut c.ebx, 0)
        }
        _ => {
            x87(c, m, 0x0026247e, &[0xdc, 0xc0], None)?;
            x87(
                c,
                m,
                0x00262480,
                &[0xd9, 0x44, 0x24, 0x28],
                Some(at(c.esp, 0x28)),
            )?;
            x87(c, m, 0x00262484, &[0xd9, 0xc9], None)?;
            x87(c, m, 0x00262486, &[0xdf, 0xf1], None)?;
            x87(c, m, 0x00262488, &[0xdd, 0xd8], None)?;

            if c.eflags & 0x41 == 0 {
                low8(&mut c.ebx, 0)
            }
        }
    }
    low8(&mut c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    considered(c, m)
}
fn considered(c: &mut CpuAbi, m: &Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esp = add(c, c.esp, 12);
    m.ret(c, 12)
}

fn candidate(base: u32, index: u16) -> u32 {
    at(base, sx(index).wrapping_mul(CANDIDATE_STRIDE))
}

/// Collect designer-authored squad positions before scripted positions.
pub(super) fn available(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x261d20 => {
            c.esp = sub(c, c.esp, 12);
            c.edx = get(m, c.esp, 16)?;
            c.eax = m.u32(ACTORS)?;
            push(c, m, c.ebx)?;
            c.ebx = get(m, c.esp, 32)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.eax, 0x44)?;
            push(c, m, c.esi)?;
            c.eax = 0;
            c.esi = at(actor_offset(c.edx), c.ebp);
            push(c, m, c.edi)?;
            put(m, c.esp, 16, 0)?;
            c.ecx = get(m, c.esi, 0x30)?;
            c.edi = NONE;
            cmp(c, c.ecx, c.edi);
            if c.ecx != c.edi {
                c.eax = get(m, c.esp, 0x28)?;
                push(c, m, c.ebx)?;
                push(c, m, c.eax)?;
                c.eax = at(c.esp, 24);
                push(c, m, c.eax)?;
                c.eax = get(m, c.esp, 0x30)?;
                return call(c, m, &[c.eax, c.ecx, c.edx], 0x261ec0, 0x261d6e);
            }
        }
        0x261d6e => c.eax = get(m, c.esp, 16)?,
        0x261e58 | 0x261e74 => {
            if c.eax as u8 != 0 {
                if pc == 0x261e58 {
                    let count = get16(m, c.esp, 16)?;
                    c.eax = get(m, c.esp, 0x24)?;
                    c.ecx = get(m, c.esp, 0x14)?;
                    c.edi = add(c, sx(count).wrapping_mul(CANDIDATE_STRIDE), c.eax);
                    return call(c, m, &[c.ecx], LOAD, 0x261e74);
                }
                if get16(m, c.ebx, 2)? == 1 {
                    let count = get16(m, c.esp, 16)?;
                    c.eax = sx(count).wrapping_mul(CANDIDATE_STRIDE);
                    c.edx = sx(c.ebp as u16);
                    let flags = get16(m, at(c.ebx, c.edx.wrapping_mul(2)), 0x444)?;
                    low16(&mut c.ecx, flags);
                    c.edx = get(m, c.esp, 0x24)?;
                    put16(m, at(c.eax, c.edx), 0x5c, flags)?;
                }
                c.eax = at(get(m, c.esp, 16)?, 1);
                put(m, c.esp, 16, c.eax)?;
            } else {
                c.eax = get(m, c.esp, 16)?
            }
            c.ebp = at(c.ebp, 1);
            if c.ebp as i16 >= get16(m, c.ebx, 8)? as i16 {
                return available_result(c, m);
            }
            c.edx = get(m, c.esp, 24)?;
            return scripted_candidate(c, m);
        }
        _ => unreachable!(),
    }
    c.edx = get(m, c.esi, 0x3f4)?;
    put(m, c.esp, 24, c.edx)?;
    if c.edx == c.edi {
        return available_result(c, m);
    }
    if c.ebx != 0 && get16(m, c.ebx, 0)? == 4 {
        c.ecx = get(m, c.esi, 0x30)?;
        if c.ecx != c.edi && c.eax as i16 > 0 {
            c.ebp = get(m, m.u32(SQUADS)?, 0x44)?;
            c.ecx = at((c.ecx & 0xffff) * 0x98, c.ebp);
            let order = get16(m, c.ecx, 0x2a)?;
            if order != 0xffff && get8(m, c.esi, 0x3c)? == 0 {
                c.ebp = get(m, m.u32(SCENARIO)?, 0x244)?;
                let def = at(sx(order).wrapping_mul(0x7c), c.ebp);
                let flags = get(m, def, 0x24)?;
                if (flags & 16 != 0 || flags & 32 != 0 && get16(m, def, 0x4e)? != 0xffff)
                    && get(m, c.ecx, 0x80)? != NONE
                {
                    c.edx = def;
                    return available_result(c, m);
                }
            }
        }
    }
    c.ecx = m.u32(SCRIPTED)?;
    c.edi = get(m, c.ecx, 0x44)?;
    c.ebx = at((c.edx & 0xffff) * 0x484, c.edi);
    c.ebp = 0;
    if get16(m, c.ebx, 8)? as i16 <= 0 {
        return available_result(c, m);
    }
    scripted_candidate(c, m)
}

fn scripted_candidate(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = get(m, c.esp, 0x28)?;
    c.ecx = sx(c.eax as u16);
    if c.ecx as i32 >= c.edi as i32 {
        return available_result(c, m);
    }
    c.eax = get(m, c.esp, 32)?;
    c.edx = logic(c, c.edx | 0xffff8000);
    put16(m, c.esp, 0x16, c.edx as u16)?;
    put16(m, c.esp, 0x14, c.ebp as u16)?;
    c.edx = get(m, c.esp, 0x14)?;
    push(c, m, c.edx)?;
    push(c, m, c.esi)?;
    push(c, m, c.eax)?;
    c.eax = get(m, c.esp, 0x38)?;
    m.call(c, CONSIDER, 0x261e58)
}
fn available_result(c: &mut CpuAbi, m: &Guest) -> Step {
    clump::restore(c, m)?;
    c.esp = add(c, c.esp, 12);
    m.ret(c, 16)
}

pub(super) fn area(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x262180 => {
            c.eax = m.u32(ACTORS)?;
            c.esp = sub(c, c.esp, 8);
            push(c, m, c.ebx)?;
            c.ebx = get(m, c.eax, 0x44)?;
            c.eax = get(m, c.esp, 0x14)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x24)?;
            push(c, m, c.esi)?;
            c.esi = at(actor_offset(get(m, c.esp, 0x18)?), c.ebx);
            push(c, m, c.edi)?;
            let vehicle = get(m, c.esi, 0x26c)? != NONE;
            low8(&mut c.ecx, u8::from(vehicle));
            if c.eax == NONE {
                return area_result(c, m);
            }
            c.edi = get(m, c.esp, 0x24)?;
            if c.edi == NONE {
                return area_result(c, m);
            }
            c.ebx = get(m, c.esp, 0x34)?;
            if c.ebx != 0 && get8(m, c.ebx, 0x68c)? != 0 {
                c.edx = sx(get16(m, c.ebx, 0x68e)?);
                if c.eax != c.edx {
                    return area_result(c, m);
                }
                c.edx = sx(get16(m, c.ebx, 0x690)?);
                if c.edi != c.edx {
                    return area_result(c, m);
                }
            }
            c.edx = m.u32(SCENARIO)?;
            c.eax = at((c.eax & 0xffff) * 0x38, get(m, c.edx, 0x16c)?);
            let bsp = get16(m, c.eax, 0x24)?;
            low16(&mut c.edx, bsp);
            if bsp != get16(m, 0x4686c4, 0)? {
                return area_result(c, m);
            }
            c.edx = get(m, c.eax, 0x34)?;
            c.edi = at(c.edi.wrapping_mul(0x88), c.edx);
            c.eax = get(m, c.edi, 0x20)?;
            c.edx = c.eax & 1;
            put(m, c.esp, 20, c.edi)?;
            if c.ecx as u8 != c.edx as u8 {
                return area_result(c, m);
            }
            c.eax = (c.eax >> 1) & 0xffffff01;
            if c.ebx != 0 {
                let mut check = true;
                let mut want = false;
                if !vehicle {
                    let special = get8(m, c.ebx, 0x57)?;
                    low8(&mut c.ecx, special);
                    want = special != 0;
                    if !want {
                        let any = get8(m, c.ebx, 0x59)?;
                        low8(&mut c.ecx, any);
                        check = any == 0;
                    }
                }
                if check && (c.eax as u8 != 0) != want {
                    return area_result(c, m);
                }
            }
            c.ecx = sx(get16(m, c.ebp, 0)?);
            c.edx = get(m, c.esp, 0x30)?;
            c.eax = get16(m, c.edi, 0x38)?.into();
            put(m, c.esp, 0x2c, c.eax)?;
            if c.ecx as i32 >= c.edx as i32 {
                return area_done(c, m);
            }
        }
        0x2622bd | 0x2622d8 => {
            if pc == 0x2622bd && c.eax as u8 != 0 {
                c.eax = get(m, c.esp, 0x28)?;
                c.edi = add(
                    c,
                    sx(get16(m, c.ebp, 0)?).wrapping_mul(CANDIDATE_STRIDE),
                    c.eax,
                );
                return call(c, m, &[c.ebx], LOAD, 0x2622d8);
            }
            if pc == 0x2622d8 {
                if c.eax as u8 != 0 {
                    let kind = get16(m, c.esp, 0x38)?;
                    let count = get16(m, c.ebp, 0)?;
                    let out = candidate(get(m, c.esp, 0x28)?, count);
                    match kind {
                        1 => put8(m, out, 0x5b, 1)?,
                        2 => put8(m, out, 0x5a, 1)?,
                        _ => {}
                    }
                    let flags = get8(m, m.u32(out)?, 14)?;
                    put8(m, out, 0x58, flags >> 5 & 1)?;
                    put8(m, out, 0x59, !(flags >> 6) & 1)?;
                    put16(m, c.ebp, 0, count.wrapping_add(1))?;
                }
                c.edi = get(m, c.esp, 20)?;
            }
            c.edx = get(m, c.esp, 0x2c)?;
            c.eax = sx(get16(m, c.ebp, 0)?);
            c.ecx = get(m, c.esp, 0x30)?;
            c.ebx = get(m, c.esp, 0x34)?;
            c.edx = at(c.edx, 1);
            put(m, c.esp, 0x2c, c.edx)?;
            if c.eax as i32 >= c.ecx as i32 {
                return area_done(c, m);
            }
            c.eax = c.edx
        }
        _ => return area_result(c, m),
    }
    c.ecx = sx(get16(m, c.edi, 0x3a)?);
    c.edx = at(sx(get16(m, c.edi, 0x38)?), c.ecx);
    c.ecx = sx(c.eax as u16);
    cmp(c, c.ecx, c.edx);
    if c.ecx as i32 >= c.edx as i32 {
        return area_done(c, m);
    }
    low16(&mut c.edx, get16(m, c.esp, 0x20)?);
    put16(m, c.esp, 0x10, c.eax as u16)?;
    c.eax = get(m, c.esp, 0x1c)?;
    put16(m, c.esp, 0x12, c.edx as u16)?;
    c.ebx = get(m, c.esp, 16)?;
    push(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    push(c, m, c.eax)?;
    c.eax = get(m, c.esp, 0x40)?;
    m.call(c, CONSIDER, 0x2622bd)
}

fn area_done(c: &mut CpuAbi, m: &mut Guest) -> Step {
    if c.ebx != 0 {
        let flying = get8(m, c.ebx, 0x56)?;
        low8(&mut c.eax, flying);
        test8(c, flying);
        if flying != 0 {
            c.eax = get(m, c.esp, 0x24)?;
            c.edx = get(m, c.esp, 0x20)?;
            c.esi = at(c.ebx, 0x6a0);
            return m.call(c, 0x29db90, 0x262384);
        }
    }
    area_result(c, m)
}
fn area_result(c: &mut CpuAbi, m: &Guest) -> Step {
    low16(&mut c.eax, get16(m, c.ebp, 0)?);
    clump::restore(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 32)
}

const AREA: u32 = 0x262180;
/// Enumerate explicitly assigned areas, a referenced squad's order, or
/// the scenario default zone if the squad has no active order.
pub(super) fn squad(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x261faf => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            put8(m, c.esp, 7, c.eax as u8)?;
            c.ebx = pop(c, m)?;
            c.esp = add(c, c.esp, 16);
            return m.ret(c, 24);
        }
        0x261f3d => {
            let n = get8(m, c.edi, 0x30)? as i8 as u16;
            low16(&mut c.edx, n);
            c.esi = at(c.esi, 1);
            cmp16(c, c.esi as u16, n);
            if (c.esi as i16) < n as i16 {
                return squad_assignment(c, m);
            }
            return squad_result(c, m);
        }
        0x2620dc => return order_areas(c, m, true),
        0x26215e => {
            c.ecx = get(m, c.esi, 0x30)?;
            c.edi = at(c.edi, 1);
            c.eax = sx(c.edi as u16);
            cmp(c, c.eax, c.ecx);
            if (c.eax as i32) < c.ecx as i32 {
                return default_area(c, m);
            }
            return squad_result(c, m);
        }
        _ => {}
    }
    c.esp = sub(c, c.esp, 16);
    c.eax = get(m, c.esp, 24)?;
    c.ecx = m.u32(SQUADS)?;
    c.edx = get(m, c.ecx, 0x44)?;
    clump::save(c, m)?;
    c.eax &= 0xffff;
    c.edi = at(c.eax * 0x98, c.edx);
    c.ecx = get(m, c.edi, 0x80)?;
    put8(m, c.esp, 0x13, 0)?;
    if c.ecx != NONE {
        let n = get8(m, c.edi, 0x30)?;
        low8(&mut c.eax, n);
        if n as i8 >= 0 {
            c.esi = 0;
            test8(c, n);
            put8(m, c.esp, 0x13, 1)?;
            if n != 0 {
                c.ebx = get(m, c.esp, 0x38)?;
                c.ebp = get(m, c.esp, 0x34)?;
                return squad_assignment(c, m);
            }
        }
        return squad_result(c, m);
    }
    let index = get16(m, c.edi, 0x2a)?;
    low16(&mut c.ecx, index);
    if index == 0xffff {
        c.edx = m.u32(SCENARIO)?;
        c.eax *= 0x74;
        c.ecx = get(m, c.edx, 0x164)?;
        let zone = get16(m, at(c.eax, c.ecx), 0x38)?;
        low16(&mut c.ecx, zone);
        if zone != 0xffff {
            c.edi = get(m, c.edx, 0x16c)?;
            c.esi = at(u32::from(zone) * 0x38, c.edi);
            c.eax = get(m, c.esi, 0x30)?;
            c.edi = 0;
            if c.eax as i32 > 0 {
                c.ebx = get(m, c.esp, 0x38)?;
                c.eax = logic(c, 0);
                c.ebp = sx(zone);
                return default_area(c, m);
            }
        }
        return squad_result(c, m);
    }
    c.eax = m.u32(SCENARIO)?;
    c.ecx = get(m, c.eax, 0x244)?;
    c.ebp = at(sx(index).wrapping_mul(0x7c), c.ecx);
    let flags = get8(m, c.ebp, 0x24)?;
    put(m, c.esp, 0x18, c.ebp)?;
    if flags & 32 != 0 {
        let parent = get16(m, c.ebp, 0x4e)?;
        cmp16(c, parent, 0xffff);
        if parent != 0xffff {
            c.ecx = get(m, c.esp, 0x38)?;
            c.edx = get(m, c.esp, 0x34)?;
            push(c, m, c.ecx)?;
            c.ecx = get(m, c.esp, 0x34)?;
            push(c, m, c.edx)?;
            c.edx = get(m, c.esp, 0x34)?;
            push(c, m, c.ecx)?;
            c.ecx = get(m, c.esp, 0x30)?;
            c.eax = sx(parent);
            return call(c, m, &[c.edx, c.eax, c.ecx], 0x261ec0, 0x261faf);
        }
    }
    let actor = at(
        actor_offset(get(m, c.esp, 0x24)?),
        get(m, m.u32(ACTORS)?, 0x44)?,
    );
    c.esi = at(
        c.ebp,
        if get8(m, c.edi, 0x60)? != 0 {
            0x5c
        } else {
            0x54
        },
    );
    put(m, c.esp, 0x28, c.esi)?;
    put8(m, c.esp, 0x13, 1)?;
    c.edx = if get8(m, actor, 0x3f2)? != 0 { 6 } else { 4 };
    c.ecx = get(m, c.esp, 0x38)?;
    if c.ecx == 0 || get8(m, c.ecx, 0x69c)? == 0 {
        c.edx |= 1
    } else {
        let mut alternate = false;
        let count = m.u32(c.esi)? as i32;
        let entries = get(m, c.esi, 4)?;
        for i in 0..count {
            if get16(m, entries, i as u32 * 8)? == 2 {
                alternate = true;
                break;
            }
        }
        if !alternate {
            c.edx |= 1
        }
    }
    if c.ecx != 0 {
        put16(m, c.ecx, 0x69e, c.edx as u16)?
    }
    c.eax = 0;
    c.ecx = get(m, c.esp, 0x28)?;
    put(m, c.esp, 0x14, 0)?;
    if m.u32(c.ecx)? as i32 <= 0 {
        return squad_result(c, m);
    }
    c.esi = get(m, c.esp, 0x34)?;
    c.ebx = get(m, c.esp, 0x30)?;
    put(m, c.esp, 0x1c, c.edx)?;
    order_areas(c, m, false)
}

fn order_areas(c: &mut CpuAbi, m: &mut Guest, mut advance: bool) -> Step {
    loop {
        if advance {
            c.eax = get(m, c.esp, 20)?;
            c.edx = get(m, c.esp, 0x28)?;
            c.ecx = m.u32(c.edx)?;
            c.eax = at(c.eax, 1);
            put(m, c.esp, 20, c.eax)?;
            c.eax = sx(c.eax as u16);
            if c.eax as i32 >= c.ecx as i32 {
                return squad_result(c, m);
            }
            c.ebp = get(m, c.esp, 24)?
        }
        let table = if get8(m, c.edi, 0x60)? == 0 {
            0x58
        } else {
            0x60
        };
        c.eax = at(get(m, c.ebp, table)?, c.eax.wrapping_mul(8));
        c.edx = get16(m, c.eax, 0)?.into();
        c.ebp = 1 << (c.edx & 31);
        c.ecx = get(m, c.esp, 0x1c)?;
        logic(c, c.ecx & c.ebp);
        if c.ecx & c.ebp != 0 {
            c.ecx = get(m, c.esp, 0x2c)?;
            push(c, m, c.edx)?;
            c.edx = get(m, c.esp, 0x3c)?;
            push(c, m, c.edx)?;
            c.edx = sx(get16(m, c.eax, 6)?);
            c.eax = sx(get16(m, c.eax, 4)?);
            push(c, m, c.esi)?;
            push(c, m, c.ebx)?;
            push(c, m, c.ecx)?;
            c.ecx = get(m, c.esp, 0x38)?;
            return call(c, m, &[c.edx, c.eax, c.ecx], AREA, 0x2620dc);
        }
        advance = true
    }
}

fn squad_assignment(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = get(m, c.esp, 0x30)?;
    c.ecx = get(m, c.esp, 0x2c)?;
    push(c, m, 0)?;
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    push(c, m, c.edx)?;
    let assignment = at(c.edi, sx(c.esi as u16).wrapping_mul(4));
    c.edx = sx(get16(m, assignment, 0x34)?);
    c.eax = sx(get16(m, assignment, 0x32)?);
    push(c, m, c.ecx)?;
    c.ecx = get(m, c.esp, 0x38)?;
    call(c, m, &[c.edx, c.eax, c.ecx], AREA, 0x261f3d)
}
fn default_area(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = get(m, c.esp, 0x34)?;
    c.ecx = get(m, c.esp, 0x30)?;
    push(c, m, 0)?;
    push(c, m, c.ebx)?;
    push(c, m, c.edx)?;
    c.edx = get(m, c.esp, 0x38)?;
    push(c, m, c.ecx)?;
    push(c, m, c.edx)?;
    push(c, m, c.eax)?;
    c.eax = get(m, c.esp, 0x3c)?;
    call(c, m, &[c.ebp, c.eax], AREA, 0x26215e)
}
fn squad_result(c: &mut CpuAbi, m: &Guest) -> Step {
    low8(&mut c.eax, get8(m, c.esp, 0x13)?);
    clump::restore(c, m)?;
    c.esp = add(c, c.esp, 16);
    m.ret(c, 24)
}
