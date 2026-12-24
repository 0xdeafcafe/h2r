use super::*;

const OBJECTS: u32 = 0x4e0300;
const WEAPON_COUNT: u32 = 0xc18;
const FIRST_WEAPON: u32 = 0xc1c;
const BATCH: u32 = 0x10000;

/// Validate both the slot and the salt. The engine allows damage from a
/// missing source, but only sends damage notifications for a live victim.
fn player_salt(c: &mut CpuAbi, m: &Guest, id: u32) -> Result<bool, GuestFault> {
    if equal(c, id, NONE) {
        return Ok(false);
    }
    c.eax = m.u32(at(c.ecx, 0x38))?;
    c.edx = mask_slot(c, id);
    equal(c, c.edx, c.eax);
    if c.edx as i32 >= c.eax as i32 {
        return Ok(false);
    }
    c.eax = m.u32(at(c.ecx, 0x24))?;
    c.eax = imul(c, c.eax, c.edx);
    c.eax = add(c, c.eax, m.u32(at(c.ecx, 0x44))?);
    let salt = word(m, c.eax)?;
    half(&mut c.eax, salt);
    Ok(test(c, salt as i16 as u32))
}

pub(super) fn damaged(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x15cbf0 {
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.edi = c.ecx;
        equal(c, c.edi, NONE);
        c.ecx = m.u32(PLAYERS)?;
        c.esi = c.eax;
        let source = if player_salt(c, m, c.edi)? {
            c.edx = (c.edi as i32 >> 16) as u32;
            c.eax = c.eax as i16 as u32;
            equal(c, c.eax, c.edx)
        } else {
            false
        };
        if !source {
            c.edi = NONE;
        }
        if player_salt(c, m, c.esi)? {
            c.edx = c.eax as i16 as u32;
            c.ecx = (c.esi as i32 >> 16) as u32;
            if equal(c, c.edx, c.ecx) {
                byte(&mut c.ecx, 3);
                c.eax = c.esi;
                return m.call(c, 0x1628f0, 0x15cc6f);
            }
        }
        c.esi = NONE;
        logic_flags(c, NONE);
    }
    if pc != 0x15cc96 {
        c.eax = m.u32(ENGINE)?;
        c.ecx = mode(m, c.eax)?;
        c.ecx = engine(m, c.ecx)?;
        if test(c, c.ecx) && !equal(c, c.esi, NONE) {
            c.eax = m.u32(sp(c, 12))?;
            c.edx = m.u32(c.ecx)?;
            for v in [c.eax, c.esi, c.edi] {
                push(c, m, v)?
            }
            return m.call(c, m.u32(at(c.edx, 0x74))?, 0x15cc96);
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

fn shooter(c: &mut CpuAbi, m: &Guest) -> Result<u32, GuestFault> {
    if equal(c, c.ebp, NONE) {
        return Ok(0);
    }
    c.ecx = m.u32(at(c.esi, 0x38))?;
    c.edx = mask_slot(c, c.ebp);
    equal(c, c.edx, c.ecx);
    if c.edx as i32 >= c.ecx as i32 {
        return Ok(0);
    }
    c.ecx = m.u32(at(c.esi, 0x24))?;
    c.ecx = imul(c, c.ecx, c.edx);
    c.ecx = add(c, c.ecx, m.u32(at(c.esi, 0x44))?);
    c.edx = word(m, c.ecx)?;
    if !test(c, c.edx as i16 as u32) {
        return Ok(0);
    }
    c.ebx = (c.ebp as i32 >> 16) as u32;
    c.edx = c.edx as i16 as u32;
    Ok(if equal(c, c.edx, c.ebx) { c.ecx } else { 0 })
}

/// A hit consumes each matching shot id in the eight-entry history.
pub(super) fn shot_hit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    let scan = match pc {
        0x15cd90 => {
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = m.u32(sp(c, 12))?;
            push(c, m, c.esi)?;
            c.esi = m.u32(PLAYERS)?;
            push(c, m, c.edi)?;
            c.edi = 0;
            c.edi = shooter(c, m)?;
            if !cmp16(c, word(m, sp(c, 24))?, NONE) && test(c, c.edi) && select_engine(c, m)? {
                c.esi = m.u32(at(c.esi, 0x44))?;
                half(&mut c.edx, m.u8(at(c.edi, 0xc0))? as i8 as u32);
                c.eax = imul(c, c.eax & 0xffff, PLAYER_SIZE);
                let team = m.u8(at(at(c.eax, c.esi), 0xc0))?;
                half(&mut c.eax, team as i8 as u32);
                c.esi = m.u32(c.ecx)?;
                push(c, m, c.edx)?;
                push(c, m, c.eax)?;
                return m.call(c, m.u32(at(c.esi, 0x6c))?, 0x15ce24);
            }
            false
        }
        0x15ce24 => {
            if test_al(c) {
                c.esi = at(c.edi, 0x1d8);
                c.edi = 8;
                true
            } else {
                false
            }
        }
        0x15ce33 => true,
        0x15ce45 => {
            push(c, m, c.eax)?;
            c.ecx = mask_slot(c, c.ebp);
            c.ebx = 1;
            c.eax = 5;
            return m.call(c, 0x196e60, 0x15ce5d);
        }
        _ => {
            set_word(m, c.esi, NONE)?;
            true
        }
    };
    if scan {
        let mut consumed = pc == 0x15ce5d;
        for _ in 0..8 {
            if !consumed {
                half(&mut c.eax, word(m, at(c.esp, 24))?);
                if cmp16(c, word(m, c.esi)?, c.eax) {
                    byte(&mut c.ecx, m.u8(at(c.esi, 2))?);
                    return m.call(c, 0x196ef0, 0x15ce45);
                }
            }
            consumed = false;
            c.esi = add(c, c.esi, 8);
            c.edi = dec(c, c.edi);
            if c.edi == 0 {
                break;
            }
        }
        if c.edi != 0 {
            return Ok(TransferAbi::resume(0x15ce33));
        }
    }
    restore_saved(c, m)?;
    m.ret(c, 8)
}

/// Take a snapshot first, since deleting a weapon changes the live list.
pub(super) fn delete_weapons(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x15e50f {
        push(c, m, c.ebx)?;
        return m.call(c, 0xb8540, 0x15e515);
    }
    let another = if pc == 0x15e515 {
        c.edi = inc(c, c.edi);
        equal(c, c.edi, c.esi);
        if (c.edi as i32) < c.esi as i32 {
            true
        } else {
            c.ebx = pop(c, m)?;
            false
        }
    } else {
        let copy = if pc == 0x15e4d0 {
            c.eax = m.u32(ENGINE)?;
            c.ecx = m.u32(at(c.eax, WEAPON_COUNT))?;
            reserve(c, 32);
            push(c, m, c.esi)?;
            c.esi = 0;
            test(c, c.ecx);
            push(c, m, c.edi)?;
            if c.ecx as i32 > 0 {
                c.eax = add(c, c.eax, FIRST_WEAPON);
                true
            } else {
                false
            }
        } else {
            true
        };
        if copy {
            for _ in 0..BATCH {
                c.edx = m.u32(c.eax)?;
                m.set_u32(sp(c, at(c.esi.wrapping_mul(4), 8)), c.edx)?;
                c.esi = inc(c, c.esi);
                c.eax = add(c, c.eax, 16);
                c.ecx = dec(c, c.ecx);
                if c.ecx == 0 {
                    break;
                }
            }
            if c.ecx != 0 {
                return Ok(TransferAbi::resume(0x15e4f0));
            }
        }
        c.edi = 0;
        test(c, c.esi);
        if c.esi as i32 > 0 {
            push(c, m, c.ebx)?;
            true
        } else {
            false
        }
    };
    if another {
        c.ebx = m.u32(sp(c, at(c.edi.wrapping_mul(4), 12)))?;
        c.eax = c.ebx;
        return m.call(c, 0x15e130, 0x15e50f);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    release(c, 32);
    m.ret(c, 0)
}

pub(super) fn object_list(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x15e730 {
        push(c, m, c.ebp)?;
        return m.call(c, 0x1ded60, 0x15e736);
    }
    if pc == 0x15e736 {
        c.ebp = c.eax;
        if !equal(c, c.ebp, NONE) {
            push(c, m, c.ebx)?;
            c.ebx = m.u32(ENGINE)?;
            c.eax = mode(m, c.ebx)?;
            c.ecx = engine(m, c.eax)?;
            if test(c, c.ecx) {
                c.eax = m.u32(at(c.ebx, WEAPON_COUNT))?;
                push(c, m, c.esi)?;
                c.esi = 0;
                test(c, c.eax);
                if c.eax as i32 > 0 {
                    push(c, m, c.edi)?;
                    c.edi = at(c.ebx, FIRST_WEAPON);
                    return append_object(c, m);
                }
                c.esi = pop(c, m)?;
            }
            c.ebx = pop(c, m)?;
        }
    } else {
        c.eax = m.u32(at(c.ebx, WEAPON_COUNT))?;
        c.esi = inc(c, c.esi);
        c.edi = add(c, c.edi, 16);
        equal(c, c.esi, c.eax);
        if (c.esi as i32) < c.eax as i32 {
            return append_object(c, m);
        }
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        c.ebx = pop(c, m)?;
    }
    c.eax = c.ebp;
    c.ebp = pop(c, m)?;
    m.ret(c, 0)
}
fn append_object(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.ecx = m.u32(c.edi)?;
    push(c, m, c.ecx)?;
    c.eax = c.ebp;
    m.call(c, 0x1dedb0, 0x15e77a)
}
fn object(m: &Guest, base: u32, index: u32) -> Result<u32, GuestFault> {
    m.u32(at(base, at(index.wrapping_mul(4), 8)))
}
fn definition(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    c.ecx = m.u32(c.edx)?;
    c.edx = m.u32(TAGS)?;
    c.ecx = shl(c, c.ecx & 0xffff, 4);
    c.ecx = m.u32(at(at(c.ecx, c.edx), 8))?;
    Ok(())
}
pub(super) fn deleted_object(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x15e7a0 {
        push(c, m, c.esi)?;
        c.esi = m.u32(sp(c, 8))?;
        c.ecx = mask_slot(c, c.esi);
        c.eax = c.ecx * 3;
        c.ecx = m.u32(OBJECTS)?;
        c.edx = m.u32(at(c.ecx, 0x44))?;
        c.edx = object(m, c.edx, c.eax)?;
        byte(&mut c.ecx, m.u8(at(c.edx, 0xaa))?);
        c.eax = bit(c, c.ecx);
        if test(c, c.eax & 4) {
            byte(&mut c.ecx, m.u8(at(c.edx, 0x16c))? >> 6);
            if test(c, c.ecx & 1) {
                c.eax = c.esi;
                return m.call(c, 0x15e130, 0x15e7e3);
            }
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

fn scoring_seat(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    if cmp8(c, m.u8(at(c.eax, 12))?, 4) {
        return Ok(false);
    }
    c.eax = m.u32(at(c.esi, 0x13c))?;
    c.edi = NONE;
    if equal(c, c.eax, NONE) {
        return Ok(false);
    }
    half(&mut c.ebx, word(m, at(c.esi, 0x1fc))?);
    if cmp16(c, c.ebx, c.edi) {
        return Ok(false);
    }
    c.ecx = mask_slot(c, c.ecx) * 3;
    c.edx = object(m, c.edx, c.ecx)?;
    definition(c, m)?;
    c.ecx = m.u32(at(c.ecx, 0x1cc))?;
    c.edx = imul(c, c.ebx as i16 as u32, 0xb0);
    c.edx = m.u32(at(c.edx, c.ecx))? >> 11;
    Ok(test(c, c.edx & 1))
}

pub(super) fn entered_vehicle(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    let saved = match pc {
        0x15e7f0 => {
            c.edx = m.u32(OBJECTS)?;
            c.edx = m.u32(at(c.edx, 0x44))?;
            c.eax &= 0xffff;
            reserve(c, 0x24);
            c.eax *= 3;
            push(c, m, c.esi)?;
            c.esi = object(m, c.edx, c.eax)?;
            c.eax = m.u32(OPTIONS)?;
            push(c, m, c.edi)?;
            if equal(c, m.u32(at(c.eax, 8))?, 2) {
                push(c, m, c.ebx)?;
                if scoring_seat(c, m)? {
                    c.ecx = 0;
                    logic_flags(c, 0);
                    m.set_u32(sp(c, 12), 0)?;
                    m.set_u32(sp(c, 40), 0)?;
                    c.ecx = sp(c, 12);
                    m.set_u32(sp(c, 16), 0x2c)?;
                    for off in (20..40).step_by(4) {
                        m.set_u32(sp(c, off), c.edi)?;
                    }
                    set_word(m, sp(c, 44), c.edi)?;
                    return m.call(c, 0x19ebe0, 0x15e8b5);
                }
                true
            } else {
                false
            }
        }
        0x15e8b5 => {
            c.eax = c.ecx;
            return m.call(c, 0x19eb90, 0x15e8bc);
        }
        0x15e8bc => {
            c.ecx = mask_slot(c, m.u32(at(c.esi, 0x13c))?);
            c.ebx = 1;
            c.eax = 11;
            return m.call(c, 0x1970a0, 0x15e8d7);
        }
        _ => true,
    };
    if saved {
        c.ebx = pop(c, m)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    release(c, 0x24);
    m.ret(c, 0)
}

pub(super) fn nearby_item(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x15e8e0 {
        c.eax = m.u32(ENGINE)?;
        c.ecx = mode(m, c.eax)?;
        push(c, m, c.esi)?;
        c.esi = engine(m, c.ecx)?;
        if test(c, c.esi) {
            c.eax = mask_slot(c, c.edi);
            c.edx = c.eax * 3;
            c.eax = m.u32(OBJECTS)?;
            c.ecx = m.u32(at(c.eax, 0x44))?;
            c.eax = object(m, c.ecx, c.edx)?;
            byte(&mut c.ecx, m.u8(at(c.eax, 0xaa))?);
            c.edx = bit(c, c.ecx);
            if test(c, c.edx & 4) {
                c.ecx = m.u32(c.eax)?;
                c.edx = m.u32(TAGS)?;
                c.ecx = shl(c, c.ecx & 0xffff, 4);
                c.ecx = m.u32(at(at(c.ecx, c.edx), 8))?;
                if !cmp16(c, word(m, at(c.ecx, 0x290))?, 0) {
                    c.eax = m.u32(sp(c, 8))?;
                    c.edx = m.u32(c.esi)?;
                    push(c, m, c.edi)?;
                    push(c, m, c.eax)?;
                    c.ecx = c.esi;
                    return m.call(c, m.u32(at(c.edx, 0x44))?, 0x15e94b);
                }
                c.ecx = m.u32(CLOCK)?;
                c.edx = m.u32(at(c.ecx, 8))?;
                m.set_u32(at(c.eax, 0x150), c.edx)?;
            }
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn nav_points(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x15ea50 && select_engine(c, m)? && !equal(c, c.eax, NONE) {
        c.edx = m.u32(c.ecx)?;
        push(c, m, c.eax)?;
        return m.call(c, m.u32(at(c.edx, 0x38))?, 0x15ea72);
    }
    m.ret(c, 0)
}

pub(super) fn weapon_index(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x15eb80 {
        c.eax = m.u32(GLOBALS)?;
        c.ecx = m.u32(at(c.eax, 0x16c))?;
        c.edx = m.u32(TAGS)?;
        c.ecx = shl(c, c.ecx & 0xffff, 4);
        c.eax = m.u32(at(at(c.ecx, c.edx), 8))?;
        c.ecx = m.u32(at(c.eax, 12))?;
        c.edx = m.u32(at(c.ecx, 0x68))?;
        c.eax = NONE;
        test(c, c.edx);
        if c.edx as i32 <= 0 {
            return m.ret(c, 0);
        }
        push(c, m, c.esi)?;
        c.esi = 0;
        c.ecx = m.u32(at(c.ecx, 0x6c))?;
        c.ecx = add(c, c.ecx, 4);
    }
    for _ in 0..BATCH {
        if equal(c, c.edi, m.u32(c.ecx)?) {
            c.eax = c.esi;
            c.esi = pop(c, m)?;
            return m.ret(c, 0);
        }
        c.esi = inc(c, c.esi);
        c.ecx = add(c, c.ecx, 8);
        equal(c, c.esi, c.edx);
        if c.esi as i32 >= c.edx as i32 {
            c.esi = pop(c, m)?;
            return m.ret(c, 0);
        }
    }
    Ok(TransferAbi::resume(0x15ebb8))
}

pub(super) fn motion_sensor(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    let active = select_engine(c, m)?;
    byte(&mut c.eax, 1);
    if active {
        c.eax = m.u32(OPTIONS)?;
        let special = if equal(c, m.u32(at(c.eax, 0x180))?, 7) {
            byte(&mut c.ecx, m.u8(at(c.esp, 4))?);
            c.edx = bit(c, c.ecx);
            c.ecx = m.u32(0x510c9c)?;
            c.ecx = word(m, c.ecx)?;
            test(c, c.ecx & c.edx)
        } else {
            false
        };
        if special {
            let value = m.u8(at(c.eax, 0x22c))?;
            byte(&mut c.eax, value & 1)
        } else {
            c.eax = m.u32(at(c.eax, 0x184))? >> 1;
            let value = c.eax as u8;
            byte(&mut c.eax, value & 1)
        }
        logic_flags(c, c.eax & 1);
    }
    m.ret(c, 4)
}

pub(super) fn test_trait(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    let active = select_engine(c, m)?;
    byte(&mut c.eax, 0);
    if active {
        c.eax = m.u32(c.ecx)?;
        return Ok(TransferAbi::jump(m.u32(at(c.eax, 0x8c))?));
    }
    m.ret(c, 8)
}

pub(super) fn bomb(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.edx = m.u32(OPTIONS)?;
    push(c, m, c.esi)?;
    c.esi = m.u32(at(c.edx, 0x180))?;
    byte(&mut c.eax, 0);
    let assault = equal(c, c.esi, 9);
    c.esi = pop(c, m)?;
    if assault && !equal(c, c.ecx, NONE) {
        c.edx = m.u32(OBJECTS)?;
        c.edx = m.u32(at(c.edx, 0x44))?;
        c.ecx = mask_slot(c, c.ecx) * 3;
        c.ecx = object(m, c.edx, c.ecx)?;
        c.edx = m.u32(c.ecx)?;
        c.ecx = m.u32(TAGS)?;
        c.edx = shl(c, c.edx & 0xffff, 4);
        c.edx = m.u32(at(at(c.edx, c.ecx), 8))?;
        if cmp16(c, word(m, at(c.edx, 0x290))?, 1) {
            byte(&mut c.eax, 1)
        }
    }
    m.ret(c, 0)
}

pub(super) fn arming(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x162b70 {
        c.eax = m.u32(OPTIONS)?;
        if equal(c, m.u32(at(c.eax, 0x180))?, 9) {
            c.eax = m.u32(sp(c, 4))?;
            return m.call(c, 0x242140, 0x162b87);
        }
        c.xmm[0] = [0; 16]
    }
    m.ret(c, 4)
}
