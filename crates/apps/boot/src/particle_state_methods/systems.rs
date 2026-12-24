//! System allocation, ownership, BSP changes and definition lookup.
use super::*;
use scalar_math::fp;
const EFFECT: u32 = 0x65666665;

pub(super) fn initialize_for_new_structure_bsp(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x173ee0 {
        reserve(c, 8);
        push(c, m, c.ebx)?;
        c.ebx = m.u32(SYSTEMS)?;
        push(c, m, c.ebp)?;
        low_word(&mut c.ebp, word(m, 0x4686c4)?);
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.edi = NONE;
    }
    if pc == 0x173f7d {
        cmp(c, c.eax, NONE);
        w(m, c.esp, 16, c.eax)?;
        if c.eax != NONE {
            c.ecx = m.u32(0x4e0348)?;
            c.edx = r(m, c.ecx, 0x30)?;
            let cluster = word(m, c.edx.wrapping_add(c.eax.wrapping_mul(8)))?;
            low_word(&mut c.eax, cluster);
            set_word(m, c.esp.wrapping_add(20), c.eax as u16)?;
        } else {
            set_word(m, c.esp.wrapping_add(20), 0xffff)?;
        }
        return place(c, m);
    }
    // Data-array indices occupy a word. Avoid blocking on a corrupt limit.
    let mut budget = 65536;
    loop {
        c.eax = c.edi.wrapping_add(1);
        logic_flags(c, c.eax);
        if (c.eax as i32) < 0 {
            break;
        }
        c.esi = r(m, c.ebx, 0x38)?;
        cmp(c, c.eax, c.esi);
        if c.eax as i32 >= c.esi as i32 {
            break;
        }
        c.edx = r(m, c.ebx, 0x48)?;
        while (c.eax as i32) < c.esi as i32 {
            if budget == 0 {
                return Err(invalid(c.eax));
            }
            budget -= 1;
            c.edi = 1u32.wrapping_shl(c.eax);
            c.ecx = sar(c, c.eax, 5);
            if test(c, r(m, c.edx, c.ecx.wrapping_mul(4))? & c.edi) {
                break;
            }
            c.eax = c.eax.wrapping_add(1);
            cmp(c, c.eax, c.esi);
        }
        if c.eax == c.esi {
            break;
        }
        cmp(c, c.eax, NONE);
        c.esi = r(m, c.ebx, 0x24)?;
        c.ecx = r(m, c.ebx, 0x44)?;
        c.esi = imul(c, c.esi, c.eax);
        c.esi = add(c, c.esi, c.ecx);
        c.edi = c.eax;
        if c.esi == 0 {
            break;
        }
        let bsp = word(m, c.esi.wrapping_add(0x22))?;
        cmp16(c, bsp, c.ebp as u16);
        if bsp == c.ebp as u16 {
            continue;
        }
        c.eax = r(m, c.esi, 0x30)?;
        c.ecx = NONE;
        cmp(c, c.eax, c.ecx);
        if c.eax != NONE {
            c.edx = m.u32(LOCATIONS)?;
            c.eax = slot(c, c.eax, 0x34);
            c.eax = add(c, c.eax, r(m, c.edx, 0x44)?);
            cmp16(c, c.ebp as u16, 0xffff);
            if c.ebp as u16 != 0xffff {
                c.ecx = m.u32(0x4e033c)?;
                c.edx = c.eax.wrapping_add(16);
                c.eax = 0;
                logic_flags(c, 0);
                return m.call(c, 0x14a280, 0x173f7d);
            }
        }
        w(m, c.esp, 16, c.ecx)?;
        set_word(m, c.esp.wrapping_add(20), c.ecx as u16)?;
        return place(c, m);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    release(c, 8);
    m.ret(c, 0)
}

fn place(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = c.esp.wrapping_add(16);
    push(c, m, c.ecx)?;
    c.ecx = c.esi;
    set_word(m, c.esp.wrapping_add(0x1a), c.ebp as u16)?;
    m.call(c, 0x175180, 0x173fbd)
}

pub(super) fn create(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x173fd0 => {
            low(&mut c.eax, m.u8(c.edi.wrapping_add(0x16))?);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = arg(c, m, 12)?;
            let carry = c.eax >> 2 & 1;
            let flags = (c.eax as u8) >> 3;
            low(&mut c.eax, flags);
            test_byte(c, flags);
            shifted(c, carry, 0, 3);
            push(c, m, c.esi)?;
            c.esi = NONE;
            low(&mut c.eax, !flags);
            test_byte(c, !flags & 1);
            c.ebx = c.esi;
            if flags & 1 != 0 {
                return finish_create(c, m);
            }
            c.edx = r(m, c.edi, 4)?;
            cmp(c, c.edx, c.esi);
            if c.edx == c.esi {
                return finish_create(c, m);
            }
            return m.call(c, 0x137bd0, 0x173ffc);
        }
        0x173ffc => {
            if !test(c, c.eax) {
                return finish_create(c, m);
            }
            c.eax = r(m, c.edi, 0x30)?;
            logic_flags(c, c.eax);
            if c.eax as i32 <= 0 {
                return finish_create(c, m);
            }
            cmp(c, c.ebp, c.esi);
            if c.ebp != c.esi {
                c.eax = c.ebp;
                return m.call(c, 0x178af0, 0x17401a);
            }
            c.edx = m.u32(SYSTEMS)?;
            return m.call(c, 0x16b840, 0x17402d);
        }
        0x17401a => {
            if !test8(c, c.eax as u8) {
                return finish_create(c, m);
            }
            c.edx = m.u32(SYSTEMS)?;
            return m.call(c, 0x16b840, 0x17402d);
        }
        0x17402d => {
            c.ebx = c.eax;
            cmp(c, c.ebx, c.esi);
            if c.ebx != c.esi {
                initialize_system(c, m)?;
            } else {
                c.ecx = m.u32(0x510c54)?;
                c.edx = signed_word(m, c.ecx.wrapping_add(2))?;
                c.eax = r(m, c.ecx, 8)?;
                c.edx = imul(c, c.edx, 60);
                c.ecx = c.eax;
                c.ecx = c.ecx.wrapping_sub(m.u32(0x47ff88)?);
                cmp(c, c.ecx, c.edx);
                if c.ecx as i32 > c.edx as i32 {
                    m.set_u32(0x47ff88, c.eax)?;
                }
            }
            cmp(c, c.ebx, c.esi);
            if c.ebx != c.esi {
                cmp(c, c.ebp, c.esi);
                if c.ebp != c.esi {
                    c.edx = signed_word(m, c.esp.wrapping_add(20))?;
                    c.eax = m.u32(TAGS)?;
                    c.edx = shl(c, c.edx, 4);
                    let kind = r(m, c.eax, c.edx)?;
                    cmp(c, kind, EFFECT);
                    if kind == EFFECT {
                        push(c, m, c.ebx)?;
                        push(c, m, c.edi)?;
                        c.eax = c.ebp;
                        return m.call(c, 0x178b30, 0x174176);
                    }
                }
            }
        }
        _ => debug_assert_eq!(pc, 0x174176),
    }
    finish_create(c, m)
}

fn finish_create(c: &mut CpuAbi, m: &Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.eax = c.ebx;
    c.ebx = pop(c, m)?;
    m.ret(c, 16)
}

fn initialize_system(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.ecx = r(m, c.edx, 0x44)?;
    c.eax = slot(c, c.eax, 0x54);
    c.eax = add(c, c.eax, c.ecx);
    let status = c.eax.wrapping_add(12);
    let source = c.edi.wrapping_add(0x16);
    set_word(m, status, 9)?;
    let v = m.u8(source)? & 1;
    low(&mut c.ecx, v);
    let bits = u16::from(v) << 4 | 9;
    low_word(&mut c.edx, bits);
    logic_flags(c, bits.into());
    set_word(m, status, bits)?;
    for shift in [1, 2] {
        let v = m.u8(source)? >> shift;
        low(if shift == 1 { &mut c.ecx } else { &mut c.edx }, v);
        test_byte(c, v & 1);
        let mask = 0x10 << shift;
        let old = m.u8(status)?;
        let new = if v & 1 != 0 { old | mask } else { old & !mask };
        m.set_u8(status, new)?;
        test_byte(c, new);
    }
    c.edx = m.u32(0x4e7408)?;
    // The effect random stream consumes two draws. The high word is a
    // nonnegative integer, converted and scaled with guest x87 rounding.
    for delta in [0, 0x30] {
        c.ecx = r(m, c.edx, 4)?;
        c.ecx = imul(c, c.ecx, 0x19660d);
        c.ecx = add(c, c.ecx, 0x3c6ef35f);
        w(m, c.edx, 4, c.ecx)?;
        c.ecx >>= 16;
        logic_flags(c, c.ecx);
        w(m, c.esp, 16, c.ecx)?;
        fp(
            c,
            m,
            0x1740aa + delta,
            0x344,
            Code::Fild_m32int,
            c.esp.wrapping_add(16),
        )?;
        fp(c, m, 0x1740b6 + delta, 0x00d, Code::Fmul_m32fp, 0x45dc50)?;
        if delta != 0 {
            c.ecx = arg(c, m, 20)?;
            low_word(&mut c.edx, word(m, c.esp.wrapping_add(24))?);
        }
        let (pc, off) = if delta == 0 {
            (0x1740bc, 0x28)
        } else {
            (0x1740f5, 0x2c)
        };
        fp(c, m, pc, 0x158, Code::Fstp_m32fp, c.eax.wrapping_add(off))?;
    }
    w(m, c.eax, 16, c.ecx)?;
    c.ecx = arg(c, m, 28)?;
    w(m, c.eax, 0x18, c.ebp)?;
    for off in [0x38, 0x3c, 0x30, 0x34] {
        w(m, c.eax, off, c.esi)?;
    }
    set_word(m, c.eax.wrapping_add(14), c.edx as u16)?;
    w(m, c.eax, 20, c.ecx)?;
    for off in [0x40, 0x44] {
        w(m, c.eax, off, c.esi)?;
    }
    w(m, c.eax, 0x48, 0)?;
    w(m, c.eax, 0x4c, c.esi)?;
    w(m, c.eax, 0x50, 0xff808080)
}

pub(super) fn destroy(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x174180 {
        c.eax = m.u32(SYSTEMS)?;
        c.ecx = r(m, c.eax, 0x44)?;
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.ebp = arg(c, m, 12)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.edi = slot(c, c.ebp, 0x54);
        c.edi = add(c, c.edi, c.ecx);
        c.ebx = c.edi;
        return m.call(c, 0x1753f0, 0x1741a4);
    }
    if pc == 0x1741d2 {
        push(c, m, c.esi)?;
        return m.call(c, 0x174180, 0x1741d8);
    }
    if pc == 0x1741a4 || pc == 0x1741d8 {
        if pc == 0x1741a4 {
            c.esi = r(m, c.edi, 0x40)?;
            cmp(c, c.esi, NONE);
            c.ebx = c.edi.wrapping_add(0x40);
        } else {
            cmp(c, c.ebp, NONE);
            c.esi = c.ebp;
        }
        if c.esi != NONE {
            c.edx = m.u32(SYSTEMS)?;
            c.ebp = r(m, c.edx, 0x44)?;
            c.ecx = slot(c, c.esi, 0x54);
            c.eax = c.edi.wrapping_add(0x44);
            c.ecx = add(c, c.ecx, c.ebp);
            c.ebp = r(m, c.ecx, 0x38)?;
            push(c, m, c.eax)?;
            return m.call(c, 0x175100, 0x1741d2);
        }
        if pc == 0x1741d8 {
            c.ebp = arg(c, m, 20)?;
        }
        c.eax = r(m, c.edi, 0x18)?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            c.ecx = signed_word(m, c.edi.wrapping_add(16))?;
            c.edx = m.u32(TAGS)?;
            c.ecx = shl(c, c.ecx, 4);
            let kind = r(m, c.edx, c.ecx)?;
            cmp(c, kind, EFFECT);
            if kind == EFFECT {
                c.edx = c.ebp;
                return m.call(c, 0x178b80, 0x174208);
            }
        }
    }
    if pc != 0x174215 {
        c.edx = m.u32(SYSTEMS)?;
        c.eax = c.ebp;
        return m.call(c, 0x16ba40, 0x174215);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

// Signed division by the 84-byte system stride. Preserve the high half
// of the reciprocal multiply because the caller keeps the shifted value.
fn index(delta: u32) -> u32 {
    ((i64::from(delta as i32) * 0x30c30c31i64) >> 36) as u32
}

pub(super) fn add_to_list(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = signed_word(m, c.esi)?;
    push(c, m, c.ebp)?;
    c.ebp = arg(c, m, 8)?;
    push(c, m, c.edi)?;
    c.edi = m.u32(SYSTEMS)?;
    c.eax = r(m, c.edi, 0x44)?;
    c.edx = index(c.esi.wrapping_sub(c.eax));
    c.eax = c.edx.wrapping_add(c.edx >> 31);
    c.edx = NONE;
    c.ecx = c.ecx << 16 | c.eax;
    logic_flags(c, c.ecx);
    w(m, c.esi, 0x38, c.edx)?;
    let head = m.u32(c.ebp)?;
    cmp(c, head, c.edx);
    if head == c.edx {
        m.set_u32(c.ebp, c.ecx)?;
    }
    c.eax = m.u32(c.ebx)?;
    cmp(c, c.eax, c.edx);
    if c.eax != c.edx {
        c.ebp = r(m, c.edi, 0x44)?;
        c.eax = slot(c, c.eax, 0x54);
        c.eax = add(c, c.eax, c.ebp);
        c.ebp = signed_word(m, c.eax)?;
        w(m, c.eax, 0x38, c.ecx)?;
        c.edx = index(c.eax.wrapping_sub(r(m, c.edi, 0x44)?));
        c.eax = c.edx.wrapping_add(c.edx >> 31);
        c.ebp = c.ebp << 16 | c.eax;
        logic_flags(c, c.ebp);
        w(m, c.esi, 0x3c, c.ebp)?;
        c.edi = pop(c, m)?;
        m.set_u32(c.ebx, c.ecx)?;
    } else {
        c.edi = pop(c, m)?;
        m.set_u32(c.ebx, c.ecx)?;
        w(m, c.esi, 0x3c, c.edx)?;
    }
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn remove_from_list(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ebp)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.edi = m.u32(SYSTEMS)?;
    c.esi = r(m, c.edi, 0x44)?;
    c.edx = index(c.ecx.wrapping_sub(c.esi));
    c.eax = c.edx >> 31;
    c.edx = add(c, c.edx, c.eax);
    c.eax = signed_word(m, c.ecx)? << 16;
    c.edx |= c.eax;
    logic_flags(c, c.edx);
    c.eax = r(m, c.ecx, 0x38)?;
    c.ebp = NONE;
    cmp(c, c.eax, c.ebp);
    if c.eax != c.ebp {
        c.ebp = r(m, c.ecx, 0x3c)?;
        c.eax = slot(c, c.eax, 0x54);
        w(m, c.esi.wrapping_add(c.eax), 0x3c, c.ebp)?;
        c.ebp = NONE;
        logic_flags(c, c.ebp);
    }
    c.eax = r(m, c.ecx, 0x3c)?;
    cmp(c, c.eax, c.ebp);
    if c.eax != c.ebp {
        c.esi = r(m, c.edi, 0x44)?;
        c.edi = r(m, c.ecx, 0x38)?;
        c.eax = slot(c, c.eax, 0x54);
        w(m, c.esi.wrapping_add(c.eax), 0x38, c.edi)?;
    }
    let head = m.u32(c.ebx)?;
    cmp(c, head, c.edx);
    if head == c.edx {
        c.eax = r(m, c.ecx, 0x38)?;
        m.set_u32(c.ebx, c.eax)?;
    }
    c.eax = arg(c, m, 16)?;
    let tail = m.u32(c.eax)?;
    cmp(c, tail, c.edx);
    if tail == c.edx {
        c.edx = r(m, c.ecx, 0x3c)?;
        m.set_u32(c.eax, c.edx)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    w(m, c.ecx, 0x38, c.ebp)?;
    w(m, c.ecx, 0x3c, c.ebp)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn set_location(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x175180 {
        push(c, m, c.esi)?;
        c.esi = r(m, c.ecx, 0x40)?;
        cmp(c, c.esi, NONE);
        push(c, m, c.edi)?;
        c.edi = arg(c, m, 12)?;
        c.eax = m.u32(c.edi)?;
        w(m, c.ecx, 0x1c, c.eax)?;
        c.edx = r(m, c.edi, 4)?;
        w(m, c.ecx, 0x20, c.edx)?;
    } else {
        c.esi = r(m, c.esi, 0x38)?;
        cmp(c, c.esi, NONE);
    }
    if c.esi != NONE {
        c.eax = m.u32(SYSTEMS)?;
        c.edx = r(m, c.eax, 0x44)?;
        c.esi = slot(c, c.esi, 0x54);
        c.esi = add(c, c.esi, c.edx);
        push(c, m, c.edi)?;
        c.ecx = c.esi;
        return m.call(c, 0x175180, 0x1751bb);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn get_particle_system_definition(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1751d0 => {
            c.edx = m.u32(TAGS)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            c.eax = r(m, c.esi, 16)?;
            c.ecx = tag_kind(c, c.eax);
            c.ecx = r(m, c.edx, c.ecx)?;
            match c.ecx {
                0x62736474 => {
                    c.eax = tag_offset(c, c.eax);
                    c.edx = r(m, c.eax.wrapping_add(c.edx), 8)?;
                    c.eax = word(m, c.esi.wrapping_add(14))?.into();
                    c.ecx = r(m, c.edx, 24)?;
                    c.eax = imul(c, c.eax, 0x38);
                    c.eax = add(c, c.eax, c.ecx);
                }
                EFFECT => {
                    cmp(c, c.ecx, EFFECT);
                    c.ecx = r(m, c.esi, 20)?;
                    c.eax &= 0xffff;
                    c.ecx = imul(c, c.ecx, 0x38);
                    c.eax = shl(c, c.eax, 4);
                    c.eax = r(m, c.eax.wrapping_add(c.edx), 8)?;
                    c.edx = r(m, c.eax, 24)?;
                    c.eax = word(m, c.esi.wrapping_add(14))?.into();
                    c.esi = r(m, c.edx.wrapping_add(c.ecx), 0x34)?;
                    c.eax = imul(c, c.eax, 0x38);
                    c.eax = add(c, c.eax, c.esi);
                }
                0x5052544d | 0x70727433 => {
                    cmp(c, c.ecx, c.ecx);
                    c.ecx = r(m, c.esi, 0x48)?;
                    return m.call(c, 0x1751d0, 0x175251);
                }
                _ => {
                    c.eax = 0;
                    logic_flags(c, 0);
                }
            }
        }
        0x175251 => {
            c.edx = r(m, c.eax, 4)?;
            return m.call(c, 0x137bd0, 0x175259);
        }
        0x175259 => {
            c.ecx = word(m, c.esi.wrapping_add(14))?.into();
            c.edx = m.u32(c.eax)?;
            push(c, m, c.ecx)?;
            c.ecx = c.eax;
            return m.call(c, r(m, c.edx, 0x1c)?, 0x175265);
        }
        _ => debug_assert_eq!(pc, 0x175265),
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}
