//! Candidate scoring after line-of-sight evaluation. A null candidate asks
//! for the score bound at context + 0x680 instead of an individual score.
use super::*;

fn finish_score(c: &mut CpuAbi, m: &Guest, candidate: u32) -> Step {
    logic(c, candidate);
    let result = if candidate == 0 {
        1
    } else {
        get8(m, candidate, 0x4c)?
    };
    low8(&mut c.eax, result);
    m.ret(c, 12)
}

fn bonus(c: &mut CpuAbi, m: &mut Guest, pc: u32, address: u32, weight: u32) -> Fault {
    load_ss(c, 0, m.u32(address)?);
    sse(c, pc, AddSs, 0, m.u32(weight)?)?;
    m.set_u32(address, lane(c, 0))
}

pub(super) fn flying(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x25fb60 {
        c.ecx = get(m, c.esp, 4)?;
        c.eax = m.u32(ACTORS)?;
        c.edx = get(m, c.eax, 0x44)?;
        c.ecx = actor_offset(c.ecx);
        push(c, m, c.esi)?;
        c.esi = get(m, c.esp, 16)?;
        push(c, m, c.edi)?;
        c.edi = get(m, c.esp, 16)?;
        c.ecx = at(c.ecx, c.edx);
        let score = get8(m, c.edi, 0x56)? != 0
            || get8(m, c.edi, 0x5a)? != 0 && (c.esi == 0 || get8(m, c.esi, 0x58)? != 0)
            || get8(m, c.edi, 0x58)? != 0 && (c.esi == 0 || get8(m, c.esi, 0x59)? != 0);
        if score {
            if c.esi == 0 {
                logic(c, 0);
                bonus(c, m, 0x25fbbb, at(c.edi, 0x680), 0x45dbf8)?
            } else {
                let valid = get8(m, c.esi, 0x4c)?;
                test8(c, valid);
                if valid != 0 {
                    c.eax = get(m, c.esi, 4)?;
                    push(c, m, c.ebx)?;
                    c.ebx = get(m, c.ecx, 0x26c)?;
                    c.edx = at(c.edi, 0x6a0);
                    push(c, m, c.edx)?;
                    c.edx = m.u32(c.esi)?;
                    push(c, m, c.eax)?;
                    push(c, m, c.edx)?;
                    c.eax = at(c.edi, 0x60c);
                    return m.call(c, 0x29e050, 0x25fbf4);
                }
            }
        }
    } else {
        test8(c, c.eax as u8);
        c.ebx = pop(c, m)?;
        if c.eax as u8 != 0 {
            bonus(c, m, 0x25fbfe, at(c.esi, 0x54), 0x45dbf8)?
        } else {
            let keep = reject(m, c.edi, c.esi)?;
            low8(&mut c.eax, keep)
        }
    }
    logic(c, c.esi);
    let result = if c.esi == 0 { 1 } else { get8(m, c.esi, 0x4c)? };
    low8(&mut c.eax, result);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 12)
}

pub(super) fn pursuit(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = get(m, c.esp, 12)?;
    logic(c, c.ecx);
    if c.ecx == 0 {
        low8(&mut c.eax, 0);
        return m.ret(c, 12);
    }
    push(c, m, c.ebp)?;
    c.ebp = get(m, c.esp, 12)?;
    let skip = get8(m, c.ebp, 0x11)?;
    low8(&mut c.eax, skip);
    test8(c, skip);
    if skip == 0 {
        push(c, m, c.ebx)?;
        c.ebx = m.u32(TIME)?;
        c.eax = get(m, c.ebx, 8)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.edi = 0;
        c.esi = NONE;
        let class = get16(m, c.ecx, 8)?;
        cmp16(c, class, 0);
        low8(&mut c.edx, 1);
        if class == 0 {
            load_ss(c, 0, m.u32(0x45dbfc)?);
            if greater(c, 0x25fc6d, 0, get(m, c.ecx, 0x18)?)? {
                c.esi = c.eax;
                c.edi = 7;
                low8(&mut c.edx, 0)
            }
        }
        let allow = get8(m, c.ebp, 0x10)? != 0;
        test8(c, c.edx as u8);
        if allow && c.edx as u8 != 0 {
            bonus(c, m, 0x25fc8b, at(c.ecx, 0x54), 0x45dbf8)?
        } else if !allow && c.edx as u8 == 0 {
            let keep = reject(m, c.ebp, c.ecx)?;
            low8(&mut c.edx, keep)
        }
        let valid = get8(m, c.ecx, 0x4c)?;
        low8(&mut c.edx, valid);
        test8(c, valid);
        if valid != 0 {
            cmp(c, c.esi, NONE);
            c.xmm[2] = [0; 16];
            load_ss(c, 0, m.u32(0x45dc00)?);
            c.xmm[1] = c.xmm[2];
            if c.esi != NONE {
                c.edx = sx(get16(m, c.ebx, 2)?);
                sse(c, 0x25fccf, Cvtsi2ss, 3, c.edx)?;
                sse(c, 0x25fcd3, MulSs, 3, lane(c, 0))?;
                put(m, c.esp, 0x1c, lane(c, 3))?;
                x87(
                    c,
                    m,
                    0x25fcdd,
                    &[0xd9, 0x44, 0x24, 0x1c],
                    Some(at(c.esp, 0x1c)),
                )?;
                x87(
                    c,
                    m,
                    0x25fce1,
                    &[0xdb, 0x5c, 0x24, 0x18],
                    Some(at(c.esp, 0x18)),
                )?;
                c.edx = at(get(m, c.esp, 0x18)?, c.esi);
                // This stamp was set to the current tick above. Only an expired
                // or wrapped interval receives the full time bonus.
                if (c.edx as i32) < (c.eax as i32) {
                    c.xmm[1] = c.xmm[0]
                }
            } else {
                c.xmm[1] = c.xmm[0]
            }
            cmp16(c, c.edi as u16, 4);
            load_ss(c, 0, get(m, c.ecx, 0x54)?);
            sse(c, 0x25fd0c, AddSs, 0, lane(c, 1))?;
            put(m, c.ecx, 0x54, lane(c, 0))?;
            c.xmm[1] = c.xmm[2];
            if c.edi < 4 {
                c.eax = c.edi;
                c.edx = sub(c, 4, c.eax);
                sse(c, 0x25fd24, Cvtsi2ss, 1, c.edx)?;
                sse(c, 0x25fd28, MulSs, 1, m.u32(0x45dbf0)?)?;
            }
            sse(c, 0x25fd30, AddSs, 0, lane(c, 1))?;
            put(m, c.ecx, 0x54, lane(c, 0))?;
        }
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        c.ebx = pop(c, m)?;
    }
    low8(&mut c.eax, get8(m, c.ecx, 0x4c)?);
    c.ebp = pop(c, m)?;
    m.ret(c, 12)
}

pub(super) fn cover(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let hide = pc == 0x25fd50;
    c.ecx = get(m, c.esp, 8)?;
    let active = get8(m, c.ecx, 0x618)?;
    test8(c, active);
    c.eax = get(m, c.esp, 12)?;
    if active != 0 {
        logic(c, c.eax);
        if c.eax == 0 {
            let (site, weight) = if hide {
                (0x25fd72, 0x45dbf8)
            } else {
                (0x25fe6e, 0x45dc00)
            };
            bonus(c, m, site, at(c.ecx, 0x680), weight)?;
        } else {
            let class = sx(get16(m, c.eax, 8)?);
            c.xmm[0] = [0; 16];
            let weight = if !hide {
                c.ecx = class;
                cmp(c, class, 4);
                match class {
                    0 => 0x45dc00,
                    1 | 4 => 0x45dc0c,
                    _ => 0,
                }
            } else {
                let protected = get8(m, c.eax, 0x58)?;
                low8(&mut c.edx, protected);
                cmp(c, class, 4);
                if protected != 0 {
                    c.ecx = class;
                    match class {
                        0 | 1 => 0x45dbfc,
                        2 => 0x45dbf8,
                        3 => 0x45dc18,
                        4 => 0x45dc14,
                        _ => 0,
                    }
                } else {
                    c.edx = class;
                    match class {
                        0 | 1 => {
                            if class == 1 {
                                c.edx = m.u32(c.eax)?
                            }
                            if class == 0 || get8(m, c.edx, 14)? & 16 == 0 {
                                let keep = reject(m, c.ecx, c.eax)?;
                                low8(&mut c.edx, keep);
                                test8(c, keep)
                            }
                            0
                        }
                        2 => 0x45dc14,
                        3 => 0x45dc10,
                        4 => 0x45dc00,
                        _ => 0,
                    }
                }
            };
            if weight != 0 {
                load_ss(c, 0, m.u32(weight)?)
            }
            load_ss(c, 1, get(m, c.eax, 0x54)?);
            sse(
                c,
                if hide { 0x25fe09 } else { 0x25fead },
                AddSs,
                1,
                lane(c, 0),
            )?;
            put(m, c.eax, 0x54, lane(c, 1))?;
        }
    }
    finish_score(c, m, c.eax)
}

pub(super) fn uncover(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = get(m, c.esp, 8)?;
    let active = get8(m, c.edx, 0x618)?;
    test8(c, active);
    c.eax = get(m, c.esp, 12)?;
    if active != 0 {
        logic(c, c.eax);
        if c.eax == 0 {
            bonus(c, m, 0x25ff02, at(c.edx, 0x680), 0x45dc08)?;
        } else {
            c.ecx = sub(c, sx(get16(m, c.eax, 8)?), 0);
            c.xmm[1] = [0; 16];
            if c.ecx == 0 {
                load_ss(c, 1, m.u32(0x45dc08)?)
            } else {
                c.ecx = dec(c, c.ecx);
                if c.ecx == 0 {
                    load_ss(c, 1, m.u32(0x45dc00)?)
                } else {
                    load_ss(c, 0, get(m, c.edx, 0x61c)?);
                    sse(c, 0x25ff2e, SubSs, 0, m.u32(0x45dc04)?)?;
                    let far = if greater(c, 0x25ff36, 1, lane(c, 0))? {
                        true
                    } else {
                        c.xmm[2] = c.xmm[0];
                        sse(c, 0x25ff3e, MulSs, 2, lane(c, 0))?;
                        load_ss(c, 0, get(m, c.eax, 0x30)?);
                        greater(c, 0x25ff47, 0, lane(c, 2))?
                    };
                    if far {
                        let keep = reject(m, c.edx, c.eax)?;
                        low8(&mut c.ecx, keep);
                        test8(c, keep)
                    }
                }
            }
            sse(c, 0x25ff6f, AddSs, 1, get(m, c.eax, 0x54)?)?;
            put(m, c.eax, 0x54, lane(c, 1))?;
        }
    }
    finish_score(c, m, c.eax)
}

pub(super) fn attack(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 8)?;
    let active = get8(m, c.eax, 0x618)?;
    test8(c, active);
    c.ecx = get(m, c.esp, 12)?;
    if active != 0 {
        logic(c, c.ecx);
        if c.ecx == 0 {
            let flag = get8(m, c.eax, 0x644)?;
            low8(&mut c.ecx, flag);
            test8(c, flag);
            load_ss(c, 0, m.u32(if flag == 0 { 0x45dbf8 } else { 0x45dbfc })?);
            load_ss(c, 1, get(m, c.eax, 0x680)?);
            sse(c, 0x25ffcc, AddSs, 1, lane(c, 0))?;
            put(m, c.eax, 0x680, lane(c, 1))?;
            low8(&mut c.eax, 1);
            return m.ret(c, 12);
        }
        let class = sx(get16(m, c.ecx, 8)?);
        c.edx = class.saturating_sub(1);
        c.xmm[0] = [0; 16];
        let flag = get8(m, c.eax, 0x644)?;
        low8(&mut c.edx, flag);
        test8(c, flag);
        match class {
            0 => load_ss(c, 0, m.u32(if flag == 0 { 0x45dbf8 } else { 0x45dbfc })?),
            1 => load_ss(c, 0, m.u32(if flag == 0 { 0x45dbf0 } else { 0x45dbf4 })?),
            _ if flag == 0 => {
                let keep = reject(m, c.eax, c.ecx)?;
                low8(&mut c.edx, keep);
                test8(c, keep)
            }
            _ => {}
        }
        load_ss(c, 1, get(m, c.ecx, 0x54)?);
        sse(c, 0x26003e, AddSs, 1, lane(c, 0))?;
        put(m, c.ecx, 0x54, lane(c, 1))?;
    }
    finish_score(c, m, c.ecx)
}
