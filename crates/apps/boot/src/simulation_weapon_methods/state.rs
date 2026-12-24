//! Creation data and deltas against the replicated weapon state.
use super::*;

pub(super) fn interpolation(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.esi)?;
    c.esi = stack(c, m, 0x10)?;
    push(c, m, c.edi)?;
    c.edi = stack(c, m, 0x10)?;
    c.edi = add(c, c.edi, 0x68);
    dwords(c, m, 10, true)?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 12)
}

pub(super) fn creation(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = stack(c, m, 12)?;
    c.ecx = logic(c, 0);
    c.edx = c.eax;
    // The creation record and the item prefix are both sixteen bytes.
    for _ in 0..2 {
        for offset in [0, 4, 8, 12] {
            m.set_u32(at(c.edx, offset), 0)?;
        }
    }
    c.ecx = stack(c, m, 4)?;
    c.edx = m.u32(OBJECTS)?;
    c.edx = m.u32(at(c.edx, 0x44))?;
    c.ecx = logic(c, c.ecx & 0xffff) * 3;
    c.ecx = m.u32(at(c.edx, c.ecx * 4 + 8))?;
    c.edx = m.u32(c.ecx)?;
    m.set_u32(at(c.eax, 4), c.edx)?;
    c.edx = word(m, at(c.ecx, 0x1a))? as i16 as u32;
    m.set_u32(c.eax, c.edx)?;
    set_low(&mut c.edx, m.u8(at(c.ecx, 0xaf))?);
    m.set_u8(at(c.eax, 8), c.edx as u8)?;
    c.ecx = m.u32(at(c.ecx, 0x24))?;
    m.set_u32(at(c.eax, 12), c.ecx)?;
    m.ret(c, 12)
}

pub(super) fn create(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    m.set_u32(local(c, 0x10), 0x94)?;
    m.set_u32(local(c, 4), 0x10)?;
    Ok(TransferAbi::jump(0x0a_0350))
}

pub(super) fn baseline(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0a_1f10 {
        push(c, m, c.ecx)?;
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.esi = stack(c, m, 0x1c)?;
        push(c, m, c.edi)?;
        m.set_u32(local(c, 12), c.ecx)?;
        c.eax = logic(c, 0);
        for words in [0x28, 0x25] {
            c.edi = c.esi;
            dwords(c, m, words, false)?;
        }
        c.eax = stack(c, m, 0x18)?;
        clear_low(c, |c| &mut c.ebx);
        return m.call(c, 0x0a_5bd0, 0x0a_1f3b);
    }
    let valid = test_al(c);
    c.edi = pop(c, m)?;
    if valid {
        for field in [0x90, 0x94] {
            m.set_u8(at(c.esi, field), c.ebx as u8)?;
        }
        set_word(m, at(c.esi, 0x96), 0xffff)?;
    }
    c.esi = pop(c, m)?;
    set_low(&mut c.eax, if valid { 1 } else { c.ebx as u8 });
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 16)
}

pub(super) fn collect_update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0a_1f70 {
        c.edx = stack(c, m, 4)?;
        push(c, m, c.ebx)?;
        c.ebx = m.u32(OBJECTS)?;
        push(c, m, c.ebp)?;
        c.ebp = stack(c, m, 0x18)?;
        push(c, m, c.esi)?;
        c.eax = logic(c, c.edx & 0xffff);
        c.esi = c.eax * 3;
        c.eax = m.u32(at(c.ebx, 0x44))?;
        push(c, m, c.edi)?;
        c.esi = shl(c, c.esi, 2);
        c.edi = m.u32(at(c.eax, at(c.esi, 8)))?;
        c.eax = stack(c, m, 0x18)?;
        push(c, m, c.ebp)?;
        push(c, m, 0x94)?;
        c.eax = logic(c, c.eax & 0x7ff);
        push(c, m, c.eax)?;
        push(c, m, c.edx)?;
        return m.call(c, 0x0a_02e0, 0x0a_1fac);
    }
    if pc == 0x0a_1fac {
        c.ecx = m.u32(at(c.ebx, 0x44))?;
        c.ebx = stack(c, m, 0x18)?;
        c.edx = c.eax;
        c.eax = m.u32(at(c.ecx, at(c.esi, 8)))?;
        c.ecx = m.u32(c.eax)?;
        c.esi = m.u32(TAGS)?;
        c.ecx = (c.ecx & 0xffff) << 4;
        c.eax = m.u32(at(c.esi, c.ecx + 8))?;
        let kind = word(m, at(c.eax, 0x290))?;
        m.set_u32(local(c, 0x20), c.edx)?;
        if kind != 0 {
            if c.ebx & FLAGS != 0 {
                c.ecx = word(m, at(c.edi, 0x16c))?.into();
                c.eax = (c.ecx >> 8) & 15;
                if m.u8(at(c.ebp, 0x94))? != c.eax as u8 {
                    c.edx |= FLAGS;
                    m.set_u8(at(c.ebp, 0x94), c.eax as u8)?;
                    m.set_u32(local(c, 0x20), c.edx)?;
                }
            }
            if c.ebx & REGISTRATION != 0 {
                set_low_word(&mut c.eax, word(m, at(c.edi, 0x17e))?);
                if word(m, at(c.ebp, 0x96))? != c.eax as u16 {
                    c.edx |= REGISTRATION;
                    set_word(m, at(c.ebp, 0x96), c.eax as u16)?;
                    m.set_u32(local(c, 0x20), c.edx)?;
                }
            }
        }
        logic8(c, (c.ebx >> 8) as u8 & 0x20);
        if c.ebx & AMMO != 0 {
            c.ecx = m.u32(c.edi)?;
            c.eax = stack(c, m, 0x14)?;
            c.ecx = (c.ecx & 0xffff) << 4;
            c.esi = m.u32(at(c.esi, c.ecx + 8))?;
            clear_low(c, |c| &mut c.ebx);
            return m.call(c, 0x10_0f00, 0x0a_2071);
        }
        c.eax = c.edx;
    } else {
        return collect_ammo(c, m);
    }
    finish_update(c, m)
}

fn finish_update(c: &mut CpuAbi, m: &Guest) -> Step {
    restore(c, m)?;
    m.ret(c, 16)
}

/// An idle weapon forces the update even if the cached fraction compares
/// equal. The fraction is checked even when the weapon has no magazines.
fn collect_ammo(c: &mut CpuAbi, m: &mut Guest) -> Step {
    load(c, m, 0, at(c.ebp, 0x9c))?;
    let force = c.eax as u8 == 0;
    set_low(&mut c.ecx, force as u8);
    // NEG / SBB / INC on CL. The last increment preserves carry, which
    // remains visible if the following floating-point comparison traps.
    c.eflags = c.eflags & !0x8d5 | if force { 0 } else { 0x55 };
    c.eflags_defined |= 0x8d5;
    let args = [
        u128::from_le_bytes(c.xmm[0]),
        m.u32(at(c.edi, 0x184))?.into(),
    ];
    let bits = ir::interp::sse_op(&mut c.mxcsr, SseOp::Ucomiss, &args)
        .map_err(|_| simd_fault(0x0a_2081))? as u32;
    // LAHF / test AH,44h / JP treats unordered as unequal.
    let changed = bits & 0x44 != 0x40 || force;
    if changed {
        c.edx = m.u32(at(c.edi, 0x184))?;
        c.eax = stack(c, m, 0x20)?;
        m.set_u32(at(c.ebp, 0x9c), c.edx)?;
        c.eax |= AMMO;
        set_low(&mut c.ebx, 1);
    } else {
        c.eax = stack(c, m, 0x20)?;
    }
    c.edx = m.u32(at(c.esi, 0x2c0))?;
    logic(c, c.edx);
    if c.edx as i32 <= 0 {
        return finish_update(c, m);
    }
    set_low_word(&mut c.edx, word(m, at(c.ebp, 0x98))?);
    if c.edx as u16 == word(m, at(c.edi, 0x22c))? {
        set_low_word(&mut c.edx, word(m, at(c.ebp, 0x9a))?);
        if c.edx as u16 == word(m, at(c.edi, 0x22a))? {
            logic8(c, c.ebx as u8);
            if c.ebx as u8 == 0 {
                logic8(c, c.ecx as u8);
                if !force {
                    return finish_update(c, m);
                }
            }
        }
    }
    c.ecx = m.u32(at(c.edi, 0x184))?;
    m.set_u32(at(c.ebp, 0x9c), c.ecx)?;
    set_low_word(&mut c.edx, word(m, at(c.edi, 0x22c))?);
    set_word(m, at(c.ebp, 0x98), c.edx as u16)?;
    set_low_word(&mut c.ecx, word(m, at(c.edi, 0x22a))?);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    set_word(m, at(c.ebp, 0x9a), c.ecx as u16)?;
    c.ebp = pop(c, m)?;
    c.eax = logic(c, c.eax | AMMO);
    c.ebx = pop(c, m)?;
    m.ret(c, 16)
}

pub(super) fn apply_update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0a_2140 {
        push(c, m, c.ecx)?;
        c.ecx = stack(c, m, 8)?;
        push(c, m, c.ebx)?;
        c.ebx = stack(c, m, 16)?;
        push(c, m, c.ebp)?;
        c.ebp = (c.ecx & 0xffff) * 12;
        c.eax = m.u32(OBJECTS)?;
        c.edx = m.u32(at(c.eax, 0x44))?;
        c.ebx = logic(c, c.ebx & 0x7ff);
        push(c, m, c.esi)?;
        c.esi = m.u32(at(c.edx, c.ebp + 8))?;
        push(c, m, c.edi)?;
        c.edi = stack(c, m, 0x24)?;
        m.set_u32(local(c, 16), c.esi)?;
        if c.ebx != 0 {
            logic8(c, (c.ebx >> 8) as u8 & 4);
            if c.ebx & 0x400 != 0 {
                set_low(&mut c.edx, m.u8(at(c.edi, 0x90))?);
                push(c, m, c.ecx)?;
                return m.call(c, 0x0b_9b90, 0x0a_218a);
            }
        }
    }
    if pc <= 0x0a_218a {
        c.ebx = logic(c, c.ebx & 0x3ff);
        if c.ebx != 0 {
            c.esi = stack(c, m, 0x18)?;
            push(c, m, c.ebx)?;
            return m.call(c, 0x0a_6430, 0x0a_219c);
        }
    }
    if pc == 0x0a_219c {
        c.esi = stack(c, m, 16)?;
    }
    let mut register = pc == 0x0a_227a;
    if pc <= 0x0a_219c && registration_changed(c, m)? {
        set_low(&mut c.ecx, m.u8(at(c.esi, 0x16c))? >> 6);
        logic8(c, c.ecx as u8 & 1);
        if c.ecx & 1 != 0 {
            c.eax = stack(c, m, 0x18)?;
            return m.call(c, 0x15_e130, 0x0a_227a);
        }
        register = true;
    }
    if register {
        c.eax = word(m, at(c.edi, 0x96))?.into();
        cmp16(c, c.eax as u16, 0xffff);
        if c.eax != 0xffff {
            c.edx = stack(c, m, 0x18)?;
            push(c, m, c.eax)?;
            push(c, m, c.edx)?;
            return m.call(c, 0x15_e050, 0x0a_2294);
        }
    }
    c.eax = stack(c, m, 0x1c)?;
    logic8(c, (c.eax >> 8) as u8 & 0x20);
    if c.eax & AMMO != 0 {
        apply_ammo(c, m)?;
    }
    restore(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 16)
}

fn registration_changed(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.ecx = stack(c, m, 0x1c)?;
    c.eax = c.ecx & FLAGS;
    if c.ecx & (FLAGS | REGISTRATION) == 0 {
        return Ok(false);
    }
    c.edx = m.u32(OBJECTS)?;
    c.edx = m.u32(at(c.edx, 0x44))?;
    c.edx = m.u32(at(c.edx, at(c.ebp, 8)))?;
    c.edx = m.u32(c.edx)?;
    c.ebx = m.u32(TAGS)?;
    c.edx = m.u32(at(c.ebx, ((c.edx & 0xffff) << 4) + 8))?;
    if word(m, at(c.edx, 0x290))? == 0 {
        return Ok(false);
    }
    if c.eax != 0 {
        let flags = at(c.esi, 0x16d);
        for bit in [1, 2, 4, 8] {
            let set = m.u8(at(c.edi, 0x94))? & bit;
            m.set_u8(flags, (m.u8(flags)? & !bit) | set)?;
        }
    }
    if c.ecx & REGISTRATION == 0 {
        return Ok(false);
    }
    set_low_word(&mut c.eax, word(m, at(c.esi, 0x17e))?);
    Ok(c.eax as u16 != word(m, at(c.edi, 0x96))?)
}

fn apply_ammo(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.eax = m.u32(c.esi)?;
    c.ecx = m.u32(TAGS)?;
    c.edx = m.u32(at(c.edi, 0x9c))?;
    c.eax = m.u32(at(c.ecx, ((c.eax & 0xffff) << 4) + 8))?;
    m.set_u32(at(c.esi, 0x184), c.edx)?;
    c.ecx = m.u32(at(c.eax, 0x2c0))?;
    logic(c, c.ecx);
    if c.ecx as i32 <= 0 {
        return Ok(());
    }
    c.eax = m.u32(at(c.eax, 0x2c4))?;
    set_low_word(&mut c.ecx, word(m, at(c.edi, 0x98))?);
    let max = word(m, at(c.eax, 10))?;
    cmp16(c, c.ecx as u16, max);
    if c.ecx as i16 > max as i16 {
        return Ok(());
    }
    set_low_word(&mut c.edx, word(m, at(c.edi, 0x9a))?);
    let max = word(m, at(c.eax, 12))?;
    cmp16(c, c.edx as u16, max);
    if c.edx as i16 <= max as i16 {
        set_word(m, at(c.esi, 0x22c), c.ecx as u16)?;
        set_low_word(&mut c.eax, word(m, at(c.edi, 0x9a))?);
        set_word(m, at(c.esi, 0x22a), c.eax as u16)?;
    }
    Ok(())
}
