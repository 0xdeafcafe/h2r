use super::*;

/// A prop request can reuse the path only for the same reference, with
/// the same distance threshold and a still-valid location.
pub(super) fn move_to_prop(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_4810 => {
            c.eax = get(m, c.esp, 4)?;
            c.ecx = m.u32(ACTORS)?;
            c.edx = m.u32(EMPTY_POSITION)?;
            push(c, m, c.ebx)?;
            c.ebx = get(m, c.ecx, 0x44)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 16)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            push(c, m, c.edx)?;
            c.esi = at(actor_offset(c.eax), c.ebx);
            low8(&mut c.ebx, 0);
            test8(c, 0);
            push(c, m, c.eax)?;
            put8(m, c.esp, 0x20, 0)?;
            return m.call(c, RELEASE_POSITION, 0x1f_4848);
        }
        0x1f_4848 => {
            let mode = get16(m, c.esi, 0x4ac)?;
            low8(&mut c.eax, get8(m, c.esp, 0x20)?);
            put8(m, c.esi, 0x4ae, c.eax as u8)?;
            if mode == 7 && get(m, c.esi, 0x4b8)? == c.ebp {
                load_ss(c, 0, get(m, c.esi, 0x4d0)?);
                let flags = compare(c, 0x1f_4874, SseOp::Ucomiss, get(m, c.esp, 0x1c)?)?;
                // LAHF and the parity test exclude unordered comparisons.
                c.eax = (c.eax & !0xff00) | ((flags | 2) << 8);
                if flags & 0x44 == 0x40 {
                    c.edx = m.u32(REFS)?;
                    c.edi = get(m, c.edx, 0x44)?;
                    c.xmm[0] = [0; 16];
                    c.ecx = add(c, (c.ebp & 0xffff) * 0x3c, c.edi);
                    put(m, c.esp, 0x20, 0)?;
                    return m.call(c, 0x25_d690, 0x1f_48a7);
                }
            }
            return replace(c, m, true);
        }
        0x1f_48a7 => {
            c.edi = c.eax;
            c.eax = c.ebp;
            return m.call(c, 0x26_c2d0, 0x1f_48b0);
        }
        0x1f_48b0 => {
            let flying = get8(m, c.esi, 0x229)?;
            c.eax = at(c.esi, 0x4ec);
            if flying != 0 {
                c.edi = add(c, c.edi, 0x10);
                return m.call(c, 0x21_0ac0, 0x1f_48c8);
            }
            c.ecx = at(c.edi, 0x48);
            for offset in [0, 4, 8] {
                c.ebx = get(m, c.ecx, offset)?;
                put(m, c.eax, offset, c.ebx)?;
            }
            c.edx = get(m, c.ecx, 12)?;
            put(m, c.eax, 12, c.edx)?;
            let sector = get16(m, c.esi, 0x51c)?;
            low16(&mut c.eax, sector);
            if sector == get16(m, c.edi, 0x54)? {
                c.edx = get(m, c.esi, 0x520)?;
                let reference = get(m, c.edi, 0x44)?;
                cmp(c, c.edx, reference);
                if c.edx == reference {
                    c.eax = at(c.esi, 0x510);
                    c.edi = c.ecx;
                    return m.call(c, 0x21_0970, 0x1f_490e);
                }
            }
            low8(&mut c.ebx, 1);
        }
        0x1f_48c8 | 0x1f_490e => {
            x87(c, m, pc, &[0xd9, 0x5c, 0x24, 0x20], Some(at(c.esp, 0x20)))?;
            if pc == 0x1f_490e {
                low8(&mut c.ebx, get8(m, c.esp, 0x18)?)
            }
        }
        0x1f_4952 => {
            c.ebx = c.eax;
            c.eax = get(m, c.esp, 0x14)?;
            return m.call(c, PATH_CLEAR, 0x1f_495d);
        }
        0x1f_495d => {
            c.xmm[0] = [0; 16];
            c.ecx = 0;
            requests::clear_limits(m, c.esi)?;
            let tolerance = get(m, c.esp, 0x1c)?;
            load_ss(c, 0, tolerance);
            put16(m, c.esi, 0x4ac, 0)?;
            for offset in [0x4ae, 0x4d4, 0x4d5] {
                put8(m, c.esi, offset, 0)?
            }
            put(m, c.esi, 0x4e4, NONE)?;
            put8(m, c.esi, 0x4e8, 0)?;
            put16(m, c.esi, 0x4ac, 7)?;
            put(m, c.esi, 0x4b8, c.ebp)?;
            put(m, c.esi, 0x4d0, tolerance)?;
            c.eax = get(m, c.ebx, 0x3c)?;
            if c.eax == NONE {
                c.eax = get(m, c.edi, 0x20)?
            }
            put(m, c.esi, 0x4e4, c.eax)?;
            let flying = get8(m, c.esi, 0x229)?;
            low8(&mut c.eax, flying);
            test8(c, flying);
            if flying != 0 {
                put16(m, c.esi, 0x656, 0)?
            }
            return refresh(c, m);
        }
        0x1f_49f6 => {
            low8(&mut c.ebx, c.eax as u8);
            c.eax = get(m, c.esp, 0x14)?;
            test8(c, c.ebx as u8);
            low8(&mut c.edx, u8::from(c.ebx as u8 == 0));
            c.ecx = c.ebp;
            return call(c, m, &[c.edx, c.eax], 0x26_5c30, 0x1f_4a0a);
        }
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            low8(&mut c.eax, c.ebx as u8);
            c.ebx = pop(c, m)?;
            return m.ret(c, 16);
        }
    }
    load_ss(c, 0, get(m, c.esp, 0x20)?);
    let far = compare(c, 0x1f_4920, SseOp::Comiss, get(m, c.esp, 0x1c)?)? == 0;
    if !far {
        test8(c, c.ebx as u8);
        if c.ebx as u8 == 0 {
            return refresh(c, m);
        }
    }
    replace(c, m, far)
}

fn replace(c: &mut CpuAbi, m: &mut Guest, changed: bool) -> Step {
    if changed {
        put8(m, c.esp, 0x18, 1)?
    }
    c.eax = m.u32(REFS)?;
    c.ebx = get(m, c.eax, 0x44)?;
    c.edi = add(c, (c.ebp & 0xffff) * 0x3c, c.ebx);
    c.ecx = c.edi;
    m.call(c, 0x25_d690, 0x1f_4952)
}

fn refresh(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = get(m, c.esp, 0x14)?;
    call(c, m, &[0, c.ecx], PATH_REFRESH, 0x1f_49f6)
}
