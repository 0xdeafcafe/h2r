//! Merge a received results update into a local snapshot. All fields are
//! read in guest order so overlap and the first fault are observable.
use super::*;

fn profiles(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.edx = add(c, c.edx, 0x154);
    c.eax = at(c.ebx, 20);
    c.ebp = 4;
    for _ in 0..4 {
        for row in 0..4 {
            let source = at(c.eax, row * 0xa8);
            let target = at(c.edx.wrapping_sub(0x144), row * 0xa4);
            byte(&mut c.ecx, m.u8(source.wrapping_sub(4))?);
            if !test(c, c.ecx as i8 as u32) {
                continue;
            }
            byte(&mut c.ecx, m.u8(source)?);
            if row != 0 {
                c.esi = source
            }
            c.edi = target;
            m.set_u8(c.edi, c.ecx as u8)?;
            byte(&mut c.ecx, m.u8(at(source, 0xa0))?);
            m.set_u8(at(target, 0xa0), c.ecx as u8)?;
            byte(&mut c.ecx, m.u8(source.wrapping_sub(3))?);
            if test(c, c.ecx as i8 as u32) {
                c.ecx = 41;
                c.esi = source;
                copy(c, m)?;
            }
        }
        c.eax = add(c, c.eax, 0x2a0);
        c.edx = add(c, c.edx, 0x290);
        c.ebp = dec(c, c.ebp);
    }
    Ok(())
}

fn teams(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.ecx = m.u32(sp(c, 36))?;
    c.ecx = add(c, c.ecx, 0xa52);
    c.eax = at(c.ebx, 0xa96);
    c.esi = 4;
    for _ in 0..4 {
        for row in 0..4 {
            let source = at(c.eax.wrapping_sub(2), row * 28);
            let target = at(c.ecx.wrapping_sub(2), row * 24);
            byte(&mut c.edx, m.u8(source.wrapping_sub(4))?);
            if !test(c, c.edx as i8 as u32) {
                continue;
            }
            for n in 0..2 {
                byte(&mut c.edx, m.u8(at(source, n))?);
                m.set_u8(at(target, n), c.edx as u8)?;
            }
            half(&mut c.edx, word(m, at(source, 2))?);
            set_word(m, at(target, 2), c.edx)?;
            byte(&mut c.edx, m.u8(source.wrapping_sub(3))?);
            if test(c, c.edx as i8 as u32) {
                for off in (0..24).step_by(4) {
                    c.edx = m.u32(at(source, off))?;
                    m.set_u32(at(target, off), c.edx)?;
                }
            }
        }
        c.ecx = add(c, c.ecx, 96);
        c.eax = add(c, c.eax, 112);
        c.esi = dec(c, c.esi);
    }
    Ok(())
}

enum Field {
    Counter,
    Weapon,
    Versus,
}

/// A set high bit requests replacement of the low fifteen bits. The
/// destination's high bit survives, including on repeated versus writes.
fn merge(
    c: &mut CpuAbi,
    m: &mut Guest,
    source: u32,
    target: u32,
    field: Field,
) -> Result<(), GuestFault> {
    let incoming = word(m, source)?;
    if matches!(field, Field::Weapon) {
        half(&mut c.edx, incoming)
    } else {
        half(&mut c.ecx, incoming)
    }
    test(c, (incoming >> 8) as i8 as u32);
    if incoming & 0x8000 == 0 {
        return Ok(());
    }
    let versus = matches!(field, Field::Versus);
    if versus {
        c.ebp = 0
    } else {
        c.ebx = 0
    }
    logic_flags(c, 0);
    let delta = (word(m, target)? ^ incoming) & 0x7fff;
    if versus {
        c.ebp = delta
    } else {
        c.ebx = delta
    }
    logic_flags(c, delta);
    let value = word(m, target)? ^ delta;
    set_word(m, target, value)?;
    logic_flags(c, value as i16 as u32);
    Ok(())
}

/// Player and team counters are unrolled five at a time, medals four.
fn batch(c: &mut CpuAbi, m: &mut Guest, n: u32) -> Result<(), GuestFault> {
    for i in 0..n {
        let source = at(c.edx.wrapping_sub(6), i * 2);
        let target = at(c.eax.wrapping_sub(2), i * 2);
        merge(c, m, source, target, Field::Counter)?;
    }
    Ok(())
}

fn player_stats(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.ecx = m.u32(sp(c, 36))?;
    c.eax = at(c.ebx, 0xc50);
    m.set_u32(sp(c, 16), c.eax)?;
    c.eax = sub(c, 0xfffff3b0, c.ebx);
    m.set_u32(sp(c, 20), c.eax)?;
    c.eax = sub(c, 0xfffff3d4, c.ecx);
    c.ebp = at(c.ecx, 0xc2c);
    m.set_u32(sp(c, 28), c.eax)?;
    m.set_u32(sp(c, 24), 16)?;
    for _ in 0..16 {
        c.ecx = m.u32(sp(c, 16))?;
        if !cmp8(c, m.u8(c.ecx)?, 0) {
            c.ecx = add(c, c.ecx, 2);
            c.edx = at(c.ecx, 6);
            c.ecx = sub(c, c.ecx, c.ebp);
            c.eax = c.ebp.wrapping_sub(90);
            c.edi = at(c.ecx, 92);
            c.esi = 9;
            for _ in 0..9 {
                batch(c, m, 5)?;
                c.eax = add(c, c.eax, 10);
                c.edx = add(c, c.edx, 10);
                c.esi = dec(c, c.esi);
            }
        }
        c.ecx = m.u32(sp(c, 16))?;
        if load_al(c, m, at(c.ecx, 92))? {
            c.ecx = add(c, c.ecx, 94);
            c.edx = at(c.ecx, 6);
            c.ecx = sub(c, c.ecx, c.ebp);
            c.eax = c.ebp;
            c.edi = at(c.ecx, 2);
            c.esi = 8;
            for _ in 0..8 {
                batch(c, m, 4)?;
                c.eax = add(c, c.eax, 8);
                c.edx = add(c, c.edx, 8);
                c.esi = dec(c, c.esi);
            }
            c.ecx = m.u32(sp(c, 16))?;
        }
        c.esi = m.u32(sp(c, 20))?;
        c.ecx = add(c, c.ecx, 0xa4);
        c.esi = add(c, c.esi, 0xffffff5c);
        c.edi = 45;
        for _ in 0..45 {
            if load_al(c, m, c.ecx.wrapping_sub(6))? {
                c.edx = m.u32(sp(c, 28))?;
                c.eax = m.u32(sp(c, 36))?;
                c.edx = add(c, c.edx, c.ebp);
                c.edx = add(c, c.edx, c.esi);
                c.edx = add(c, c.edx, c.eax);
                c.eax = at(at(c.edx, c.ecx), 0xc6c);
                for off in (0..14).step_by(2) {
                    merge(
                        c,
                        m,
                        at(c.ecx.wrapping_sub(4), off),
                        at(c.eax, off),
                        Field::Weapon,
                    )?;
                }
            }
            c.ecx = add(c, c.ecx, 16);
            c.edi = dec(c, c.edi);
        }
        c.esi = m.u32(sp(c, 20))?;
        c.edx = m.u32(sp(c, 16))?;
        c.eax = 0x36e;
        c.esi = sub(c, c.esi, c.eax);
        c.edx = add(c, c.edx, c.eax);
        c.eax = m.u32(sp(c, 24))?;
        c.ebp = add(c, c.ebp, 0x36a);
        c.eax = dec(c, c.eax);
        m.set_u32(sp(c, 20), c.esi)?;
        m.set_u32(sp(c, 16), c.edx)?;
        m.set_u32(sp(c, 24), c.eax)?;
    }
    Ok(())
}

fn versus(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.edx = m.u32(sp(c, 40))?;
    c.eax = m.u32(sp(c, 36))?;
    c.edx = add(c, c.edx, 0x4330);
    c.eax = add(c, c.eax, 0x4270);
    c.ebx = 16;
    for _ in 0..16 {
        c.esi = 16;
        for _ in 0..16 {
            if !cmp8(c, m.u8(c.edx)?, 0) {
                c.edi = 2;
                for _ in 0..2 {
                    merge(c, m, at(c.edx, 2), c.eax, Field::Versus)?;
                    merge(c, m, at(c.edx, 4), at(c.eax, 2), Field::Versus)?;
                    c.edi = dec(c, c.edi);
                }
            }
            c.eax = add(c, c.eax, 4);
            c.edx = add(c, c.edx, 6);
            c.esi = dec(c, c.esi);
        }
        c.ebx = dec(c, c.ebx);
    }
    Ok(())
}

fn team_stats(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.ebp = m.u32(sp(c, 36))?;
    c.edi = m.u32(sp(c, 40))?;
    c.ebp = add(c, c.ebp, 0x4670);
    c.edi = add(c, c.edi, 0x4932);
    m.set_u32(sp(c, 20), 16)?;
    for _ in 0..16 {
        if load_al(c, m, c.edi.wrapping_sub(2))? {
            c.esi = c.edi;
            c.edx = at(c.edi, 6);
            c.eax = at(c.ebp, 2);
            c.esi = sub(c, c.esi, c.ebp);
            m.set_u32(sp(c, 24), 9)?;
            for _ in 0..9 {
                batch(c, m, 5)?;
                c.ecx = m.u32(sp(c, 24))?;
                c.eax = add(c, c.eax, 10);
                c.edx = add(c, c.edx, 10);
                c.ecx = dec(c, c.ecx);
                m.set_u32(sp(c, 24), c.ecx)?;
            }
        }
        c.eax = m.u32(sp(c, 20))?;
        c.edi = add(c, c.edi, 92);
        c.ebp = add(c, c.ebp, 90);
        c.eax = dec(c, c.eax);
        m.set_u32(sp(c, 20), c.eax)?;
    }
    Ok(())
}

fn machines(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.ecx = m.u32(sp(c, 36))?;
    c.eax = m.u32(sp(c, 40))?;
    c.ecx = add(c, c.ecx, 0x4c1b);
    c.eax = add(c, c.eax, 0x4efd);
    c.esi = 4;
    c.ebp = pop(c, m)?;
    for _ in 0..4 {
        for row in 0..4 {
            let source = at(c.eax.wrapping_sub(12), row * 12);
            byte(&mut c.edx, m.u8(source.wrapping_sub(1))?);
            if !test(c, c.edx as i8 as u32) {
                continue;
            }
            c.edx = source;
            c.ebx = m.u32(c.edx)?;
            c.edi = at(c.ecx.wrapping_sub(11), row * 11);
            m.set_u32(c.edi, c.ebx)?;
            c.ebx = m.u32(at(c.edx, 4))?;
            m.set_u32(at(c.edi, 4), c.ebx)?;
            half(&mut c.ebx, word(m, at(c.edx, 8))?);
            set_word(m, at(c.edi, 8), c.ebx)?;
            let suffix = m.u8(at(c.edx, 10))?;
            byte(&mut c.edx, suffix);
            m.set_u8(at(c.edi, 10), suffix)?;
        }
        c.eax = add(c, c.eax, 48);
        c.ecx = add(c, c.ecx, 44);
        c.esi = dec(c, c.esi);
    }
    Ok(())
}

pub(super) fn update(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.edx = m.u32(sp(c, 4))?;
    reserve(c, 16);
    push(c, m, c.ebx)?;
    c.ebx = m.u32(sp(c, 28))?;
    let started = load_al(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    m.set_u8(at(c.edx, 1), c.eax as u8)?;
    if started {
        c.eax = m.u32(at(c.ebx, 4))?;
        m.set_u32(at(c.edx, 4), c.eax)?;
    }
    let ended = load_al(c, m, at(c.ebx, 8))?;
    m.set_u8(c.edx, c.eax as u8)?;
    if ended {
        c.ecx = m.u32(at(c.ebx, 12))?;
        m.set_u32(at(c.edx, 12), c.ecx)?;
    }
    push(c, m, c.ebp)?;
    profiles(c, m)?;
    teams(c, m)?;
    player_stats(c, m)?;
    versus(c, m)?;
    team_stats(c, m)?;
    machines(c, m)?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    release(c, 16);
    m.ret(c, 8)
}
