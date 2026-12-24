//! Merge clump memories by object, preserving swarm membership and the
//! original prop order even when allocation recycles a source record.
use super::clump::{clump_offset, next_slot, prop_offset, restore, save};
use super::*;

const GENERATION: u32 = 0x4de2fc;
const SEEN: u32 = 0x4de300;
const SWARMS: u32 = 0x5044c8;
fn swarm_member(m: &Guest, object: u32) -> Result<Option<u32>, GuestFault> {
    if get(m, object, 0x134)? != 0 {
        return Ok(None);
    }
    let member = at(object, sx(get16(m, object, 0x13a)?));
    Ok((member != 0).then_some(member))
}

pub(super) fn swarm_head(m: &Guest, swarm: u32) -> Result<u32, GuestFault> {
    let records = get(m, m.u32(SWARMS)?, 0x44)?;
    get(m, at(records, (swarm & 0xffff) * 0x34), 0x18)
}
pub(super) fn next_member(m: &Guest, records: u32, handle: u32) -> Result<u32, GuestFault> {
    let object = get(m, at(records, (handle & 0xffff) * 12), 8)?;
    if let Some(member) = swarm_member(m, object)? {
        get(m, member, 12)
    } else {
        Ok(NONE)
    }
}
pub(super) fn mark(m: &mut Guest, handle: u32, generation: &mut u32) -> Fault {
    let slot = SEEN + 4 * (handle & 0xffff);
    if m.u32(slot)? != *generation {
        m.set_u32(slot, *generation)?;
        *generation = m.u32(GENERATION)?
    }
    Ok(())
}

fn remember(m: &mut Guest, objects: u32, handle: u32, generation: &mut u32) -> Fault {
    if handle == NONE {
        return Ok(());
    }
    let index = handle & 0xffff;
    if index as i32 >= get(m, objects, 0x38)? as i32 {
        return Ok(());
    }
    let headers = get(m, objects, 0x44)?;
    let header = at(headers, index.wrapping_mul(get(m, objects, 0x24)?));
    let salt = get16(m, header, 0)?;
    if salt == 0 || salt != (handle >> 16) as u16 {
        return Ok(());
    }
    let object = get(m, header, 8)?;
    if object == 0 {
        return Ok(());
    }
    if get8(m, object, 0xaa)? == 12 {
        if let Some(member) = swarm_member(m, object)? {
            let swarm = get(m, member, 8)?;
            if swarm != NONE {
                let mut id = swarm_head(m, swarm)?;
                while id != NONE {
                    let next = next_member(m, headers, id)?;
                    mark(m, id, generation)?;
                    id = next
                }
                return Ok(());
            }
        }
    }
    mark(m, handle, generation)
}

pub(super) fn absorb(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x269580 => {
            c.esp = sub(c, c.esp, 0xd8);
            c.edx = m.u32(CLUMPS)?;
            push(c, m, c.ebx)?;
            c.ebx = m.u32(GENERATION)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = get(m, c.edx, 0x44)?;
            c.eax = clump_offset(c.eax);
            c.ecx = clump_offset(c.ecx);
            put(m, c.esp, 24, c.esi)?;
            c.esi = at(c.esi, c.eax);
            c.ebx = at(c.ebx, 1);
            m.set_u32(GENERATION, c.ebx)?;
            m.set_u8(GENERATION - 4, 1)?;
            put(m, c.esp, 20, c.ecx)?;
            c.ecx = get(m, c.edx, 0x44)?;
            c.ebp = get(m, at(c.ecx, c.eax), 20)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(OBJECTS)?;
            put(m, c.esp, 16, c.esi)?;
            while c.ebp != NONE {
                let item = at(get(m, m.u32(PROPS)?, 0x44)?, prop_offset(c.ebp));
                c.ebp = get(m, item, 20)?;
                remember(m, c.edi, get(m, item, 8)?, &mut c.ebx)?;
            }
            c.eax = m.u32(CLUMPS)?;
            c.ecx = get(m, c.eax, 0x44)?;
            c.eax = get(m, c.esp, 24)?;
            c.ecx = get(m, at(c.ecx, c.eax), 20)?;
            c.edx = 0;
            while c.ecx != NONE {
                c.esi = m.u32(PROPS)?;
                c.edi = get(m, c.esi, 0x44)?;
                c.eax = at(prop_offset(c.ecx), c.edi);
                c.esi = c.ecx;
                c.ecx = get(m, c.eax, 20)?;
                c.eax = sx(c.edx as u16);
                put(m, at(c.esp, c.eax.wrapping_mul(4)), 0x20, c.esi)?;
                c.edx = at(c.edx, 1)
            }
            if c.edx as i16 <= 0 {
                return merge_state(c, m);
            }
            c.ecx = c.edx & 0xffff;
            c.ebp = at(c.esp, 32);
            put(m, c.esp, 20, c.ecx)?;
        }
        0x2697b6 => {
            if c.eax != 0 {
                c.edi &= 0xffff;
                let slot = SEEN + c.edi * 4;
                let last = m.u32(slot)?;
                cmp(c, last, c.ebx);
                if last != c.ebx {
                    m.set_u32(slot, c.ebx)?;
                    c.ebx = get(m, c.esp, 16)?;
                    c.eax = c.esi;
                    return m.call(c, 0x26a860, 0x2697db);
                }
            }
        }
        0x2697db | 0x2697e8 => {
            if pc == 0x2697db {
                cmp(c, c.eax, NONE);
                if c.eax != NONE {
                    push(c, m, c.eax)?;
                    c.eax = c.ebx;
                    return m.call(c, 0x26a960, 0x2697e8);
                }
            }
            c.ebx = m.u32(GENERATION)?
        }
        _ => unreachable!(),
    }
    let mut advance = pc != 0x269580;
    loop {
        if advance {
            c.eax = get(m, c.esp, 20)?.wrapping_sub(1);
            c.ebp = at(c.ebp, 4);
            put(m, c.esp, 20, c.eax)?;
            if c.eax == 0 {
                return merge_state(c, m);
            }
        }
        advance = true;
        c.ecx = m.u32(c.ebp)?;
        if c.ecx == NONE {
            continue;
        }
        c.edx = m.u32(PROPS)?;
        c.esi = get(m, c.edx, 0x38)?;
        c.eax = c.ecx & 0xffff;
        if c.eax as i32 >= c.esi as i32 {
            continue;
        }
        c.esi = get(m, c.edx, 0x24)?.wrapping_mul(c.eax);
        c.edi = get(m, c.edx, 0x44)?;
        c.esi = at(c.esi, c.edi);
        let salt = get16(m, c.esi, 0)?;
        if salt == 0 {
            continue;
        }
        c.edx = sx(salt);
        c.ecx = sx((c.ecx >> 16) as u16);
        cmp(c, c.edx, c.ecx);
        if c.edx != c.ecx {
            continue;
        }
        c.edi = get(m, c.esi, 8)?;
        push(c, m, NONE)?;
        c.eax = c.edi;
        return m.call(c, 0x0badc0, 0x2697b6);
    }
}

fn merge_state(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = get(m, c.esp, 24)?;
    c.edx = get(m, c.esp, 28)?;
    c.ecx = get(m, c.esp, 16)?;
    m.set_u8(GENERATION - 4, 0)?;
    let src = at(c.esi, c.edx);
    load_ss(c, 0, get(m, src, 0x2c)?);
    if greater(c, 0x269819, 0, get(m, c.ecx, 0x2c)?)? {
        c.eax = get(m, src, 0x2c)?;
        put(m, c.ecx, 0x2c, c.eax)?;
    }
    let flags = get8(m, src, 0x30)? | get8(m, c.ecx, 0x30)?;
    c.edi = get(m, c.ecx, 0x34)?;
    put8(m, c.ecx, 0x30, flags)?;
    c.eax = get(m, src, 0x34)?;
    if c.eax as i32 > c.edi as i32 {
        put(m, c.ecx, 0x34, c.eax)?
    }
    let state = get16(m, src, 0x26)?;
    low16(&mut c.eax, state);
    if state as i16 > get16(m, c.ecx, 0x26)? as i16 {
        put16(m, c.ecx, 0x26, state)?;
        c.edx = get(m, src, 0x28)?;
        put(m, c.ecx, 0x28, c.edx)?;
    }
    restore(c, m)?;
    c.esp = add(c, c.esp, 0xd8);
    m.ret(c, 0)
}

pub(super) fn deleted(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x26ae30 {
        c.esp = sub(c, c.esp, 0x24);
        c.eax = m.u32(OBJECTS)?;
        c.edx = get(m, c.eax, 0x44)?;
        save(c, m)?;
        c.edi = get(m, c.esp, 0x38)?;
        c.eax = c.edi & 0xffff;
        c.ecx = c.eax * 3;
        c.esi = get(m, at(c.edx, c.ecx * 4), 8)?;
        let kind = get8(m, c.esi, 0xaa)?;
        low16(&mut c.ecx, kind as i8 as u16);
        c.ebx = NONE;
        put8(m, c.esp, 0x12, 0)?;
        put8(m, c.esp, 0x13, 0)?;
        put(m, c.esp, 24, NONE)?;
        put(m, c.esp, 28, c.esi)?;
        if kind == 12 {
            if let Some(member) = swarm_member(m, c.esi)? {
                let swarm = get(m, member, 8)?;
                put8(m, c.esp, 0x12, 1)?;
                if swarm != NONE {
                    c.ecx = swarm_head(m, swarm)?;
                    while c.ecx != NONE {
                        c.esi = c.ecx;
                        c.ecx = next_member(m, c.edx, c.esi)?;
                        if c.esi != c.edi {
                            put(m, c.esp, 24, c.esi)?;
                            break;
                        }
                    }
                }
            }
        } else {
            c.edx = 1 << (kind & 31);
            if c.edx & 3 != 0 {
                put8(m, c.esp, 0x13, 1)?
            }
        }
        c.eax = m.u32(AI)?;
        let enabled = get8(m, c.eax, 1)?;
        low8(&mut c.ecx, enabled);
        if enabled != 0 {
            c.ecx = m.u32(CLUMPS)?;
            put(m, c.esp, 0x24, c.ecx)?;
            put(m, c.esp, 0x2c, c.ebx)?;
        }
    }
    c.edi = m.u32(PROPS)?;
    c.ebp = m.u32(REFS)?;
    let mut more = pc == 0x26b00b && get8(m, c.esp, 0x13)? != 0;
    loop {
        if !more {
            c.edx = m.u32(AI)?;
            let enabled = get8(m, c.edx, 1)?;
            low8(&mut c.eax, enabled);
            put(m, c.esp, 20, 0)?;
            if enabled == 0 {
                break;
            }
            let pool = get(m, c.esp, 0x24)?;
            if !next_slot(
                m,
                pool,
                get(m, c.esp, 0x2c)?,
                &mut c.eax,
                &mut c.esi,
                &mut c.edx,
                &mut c.ecx,
                &mut c.ebx,
            )? {
                c.edx = pool;
                c.eax = get(m, pool, 32)?;
                put(m, c.esp, 0x2c, c.eax)?;
                c.ecx = NONE;
                break;
            }
            c.esi = get(m, pool, 0x44)?;
            c.edx = at(get(m, pool, 0x24)?.wrapping_mul(c.eax), c.esi);
            c.ecx = u32::from(get16(m, c.edx, 0)?) << 16 | c.eax;
            put(m, c.esp, 0x2c, c.eax)?;
            put(m, c.esp, 20, c.edx)?;
            if c.edx == 0 {
                break;
            }
            c.edx = m.u32(CLUMPS)?;
            c.eax = get(m, c.edx, 0x44)?;
            c.ecx = clump_offset(c.ecx);
            low8(&mut c.ebx, 0);
            c.esi = get(m, at(c.ecx, c.eax), 20)?;
        }
        more = false;
        if c.esi == NONE {
            continue;
        }
        c.ecx = get(m, c.edi, 0x44)?;
        c.edx = get(m, c.esp, 0x38)?;
        c.eax = at(prop_offset(c.esi), c.ecx);
        c.ecx = c.esi;
        c.esi = get(m, c.eax, 20)?;
        if get(m, c.eax, 8)? == c.edx {
            c.edx = get(m, c.esp, 24)?;
            cmp(c, c.edx, NONE);
            low8(&mut c.ebx, 1);
            if c.edx == NONE {
                push(c, m, c.ecx)?;
                c.ecx = get(m, c.esp, 24)?;
                return call(c, m, &[c.ecx], 0x26aaf0, 0x26b00b);
            }
            put(m, c.eax, 8, c.edx)?;
        } else if get(m, c.eax, 0x94)? == c.edx {
            put(m, c.eax, 0x94, NONE)?;
            put8(m, c.eax, 0xbe, 0)?;
            put8(m, c.eax, 0xbd, 0)?;
        }
        let swarm = get8(m, c.esp, 0x12)?;
        low8(&mut c.edx, swarm);
        if swarm != 0 {
            let tracked = get8(m, c.eax, 0x22)?;
            low8(&mut c.edx, tracked);
            if tracked != 0 {
                c.edx = get(m, c.edi, 0x44)?;
                c.ecx = get(m, at(c.edx, prop_offset(c.ecx)), 24)?;
                while c.ecx != NONE {
                    c.edx = get(m, c.esp, 0x38)?;
                    c.eax = at(get(m, c.ebp, 0x44)?, (c.ecx & 0xffff) * 0x3c);
                    c.ecx = get(m, c.eax, 0x34)?;
                    if get(m, c.eax, 0x20)? == c.edx {
                        c.edx = get(m, c.esp, 24)?;
                        put(m, c.eax, 0x20, c.edx)?;
                        low8(&mut c.ebx, 1)
                    }
                }
            }
        }
        more = c.ebx as u8 == 0 || get8(m, c.esp, 0x13)? != 0;
    }
    c.eax = get(m, c.esp, 28)?;
    if get8(m, c.eax, 0xaa)? == 1 {
        c.edi = m.u32(0x502414)?;
        c.ebx = get(m, c.esp, 0x38)?;
        c.eax = NONE;
        while next_slot(
            m, c.edi, c.eax, &mut c.eax, &mut c.esi, &mut c.edx, &mut c.ecx, &mut c.ebp,
        )? {
            c.edx = get(m, c.edi, 0x44)?;
            c.ecx = at(get(m, c.edi, 0x24)?.wrapping_mul(c.eax), c.edx);
            if c.ecx == 0 {
                break;
            }
            if get(m, c.ecx, 0x40)? == c.ebx {
                put(m, c.ecx, 0x40, NONE)?
            }
        }
    }
    restore(c, m)?;
    c.esp = add(c, c.esp, 0x24);
    m.ret(c, 4)
}
