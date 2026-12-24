//! Search, retreat, pursuit, self-preservation, cover, turret and stalk
//! behaviours. `pc` is the entry or a return from a call.

use super::*;

/// `0x1b5470`.
pub(super) fn search_retreat_impulse(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1b_5482 {
        push(c, m, c.esi)?;
        c.esi = local(c, m, 8)?;
        push(c, m, c.edi)?;
        c.edi = m.u32(NEXT_DONE)?;
        return call(c, m, &[c.esi], 0x1a_fde0, 0x1b_5482);
    }
    cmp16(c, c.eax as u16, 3);
    if c.eax as i16 >= 3 {
        c.eax = m.u32(0x46_efa0)?;
        c.ecx = m.u32(at(c.eax, 8))?;
        let unused = m.u32(UNUSED)?;
        cmp(c, c.ecx, unused);
        if c.ecx == unused {
            c.edx = m.u32(ACTORS)?;
            c.eax = m.u32(at(c.edx, 0x44))?;
            c.esi = offset(c, c.esi, ACTOR_STRIDE);
            m.set_u8(at(at(c.esi, c.eax), 0x222), 1)?;
            c.edi = pop(c, m)?;
            c.eax = 0x46;
            c.esi = pop(c, m)?;
            return m.ret(c, 8);
        }
    }
    low16(&mut c.eax, c.edi as u16);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1b5ee0`.
pub(super) fn postsearch_next(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1b_5ef2 {
        push(c, m, c.esi)?;
        c.esi = local(c, m, 8)?;
        push(c, m, c.edi)?;
        c.edi = m.u32(NEXT_STAY)?;
        return call(c, m, &[c.esi], 0x1b_5a20, 0x1b_5ef2);
    }
    test16(c, c.eax as u16);
    if c.eax as i16 > 0 {
        c.edi = pop(c, m)?;
        c.eax = 0x22;
    } else {
        c.eax = m.u32(ACTORS)?;
        c.ecx = m.u32(at(c.eax, 0x44))?;
        low16(&mut c.eax, word(m, NEXT_DONE)?);
        c.esi = offset(c, c.esi, ACTOR_STRIDE);
        let mode = word(m, at(at(c.esi, c.ecx), 0x504))?;
        cmp16(c, mode, 2);
        if mode != 2 {
            low16(&mut c.eax, c.edi as u16);
        }
        c.edi = pop(c, m)?;
    }
    c.esi = pop(c, m)?;
    m.ret(c, 12)
}

/// `0x1b60d0`: EAX the prop, BP and DI the area.
pub(super) fn pursuit_set_area(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1b_60e4 {
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.ebp = local(c, m, 12)?;
        push(c, m, c.esi)?;
        c.esi = c.eax;
        push(c, m, c.edi)?;
        push(c, m, c.ebp)?;
        c.ecx = c.esi;
        logic(c, 0);
        low8(&mut c.ebx, 0);
        return m.call(c, 0x1b_6070, 0x1b_60e4);
    }
    test8(c, c.eax as u8);
    let set = c.eax as u8 == 0;
    if set {
        c.eax = m.u32(PROPS)?;
        c.ecx = m.u32(at(c.eax, 0x44))?;
        c.esi = offset(c, c.esi, 0xc4);
        c.esi = add(c, c.esi, c.ecx);
        set_word(m, at(c.esi, 0x54), c.ebp as u16)?;
        set_word(m, at(c.esi, 0x56), c.edi as u16)?;
    }
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low8(&mut c.eax, if set { 1 } else { c.ebx as u8 });
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x1b75b0`.
pub(super) fn self_preservation_next(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = local(c, m, 4)?;
    c.edx = m.u32(ACTORS)?;
    c.eax = m.u32(NEXT_DONE)?;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    push(c, m, c.esi)?;
    c.esi = m.u32(at(c.edx, 0x44))?;
    c.edx = m.u32(at(at(c.ecx, c.esi), 0x338))?;
    c.ecx = add(c, c.ecx, c.esi);
    cmp(c, c.edx, NONE);
    if c.edx != NONE {
        push(c, m, c.ebx)?;
        low8(&mut c.ebx, m.u8(at(c.ecx, 0x225))?);
        test8(c, c.ebx as u8);
        if c.ebx as u8 == 0 {
            c.ecx = local(c, m, 0x10)?;
            low8(&mut c.ebx, m.u8(at(c.ecx, 13))?);
            test8(c, c.ebx as u8);
            if c.ebx as u8 == 0 {
                c.ecx = records(m, REFS)?;
                c.edx = offset(c, c.edx, REF_STRIDE);
                let state = word(m, at(at(c.edx, c.ecx), 0x18))?;
                cmp16(c, state, 1);
                if state == 1 {
                    low16(&mut c.eax, word(m, NEXT_STAY)?);
                }
            } else if flees(c, m)? {
                c.ebx = pop(c, m)?;
                c.eax = 0x36;
                c.esi = pop(c, m)?;
                return m.ret(c, 12);
            }
        }
        c.ebx = pop(c, m)?;
    }
    c.esi = pop(c, m)?;
    m.ret(c, 12)
}

/// Whether behaviour 54 may run, from `0x1b75f3`.
fn flees(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    c.ecx = m.u32(0x46_ef90)?;
    c.edx = m.u32(at(c.ecx, 8))?;
    let unused = m.u32(UNUSED)?;
    cmp(c, c.edx, unused);
    if c.edx == unused {
        return Ok(false);
    }
    c.edx = m.u32(at(c.ecx, 4))?;
    c.ecx = m.u32(0x4e_e4ec)?;
    c.edx = logic(c, c.edx & c.ecx);
    cmp(c, c.edx, c.ecx);
    if c.edx != c.ecx {
        return Ok(false);
    }
    c.ecx = m.u32(0x55_7c44)? >> 22;
    let bit = c.ecx as u8 & 1;
    test8(c, bit);
    Ok(bit != 0)
}

/// `0x1b76d0`.
pub(super) fn self_preservation_decide(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1b_7714 {
        c.eax = local(c, m, 4)?;
        c.ecx = m.u32(ACTORS)?;
        c.edx = m.u32(at(c.ecx, 0x44))?;
        push(c, m, c.esi)?;
        c.esi = c.eax;
        c.esi = offset(c, c.esi, ACTOR_STRIDE);
        low8(&mut c.ecx, m.u8(at(at(c.esi, c.edx), 0x225))?);
        c.esi = add(c, c.esi, c.edx);
        test8(c, c.ecx as u8);
        if c.ecx as u8 != 0 {
            low16(&mut c.eax, word(m, NEXT_DONE)?);
            c.esi = pop(c, m)?;
            return m.ret(c, 12);
        }
        c.edx = local(c, m, 0x10)?;
        push(c, m, c.edi)?;
        c.edi = local(c, m, 0x10)?;
        return call(c, m, &[c.edx, c.edi, c.eax], 0x1a_79e0, 0x1b_7714);
    }
    let done = word(m, NEXT_DONE)?;
    cmp16(c, c.eax as u16, done);
    if c.eax as u16 == done {
        c.eax = sx(c.edi as u16);
        c.eax = shl(c, c.eax, 6);
        m.set_u8(at(at(c.eax, c.esi), 0x9d), 1)?;
        c.eax = 2;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 12)
}

/// `0x1b7c70`: counts down, then asks the unit for request 32.
pub(super) fn suppress_update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1b_7cba {
        c.ecx = local(c, m, 8)?;
        c.eax = logic(c, 0);
        let left = word(m, at(c.ecx, 0x20))?;
        low16(&mut c.eax, left);
        test16(c, left);
        if left as i16 > 0 {
            c.eax = dec(c, c.eax);
            test16(c, c.eax as u16);
            set_word(m, at(c.ecx, 0x20), c.eax as u16)?;
            if c.eax as u16 == 0 {
                c.eax = local(c, m, 4)?;
                c.ecx = m.u32(ACTORS)?;
                c.edx = m.u32(at(c.ecx, 0x44))?;
                c.eax = offset(c, c.eax, ACTOR_STRIDE);
                c.eax = m.u32(at(at(c.eax, c.edx), 0x18))?;
                cmp(c, c.eax, NONE);
                if c.eax != NONE {
                    let words = [0, NONE, NONE, NONE, c.eax, 0x20];
                    return call(c, m, &words, 0x20_ba60, 0x1b_7cba);
                }
            }
        }
    }
    m.ret(c, 8)
}

/// `0x1bf480`.
pub(super) fn coverfriend_desire(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_f4a7 => {
            test16(c, c.eax as u16);
            if c.eax as u16 != 0 {
                c.ecx = logic(c, 0);
                low16(&mut c.ecx, word(m, at(c.esi, 0x3d0))?);
                c.eax = c.edi;
                push(c, m, c.ecx)?;
                c.ecx = m.u32(at(c.esi, 0x3cc))?;
                return m.call(c, 0x1b_f3f0, 0x1b_f4c3);
            }
        }
        0x1b_f4c3 => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.edi = pop(c, m)?;
                c.esi = pop(c, m)?;
                c.eax = 3;
                c.ebx = pop(c, m)?;
                return m.ret(c, 4);
            }
        }
        _ => {
            c.eax = m.u32(ACTORS)?;
            c.ecx = m.u32(at(c.eax, 0x44))?;
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = local(c, m, 0x10)?;
            c.esi = c.edi;
            c.esi = offset(c, c.esi, ACTOR_STRIDE);
            push(c, m, c.edi)?;
            c.ebx = logic(c, 0);
            c.esi = add(c, c.esi, c.ecx);
            return m.call(c, 0x1b_7920, 0x1b_f4a7);
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    low16(&mut c.eax, c.ebx as u16);
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x1bf590`.
pub(super) fn coverfriend_next(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1b_f5ae {
        c.eax = local(c, m, 8)?;
        c.ecx = logic(c, 0);
        low16(&mut c.ecx, word(m, at(c.eax, 12))?);
        push(c, m, c.esi)?;
        c.esi = m.u32(NEXT_DONE)?;
        push(c, m, c.ecx)?;
        c.ecx = m.u32(at(c.eax, 0x10))?;
        c.eax = local(c, m, 12)?;
        return m.call(c, 0x1b_f3f0, 0x1b_f5ae);
    }
    let kept = c.eax as u8 != 0;
    test8(c, c.eax as u8);
    low16(&mut c.eax, word(m, NEXT_STAY)?);
    if !kept {
        low16(&mut c.eax, c.esi as u16);
    }
    c.esi = pop(c, m)?;
    m.ret(c, 12)
}

/// `0x1c1080`: ESI the turret, EDI the control block.
pub(super) fn deploy_turret_setup(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1c_1087 {
        c.edx = c.esi;
        return m.call(c, 0x25_ab50, 0x1c_1087);
    }
    test8(c, c.eax as u8);
    if c.eax as u8 != 0 {
        m.set_u8(at(c.edi, 0x21), 1)?;
        m.set_u32(at(c.edi, 0x24), c.esi)?;
    }
    m.ret(c, 0)
}

/// `0x1c1540`: ECX the actor.
pub(super) fn handle_deployed_turret(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1c_1564 {
        c.eax = m.u32(ACTORS)?;
        c.edx = m.u32(at(c.eax, 0x44))?;
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        c.esi = offset(c, c.esi, ACTOR_STRIDE);
        push(c, m, c.edi)?;
        c.edi = 0x82;
        c.esi = add(c, c.esi, c.edx);
        return m.call(c, 0x1a_6fe0, 0x1c_1564);
    }
    c.eax = sx(c.eax as u16);
    cmp(c, c.eax, NONE);
    if c.eax != NONE {
        c.ecx = local(c, m, 12)?;
        c.eax = shl(c, c.eax, 6);
        m.set_u32(at(at(c.eax, c.esi), 0xa0), c.ecx)?;
    }
    c.edi = pop(c, m)?;
    m.set_u8(at(c.esi, 0x22a), 0)?;
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x1c15c0`.
pub(super) fn stalk_activate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1c_162d {
        c.ecx = m.u32(ACTORS)?;
        c.edx = m.u32(at(c.ecx, 0x44))?;
        push(c, m, c.ebx)?;
        c.ebx = local(c, m, 8)?;
        c.eax = c.ebx;
        c.eax = offset(c, c.eax, ACTOR_STRIDE);
        c.eax = add(c, c.eax, c.edx);
        c.ecx = logic(c, 0);
        m.set_u8(at(c.eax, 0x50c), 0)?;
        c.edx = logic(c, NONE);
        m.set_u32(at(c.eax, 0x5ac), NONE)?;
        set_word(m, at(c.eax, 0x5b0), 0xffff)?;
        c.edx = local(c, m, 12)?;
        for field in [0x5b4, 0x5b6, 0x4ac, 0x504] {
            set_word(m, at(c.eax, field), 0)?;
        }
        m.set_u8(at(c.edx, 0x10), 0)?;
        c.ecx = m.u32(at(c.eax, 0x338))?;
        m.set_u32(at(c.edx, 12), c.ecx)?;
        m.set_u8(at(c.eax, 0x354), 1)?;
        return m.call(c, 0x26_5cb0, 0x1c_162d);
    }
    low8(&mut c.eax, 1);
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}
