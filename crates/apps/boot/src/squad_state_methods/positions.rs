use super::*;

const EMPTY: u32 = 0x470fa0;
const RESERVATIONS: u32 = 0x557c6c;
const CURRENT: u32 = 0x418;

pub(super) fn hash_position(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.eax = (m.u32(sp(c, 4))? & 0xff) << 2;
    logic_flags(c, c.eax);
    c.eflags_defined &= !0x800;
    m.ret(c, 4)
}

pub(super) fn compare_positions(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.ecx = m.u32(sp(c, 4))?;
    c.edx = m.u32(sp(c, 8))?;
    c.eax = equal(c, c.ecx, c.edx).into();
    m.ret(c, 8)
}

/// Four discarded positions form a ring. On a hit, only a hard discard
/// can replace the existing kind. The signed remainder also handles -1.
pub(super) fn discard(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.ecx = m.u32(EMPTY)?;
    push(c, m, c.ebp)?;
    c.ebp = m.u32(sp(c, 8))?;
    if !equal(c, c.ebp, c.ecx) {
        c.ecx = m.u32(ACTORS)?;
        c.edx = m.u32(at(c.ecx, 0x44))?;
        c.eax = offset(c, c.eax, ACTOR);
        c.eax = add(c, c.eax, c.edx);
        c.ecx = c.eax;
        push(c, m, c.esi)?;
        c.esi = at(c.ecx, 0x400);
        push(c, m, c.edi)?;
        byte(&mut c.edx, 1);
        c.eax = c.esi;
        c.edi = 4;
        while c.edi != 0 {
            if equal(c, c.ebp, m.u32(at(c.eax, 2))?) {
                byte(&mut c.edx, 0);
                if !flags8(c, c.ebx as u8) {
                    m.set_u8(c.eax, 0)?;
                }
            }
            c.eax = add(c, c.eax, 6);
            c.edi -= 1;
        }
        if flags8(c, c.edx as u8) {
            let previous = short(m, at(c.ecx, 0x3fe))? as i32;
            c.eax = ((previous + 1) % 4) as u32;
            logic_flags(c, c.eax);
            if previous + 1 < 0 {
                inc_flags(c, c.eax.wrapping_sub(1));
            }
            set_word(m, at(c.ecx, 0x3fe), c.eax)?;
            c.edx = c.eax.wrapping_mul(3);
            m.set_u8(at(c.esi, c.edx.wrapping_mul(2)), c.ebx as u8)?;
            c.eax = short(m, at(c.ecx, 0x3fe))?.wrapping_mul(3);
            m.set_u32(at(at(c.esi, c.eax.wrapping_mul(2)), 2), c.ebp)?;
        }
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
    }
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

/// The reservation table stores a payload of configurable size. REP
/// transfers a dword at a time followed by up to three bytes. Retain
/// direction, partial progress and the original source on a write fault.
fn copy(c: &mut CpuAbi, m: &mut Guest, width: u32) -> Result<bool, GuestFault> {
    let delta = if c.eflags & 0x400 == 0 {
        width
    } else {
        width.wrapping_neg()
    };
    for _ in 0..c.ecx.min(WALK) {
        if width == 4 {
            m.set_u32(c.edi, m.u32(c.esi)?)?;
        } else {
            m.set_u8(c.edi, m.u8(c.esi)?)?;
        }
        c.esi = at(c.esi, delta);
        c.edi = at(c.edi, delta);
        c.ecx -= 1;
    }
    Ok(c.ecx == 0)
}

fn payload_size(c: &mut CpuAbi, size: u32) {
    c.ecx = size >> 2;
    logic_flags(c, c.ecx);
    c.eflags |= (size >> 1) & 1;
    c.eflags_defined &= !0x800;
}

fn tail_bytes(c: &mut CpuAbi, m: &mut Guest, size: u32) -> Result<(), GuestFault> {
    c.ecx = size & 3;
    logic_flags(c, c.ecx);
    copy(c, m, 1)?;
    Ok(())
}

pub(super) fn owner(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x262a30 {
        push(c, m, c.ecx)?;
        c.eax = m.u32(sp(c, 8))?;
        for v in [c.ebx, c.esi, c.edi] {
            push(c, m, v)?;
        }
        c.edi = m.u32(RESERVATIONS)?;
        c.esi = NONE;
        logic_flags(c, NONE);
        push(c, m, c.eax)?;
        m.set_u32(sp(c, 16), NONE)?;
        c.ebx = c.edi;
        return m.call(c, 0x13e2d0, 0x262a4d);
    }
    let mut found = pc == 0x262a68;
    if !found && test(c, c.eax) {
        c.ecx = sp(c, 12);
        if test(c, c.ecx) {
            c.edx = m.u32(at(c.ebx, 0x28))?;
            payload_size(c, c.edx);
            c.esi = at(c.eax, 12);
            c.edi = sp(c, 12);
            found = true;
        }
    }
    if found {
        if !copy(c, m, 4)? {
            return Ok(TransferAbi::resume(0x262a68));
        }
        tail_bytes(c, m, c.edx)?;
        c.eax = m.u32(sp(c, 12))?;
        c.edi = pop(c, m)?;
    } else {
        c.edi = pop(c, m)?;
        c.eax = c.esi;
    }
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 4)
}

/// Remove the actor's old reservation, displace the new position's owner,
/// then replace the payload in place or insert a new key.
pub(super) fn set_position(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x2628f0 {
        push(c, m, c.ecx)?;
        c.eax = m.u32(sp(c, 8))?;
        c.ecx = m.u32(ACTORS)?;
        c.edx = m.u32(at(c.ecx, 0x44))?;
        c.ecx = m.u32(EMPTY)?;
        c.eax = offset(c, c.eax, ACTOR);
        push(c, m, c.ebp)?;
        c.eax = add(c, c.eax, c.edx);
        push(c, m, c.esi)?;
        c.esi = c.eax;
        c.eax = m.u32(at(c.esi, CURRENT))?;
        let empty = equal(c, c.eax, c.ecx);
        push(c, m, c.edi)?;
        m.set_u32(sp(c, 12), c.esi)?;
        if !empty {
            c.edi = m.u32(RESERVATIONS)?;
            push(c, m, c.eax)?;
            return m.call(c, 0x13e320, 0x262930);
        }
    }
    if matches!(pc, 0x2628f0 | 0x262930) {
        c.ebp = m.u32(sp(c, 24))?;
        if !equal(c, c.ebp, m.u32(EMPTY)?) {
            c.edi = m.u32(RESERVATIONS)?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            m.set_u32(sp(c, 32), NONE)?;
            c.ebx = c.edi;
            return m.call(c, 0x13e2d0, 0x262957);
        }
        c.edi = pop(c, m)?;
        m.set_u32(at(c.esi, CURRENT), c.ebp)?;
        c.esi = pop(c, m)?;
    } else if matches!(pc, 0x262957 | 0x262978) {
        let mut found = pc == 0x262978;
        if !found && test(c, c.eax) {
            c.edx = sp(c, 28);
            if test(c, c.edx) {
                c.ecx = m.u32(at(c.ebx, 0x28))?;
                c.esi = at(c.eax, 12);
                c.eax = c.ecx;
                payload_size(c, c.eax);
                c.edi = c.edx;
                found = true;
            }
        }
        if found {
            if !copy(c, m, 4)? {
                return Ok(TransferAbi::resume(0x262978));
            }
            tail_bytes(c, m, c.eax)?;
            c.eax = m.u32(sp(c, 28))?;
            if !equal(c, c.eax, NONE) {
                c.ecx = m.u32(ACTORS)?;
                c.edx = m.u32(at(c.ecx, 0x44))?;
                c.ecx = m.u32(EMPTY)?;
                c.eax = offset(c, c.eax, ACTOR);
                m.set_u32(at(at(c.eax, c.edx), CURRENT), c.ecx)?;
                c.edi = m.u32(RESERVATIONS)?;
                push(c, m, c.ebp)?;
                c.esi = c.edi;
                return m.call(c, 0x13e2d0, 0x2629b9);
            }
            c.esi = m.u32(sp(c, 16))?;
        }
        c.ebx = m.u32(RESERVATIONS)?;
        c.ecx = sp(c, 24);
        push(c, m, c.ecx)?;
        c.eax = c.ebp;
        return m.call(c, 0x13e270, 0x2629fd);
    } else if pc == 0x2629fd {
        c.ebx = pop(c, m)?;
        c.edi = pop(c, m)?;
        m.set_u32(at(c.esi, CURRENT), c.ebp)?;
        c.esi = pop(c, m)?;
    } else if pc == 0x2629b9 && !test(c, c.eax) {
        c.edx = m.u32(sp(c, 16))?;
        c.ebx = pop(c, m)?;
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        m.set_u32(at(c.edx, CURRENT), c.ebp)?;
    } else {
        if pc == 0x2629b9 {
            c.edx = m.u32(at(c.esi, 0x28))?;
            payload_size(c, c.edx);
            c.edi = at(c.eax, 12);
            c.eax = m.u32(sp(c, 16))?;
            c.esi = sp(c, 24);
        }
        if !copy(c, m, 4)? {
            return Ok(TransferAbi::resume(0x2629d0));
        }
        c.ecx = c.edx;
        c.ebx = pop(c, m)?;
        tail_bytes(c, m, c.ecx)?;
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        m.set_u32(at(c.eax, CURRENT), c.ebp)?;
    }
    c.ebp = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 8)
}

pub(super) fn change_position(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x2626b0 {
        c.eax = m.u32(EMPTY)?;
        push(c, m, c.ebx)?;
        c.ebx = m.u32(sp(c, 8))?;
        push(c, m, c.ebp)?;
        c.ebp = m.u32(sp(c, 16))?;
        push(c, m, c.esi)?;
        c.esi = m.u32(ACTORS)?;
        c.edx = m.u32(at(c.esi, 0x44))?;
        push(c, m, c.edi)?;
        c.edi = offset(c, c.ebx, ACTOR);
        c.edi = add(c, c.edi, c.edx);
        if equal(c, c.ebp, c.eax) {
            push(c, m, c.ebx)?;
            return m.call(c, 0x1f4280, 0x2626e4);
        }
        c.ecx = m.u32(at(c.edi, CURRENT))?;
        if !equal(c, c.ecx, c.eax) && !equal(c, c.ecx, c.ebp) {
            c.eax = m.u32(sp(c, 20))?;
            push(c, m, c.ecx)?;
            byte(&mut c.ebx, 1);
            return m.call(c, 0x262800, 0x262717);
        }
    }
    if pc == 0x2626e4 {
        c.eax = m.u32(EMPTY)?;
        push(c, m, c.eax)?;
        push(c, m, c.ebx)?;
        return m.call(c, 0x2628f0, 0x2626f0);
    }
    if matches!(pc, 0x2626b0 | 0x262717) {
        if pc == 0x262717 {
            c.ebx = m.u32(sp(c, 20))?;
        }
        c.eax = m.u32(sp(c, 28))?;
        if !equal(c, c.eax, NONE) {
            return m.call(c, 0x16bae0, 0x262729);
        }
    }
    if pc == 0x262729 && test(c, c.eax) {
        c.esi = m.u32(sp(c, 28))?;
        push(c, m, c.esi)?;
        return m.call(c, 0x1f4280, 0x262737);
    }
    if pc == 0x262737 {
        c.edx = m.u32(EMPTY)?;
        push(c, m, c.edx)?;
        push(c, m, c.esi)?;
        return m.call(c, 0x2628f0, 0x262744);
    }
    if matches!(pc, 0x2626b0 | 0x262717 | 0x262729 | 0x262744 | 0x262753) {
        if pc != 0x262753 && !equal(c, m.u32(at(c.edi, CURRENT))?, c.ebp) {
            push(c, m, c.ebp)?;
            push(c, m, c.ebx)?;
            return m.call(c, 0x2628f0, 0x262753);
        }
        byte(&mut c.ebx, m.u8(at(c.esp, 36))?);
        if pc == 0x262753 {
            let enabled = !flags8(c, c.ebx as u8);
            byte(&mut c.eax, enabled.into());
            m.set_u8(at(c.edi, 0x3f0), c.eax as u8)?;
            m.set_u8(at(c.edi, 0x3f1), 0)?;
        }
        if low(c, m.u8(sp(c, 40))?) {
            push(c, m, c.ebp)?;
            return m.call(c, 0x262b40, 0x26277d);
        }
    }
    if pc == 0x26277d && test(c, c.eax) {
        let flags = word(m, at(c.eax, 14))?;
        half(&mut c.eax, flags);
        // The two position flags select one of three action types.
        let (kind, actor, deadline) = if test(c, c.eax & 0x20) {
            c.eax = m.u32(sp(c, 32))?;
            c.ecx = m.u32(sp(c, 20))?;
            (6, c.ecx, c.eax)
        } else if !test(c, c.eax & 0x40) {
            c.eax = m.u32(sp(c, 32))?;
            c.edx = m.u32(sp(c, 20))?;
            (5, c.edx, c.eax)
        } else {
            c.ecx = m.u32(sp(c, 32))?;
            c.eax = m.u32(sp(c, 20))?;
            (4, c.eax, c.ecx)
        };
        let enabled = c.ebx as u8 != 0;
        let bl = c.ebx as u8;
        sub_flags(c, 0, bl.into(), 8);
        byte(&mut c.ebx, bl.wrapping_neg());
        push(c, m, u32::from(kind == 5))?;
        c.ebx = if enabled { deadline } else { 0 };
        logic_flags(c, c.ebx);
        for v in [c.ebx, c.ebp, kind, actor] {
            push(c, m, v)?;
        }
        return m.call(c, 0x1f46f0, 0x2627d5);
    }
    if pc == 0x26277d || (pc == 0x2627d5 && !test_al(c)) {
        c.ecx = m.u32(EMPTY)?;
        c.edx = m.u32(sp(c, 20))?;
        push(c, m, c.ecx)?;
        push(c, m, c.edx)?;
        return m.call(c, 0x2628f0, 0x2627ea);
    }
    c.eax = m.u32(at(c.edi, CURRENT))?;
    restore_saved(c, m)?;
    m.ret(c, 24)
}

/// Both evaluator tables pair a signed word mask with a function address.
/// The context's first byte selects the bit. Post-evaluation stops on AL=0.
pub(super) fn pre_evaluate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x260060 {
        c.eax = m.u32(0x44ad94)?;
        let any = test(c, c.eax);
        push(c, m, c.ebp)?;
        c.ebp = m.u32(sp(c, 12))?;
        if !any {
            c.ebp = pop(c, m)?;
            return m.ret(c, 8);
        }
        push(c, m, c.esi)?;
        c.esi = 0x44ad94;
    }
    let mut budget = WALK;
    let mut advance = pc == 0x26008f;
    loop {
        if advance {
            c.eax = m.u32(at(c.esi, 8))?;
            c.esi = at(c.esi, 8);
            if !test(c, c.eax) {
                break;
            }
        }
        if budget == 0 {
            return Ok(TransferAbi::resume(0x260074));
        }
        budget -= 1;
        byte(&mut c.ecx, m.u8(c.edi)?);
        c.eax = 1u32.wrapping_shl(c.ecx);
        c.ecx = short(m, c.esi.wrapping_sub(4))?;
        if test(c, c.ecx & c.eax) {
            c.edx = m.u32(sp(c, 12))?;
            for v in [c.ebx, c.ebp, c.edi, c.edx] {
                push(c, m, v)?;
            }
            return m.call(c, m.u32(c.esi)?, 0x26008f);
        }
        advance = true;
    }
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 8)
}

pub(super) fn post_evaluate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x2600a0 {
        push(c, m, c.ebp)?;
        push(c, m, c.esi)?;
        byte(&mut c.eax, 1);
        c.esi = 0x44adf4;
    }
    let mut budget = WALK;
    let mut advance = pc == 0x2600d0;
    loop {
        if advance {
            c.esi = at(c.esi, 8);
            if !test_al(c) {
                break;
            }
        }
        if budget == 0 {
            return Ok(TransferAbi::resume(0x2600b0));
        }
        budget -= 1;
        c.edx = m.u32(c.esi)?;
        if !test(c, c.edx) {
            break;
        }
        byte(&mut c.ecx, m.u8(c.edi)?);
        c.ebp = 1u32.wrapping_shl(c.ecx);
        c.ecx = short(m, c.esi.wrapping_sub(4))?;
        if test(c, c.ecx & c.ebp) {
            c.eax = m.u32(sp(c, 12))?;
            for v in [c.ebx, c.edi, c.eax] {
                push(c, m, v)?;
            }
            return m.call(c, c.edx, 0x2600d0);
        }
        advance = true;
    }
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn forced_evaluation(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x260160 {
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.ebx = c.eax;
        c.eax = m.u32(0x4e0348)?;
        c.ebp = m.u32(at(c.eax, 0xc4))?;
        push(c, m, c.edi)?;
        c.edi = c.ecx;
        c.edx = 0;
        c.ecx = 0;
        sub_flags(c, c.ebp, 0, 32);
        if c.ebp as i32 > 0 {
            c.ecx = m.u32(at(c.eax, 0xc8))?;
        }
        c.xmm[0] = [0; 16];
        m.set_u32(at(c.ebx, 0x54), 0)?;
        m.set_u32(at(c.ebx, 0x50), 0)?;
        m.set_u8(at(c.ebx, 0x4c), 1)?;
        m.set_u8(at(c.ebx, 0x4d), 0)?;
        if m.u8(at(c.edi, 0x56))? == 0 {
            let valid = if c.ecx == 0 {
                false
            } else {
                c.eax = m.u32(c.ebx)?;
                c.eax = m.u32(at(c.eax, 20))?;
                (c.eax as i32) >= 0 && (c.eax as i32) < m.u32(c.ecx)? as i32
            };
            if !valid {
                m.set_u8(at(c.ebx, 0x4c), 0)?;
                m.set_u8(at(c.ebx, 0x4d), 1)?;
            }
        }
        let eligible = m.u8(at(c.ebx, 0x4c))?;
        sub_flags(c, eligible.into(), 0, 8);
        if eligible != 0 {
            push(c, m, 1)?;
            push(c, m, c.esi)?;
            return m.call(c, 0x260060, 0x2601be);
        }
    } else if pc == 0x2601e3 {
        m.set_u8(at(c.ebx, 0x4c), c.eax as u8)?;
    } else {
        let eligible = pc == 0x2601d7 || low(c, m.u8(at(c.ebx, 0x4c))?);
        if eligible {
            if pc != 0x2601d7 && low(c, m.u8(at(c.edi, 0x618))?) {
                for v in [c.ebx, c.edi, c.esi] {
                    push(c, m, v)?;
                }
                return m.call(c, 0x25f7b0, 0x2601d7);
            }
            c.ecx = m.u32(at(c.ebx, 0x54))?;
            push(c, m, c.esi)?;
            m.set_u32(at(c.ebx, 0x50), c.ecx)?;
            return m.call(c, 0x2600a0, 0x2601e3);
        }
    }
    byte(&mut c.eax, m.u8(at(c.ebx, 0x4c))?);
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

/// The stack probe allocates the 512 candidate rows at their retail
/// stride (0x78). Selection returns the sentinel immediately for actors
/// whose firing positions are disabled.
pub(super) fn select(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x2605d0 => {
            c.eax = 0xf000;
            return m.call(c, 0x320560, 0x2605da);
        }
        0x2605da => {
            c.eax = m.u32(ACTORS)?;
            c.ecx = m.u32(at(c.eax, 0x44))?;
            push(c, m, c.esi)?;
            c.esi = offset(c, c.edi, ACTOR);
            byte(&mut c.eax, m.u8(at(at(c.esi, c.ecx), 7))?);
            c.esi = add(c, c.esi, c.ecx);
            if !test_al(c) {
                push(c, m, c.ebx)?;
                push(c, m, c.edi)?;
                return m.call(c, 0x261510, 0x260611);
            }
            c.eax = m.u32(EMPTY)?;
        }
        0x260611 => {
            if low(c, m.u8(at(c.esi, 0x220))?) {
                m.set_u8(at(c.esi, 0x3f2), 1)?;
            }
            push(c, m, c.ebx)?;
            push(c, m, 512)?;
            c.ecx = sp(c, 12);
            push(c, m, c.ecx)?;
            push(c, m, c.edi)?;
            return m.call(c, 0x261d20, 0x260633);
        }
        0x260633 => {
            c.edx = m.u32(sp(c, 0xf014))?;
            c.ecx = m.u32(sp(c, 0xf010))?;
            push(c, m, c.edx)?;
            c.edx = m.u32(sp(c, 0xf010))?;
            push(c, m, c.ecx)?;
            c.ecx = m.u32(sp(c, 0xf010))?;
            for v in [c.edx, c.ecx, c.eax] {
                push(c, m, v)?;
            }
            c.edx = sp(c, 24);
            for v in [c.edx, c.ebx, c.edi] {
                push(c, m, v)?;
            }
            return m.call(c, 0x260670, 0x260660);
        }
        0x260660 => {}
        _ => unreachable!(),
    }
    c.esi = pop(c, m)?;
    release(c, 0xf000);
    m.ret(c, 16)
}
