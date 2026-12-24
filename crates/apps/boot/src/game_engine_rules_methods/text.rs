use super::*;

/// Multiplayer universal string list in the game globals tag.
fn strings(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    c.eax = m.u32(GLOBALS)?;
    if !test(c, c.eax) {
        return Ok(false);
    }
    c.eax = m.u32(at(c.eax, 0x16c))?;
    if equal(c, c.eax, NONE) {
        return Ok(false);
    }
    c.ecx = m.u32(TAGS)?;
    c.eax = shl(c, c.eax & 0xffff, 4);
    c.edx = m.u32(at(at(c.eax, c.ecx), 8))?;
    c.eax = m.u32(at(c.edx, 4))?;
    c.eax = m.u32(at(c.eax, 0x1c))?;
    Ok(!equal(c, c.eax, NONE))
}

pub(super) fn universal_string(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if strings(c, m)? {
        return Ok(TransferAbi::jump(0x1a0180));
    }
    m.ret(c, 4)
}

pub(super) fn place_string(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x159050 {
        reserve(c, 64);
        push(c, m, c.edi)?;
        c.edi = 0;
        test(c, c.eax);
        for rank in 0..16 {
            let prefix = if rank < 9 { 0xc000000 } else { 0xd000000 };
            m.set_u32(sp(c, 4 + 4 * rank), prefix + 0xec + rank)?;
        }
        if c.eax as i32 >= 0 {
            equal(c, c.eax, 16);
        }
        if c.eax < 16 {
            c.edi = m.u32(sp(c, 4 + 4 * c.eax))?;
        }
        if strings(c, m)? {
            c.ecx = m.u32(sp(c, 0x48))?;
            push(c, m, c.ecx)?;
            return m.call(c, 0x1a0180, 0x15911e);
        }
    }
    c.edi = pop(c, m)?;
    release(c, 64);
    m.ret(c, 4)
}

pub(super) fn score_string(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x159130 {
        push(c, m, c.esi)?;
        c.esi = c.eax;
        c.eax = m.u32(OPTIONS)?;
        c.eax = m.u32(at(c.eax, 0x180))?;
        let limit = match c.eax as i32 {
            ..=2 => 3,
            3 | 4 => 4,
            _ => 8,
        };
        equal(c, c.eax, limit);
        if matches!(c.eax, 3 | 4 | 8) {
            push(c, m, c.esi)?;
            return m.call(c, 0x161be0, 0x159153);
        }
        push(c, m, c.ecx)?;
        push(c, m, 0x4530bc)?;
        return m.call(c, 0x1630e0, 0x159160);
    }
    if pc == 0x159160 {
        release(c, 8)
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn parse_character(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x15ea80 => {
            reserve(c, 0x200);
            let time = equal(c, c.eax, 0xe423);
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.esi = c.ecx;
            c.edi = c.edx;
            if !time {
                push(c, m, 0x4539f0)?;
                return m.call(c, 0x13fb70, 0x15ea9d);
            }
            c.eax = m.u32(ENGINE)?;
            let seconds = word(m, at(c.eax, 0xe0))?;
            half(&mut c.eax, seconds);
            c.ecx = 0;
            sub_flags(c, seconds, 0, 16);
            set_word(m, sp(c, 8), 0)?;
            c.ecx = (seconds as i16).max(0) as u32;
            c.edx = sp(c, 8);
            push(c, m, c.edx)?;
            return m.call(c, 0x161be0, 0x15eace);
        }
        0x15eace => {
            c.eax = sp(c, 8);
            push(c, m, c.eax)?;
            push(c, m, 0x453a2c)?;
            return m.call(c, 0x13fb70, 0x15eadd);
        }
        0x15ea9d => release(c, 4),
        _ => release(c, 8),
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    release(c, 0x200);
    m.ret(c, 0)
}

/// Format each half into its own wide buffer, then join them. Signed
/// division truncates toward zero, including for negative score values.
pub(super) fn time_string(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x161be0 => {
            reserve(c, 0x400);
            c.eax = (c.ecx as i32 / 60) as u32;
            c.edx = imul(c, c.eax, 60);
            push(c, m, c.esi)?;
            c.ecx = sub(c, c.ecx, c.edx);
            push(c, m, c.edi)?;
            c.edi = c.ecx;
            c.ecx = 0;
            let empty = equal(c, c.eax, 0);
            set_word(m, sp(c, 0x208), 0)?;
            set_word(m, sp(c, 8), 0)?;
            c.esi = sp(c, 0x208);
            if empty {
                push(c, m, 0x42d494)?;
                return m.call(c, 0x1630e0, 0x161c28);
            }
            push(c, m, c.eax)?;
            push(c, m, 0x4530bc)?;
            m.call(c, 0x1630e0, 0x161c38)
        }
        0x161c28 | 0x161c38 => {
            release(c, if pc == 0x161c28 { 4 } else { 8 });
            equal(c, c.edi, 9);
            c.esi = sp(c, 8);
            push(c, m, c.edi)?;
            push(c, m, if c.edi as i32 > 9 { 0x4530bc } else { 0x4539e8 })?;
            m.call(c, 0x1630e0, 0x161c56)
        }
        0x161c56 => {
            c.esi = m.u32(sp(c, 0x414))?;
            release(c, 8);
            c.eax = sp(c, 8);
            push(c, m, c.eax)?;
            c.ecx = sp(c, 0x20c);
            push(c, m, c.ecx)?;
            push(c, m, 0x4539dc)?;
            m.call(c, 0x1630e0, 0x161c77)
        }
        _ => {
            release(c, 12);
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            release(c, 0x400);
            m.ret(c, 4)
        }
    }
}

pub(super) fn print(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    let (max, resume) = if matches!(pc, 0x1630e0 | 0x1630f5) {
        (255, 0x1630f5)
    } else {
        (79, 0x163122)
    };
    if pc != resume {
        c.ecx = m.u32(sp(c, 4))?;
        c.eax = sp(c, 8);
        for v in [c.eax, c.ecx, max, c.esi] {
            push(c, m, v)?
        }
        return m.call(c, 0x321ef9, resume);
    }
    release(c, 16);
    set_word(m, at(c.esi, max * 2), 0)?;
    c.eax = c.esi;
    m.ret(c, 0)
}
