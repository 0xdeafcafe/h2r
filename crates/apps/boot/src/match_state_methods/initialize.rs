use super::*;

const SESSION: u32 = 0x4cf780;
const LOCAL: u32 = 0x4cf7cc;

fn done(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.edi = pop(c, m)?;
    release(c, 20);
    m.ret(c, 0)
}
fn copy_variant(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.edx = m.u32(at(c.ebx, 16))?;
    m.set_u32(0x510de0, c.edx)?;
    c.eax = m.u32(at(c.ebx, 20))?;
    m.set_u32(0x510de4, c.eax)?;
    c.esi = at(c.ebx, 0x13c);
    c.ecx = 76;
    c.edi = 0x510de8;
    copy(c, m)?;
    c.ecx = m.u32(at(c.ebx, 32))?;
    m.set_u32(0x510f18, c.ecx)?;
    c.esi = at(c.ebx, 36);
    c.ecx = 65;
    c.edi = 0x510f1c;
    copy(c, m)?;
    c.ebp = RESULT_PLAYERS + 1;
    c.ebx = add(c, c.ebx, 0x2e4);
    m.set_u32(sp(c, 20), 16)?;
    players(c, m, false)
}

fn players(c: &mut CpuAbi, m: &mut Guest, mut advance: bool) -> Outcome {
    for _ in 0..=16 {
        if advance {
            c.eax = m.u32(sp(c, 20))?;
            c.ebx = add(c, c.ebx, 0xe4);
            c.ebp = add(c, c.ebp, 0xa4);
            c.eax = dec(c, c.eax);
            m.set_u32(sp(c, 20), c.eax)?;
            if c.eax == 0 {
                return teams(c, m);
            }
        }
        advance = true;
        let present = load_al(c, m, c.ebx.wrapping_sub(8))?;
        m.set_u8(c.ebp.wrapping_sub(1), c.eax as u8)?;
        if !present {
            continue;
        }
        c.esi = at(c.ebx, 20);
        c.edx = c.esi.wrapping_sub(14);
        c.ecx = m.u32(c.edx)?;
        c.edi = at(c.ebp, 15);
        c.eax = c.edi.wrapping_sub(14);
        m.set_u32(c.eax, c.ecx)?;
        c.ecx = m.u32(at(c.edx, 4))?;
        m.set_u32(at(c.eax, 4), c.ecx)?;
        c.edx = m.u32(at(c.edx, 8))?;
        m.set_u32(at(c.eax, 8), c.edx)?;
        c.ecx = 36;
        push(c, m, c.ebx)?;
        c.edx = RESULTS;
        copy(c, m)?;
        return m.call(c, 0x199250, 0x195bad);
    }
    Ok(TransferAbi::resume(0x195bc3))
}

fn init_team(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.ecx = m.u8(at(c.esi, 12))? as i8 as u32;
    if equal(c, c.ecx, NONE) {
        return Ok(());
    }
    c.eax = c.ecx.wrapping_mul(3);
    let team = at(RESULT_TEAMS, c.eax.wrapping_mul(8));
    byte(&mut c.edx, m.u8(team)?);
    if test(c, c.edx as i8 as u32) {
        return Ok(());
    }
    m.set_u8(team, 1)?;
    m.set_u8(at(team, 1), 255)?;
    set_word(m, at(team, 2), 0)?;
    c.edx = at(team, 12);
    c.edi = 0;
    logic_flags(c, 0);
    c.ebx = c.edx;
    for n in [0, 4, 8] {
        m.set_u32(at(c.ebx, n), 0)?
    }
    c.ebx = c.ecx.wrapping_mul(3);
    c.eax = at(team, 8);
    m.set_u32(c.eax, NONE)?;
    set_word(m, at(team, 4), NONE)?;
    byte(&mut c.ecx, m.u8(0x510dda)?);
    if test(c, c.ecx as i8 as u32) {
        c.ecx = 3;
        c.edi = 0x440070;
        c.ebp = 0;
        logic_flags(c, 0);
        let empty = same(c, m, 4)?;
        c.esi = m.u32(sp(c, 20))?;
        if !empty {
            c.ecx = c.esi;
            c.edi = m.u32(c.ecx)?;
            m.set_u32(c.edx, c.edi)?;
            c.edi = m.u32(at(c.ecx, 4))?;
            m.set_u32(at(c.edx, 4), c.edi)?;
            c.ecx = m.u32(at(c.ecx, 8))?;
            m.set_u32(at(c.edx, 8), c.ecx)?;
            c.edx = m.u32(at(c.esi, 28))?;
            m.set_u32(c.eax, c.edx)?;
            half(&mut c.eax, word(m, at(c.esi, 26))?);
            set_word(m, at(team, 4), c.eax)?;
        }
    }
    Ok(())
}

fn teams(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    byte(&mut c.eax, m.u8(0x510e30)? & 1);
    let enabled = test_al(c);
    m.set_u8(0x510ddb, c.eax as u8)?;
    if enabled {
        c.esi = 0x5110b4;
        m.set_u32(sp(c, 20), c.esi)?;
        m.set_u32(sp(c, 28), 16)?;
        for _ in 0..16 {
            if load_al(c, m, c.esi.wrapping_sub(128))? {
                init_team(c, m)?
            }
            c.eax = m.u32(sp(c, 28))?;
            c.esi = add(c, c.esi, 0xa4);
            c.eax = dec(c, c.eax);
            m.set_u32(sp(c, 20), c.esi)?;
            m.set_u32(sp(c, 28), c.eax)?;
        }
    }
    c.ecx = m.u32(SESSION)?;
    c.esi = m.u32(at(c.ecx, 12))?;
    let live = test(c, c.esi);
    m.set_u8(sp(c, 18), 0)?;
    if live {
        push(c, m, LOCAL)?;
        return m.call(c, 0x83b80, 0x195ce7);
    }
    first_machine(c, m)
}
fn first_machine(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.ebp = MACHINES + 7;
    m.set_u32(sp(c, 28), 16)?;
    machines(c, m, false)
}

fn machines(c: &mut CpuAbi, m: &mut Guest, mut advance: bool) -> Outcome {
    for _ in 0..=16 {
        if advance {
            c.eax = m.u32(sp(c, 28))?;
            c.ebp = add(c, c.ebp, 11);
            c.eax = dec(c, c.eax);
            m.set_u32(sp(c, 28), c.eax)?;
            if c.eax == 0 {
                c.edx = m.u32(OPTIONS)?;
                c.esi = pop(c, m)?;
                m.set_u8(RESULTS, 1)?;
                let client = cmp8(c, m.u8(at(c.edx, 12))?, 4);
                c.ebp = pop(c, m)?;
                c.ebx = pop(c, m)?;
                if client {
                    return done(c, m);
                }
                m.set_u8(0x510ca0, 1)?;
                m.set_u8(0x510ca1, 0)?;
                return m.call(c, 0x196470, 0x195e82);
            }
        }
        advance = true;
        if !load_al(c, m, c.ebp.wrapping_sub(1))? {
            continue;
        }
        c.ecx = m.u32(SESSION)?;
        c.edi = m.u32(at(c.ecx, 12))?;
        byte(&mut c.ebx, 0);
        if test(c, c.edi) {
            c.esi = c.ebp.wrapping_sub(7);
            push(c, m, c.esi)?;
            return m.call(c, 0x83b80, 0x195d55);
        }
        return owner(c, m);
    }
    Ok(TransferAbi::resume(0x195e47))
}

fn owner(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    let local = load_al(c, m, sp(c, 18))?;
    m.set_u8(at(c.ebp, 1), c.ebx as u8)?;
    m.set_u8(at(c.ebp, 2), c.ebx as u8)?;
    let host = test(c, c.ebx as i8 as u32);
    if host == local {
        m.set_u8(c.ebp, local as u8)?;
        return machines(c, m, true);
    }
    let session = m.u32(SESSION)?;
    if local {
        c.ecx = session
    } else {
        c.eax = session
    }
    c.esi = m.u32(at(session, 8))?;
    let connected = test(c, c.esi);
    m.set_u8(sp(c, 19), 0)?;
    if connected {
        c.ebx = c.ebp.wrapping_sub(7);
        push(c, m, c.ebx)?;
        if !local {
            c.ecx = c.eax
        }
        return m.call(c, 0x83b80, if local { 0x195dc1 } else { 0x195e12 });
    }
    status(c, m, local)
}
fn status(c: &mut CpuAbi, m: &mut Guest, local: bool) -> Outcome {
    let value = m.u8(sp(c, 19))?;
    if local {
        byte(&mut c.edx, value)
    } else {
        byte(&mut c.ecx, value)
    }
    m.set_u8(c.ebp, value)?;
    machines(c, m, true)
}

pub(super) fn start(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x195a40 => {
            reserve(c, 20);
            push(c, m, c.edi)?;
            c.eax = 0;
            logic_flags(c, 0);
            c.ecx = 0x3736;
            c.edi = RESULTS;
            fill(c, m)?;
            push(c, m, 0)?;
            m.set_u32(0x510ca4, 0)?;
            m.call(c, 0x321aae, 0x195a5d)
        }
        0x195a5d => {
            m.set_u32(0x510ca8, c.eax)?;
            c.eax = m.u32(ENGINE)?;
            c.ecx = mode(m, c.eax)?;
            c.eax = engine(m, c.ecx)?;
            release(c, 4);
            if !test(c, c.eax) {
                return done(c, m);
            }
            push(c, m, c.ebx)?;
            c.ebx = m.u32(OPTIONS)?;
            c.edx = m.u32(at(c.ebx, 16))?;
            m.set_u32(0x510de0, c.edx)?;
            c.eax = m.u32(at(c.ebx, 20))?;
            m.set_u32(0x510de4, c.eax)?;
            c.eax = m.u32(at(c.ebx, 0x138))?;
            let missing = equal(c, c.eax, NONE);
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            m.set_u32(RESULTS + 4, c.eax)?;
            if missing {
                return copy_variant(c, m);
            }
            c.eax = m.u32(at(c.ebx, 0x138))?;
            m.call(c, 0x192e60, 0x195ab4)
        }
        0x195ab4 | 0x195b19 => {
            if pc == 0x195ab4 {
                if !test(c, c.eax) {
                    return copy_variant(c, m);
                }
                let custom = equal(c, m.u32(c.eax)?, 5);
                byte(&mut c.ecx, custom as u8);
                m.set_u8(0x510dda, c.ecx as u8)?;
                for (address, kind) in [(0x510dd8, 2), (0x510dd9, 3)] {
                    c.ecx = m.u32(c.eax)?;
                    if equal(c, c.ecx, 5) || equal(c, c.ecx, kind) || equal(c, c.ecx, 4) {
                        c.ecx = 1
                    } else {
                        c.ecx = 0;
                        logic_flags(c, 0)
                    }
                    m.set_u8(address, c.ecx as u8)?;
                }
                c.edi = at(c.eax, 12);
                c.esi = RESULTS + 8;
            } else {
                c.esi = add(c, c.esi, 32);
                c.edi = add(c, c.edi, 16);
                equal(c, c.esi, 0x510dd8);
                if c.esi as i32 >= 0x510dd8 {
                    return copy_variant(c, m);
                }
            }
            for v in [16, c.esi, c.edi] {
                push(c, m, v)?
            }
            m.call(c, 0x140440, 0x195b19)
        }
        0x195bad => {
            let missing = cmp8(c, c.eax as u8, 255);
            m.set_u8(c.ebp, c.eax as u8)?;
            if missing {
                c.edi = c.ebx;
                c.edx = RESULTS;
                return m.call(c, 0x1991f0, 0x195bc0);
            }
            players(c, m, true)
        }
        0x195bc0 | 0x195bc3 => {
            if pc == 0x195bc0 {
                m.set_u8(c.ebp, c.eax as u8)?
            }
            players(c, m, true)
        }
        0x195ce7 => {
            if !equal(c, c.eax, NONE) {
                c.ecx = imul(c, m.u32(at(c.esi, 64))?, 0x10c);
                c.eax = at(at(c.ecx, c.esi), 88);
                c.eax = add(c, c.eax, 10);
                c.edx = m.u32(c.eax)?;
                let suffix = word(m, at(c.eax, 4))?;
                half(&mut c.eax, suffix);
                m.set_u32(sp(c, 28), c.edx)?;
                c.ecx = 3;
                c.edi = sp(c, 28);
                c.esi = LOCAL;
                c.edx = 0;
                logic_flags(c, 0);
                set_word(m, sp(c, 32), c.eax)?;
                if same(c, m, 2)? {
                    m.set_u8(sp(c, 18), 1)?
                }
            }
            first_machine(c, m)
        }
        0x195d55 => {
            if !equal(c, c.eax, NONE) {
                c.eax = imul(c, m.u32(at(c.edi, 64))?, 0x10c);
                c.eax = at(at(c.eax, c.edi), 88);
                c.eax = add(c, c.eax, 10);
                c.ecx = m.u32(c.eax)?;
                half(&mut c.edx, word(m, at(c.eax, 4))?);
                m.set_u32(sp(c, 20), c.ecx)?;
                c.ecx = 3;
                c.edi = sp(c, 20);
                c.eax = 0;
                logic_flags(c, 0);
                set_word(m, sp(c, 24), c.edx)?;
                if same(c, m, 2)? {
                    byte(&mut c.ebx, 1)
                }
            }
            owner(c, m)
        }
        0x195dc1 | 0x195e12 => {
            let local = pc == 0x195dc1;
            if equal(c, c.eax, NONE) {
                return status(c, m, local);
            }
            push(c, m, 3)?;
            c.edx = c.esi;
            m.call(c, 0x75d30, if local { 0x195dcf } else { 0x195e20 })
        }
        0x195dcf | 0x195e20 => {
            if !equal(c, c.eax, NONE) {
                c.eax = imul(c, c.eax, 0x528);
                if equal(c, m.u32(at(at(c.eax, c.esi), 0xa8))?, 7) {
                    m.set_u8(sp(c, 19), 1)?
                }
            }
            status(c, m, pc == 0x195dcf)
        }
        0x195e47 => machines(c, m, true),
        0x195e82 => m.call(c, 0x196780, 0x195e87),
        _ => done(c, m),
    }
}
