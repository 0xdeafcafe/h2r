//! Retire abandoned clumps and units only after checking nearby players,
//! their visibility and occupied vehicles.
use super::clump::{next_slot, restore, save};
use super::*;

pub(super) fn cull(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x268c90 => {
            c.eax = m.u32(AI)?;
            let enabled = get8(m, c.eax, 1)?;
            low8(&mut c.ecx, enabled);
            c.esp = sub(c, c.esp, 0x50);
            if enabled != 0 {
                c.ecx = m.u32(CLUMPS)?;
                put(m, c.esp, 0x28, c.ecx)?;
                put(m, c.esp, 0x30, NONE)?;
            }
            save(c, m)?;
            c.edi = get(m, c.esp, 0x38)?;
            c.ebp = m.u32(0x4e8c24)?;
        }
        0x269030 => c.ebp = m.u32(0x4e8c24)?,
        0x268e3d => {
            put8(m, c.esp, 0x13, c.eax as u8)?;
            return visibility(c, m);
        }
        0x268edf => {
            for (i, site) in [(2, 0x268ee5), (1, 0x268ef3), (0, 0x268f01)] {
                let offset = 4 * i as u32;
                load_ss(c, i, get(m, c.esp, 0x28 + offset)?);
                sse(c, site, SubSs, i, get(m, c.edi, 0x238 + offset)?)?;
            }
            for (i, site) in [(2, 0x268f0c), (1, 0x268f13), (0, 0x268f1a)] {
                c.xmm[i + 1] = c.xmm[i];
                sse(c, site, MulSs, i + 1, lane(c, i))?;
            }
            load_ss(c, 0, m.u32(0x45e624)?);
            sse(c, 0x268f26, AddSs, 3, lane(c, 2))?;
            sse(c, 0x268f2a, AddSs, 3, lane(c, 1))?;
            if greater(c, 0x268f2e, 0, lane(c, 3))? {
                put8(m, c.esp, 0x13, 1)?;
                return visibility(c, m);
            }
            return players(c, m);
        }
        0x268e90 => {
            cmp(c, c.esi, NONE);
            if c.esi != NONE {
                return call(c, m, &[1, c.esi], 0x0b83b0, 0x268ea1);
            }
            cmp(c, c.edi, NONE);
            if c.edi != NONE {
                return call(c, m, &[c.edi], 0x28e200, 0x268f4c);
            }
            return vehicle(c, m);
        }
        0x268ea1 => return call(c, m, &[1, c.esi], 0x0b8460, 0x268ea9),
        0x268ea9 | 0x268f4c => return vehicle(c, m),
        0x268fbd => {
            c.edx = c.ebx;
            return m.call(c, 0x0d0690, 0x268fc4);
        }
        0x268fc4 | 0x268ff7 => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return call(c, m, &[c.ebp], 0x0b8540, 0x269001);
            }
            c.eax = (get(m, c.esp, 0x58)? & 0xffff) * 3;
            c.ecx = get(m, at(c.esi, c.eax * 4), 8)?;
            let kind = get8(m, c.ecx, 0xaa)?;
            low8(&mut c.eax, kind);
            test8(c, kind);
            if kind != 0 {
                c.edx = at(c.esp, 0x48);
                return m.call(c, 0x0d0690, 0x268ff7);
            }
            return more_actors(c, m);
        }
        _ => return more_actors(c, m),
    }
    scan(c, m)
}

fn scan(c: &mut CpuAbi, m: &mut Guest) -> Step {
    loop {
        c.edx = m.u32(AI)?;
        let enabled = get8(m, c.edx, 1)?;
        low8(&mut c.eax, enabled);
        put(m, c.esp, 20, 0)?;
        if enabled == 0 {
            break;
        }
        if !next_slot(
            m,
            c.edi,
            get(m, c.esp, 0x40)?,
            &mut c.eax,
            &mut c.esi,
            &mut c.edx,
            &mut c.ecx,
            &mut c.ebx,
        )? {
            c.edx = get(m, c.edi, 0x20)?;
            put(m, c.esp, 0x40, c.edx)?;
            put(m, c.esp, 0x3c, NONE)?;
            c.ecx = 0;
            break;
        }
        c.ecx = at(
            get(m, c.edi, 0x24)?.wrapping_mul(c.eax),
            get(m, c.edi, 0x44)?,
        );
        c.edx = u32::from(get16(m, c.ecx, 0)?) << 16 | c.eax;
        put(m, c.esp, 0x40, c.eax)?;
        put(m, c.esp, 0x3c, c.edx)?;
        put(m, c.esp, 20, c.ecx)?;
        if c.ecx == 0 {
            break;
        }
        let requested = get8(m, c.ecx, 0x3c)?;
        low8(&mut c.eax, requested);
        test8(c, requested);
        if requested != 0 && expired(c, m)? {
            c.eax = get(m, c.ecx, 24)?;
            put8(m, c.ecx, 0x3c, 0)?;
            put(m, c.esp, 0x24, c.eax)?;
            if find_actor(c, m)? {
                return inspect(c, m);
            }
        }
        if empty(c, m)? {
            return remove(c, m);
        }
    }
    restore(c, m)?;
    c.esp = add(c, c.esp, 0x50);
    m.ret(c, 0)
}

fn expired(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    let last = get(m, c.ecx, 0x38)?;
    if last == NONE {
        return Ok(true);
    }
    cmp(c, last, NONE);
    c.eax = m.u32(TIME)?;
    c.edx = sx(get16(m, c.eax, 2)?);
    sse(c, 0x268d66, Cvtsi2ss, 0, c.edx)?;
    sse(c, 0x268d6a, MulSs, 0, m.u32(0x45dc00)?)?;
    put(m, c.esp, 0x18, lane(c, 0))?;
    x87(
        c,
        m,
        0x00268d78,
        &[0xd9, 0x44, 0x24, 0x18],
        Some(at(c.esp, 24)),
    )?;
    x87(
        c,
        m,
        0x00268d7c,
        &[0xdb, 0x5c, 0x24, 0x1c],
        Some(at(c.esp, 28)),
    )?;

    c.edx = get(m, c.ecx, 0x38)?;
    c.ebx = get(m, c.esp, 28)?;
    c.esi = get(m, c.eax, 8)?;
    c.edx = at(c.edx, c.ebx);
    Ok((c.edx as i32) < c.esi as i32)
}

fn empty(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    let count = get16(m, c.ecx, 0x10)?;
    cmp16(c, count, 0);
    Ok(count == 0)
}
fn remove(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 0x3c)?;
    call(c, m, &[c.eax], 0x2691b0, 0x269030)
}
fn more_actors(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebp = m.u32(0x4e8c24)?;
    resume_actors(c, m)
}
fn resume_actors(c: &mut CpuAbi, m: &mut Guest) -> Step {
    if find_actor(c, m)? {
        return inspect(c, m);
    }
    if empty(c, m)? {
        return remove(c, m);
    }
    scan(c, m)
}
fn find_actor(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    loop {
        c.ecx = get(m, c.esp, 0x24)?;
        if c.ecx == NONE {
            c.ecx = get(m, c.esp, 20)?;
            c.edi = get(m, c.esp, 0x38)?;
            return Ok(false);
        }
        c.edx = m.u32(ACTORS)?;
        c.esi = get(m, c.edx, 0x44)?;
        c.edi = at(actor_offset(c.ecx), c.esi);
        c.eax = get(m, c.edi, 0x80)?;
        put(m, c.esp, 0x24, c.eax)?;
        let retire = get8(m, c.edi, 12)?;
        low8(&mut c.eax, retire);
        put(m, c.esp, 0x20, c.ecx)?;
        if retire != 0 {
            return Ok(true);
        }
    }
}
fn inspect(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let active = get8(m, c.edi, 9)?;
    low8(&mut c.eax, active);
    if active == 0 {
        return detach(c, m);
    }
    put8(m, c.esp, 0x13, 0)?;
    c.ebx = NONE;
    players(c, m)
}
fn players(c: &mut CpuAbi, m: &mut Guest) -> Step {
    while next_slot(
        m, c.ebp, c.ebx, &mut c.eax, &mut c.esi, &mut c.edx, &mut c.ecx, &mut c.ebx,
    )? {
        c.ecx = at(
            get(m, c.ebp, 0x24)?.wrapping_mul(c.eax),
            get(m, c.ebp, 0x44)?,
        );
        c.edx = get(m, c.ebp, 0x44)?;
        c.ebx = c.eax;
        if c.ecx == 0 {
            break;
        }
        c.eax = get(m, c.ecx, 0x2c)?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            c.esi = at(c.esp, 40);
            return m.call(c, 0x0b9dd0, 0x268edf);
        }
    }
    c.eax = get(m, c.edi, 0x18)?;
    cmp(c, c.eax, NONE);
    if c.eax != NONE {
        return m.call(c, 0x0bba80, 0x268e3d);
    }
    visibility(c, m)
}
fn visibility(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let visible = get8(m, c.esp, 0x13)?;
    low8(&mut c.edx, visible);
    low8(&mut c.eax, u8::from(visible == 0));
    if visible != 0 {
        c.edx = get(m, c.esp, 20)?;
        put8(m, c.edx, 0x3c, 1)?;
        return resume_actors(c, m);
    }
    c.ecx = get(m, c.esp, 32)?;
    detach(c, m)
}
fn detach(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.edi, 0x26c)?;
    c.ebp = if c.eax != NONE && c.eax != get(m, c.edi, 24)? {
        c.eax
    } else {
        NONE
    };
    c.edx = m.u32(ACTORS)?;
    c.esi = get(m, c.edx, 0x44)?;
    c.eax = add(c, actor_offset(c.ecx), c.esi);
    c.edi = get(m, c.eax, 28)?;
    c.esi = get(m, c.eax, 24)?;
    call(c, m, &[c.ecx], 0x1e2a90, 0x268e90)
}

fn vehicle(c: &mut CpuAbi, m: &mut Guest) -> Step {
    if c.ebp != NONE {
        c.eax = m.u32(OBJECTS)?;
        c.edx = get(m, c.eax, 0x38)?;
        c.ecx = c.ebp & 0xffff;
        if (c.ecx as i32) < c.edx as i32 {
            c.esi = get(m, c.eax, 0x44)?;
            c.eax = at(get(m, c.eax, 0x24)?.wrapping_mul(c.ecx), c.esi);
            let salt = get16(m, c.eax, 0)?;
            low16(&mut c.ecx, salt);
            if salt != 0 {
                c.edx = sx((c.ebp >> 16) as u16);
                c.ecx = sx(salt);
                if c.edx == c.ecx {
                    let kind = get8(m, c.eax, 3)?;
                    c.edx = 1 << (kind & 31);
                    c.ecx = logic(c, get(m, c.eax, 8)?);
                    if c.ecx != 0 {
                        c.eax = c.ebp;
                        c.ebx = at(c.esp, 0x48);
                        return m.call(c, 0x0d0620, 0x268fbd);
                    }
                }
            }
        }
    }
    more_actors(c, m)
}
