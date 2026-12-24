use super::*;

/// Player profiles, statistics, team records and machine references
/// occupy noncontiguous regions of the fixed-size snapshot.
const BLOCKS: [(u32, u32, u32); 4] = [
    (16, RESULT_PLAYERS, 0x290),
    (0xbd0, RESULT_STATS, 0x1010),
    (0xa50, RESULT_TEAMS, 0x60),
    (0x4c10, MACHINES, 0x2c),
];

pub(super) fn snapshot(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.eax = 0;
    logic_flags(c, 0);
    c.ecx = 0x1330;
    c.edi = c.edx;
    fill(c, m)?;
    let started = load_al(c, m, 0x511020)?;
    m.set_u8(at(c.edx, 1), c.eax as u8)?;
    if started {
        c.ecx = m.u32(0x511024)?;
        m.set_u32(at(c.edx, 4), c.ecx)?;
    }
    let ended = load_al(c, m, 0x511028)?;
    m.set_u8(at(c.edx, 8), c.eax as u8)?;
    if ended {
        c.eax = m.u32(0x51102c)?;
        m.set_u32(at(c.edx, 12), c.eax)?;
    }
    byte(&mut c.ecx, m.u8(RESULTS + 1)?);
    m.set_u8(c.edx, c.ecx as u8)?;
    for (offset, base, count) in BLOCKS {
        c.ecx = count;
        c.esi = base;
        c.edi = at(c.edx, offset);
        copy(c, m)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn restore(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    byte(&mut c.ecx, m.u8(RESULTS + 1)?);
    if !test(c, c.ecx as i8 as u32) {
        byte(&mut c.ecx, m.u8(at(c.eax, 1))?);
        m.set_u8(0x511020, c.ecx as u8)?;
        c.edx = m.u32(at(c.eax, 4))?;
        push(c, m, c.esi)?;
        m.set_u32(0x511024, c.edx)?;
        byte(&mut c.ecx, m.u8(at(c.eax, 8))?);
        m.set_u8(0x511028, c.ecx as u8)?;
        c.edx = m.u32(at(c.eax, 12))?;
        push(c, m, c.edi)?;
        m.set_u32(0x51102c, c.edx)?;
        for (offset, base, count) in BLOCKS {
            c.esi = at(c.eax, offset);
            c.ecx = count;
            c.edi = base;
            copy(c, m)?;
        }
        let running = cmp8(c, m.u8(c.eax)?, 0);
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        if !running {
            return Ok(TransferAbi::jump(0x196390));
        }
    }
    m.ret(c, 0)
}

pub(super) fn stats(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x1984e0 {
        push(c, m, c.esi)?;
        c.esi = c.eax;
        byte(&mut c.eax, 0);
        test(c, c.esi);
        if c.esi as i32 <= 0 {
            c.esi = pop(c, m)?;
            return m.ret(c, 4);
        }
        for v in [c.ebx, c.ebp, c.edi] {
            push(c, m, v)?
        }
        c.edi = m.u32(sp(c, 20))?;
        c.ebx = c.edx;
        c.edi = sub(c, c.edi, c.edx);
        c.ebx = sub(c, c.ebx, c.ecx);
    }
    for _ in 0..65536 {
        c.edx = at(c.ebx, c.ecx);
        c.ebp = 0;
        logic_flags(c, 0);
        c.ebp = word(m, at(c.edx, c.edi))?;
        c.ebp ^= word(m, c.edx)?;
        let changed = test(c, c.ebp & 0x7fff);
        let high = at(c.ecx, 1);
        let old = m.u8(high)?;
        let marked = if changed { old | 0x80 } else { old & 0x7f };
        m.set_u8(high, marked)?;
        logic_flags(c, marked as i8 as u32);
        if changed {
            c.edx = word(m, c.edx)?;
            c.eax = 0;
            logic_flags(c, 0);
            c.eax = word(m, c.ecx)?;
            c.edx = ((c.edx ^ c.eax) & 0x7fff) ^ c.eax;
            logic_flags(c, c.edx);
            set_word(m, c.ecx, c.edx)?;
            byte(&mut c.eax, 1);
        }
        c.ecx = add(c, c.ecx, 2);
        c.esi = dec(c, c.esi);
        if c.esi == 0 {
            c.edi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
            c.esi = pop(c, m)?;
            return m.ret(c, 4);
        }
    }
    Ok(TransferAbi::resume(0x1984f6))
}

fn header(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.edx = m.u32(sp(c, 12))?;
    reserve(c, 0xcc);
    for v in [c.ebx, c.ebp, c.esi, c.edi] {
        push(c, m, v)?
    }
    c.eax = 0;
    logic_flags(c, 0);
    c.ecx = 0x13ec;
    c.edi = c.edx;
    fill(c, m)?;
    c.ecx = m.u32(sp(c, 0xe4))?;
    for (source, target) in [(1, 0), (0, 8)] {
        let active = load_al(c, m, at(c.ecx, source))?;
        m.set_u8(at(c.edx, target), c.eax as u8)?;
        if active {
            c.eax = m.u32(at(c.ecx, target + 4))?;
            m.set_u32(at(c.edx, target + 4), c.eax)?;
        }
    }
    c.ebp = m.u32(sp(c, 0xe0))?;
    c.edx = add(c, c.edx, 20);
    c.ebp = sub(c, c.ebp, c.ecx);
    c.eax = at(c.ecx, 16);
    m.set_u32(sp(c, 20), c.ebp)?;
    m.set_u32(sp(c, 16), 16)
}

/// A changed presence or standing byte alone needs no full profile.
fn profiles(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    for row in 0..16 {
        if row != 0 {
            c.ebp = m.u32(sp(c, 20))?
        }
        c.ebp = add(c, c.ebp, c.eax);
        c.ecx = 41;
        c.edi = c.ebp;
        c.esi = c.eax;
        c.ebx = 0;
        logic_flags(c, 0);
        let different = !same(c, m, 4)?;
        m.set_u8(c.edx.wrapping_sub(4), different as u8)?;
        if different {
            for offset in [0, 0xa0] {
                byte(&mut c.ecx, m.u8(at(c.eax, offset))?);
                m.set_u8(at(c.edx, offset), c.ecx as u8)?;
            }
            c.ecx = 41;
            c.esi = c.ebp;
            c.edi = sp(c, 56);
            copy(c, m)?;
            for offset in [0, 0xa0] {
                byte(&mut c.ecx, m.u8(at(c.eax, offset))?);
                m.set_u8(sp(c, 56 + offset), c.ecx as u8)?;
            }
            c.ecx = 41;
            c.edi = c.eax;
            c.esi = sp(c, 56);
            c.ebx = 0;
            logic_flags(c, 0);
            if !same(c, m, 4)? {
                c.ecx = 41;
                c.esi = c.eax;
                c.edi = c.edx;
                copy(c, m)?;
                m.set_u8(c.edx.wrapping_sub(3), 1)?;
            }
        }
        c.ecx = m.u32(sp(c, 16))?;
        c.edx = add(c, c.edx, 0xa8);
        c.eax = add(c, c.eax, 0xa4);
        c.ecx = dec(c, c.ecx);
        m.set_u32(sp(c, 16), c.ecx)?;
    }
    Ok(())
}

fn changed_team(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    for n in 0..2 {
        byte(&mut c.ecx, m.u8(at(c.eax, n))?);
        m.set_u8(at(c.ebp, n), c.ecx as u8)?;
    }
    half(&mut c.ecx, word(m, at(c.eax, 2))?);
    set_word(m, at(c.ebp, 2), c.ecx)?;
    for offset in [0, 4, 8, 12] {
        c.ecx = m.u32(at(c.edx, offset))?;
        m.set_u32(sp(c, 32 + offset), c.ecx)?;
    }
    c.ecx = m.u32(at(c.edx, 16))?;
    c.edx = m.u32(at(c.edx, 20))?;
    m.set_u32(sp(c, 48), c.ecx)?;
    byte(&mut c.ecx, m.u8(c.eax)?);
    m.set_u32(sp(c, 52), c.edx)?;
    byte(&mut c.edx, m.u8(at(c.eax, 1))?);
    m.set_u8(sp(c, 32), c.ecx as u8)?;
    half(&mut c.ecx, word(m, at(c.eax, 2))?);
    m.set_u8(sp(c, 33), c.edx as u8)?;
    set_word(m, sp(c, 34), c.ecx)?;
    c.ecx = 6;
    c.edi = c.eax;
    c.esi = sp(c, 32);
    c.edx = 0;
    logic_flags(c, 0);
    if !same(c, m, 4)? {
        c.ecx = c.eax;
        c.esi = m.u32(c.ecx)?;
        c.edx = c.ebp;
        m.set_u32(c.edx, c.esi)?;
        for offset in [4, 8, 12, 16] {
            c.esi = m.u32(at(c.ecx, offset))?;
            m.set_u32(at(c.edx, offset), c.esi)?;
        }
        c.ecx = m.u32(at(c.ecx, 20))?;
        m.set_u32(at(c.edx, 20), c.ecx)?;
        m.set_u8(c.ebp.wrapping_sub(3), 1)?;
    }
    Ok(())
}

fn teams(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.eax = m.u32(sp(c, 0xe4))?;
    c.ebp = m.u32(sp(c, 0xe8))?;
    c.eax = add(c, c.eax, 0xa50);
    c.ebp = add(c, c.ebp, 0xa94);
    m.set_u32(sp(c, 16), 16)?;
    for _ in 0..16 {
        c.edx = add(c, m.u32(sp(c, 20))?, c.eax);
        c.ecx = 6;
        c.edi = c.edx;
        c.esi = c.eax;
        c.ebx = 0;
        logic_flags(c, 0);
        let different = !same(c, m, 4)?;
        m.set_u8(c.ebp.wrapping_sub(4), different as u8)?;
        if different {
            changed_team(c, m)?
        }
        c.ecx = m.u32(sp(c, 16))?;
        c.eax = add(c, c.eax, 24);
        c.ebp = add(c, c.ebp, 28);
        c.ecx = dec(c, c.ecx);
        m.set_u32(sp(c, 16), c.ecx)?;
    }
    c.edx = m.u32(sp(c, 0xe0))?;
    c.esi = m.u32(sp(c, 0xe8))?;
    c.ebx = m.u32(sp(c, 0xe4))?;
    c.edx = add(c, c.edx, 0xc2a);
    c.esi = add(c, c.esi, 0xc50);
    m.set_u32(sp(c, 16), c.edx)?;
    c.ebx = add(c, c.ebx, 0xbd0);
    m.set_u32(sp(c, 24), 16)
}

fn player_stats(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.eax = add(c, m.u32(sp(c, 20))?, c.ebx);
    push(c, m, c.eax)?;
    c.ecx = at(c.esi, 2);
    c.eax = 45;
    c.edx = c.ebx;
    m.call(c, 0x1984e0, 0x19875e)
}
fn weapon_stats(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.eax = add(c, m.u32(sp(c, 20))?, c.edi);
    push(c, m, c.eax)?;
    c.ecx = at(c.ebp, 2);
    c.eax = 7;
    c.edx = c.edi;
    m.call(c, 0x1984e0, 0x1987a6)
}
fn versus(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.ecx = add(c, m.u32(sp(c, 20))?, c.esi);
    push(c, m, c.ecx)?;
    c.ecx = c.edi;
    c.eax = 2;
    c.edx = c.esi;
    m.call(c, 0x1984e0, 0x198825)
}
fn team_stats(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.edx = m.u32(sp(c, 20))?;
    c.eax = at(c.esi, c.edx);
    push(c, m, c.eax)?;
    c.ecx = at(c.edi, 2);
    c.eax = 45;
    c.edx = c.esi;
    m.call(c, 0x1984e0, 0x198867)
}

/// Keep every statistics call visible, including the 45 weapon rows
/// per player and the 16 by 16 versus matrix.
pub(super) fn calculate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x198540 => {
            header(c, m)?;
            profiles(c, m)?;
            teams(c, m)?;
            player_stats(c, m)
        }
        0x19875e => {
            c.edx = m.u32(sp(c, 16))?;
            m.set_u8(c.esi, c.eax as u8)?;
            push(c, m, c.edx)?;
            c.ecx = at(c.esi, 0x5e);
            c.edx = at(c.ebx, 0x5a);
            c.eax = 32;
            m.call(c, 0x1984e0, 0x198775)
        }
        0x198775 => {
            m.set_u8(at(c.esi, 0x5c), c.eax as u8)?;
            c.ebp = at(c.esi, 0x9e);
            c.edi = at(c.ebx, 0x9c);
            m.set_u32(sp(c, 28), 45)?;
            weapon_stats(c, m)
        }
        0x1987a6 => {
            m.set_u8(c.ebp, c.eax as u8)?;
            c.eax = m.u32(sp(c, 28))?;
            c.edi = add(c, c.edi, 16);
            c.ebp = add(c, c.ebp, 16);
            c.eax = dec(c, c.eax);
            m.set_u32(sp(c, 28), c.eax)?;
            if c.eax != 0 {
                return weapon_stats(c, m);
            }
            c.edx = m.u32(sp(c, 16))?;
            c.eax = m.u32(sp(c, 24))?;
            c.edx = add(c, c.edx, 0x36a);
            c.esi = add(c, c.esi, 0x36e);
            c.ebx = add(c, c.ebx, 0x36a);
            c.eax = dec(c, c.eax);
            m.set_u32(sp(c, 16), c.edx)?;
            m.set_u32(sp(c, 24), c.eax)?;
            if c.eax != 0 {
                return player_stats(c, m);
            }
            c.ebp = m.u32(sp(c, 0xe8))?;
            c.esi = m.u32(sp(c, 0xe4))?;
            c.edi = at(c.ebp, 0x4332);
            c.esi = add(c, c.esi, 0x4270);
            m.set_u32(sp(c, 24), 16)?;
            c.ebx = 16;
            versus(c, m)
        }
        0x198825 => {
            m.set_u8(c.edi.wrapping_sub(2), c.eax as u8)?;
            c.esi = add(c, c.esi, 4);
            c.edi = add(c, c.edi, 6);
            c.ebx = dec(c, c.ebx);
            if c.ebx != 0 {
                return versus(c, m);
            }
            let count = m.u32(sp(c, 24))?;
            m.set_u32(sp(c, 24), count.wrapping_sub(1))?;
            if dec(c, count) != 0 {
                c.ebx = 16;
                return versus(c, m);
            }
            c.esi = m.u32(sp(c, 0xe4))?;
            c.edi = at(c.ebp, 0x4930);
            c.esi = add(c, c.esi, 0x4670);
            c.ebx = 16;
            team_stats(c, m)
        }
        _ => {
            m.set_u8(c.edi, c.eax as u8)?;
            c.esi = add(c, c.esi, 90);
            c.edi = add(c, c.edi, 92);
            c.ebx = dec(c, c.ebx);
            if c.ebx != 0 {
                return team_stats(c, m);
            }
            machines(c, m)
        }
    }
}

fn machines(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.eax = m.u32(sp(c, 0xe4))?;
    c.edx = at(c.ebp, 0x4ef0);
    c.eax = add(c, c.eax, 0x4c10);
    c.ebp = 16;
    for _ in 0..16 {
        c.esi = m.u32(sp(c, 20))?;
        c.edi = at(c.esi, c.eax);
        c.ecx = 11;
        c.esi = c.eax;
        c.ebx = 0;
        logic_flags(c, 0);
        let different = !same(c, m, 1)?;
        if different {
            c.esi = c.eax;
            c.edi = m.u32(c.esi)?;
            c.ecx = at(c.edx, 1);
            m.set_u32(c.ecx, c.edi)?;
            c.edi = m.u32(at(c.esi, 4))?;
            m.set_u32(at(c.ecx, 4), c.edi)?;
            half(&mut c.edi, word(m, at(c.esi, 8))?);
            set_word(m, at(c.ecx, 8), c.edi)?;
            byte(&mut c.ebx, m.u8(at(c.esi, 10))?);
            m.set_u8(at(c.ecx, 10), c.ebx as u8)?;
        }
        m.set_u8(c.edx, different as u8)?;
        c.edx = add(c, c.edx, 12);
        c.eax = add(c, c.eax, 11);
        c.ebp = dec(c, c.ebp);
    }
    restore_saved(c, m)?;
    release(c, 0xcc);
    m.ret(c, 12)
}

/// Emit the presence bit even when the stream is full. Only marked
/// statistics have a following value relative to their descriptor minimum.
fn presence(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.edx = m.u32(at(c.ebx, 4))?;
    c.ecx = m.u32(at(c.ebx, 16))?;
    c.edx = sub(c, c.edx.wrapping_mul(8), c.ecx);
    equal(c, c.edx, 1);
    if c.edx as i32 >= 1 {
        c.eax = m.u32(sp(c, 0x118))?;
        c.edx = 0;
        logic_flags(c, 0);
        c.edx = word(m, at(c.eax, c.esi.wrapping_mul(2)))? >> 15;
        if test(c, c.edx & 1) {
            c.eax = c.ecx;
            c.edx = (c.ecx as i32 >> 31) as u32 & 7;
            c.eax = add(c, c.eax, c.edx);
            c.edx = m.u32(c.ebx)?;
            c.eax = add(c, (c.eax as i32 >> 3) as u32, c.edx);
            c.ecx &= 0x80000007;
            logic_flags(c, c.ecx);
            if (c.ecx as i32) < 0 {
                c.ecx = dec(c, c.ecx) | 0xfffffff8;
                logic_flags(c, c.ecx);
                c.ecx = inc(c, c.ecx);
            }
            c.esi = m.u32(sp(c, 16))?;
            let count = c.ecx & 31;
            let mask = (1u32 << count) as u8;
            byte(&mut c.edx, mask);
            if count != 0 {
                logic_flags(c, mask as i8 as u32);
                if count == 8 {
                    c.eflags |= 1
                }
                if count > 1 {
                    c.eflags_defined &= !0x800
                }
            }
            let value = m.u8(c.eax)? | mask;
            m.set_u8(c.eax, value)?;
            logic_flags(c, value as i8 as u32);
        }
    }
    c.edx = m.u32(at(c.ebx, 16))?;
    c.eax = m.u32(sp(c, 0x118))?;
    c.edx = inc(c, c.edx);
    m.set_u32(at(c.ebx, 16), c.edx)?;
    c.eax = word(m, at(c.eax, c.esi.wrapping_mul(2)))?;
    Ok(())
}
fn write_value(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    push(c, m, c.ebp)?;
    c.edx = c.edi;
    c.eax = c.ebx;
    m.call(c, 0x195720, 0x19755c)
}
pub(super) fn encode(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x19754b {
        c.esi = m.u32(sp(c, 28))?;
        release(c, 12);
        return write_value(c, m);
    }
    if pc == 0x197480 {
        reserve(c, 0x108);
        c.eax = m.u32(sp(c, 0x110))?;
        push(c, m, c.esi)?;
        c.esi = 0;
        test(c, c.eax);
        m.set_u32(sp(c, 8), 0)?;
        if c.eax as i32 <= 0 {
            c.esi = pop(c, m)?;
            release(c, 0x108);
            return m.ret(c, 12);
        }
        c.eax = m.u32(sp(c, 0x118))?;
        c.eax = add(c, c.eax, 12);
        push(c, m, c.ebp)?;
        m.set_u32(sp(c, 8), c.eax)?;
        push(c, m, c.edi)?;
    }
    let mut advance = pc == 0x19755c;
    for _ in 0..65536 {
        if advance {
            c.ecx = m.u32(sp(c, 12))?;
            c.eax = m.u32(sp(c, 0x11c))?;
            c.esi = inc(c, c.esi);
            c.ecx = add(c, c.ecx, 16);
            equal(c, c.esi, c.eax);
            m.set_u32(sp(c, 16), c.esi)?;
            m.set_u32(sp(c, 12), c.ecx)?;
            if c.esi as i32 >= c.eax as i32 {
                c.edi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                c.esi = pop(c, m)?;
                release(c, 0x108);
                return m.ret(c, 12);
            }
        }
        advance = true;
        presence(c, m)?;
        test(c, (c.eax >> 8) as i8 as u32);
        if c.eax & 0x8000 == 0 {
            continue;
        }
        c.ecx = m.u32(sp(c, 12))?;
        c.edx = word(m, c.ecx.wrapping_sub(4))?;
        c.ebp = m.u32(c.ecx)?;
        c.eax = sub(c, c.eax & 0x7fff, c.edx);
        equal(c, c.ebp, 32);
        c.edi = c.eax;
        if (c.ebp as i32) < 32 {
            c.ecx = c.ebp;
            c.eax = shl(c, 1, c.ecx);
            equal(c, c.edi, c.eax);
            if c.edi >= c.eax {
                push(c, m, c.eax)?;
                push(c, m, c.edi)?;
                push(c, m, 0x453e78)?;
                c.esi = sp(c, 32);
                m.set_u8(c.esi, 0)?;
                return m.call(c, 0xb66f0, 0x19754b);
            }
        }
        return write_value(c, m);
    }
    Ok(TransferAbi::resume(0x19755c))
}
