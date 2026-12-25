use super::*;

// The feedback screen.

pub(super) fn feedback_drop(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2b_862d => {
            clear(c, m, pc, 0x51_ecbc)?;
            push_at(c, m, 0x2b_8634, c.esi)?;
            c.esi = c.eax;
            c.eax = c.esi.wrapping_add(0x288);
            c.ecx = c.eax.wrapping_add(4);
            unless_null(c);
            write(c, m, 0x2b_8646, c.esi, 0x45_c1d0)?;
            call(c, m, 0x2b_864c, 0x22_f092, 0x2b_8651)
        }
        0x2b_8651 => {
            push_at(c, m, pc, 0x14_750b)?;
            push_at(c, m, 0x2b_8656, 4)?;
            push_at(c, m, 0x2b_8658, 0x80)?;
            c.eax = c.esi.wrapping_add(0x88);
            push_at(c, m, 0x2b_8663, c.eax)?;
            call(c, m, 0x2b_8664, 0x03_18d0, 0x2b_8669)
        }
        0x2b_8669 => call(c, m, pc, 0x14_74e8, 0x2b_866e),
        _ => {
            c.esi = pop_at(c, m, 0x2b_866e)?;
            ret(c, m, 0x2b_866f, 0)
        }
    }
}

/// Writes the row's type and asks for the next one.
fn feedback_row(c: &mut CpuAbi, m: &mut Guest, pc: u32, call_at: u32, resume: u32) -> Out {
    c.edx = read(c, m, pc, c.esi.wrapping_add(0x70))?;
    call(c, m, call_at, 0x16_b840, resume)
}

/// The row after `call 16b840`: `EAX` is its index.
fn feedback_entry(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Result<(), GuestFault> {
    list_rows(c, m, c.esi, pc)?;
    if matches!(pc, 0x2b_87c5 | 0x2b_888e) {
        c.edi = 0xffff;
    }
    c.eax &= c.edi;
    logic_flags(c, c.eax);
    Ok(())
}

pub(super) fn feedback_new(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2b_86fa => {
            push_at(c, m, pc, c.ebp)?;
            c.ebp = c.esp.wrapping_sub(0x70);
            sub_flags(c, c.esp, 0xa4, 32);
            c.esp = c.esp.wrapping_sub(0xa4);
            push_at(c, m, 0x2b_8705, c.ebx)?;
            push_at(c, m, 0x2b_8706, c.edi)?;
            let value = read(c, m, 0x2b_8707, c.ebp.wrapping_add(0x78))?;
            push_at(c, m, 0x2b_8707, value)?;
            c.eax = c.esi;
            call(c, m, 0x2b_870c, 0x24_bb00, 0x2b_8711)
        }
        0x2b_8711 => {
            push_at(c, m, pc, 0x24_abae)?;
            push_at(c, m, 0x2b_8716, 4)?;
            push_at(c, m, 0x2b_8718, 0x80)?;
            c.eax = c.esi.wrapping_add(0x88);
            push_at(c, m, 0x2b_8723, c.eax)?;
            write(c, m, 0x2b_8724, c.esi, 0x45_c1d0)?;
            call(c, m, 0x2b_872a, 0x02_0670, 0x2b_872f)
        }
        0x2b_872f => {
            c.eax = read(c, m, pc, c.ebp.wrapping_add(0x7c))?;
            c.ebx = c.esi.wrapping_add(0x288);
            c.edx = zero(c);
            for (at, offset, value) in [
                (0x2b_873a, 8, c.edx),
                (0x2b_873d, 4, c.edx),
                (0x2b_8740, 0xc, c.edx),
                (0x2b_8743, 0, 0x45_bdb0),
                (0x2b_8749, 0x10, c.esi),
                (0x2b_874c, 0x14, 0x2b_89ee),
            ] {
                write(c, m, at, c.ebx.wrapping_add(offset), value)?;
            }
            write(c, m, 0x2b_8753, c.esi.wrapping_add(0x2a4), c.eax)?;
            c.eax = c.ebp.wrapping_sub(0x14);
            call(c, m, 0x2b_875c, 0x14_887e, 0x2b_8761)
        }
        0x2b_8761 => {
            c.eax = read(c, m, pc, c.ebp.wrapping_sub(0x14))?;
            c.ecx = zero(c);
            c.eax = dec(c, c.eax);
            let mut signed_in = c.eax == 0;
            if !signed_in {
                c.eax = dec(c, c.eax);
                signed_in = c.eax == 0;
            }
            if signed_in {
                c.ecx = c.ebp.wrapping_sub(0x10);
            }
            c.eax = c.ebp.wrapping_add(0x64);
            push_at(c, m, 0x2b_8772, c.eax)?;
            c.eax = c.ebp.wrapping_sub(0x34);
            push_at(c, m, 0x2b_8776, c.eax)?;
            push_at(c, m, 0x2b_8777, c.ecx)?;
            push_at(c, m, 0x2b_8778, c.edx)?;
            push_at(c, m, 0x2b_8779, 0x47_71c8)?;
            call(c, m, 0x2b_877e, 0x08_c150, 0x2b_8783)
        }
        0x2b_8783 => {
            let mut found = test8(c, c.eax as u8);
            if found {
                c.eax = read(c, m, 0x2b_8787, c.ebp.wrapping_add(0x64))?;
                c.eax |= read(c, m, 0x2b_878a, c.ebp.wrapping_add(0x68))?;
                logic_flags(c, c.eax);
                set_byte(c, m, 0x2b_878d, c.ebp.wrapping_add(0x7b), 1)?;
                found = c.eax != 0;
            }
            if !found {
                set_byte(c, m, 0x2b_8793, c.ebp.wrapping_add(0x7b), 0)?;
            }
            push_at(c, m, 0x2b_8797, 4)?;
            push_at(c, m, 0x2b_8799, 0x45_c298)?;
            push_at(c, m, 0x2b_879e, 0xa)?;
            c.eax = pop_at(c, m, 0x2b_87a0)?;
            call(c, m, 0x2b_87a1, 0x1a_480d, 0x2b_87a6)
        }
        0x2b_87a6 => {
            write(c, m, pc, c.esi.wrapping_add(0x70), c.eax)?;
            call(c, m, 0x2b_87a9, 0x16_b790, 0x2b_87ae)
        }
        0x2b_87ae => {
            c.eax = read(c, m, pc, c.esi.wrapping_add(0x2a4))?;
            sub_flags(c, c.eax, 1, 32);
            if c.eax == 1 {
                return feedback_row(c, m, 0x2b_87bd, 0x2b_87c0, 0x2b_87c5);
            }
            sub_flags(c, c.eax, 2, 32);
            if c.eax == 2 {
                return feedback_row(c, m, 0x2b_8886, 0x2b_8889, 0x2b_888e);
            }
            feedback_focus(c, m)
        }
        0x2b_87c5 => {
            feedback_entry(c, m, pc)?;
            let at = c.ecx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(2);
            word(c, m, 0x2b_87d2, at)?;
            logic_flags(c, 0);
            set_word(c, m, 0x2b_87d2, at, 0)?;
            feedback_row(c, m, 0x2b_87d8, 0x2b_87db, 0x2b_87e0)
        }
        0x2b_87e0 => {
            feedback_entry(c, m, pc)?;
            row_type(c, m, 0x2b_87e8, 1)?;
            feedback_row(c, m, 0x2b_87ef, 0x2b_87f2, 0x2b_87f7)
        }
        0x2b_87f7 => {
            feedback_entry(c, m, pc)?;
            row_type(c, m, 0x2b_87ff, 2)?;
            feedback_row(c, m, 0x2b_8806, 0x2b_8809, 0x2b_880e)
        }
        0x2b_880e => {
            feedback_entry(c, m, pc)?;
            row_type(c, m, 0x2b_8816, 3)?;
            feedback_row(c, m, 0x2b_881d, 0x2b_8820, 0x2b_8825)
        }
        0x2b_8825 => {
            feedback_entry(c, m, pc)?;
            row_type(c, m, 0x2b_882d, 4)?;
            feedback_row(c, m, 0x2b_8834, 0x2b_8837, 0x2b_883c)
        }
        0x2b_883c => {
            feedback_entry(c, m, pc)?;
            row_type(c, m, 0x2b_8844, 5)?;
            feedback_row(c, m, 0x2b_884b, 0x2b_884e, 0x2b_8853)
        }
        0x2b_8853 => {
            feedback_entry(c, m, pc)?;
            let extra = byte(c, m, 0x2b_885b, c.ebp.wrapping_add(0x7b))?;
            sub_flags(c, extra.into(), 0, 8);
            row_type(c, m, 0x2b_885f, 6)?;
            if extra == 0 {
                return feedback_focus(c, m);
            }
            feedback_row(c, m, 0x2b_8868, 0x2b_886b, 0x2b_8870)
        }
        0x2b_8870 => {
            feedback_entry(c, m, pc)?;
            row_type(c, m, 0x2b_8878, 7)?;
            feedback_focus(c, m)
        }
        0x2b_888e => {
            feedback_entry(c, m, pc)?;
            row_type(c, m, 0x2b_889b, 8)?;
            feedback_row(c, m, 0x2b_88a2, 0x2b_88a5, 0x2b_88aa)
        }
        0x2b_88aa => {
            feedback_entry(c, m, pc)?;
            row_type(c, m, 0x2b_88b2, 9)?;
            feedback_focus(c, m)
        }
        _ => {
            c.edi = pop_at(c, m, 0x2b_88c6)?;
            c.eax = c.esi;
            c.ebx = pop_at(c, m, 0x2b_88c9)?;
            add_flags(c, c.ebp, 0x70);
            c.ebp = c.ebp.wrapping_add(0x70);
            c.eip = 0x2b_88cd;
            leave(c, m)?;
            ret(c, m, 0x2b_88ce, 8)
        }
    }
}

fn feedback_focus(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = c.esi.wrapping_add(0x84);
    c.edx = c.ebx;
    call(c, m, 0x2b_88c1, 0x22_f4cd, 0x2b_88c6)
}

pub(super) fn feedback_format(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2b_88d1 => {
            push_at(c, m, pc, c.ebx)?;
            c.ebx = stack(c, m, 0x2b_88d2, 8)?;
            push_at(c, m, 0x2b_88d6, c.esi)?;
            push_at(c, m, 0x2b_88d7, c.edi)?;
            push_at(c, m, 0x2b_88d8, 0)?;
            push_at(c, m, 0x2b_88da, 0)?;
            c.esi = c.ecx;
            push_at(c, m, 0x2b_88de, 6)?;
            c.ecx = c.ebx;
            call(c, m, 0x2b_88e2, 0x22_edb8, 0x2b_88e7)
        }
        0x2b_88e7 => {
            c.esi = read(c, m, pc, c.esi.wrapping_add(0x70))?;
            c.edi = c.eax;
            c.eax = read(c, m, 0x2b_88ec, c.ebx.wrapping_add(0x70))?;
            call(c, m, 0x2b_88ef, 0x16_bae0, 0x2b_88f4)
        }
        0x2b_88f4 => {
            if !test(c, c.edi) || !test(c, c.eax) {
                return feedback_format(0x2b_895b, c, m);
            }
            c.eax = word(c, m, 0x2b_88fc, c.eax.wrapping_add(2))? as i16 as u32;
            sub_flags(c, c.eax, 9, 32);
            const IDS: [u32; 10] = [
                0x0d00_0291,
                0x0b00_0292,
                0x0c00_0293,
                0x0800_0294,
                0x1000_0295,
                0x0a00_0296,
                0x0800_0297,
                0x0d00_0298,
                0x0c00_0299,
                0x1500_029a,
            ];
            match IDS.get(c.eax as usize) {
                Some(&id) => c.eax = id,
                None => {
                    c.eax = u32::MAX;
                    logic_flags(c, c.eax);
                }
            }
            push_at(c, m, 0x2b_8955, c.eax)?;
            call(c, m, 0x2b_8956, 0x25_3b1a, 0x2b_895b)
        }
        _ => {
            c.edi = pop_at(c, m, 0x2b_895b)?;
            c.esi = pop_at(c, m, 0x2b_895c)?;
            c.ebx = pop_at(c, m, 0x2b_895d)?;
            ret(c, m, 0x2b_895e, 8)
        }
    }
}

pub(super) fn feedback_load(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2b_8a89 => {
            push_at(c, m, pc, c.ebx)?;
            push_at(c, m, 0x2b_8a8a, c.edi)?;
            push_at(c, m, 0x2b_8a8b, 0x8c0)?;
            call(c, m, 0x2b_8a90, 0x1a_47fd, 0x2b_8a95)
        }
        0x2b_8a95 => {
            if !test(c, c.eax) {
                c.edi = zero(c);
                return feedback_show(c, m);
            }
            c.ebx = stack(c, m, 0x2b_8a99, 0xc)?;
            c.ecx = zero(c);
            c.ecx = word(c, m, 0x2b_8a9f, c.esi.wrapping_add(2))?.into();
            c.edi = c.eax;
            push_at(c, m, 0x2b_8aa5, c.ecx)?;
            let value = read(c, m, 0x2b_8aa6, c.esi.wrapping_add(8))?;
            push_at(c, m, 0x2b_8aa6, value)?;
            let value = read(c, m, 0x2b_8aa9, c.esi.wrapping_add(4))?;
            push_at(c, m, 0x2b_8aa9, value)?;
            call(c, m, 0x2b_8aac, 0x2b_868e, 0x2b_8ab1)
        }
        0x2b_8ab1 => {
            c.edi = c.eax;
            feedback_show(c, m)
        }
        _ => {
            c.eax = c.edi;
            c.edi = pop_at(c, m, 0x2b_8ac8)?;
            c.ebx = pop_at(c, m, 0x2b_8ac9)?;
            ret(c, m, 0x2b_8aca, 4)
        }
    }
}

fn feedback_show(c: &mut CpuAbi, m: &mut Guest) -> Out {
    if !test(c, c.edi) {
        return feedback_load(0x2b_8ac6, c, m);
    }
    c.ebx = c.esi;
    set_byte(c, m, 0x2b_8abd, c.edi.wrapping_add(0x6c), 1)?;
    call(c, m, 0x2b_8ac1, 0x14_7f6d, 0x2b_8ac6)
}

/// The three loaders differ only in the screen's kind.
pub(super) fn feedback_loader(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    let entry = 0x2b_8acd + ((pc - 0x2b_8acd) & !0xf);
    if pc == entry {
        push_at(c, m, pc, c.esi)?;
        c.esi = stack(c, m, pc + 1, 8)?;
        push_at(c, m, pc + 5, (entry - 0x2b_8acd) >> 4)?;
        return call(c, m, pc + 7, 0x2b_8a89, pc + 12);
    }
    c.esi = pop_at(c, m, pc)?;
    ret(c, m, pc + 1, 4)
}

pub(super) fn feedback_load_function(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = read(c, m, pc, c.ecx.wrapping_add(0x8bc))?;
    c.ecx = dec(c, c.ecx);
    c.eax = 0x2b_8acd;
    if c.ecx == 0 {
        c.eax = 0x2b_8add;
        return ret(c, m, 0x2b_8b19, 0);
    }
    c.ecx = dec(c, c.ecx);
    if c.ecx != 0 {
        return ret(c, m, 0x2b_8b19, 0);
    }
    c.eax = 0x2b_8aed;
    ret(c, m, 0x2b_8b13, 0)
}
