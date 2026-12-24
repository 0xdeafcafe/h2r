use super::*;

const SCENARIO: u32 = 0x4e0350;
const TAGS: u32 = 0x4e3b44;
const OBJECTS: u32 = 0x4e0300;

/// EAX is the scenario squad definition. The allocator keeps EDX as
/// the pool. Team zero inherits the unit team or character allegiance.
pub(super) fn new_squad(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x200c20 {
        c.edx = m.u32(SQUADS)?;
        for v in [c.ebx, c.esi, c.edi] {
            push(c, m, v)?;
        }
        c.edi = c.eax;
        return m.call(c, 0x16b840, 0x200c30);
    }
    if pc == 0x200c30 {
        c.esi = m.u32(at(c.edx, 0x44))?;
        c.eax = offset(c, c.eax, SQUAD);
        c.eax = add(c, c.eax, c.esi);
        c.esi = c.eax;
        c.ebx = 0;
        logic_flags(c, 0);
        set_word(m, at(c.esi, 2), 0)?;
        c.eax = m.u32(at(c.edi, 0x20))? >> 8;
        c.eax &= 0xffff0001;
        logic_flags(c, c.eax & 1);
        set_word(m, at(c.esi, 2), c.eax)?;
        c.eax = m.u32(at(c.edi, 0x20))?;
        let bits = (m.u8(at(c.esi, 2))? & !2) | ((c.eax >> 8) as u8 & 2);
        m.set_u8(at(c.esi, 2), bits)?;
        c.edx = NONE;
        logic_flags(c, NONE);
        for off in [0x68, 0x70, 0x78] {
            m.set_u32(at(c.esi, off), NONE)?;
        }
        set_word(m, at(c.esi, 0x7c), 0)?;
        m.set_u8(at(c.esi, 0x26), 0)?;
        for off in [0x2a, 0x62, 0x64] {
            set_word(m, at(c.esi, off), NONE)?;
        }
        for off in [0x80, 0x2c, 0x5c] {
            m.set_u32(at(c.esi, off), NONE)?;
        }
        set_word(m, at(c.esi, 0x24), 0)?;
        m.set_u8(at(c.esi, 0x60), 0)?;
        c.ecx = short(m, at(c.edi, 0x26))?;
        m.set_u32(at(c.esi, 0x6c), c.ecx)?;
        set_word(m, at(c.esi, 0x74), NONE)?;
        set_word(m, at(c.esi, 0x7e), NONE)?;
        c.ecx = at(c.esi, 0x84);
        c.eax = NONE;
        for off in [0, 4, 8, 12, 16] {
            m.set_u32(at(c.ecx, off), NONE)?;
        }
        let team = m.u8(at(c.edi, 0x24))?;
        byte(&mut c.eax, team);
        sub_flags(c, team.into(), 0, 8);
        m.set_u8(at(c.esi, 0x76), team)?;
        if team == 0 {
            let index = word(m, at(c.edi, 0x36))?;
            half(&mut c.edi, index);
            sub_flags(c, index, 0, 16);
            c.eax = m.u32(SCENARIO)?;
            if index < 0x8000 {
                c.ecx = index;
                let count = m.u32(at(c.eax, 0x178))?;
                sub_flags(c, index, count, 32);
                if (index as i32) < count as i32 {
                    c.eax = m.u32(at(c.eax, 0x17c))?;
                    push(c, m, c.ebp)?;
                    c.ebp = at(c.eax, index * 8);
                    c.eax = m.u32(at(c.ebp, 4))?;
                    if !equal(c, c.eax, NONE) {
                        c.edi = m.u32(TAGS)?;
                        c.eax = (c.eax & 0xffff) << 4;
                        c.eax = m.u32(at(c.edi, c.eax + 8))?;
                        c.ecx = m.u32(at(c.eax, 16))?;
                        if !equal(c, c.ecx, NONE) {
                            c.ecx = (c.ecx & 0xffff) << 4;
                            c.ecx = m.u32(at(c.edi, c.ecx + 8))?;
                            byte(&mut c.edx, m.u8(at(c.ecx, 0xc0))?);
                            m.set_u8(at(c.esi, 0x76), c.edx as u8)?;
                        } else {
                            c.eax = m.u32(at(c.eax, 24))?;
                            if !equal(c, c.eax, NONE) {
                                c.eax = (c.eax & 0xffff) << 4;
                                c.eax = m.u32(at(c.edi, c.eax + 8))?;
                                byte(&mut c.ecx, m.u8(at(c.eax, 0xc0))?);
                                m.set_u8(at(c.esi, 0x76), c.ecx as u8)?;
                            }
                        }
                        let team = m.u8(at(c.esi, 0x76))?;
                        sub_flags(c, team.into(), 0, 8);
                        if team == 0 {
                            c.ecx = m.u32(at(c.ebp, 4))?;
                            return m.call(c, 0x1e4990, 0x200d59);
                        }
                    }
                    c.ebp = pop(c, m)?;
                }
            }
        }
    } else {
        if !equal(c, c.eax, c.ebx) {
            let kind = word(m, at(c.eax, 4))?;
            half(&mut c.eax, kind);
            sub_flags(c, kind, c.ebx, 16);
            if kind < 0x8000 {
                sub_flags(c, kind, 20, 16);
                if kind < 20 {
                    c.edx = kind;
                    byte(&mut c.eax, m.u8(0x44aee8 + 2 * kind)?);
                    m.set_u8(at(c.esi, 0x76), c.eax as u8)?;
                }
            }
        }
        c.ebp = pop(c, m)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

/// EAX squad, ECX vehicle. ECX walks pointers to links rather than
/// object addresses so that removing the first vehicle needs no special case.
pub(super) fn remove_vehicle(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x201a50 {
        c.eax = offset(c, c.eax, SQUAD);
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        c.ecx = m.u32(SQUADS)?;
        c.edx = m.u32(at(c.ecx, 0x44))?;
        c.ecx = at(at(c.eax, c.edx), 0x70);
        if equal(c, m.u32(c.ecx)?, NONE) {
            c.esi = pop(c, m)?;
            return m.ret(c, 0);
        }
        push(c, m, c.ebx)?;
        c.ebx = m.u32(OBJECTS)?;
        push(c, m, c.edi)?;
        c.edi = m.u32(at(c.ebx, 0x44))?;
    }
    for _ in 0..WALK {
        c.edx = m.u32(c.ecx)?;
        c.eax = (c.edx & 0xffff) * 3;
        let found = equal(c, c.edx, c.esi);
        c.eax = m.u32(at(c.edi, c.eax * 4 + 8))?;
        if found {
            c.edx = m.u32(at(c.eax, 0x3a4))?;
            m.set_u32(c.ecx, c.edx)?;
            c.ecx = m.u32(at(c.ebx, 0x44))?;
            c.esi &= 0xffff;
            logic_flags(c, c.esi);
            c.eax = c.esi * 3;
            c.edx = m.u32(at(c.ecx, c.eax * 4 + 8))?;
            c.edi = pop(c, m)?;
            m.set_u32(at(c.edx, 0x3a0), NONE)?;
        } else {
            c.ecx = at(c.eax, 0x3a4);
            if !equal(c, m.u32(c.ecx)?, NONE) {
                continue;
            }
            c.edi = pop(c, m)?;
        }
        c.ebx = pop(c, m)?;
        c.esi = pop(c, m)?;
        return m.ret(c, 0);
    }
    Ok(TransferAbi::resume(0x201a80))
}

/// Return the next occupied absolute slot. Sparse arrays can take a
/// whole slice just skipping holes. EAX and the caller's bitset register
/// survive that yield; the caller owns the resume address.
fn occupied(
    c: &mut CpuAbi,
    m: &Guest,
    bits: u32,
    limit: u32,
    remaining: &mut u32,
) -> Result<Option<bool>, GuestFault> {
    loop {
        if *remaining == 0 {
            return Ok(None);
        }
        *remaining -= 1;
        c.ecx = c.eax >> 5;
        c.ebp = 1 << (c.eax & 31);
        if test(c, m.u32(at(bits, c.ecx.wrapping_mul(4)))? & c.ebp) {
            return Ok(Some(true));
        }
        c.eax = inc(c, c.eax);
        sub_flags(c, c.eax, limit, 32);
        if c.eax as i32 >= limit as i32 {
            return Ok(Some(false));
        }
    }
}

fn begin(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.eax = m.u32(AI)?;
    byte(&mut c.ecx, m.u8(at(c.eax, 1))?);
    reserve(c, 20);
    let enabled = flags8(c, c.ecx as u8);
    for v in [c.ebx, c.ebp, c.esi, c.edi] {
        push(c, m, v)?;
    }
    Ok(enabled)
}

fn finish(c: &mut CpuAbi, m: &Guest, pops: u32) -> Outcome {
    restore_saved(c, m)?;
    release(c, 20);
    m.ret(c, pops)
}

pub(super) fn create_for_map(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x200d80 {
        if begin(c, m)? {
            c.ebx = m.u32(SQUADS)?;
            c.esi = NONE;
            logic_flags(c, NONE);
        } else {
            c.esi = m.u32(sp(c, 28))?;
            c.ebx = m.u32(sp(c, 20))?;
        }
    }
    let mut budget = WALK;
    let mut scanning = pc == 0x200dd4;
    loop {
        if !scanning {
            if budget == 0 {
                return Ok(TransferAbi::resume(0x200db0));
            }
            c.ecx = m.u32(AI)?;
            let enabled = m.u8(at(c.ecx, 1))?;
            c.edx = 0;
            if !low(c, enabled) {
                break;
            }
            c.eax = at(c.esi, 1);
            logic_flags(c, c.eax);
            if (c.eax as i32) >= 0 {
                c.edi = m.u32(at(c.ebx, 0x38))?;
                sub_flags(c, c.eax, c.edi, 32);
                scanning = (c.eax as i32) < c.edi as i32;
                if scanning {
                    c.esi = m.u32(at(c.ebx, 0x48))?;
                }
            }
        }
        let found = if scanning {
            let Some(found) = occupied(c, m, c.esi, c.edi, &mut budget)? else {
                return Ok(TransferAbi::resume(0x200dd4));
            };
            found
        } else {
            false
        };
        if !found {
            c.esi = m.u32(at(c.ebx, 0x20))?;
            c.ecx = 0xffff;
            break;
        }
        scanning = false;
        c.edx = m.u32(at(c.ebx, 0x24))?;
        c.ecx = m.u32(at(c.ebx, 0x44))?;
        c.edx = imul(c, c.edx, c.eax);
        c.edx = add(c, c.edx, c.ecx);
        c.ecx = (word(m, c.edx)? << 16) | c.eax;
        c.esi = c.eax;
        c.ecx &= 0xffff;
        if !test(c, c.edx) {
            break;
        }
        c.eax = m.u32(SCENARIO)?;
        c.eax = m.u32(at(c.eax, 0x164))?;
        c.edx = offset(c, c.ecx, 0x74);
        c.edx = m.u32(at(at(c.edx, c.eax), 0x20))? >> 12;
        if test(c, c.edx & 1) {
            for v in [0, 0, NONE, c.ecx] {
                push(c, m, v)?;
            }
            c.eax = NONE;
            logic_flags(c, NONE);
            return m.call(c, 0x201520, 0x200e30);
        }
    }
    finish(c, m, 0)
}

/// Both passes walk only the top-level groups. The called operation
/// recursively handles descendants.
pub(super) fn group_roots(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    let (outer, inner, callee, resume) = if pc < 0x2024c0 {
        (0x2023a0, 0x2023c0, 0x202420, 0x20240f)
    } else {
        (0x2024f0, 0x202510, 0x202570, 0x20255f)
    };
    if matches!(pc, 0x202370 | 0x2024c0) {
        if begin(c, m)? {
            c.edi = m.u32(GROUPS)?;
            c.esi = NONE;
            logic_flags(c, NONE);
        } else {
            c.esi = m.u32(sp(c, 28))?;
            c.edi = m.u32(sp(c, 20))?;
        }
    }
    let mut budget = WALK;
    let mut scanning = pc == inner;
    loop {
        if !scanning {
            if budget == 0 {
                return Ok(TransferAbi::resume(outer));
            }
            c.ecx = m.u32(AI)?;
            let enabled = m.u8(at(c.ecx, 1))?;
            c.ebx = 0;
            if !low(c, enabled) {
                break;
            }
            c.eax = at(c.esi, 1);
            logic_flags(c, c.eax);
            if (c.eax as i32) >= 0 {
                c.esi = m.u32(at(c.edi, 0x38))?;
                sub_flags(c, c.eax, c.esi, 32);
                scanning = (c.eax as i32) < c.esi as i32;
                if scanning {
                    c.edx = m.u32(at(c.edi, 0x48))?;
                }
            }
        }
        let found = if scanning {
            let Some(found) = occupied(c, m, c.edx, c.esi, &mut budget)? else {
                return Ok(TransferAbi::resume(inner));
            };
            found
        } else {
            false
        };
        if !found {
            c.esi = m.u32(at(c.edi, 0x20))?;
            c.edx = NONE;
            break;
        }
        scanning = false;
        c.ecx = m.u32(at(c.edi, 0x24))?;
        c.edx = m.u32(at(c.edi, 0x44))?;
        c.ecx = imul(c, c.ecx, c.eax);
        c.ecx = add(c, c.ecx, c.edx);
        c.edx = (word(m, c.ecx)? << 16) | c.eax;
        c.esi = c.eax;
        c.ebx = c.ecx;
        if !test(c, c.ebx) {
            break;
        }
        if equal(c, m.u32(at(c.ebx, 16))?, NONE) {
            push(c, m, c.edx)?;
            return m.call(c, callee, resume);
        }
    }
    finish(c, m, 0)
}

pub(super) fn deleted_unit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x205320 {
        reserve(c, 20);
        push(c, m, c.ebx)?;
        c.ebx = m.u32(AI)?;
        let active = low(c, m.u8(at(c.ebx, 1))?);
        for v in [c.ebp, c.esi, c.edi] {
            push(c, m, v)?;
        }
        if active {
            c.edi = m.u32(SQUADS)?;
            c.eax = NONE;
        } else {
            c.eax = m.u32(sp(c, 28))?;
            c.edi = m.u32(sp(c, 20))?;
        }
    }
    let mut budget = WALK;
    let mut scanning = pc == 0x205364;
    loop {
        if !scanning {
            if budget == 0 {
                return Ok(TransferAbi::resume(0x205350));
            }
            byte(&mut c.ecx, m.u8(at(c.ebx, 1))?);
            if !flags8(c, c.ecx as u8) {
                break;
            }
            c.eax = inc(c, c.eax);
            if (c.eax as i32) < 0 {
                break;
            }
            c.esi = m.u32(at(c.edi, 0x38))?;
            sub_flags(c, c.eax, c.esi, 32);
            if c.eax as i32 >= c.esi as i32 {
                break;
            }
            c.edx = m.u32(at(c.edi, 0x48))?;
        }
        let Some(found) = occupied(c, m, c.edx, c.esi, &mut budget)? else {
            return Ok(TransferAbi::resume(0x205364));
        };
        if !found {
            break;
        }
        scanning = false;
        c.ecx = m.u32(at(c.edi, 0x24))?;
        c.edx = m.u32(at(c.edi, 0x44))?;
        c.ecx = imul(c, c.ecx, c.eax);
        c.ecx = add(c, c.ecx, c.edx);
        if c.ecx == 0 {
            break;
        }
        c.edx = m.u32(sp(c, 40))?;
        if equal(c, m.u32(at(c.ecx, 0x80))?, c.edx) {
            m.set_u32(at(c.ecx, 0x80), NONE)?;
        }
    }
    finish(c, m, 4)
}
