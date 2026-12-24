use super::*;

const CHILD_INDEX: u32 = 0x4f_2cc2;
const CHILDREN: u32 = 0x4f_0a60;
const CUSTOM_LISTS: u32 = 0x47_0e70;
const STIMULUS_MASK: u32 = 0x4f_0a4c;
const STIMULUS_COUNT: u32 = 0x4f_09c8;
const STIMULUS_TABLE: u32 = 0x4e_e4f4;
const STIMULUS_STRIDE: u32 = BEHAVIOR_COUNT * 24;

fn decrement(c: &mut CpuAbi, n: u32) -> u32 {
    let carry = c.eflags & 1;
    let left = sub(c, n, 1);
    c.eflags = c.eflags & !1 | carry;
    left
}

/// Build the temporary index of custom lists for one actor kind. Each
/// descriptor then gets the corresponding override or a null pointer.
fn index_lists(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.eax = 0;
    c.ecx = BEHAVIOR_COUNT;
    c.edi = at(c.esp, 0xf0);
    let stride = if c.eflags & 0x400 == 0 {
        4
    } else {
        0u32.wrapping_sub(4)
    };
    while c.ecx != 0 {
        m.set_u32(c.edi, 0)?;
        c.edi = at(c.edi, stride);
        c.ecx -= 1;
    }
    let count = get16(m, c.edx, 4)?;
    c.ecx = u32::from(count);
    if count as i16 > 0 {
        c.eax = m.u32(c.edx)?;
        while c.ecx != 0 {
            c.edx = sx(get16(m, c.eax, 0)?);
            put(m, at(c.esp, 0xf0), c.edx.wrapping_mul(4), c.eax)?;
            c.eax = at(c.eax, 12);
            c.ecx -= 1;
        }
    }
    c.ebp = logic(c, 0);
    put(m, c.esp, 0x24, BEHAVIOR_COUNT)
}

fn save_list(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    let offset = get16(m, c.esp, 0x14)?;
    low16(&mut c.edx, offset);
    put16(m, c.ebx.wrapping_sub(2), 0, offset)?;
    m.set_u8(c.ebx, c.eax as u8)?;
    if c.eax as i16 > 0 {
        c.ecx = u32::from(c.eax as u16);
        c.edx = c.ecx * 4;
        c.edi = at(CHILDREN, sx(offset).wrapping_mul(4));
        c.esi = at(c.esp, 0x28);
        let stride = if c.eflags & 0x400 == 0 {
            4
        } else {
            0u32.wrapping_sub(4)
        };
        while c.ecx != 0 {
            let item = m.u32(c.esi)?;
            m.set_u32(c.edi, item)?;
            c.esi = at(c.esi, stride);
            c.edi = at(c.edi, stride);
            c.ecx -= 1;
        }
        let total = get(m, c.esp, 0x14)?.wrapping_add(c.eax);
        put(m, c.esp, 0x14, total)?;
    }
    Ok(())
}

pub(super) fn initialize(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let mut returning = pc == 0x1a_6e1e;
    if !returning {
        push(c, m, c.ebp)?;
        c.ebp = c.esp;
        c.esp = (c.esp & !7).wrapping_sub(0x2f0);
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        push(c, m, c.esi)?;
        c.ebx = CHILD_INDEX;
        c.edx = CUSTOM_LISTS;
        push(c, m, c.edi)?;
        put(m, c.esp, 0x14, 0)?;
        put(m, c.esp, 0x18, c.ebx)?;
        put(m, c.esp, 0x20, c.edx)?;
        put(m, c.esp, 0x1c, 20)?;
        index_lists(c, m)?;
    }
    loop {
        if returning {
            save_list(c, m)?;
            returning = false;
        } else {
            c.eax = get(m, BEHAVIORS, c.ebp)?;
            if c.eax != 0 && get16(m, c.eax, 2)? == 1 {
                c.edx = get(m, c.eax, 0x48)?;
                c.ecx = logic(c, 0);
                c.ecx = get16(m, c.eax, 0x44)?.into();
                c.eax = get(m, at(c.esp, c.ebp), 0xf0)?;
                push(c, m, c.ecx)?;
                push(c, m, c.edx)?;
                push(c, m, c.eax)?;
                c.ecx = at(c.esp, 0x34);
                return call(c, m, &[c.ecx], 0x1a_6ea0, 0x1a_6e1e);
            }
            put16(m, c.ebx.wrapping_sub(2), 0, 0xffff)?;
            m.set_u8(c.ebx, 0)?;
        }
        c.ebp = at(c.ebp, 4);
        c.ebx = add(c, c.ebx, 0x50);
        c.eax = decrement(c, get(m, c.esp, 0x24)?);
        put(m, c.esp, 0x24, c.eax)?;
        if c.eax != 0 {
            continue;
        }
        c.edx = at(get(m, c.esp, 0x20)?, 8);
        c.ebx = add(c, get(m, c.esp, 0x18)?, 4);
        c.eax = decrement(c, get(m, c.esp, 0x1c)?);
        put(m, c.esp, 0x20, c.edx)?;
        put(m, c.esp, 0x18, c.ebx)?;
        put(m, c.esp, 0x1c, c.eax)?;
        if c.eax == 0 {
            break;
        }
        index_lists(c, m)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = c.ebp;
    c.ebp = pop(c, m)?;
    m.ret(c, 0)
}

/// Insert before the first guard of equal or higher priority. The guest
/// can link a cycle, so yield at the original loop head on long walks.
fn insert(c: &mut CpuAbi, m: &mut Guest, priority: u16, resume: u32) -> Result<bool, GuestFault> {
    for _ in 0..256 {
        c.edx = get(m, c.ecx, 12)?;
        if priority == 0 || c.edx == 0 || get16(m, c.edx, 16)? as i16 >= priority as i16 {
            put(m, c.edi, 12, c.edx)?;
            put(m, c.ecx, 12, c.edi)?;
            put16(m, c.edi, 16, priority)?;
            return Ok(true);
        }
        c.ecx = c.edx;
        cmp(c, c.ecx, c.eax);
    }
    debug_assert!(matches!(resume, 0x1a_7280 | 0x1a_7315 | 0x1a_7360));
    Ok(false)
}

/// Resolve the insertion point. Modes 0 and 4 select the outermost
/// children, while modes 1 through 3 name a particular child.
fn destination(c: &mut CpuAbi, m: &Guest) -> Result<Option<u32>, GuestFault> {
    let kind = get16(m, c.edi.wrapping_sub(4), 0)?;
    let count = c.ebx as i16;
    match kind {
        0 => c.ecx = m.u32(c.ebp)?,
        4 => c.ecx = get(m, c.ebp, (i32::from(count) - 1).wrapping_mul(4) as u32)?,
        1..=3 if count > 0 => {
            let id = get16(m, c.edi.wrapping_sub(2), 0)?;
            low16(&mut c.esi, id);
            for index in 0..count {
                c.ecx = get(m, c.ebp, 4 * index as u32)?;
                if get16(m, c.ecx, 0)? == id {
                    if kind == 1 {
                        return Ok(Some(0));
                    }
                    c.esi = c.edi;
                    return Ok(Some(if kind == 2 { 0x1a_7315 } else { 0x1a_7360 }));
                }
            }
            return Ok(None);
        }
        _ => return Ok(None),
    }
    Ok(Some(if kind == 0 { 0 } else { 0x1a_7280 }))
}

pub(super) fn attach_stimuli(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let mut resume = pc;
    if pc == 0x1a_71f0 {
        c.edx = sx(get16(m, c.esp, 4)?);
        push(c, m, c.ebp)?;
        c.ebp = get(m, c.esp, 0xc)?;
        push(c, m, c.esi)?;
        c.esi = 1 << (c.edx & 31);
        c.edx = ((c.edx as i32) >> 5) as u32;
        c.ecx = get(m, STIMULUS_MASK, c.edx.wrapping_mul(4))?;
        c.eax = 0;
        if logic(c, c.ecx & c.esi) == 0 {
            return detach(c, m);
        }
        if c.ebx as i16 > 0 {
            c.ecx = c.ebp;
            c.edx = u32::from(c.ebx as u16);
            while c.edx != 0 {
                c.esi = m.u32(c.ecx)?;
                c.ecx = at(c.ecx, 4);
                c.edx -= 1;
                put(m, c.esi, 12, 0)?;
            }
        }
        c.ecx = sx(get16(m, c.esp, 0xc)?);
        let count = get8(m, STIMULUS_COUNT, c.ecx)?;
        cmp8(c, count, 0);
        put(m, c.esp, 0x10, 0)?;
        if count == 0 {
            c.eax = 1;
            return detach(c, m);
        }
        push(c, m, c.edi)?;
        c.edi = at(STIMULUS_TABLE, c.ecx.wrapping_mul(24));
    }
    loop {
        let target = if resume == 0x1a_71f0 {
            destination(c, m)?
        } else {
            Some(resume)
        };
        if let Some(head) = target {
            let priority = match head {
                0 => 0,
                0x1a_7315 => 1,
                _ => 2,
            };
            if !insert(c, m, priority, head)? {
                return Ok(TransferAbi::resume(head));
            }
        }
        c.ecx = sx(get16(m, c.esp, 0x10)?);
        c.edx = get(m, c.esp, 0x14)?;
        c.ecx = get8(m, STIMULUS_COUNT, c.ecx)?.into();
        c.edx = c.edx.wrapping_add(1);
        c.edi = at(c.edi, STIMULUS_STRIDE);
        cmp(c, c.edx, c.ecx);
        put(m, c.esp, 0x14, c.edx)?;
        if c.edx as i32 >= c.ecx as i32 {
            break;
        }
        resume = 0x1a_71f0;
    }
    c.edi = pop(c, m)?;
    c.eax = 1;
    detach(c, m)
}

fn detach(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 8)
}
