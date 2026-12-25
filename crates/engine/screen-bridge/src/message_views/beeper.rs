use super::*;

// The invite beeper.

pub(super) fn beeper_load(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2b_739a => {
            push_at(c, m, pc, c.esi)?;
            push_at(c, m, 0x2b_739b, c.edi)?;
            push_at(c, m, 0x2b_739c, 0x630)?;
            call(c, m, 0x2b_73a1, 0x1a_47fd, 0x2b_73a6)
        }
        0x2b_73a6 => {
            let got = test(c, c.eax);
            c.edi = stack(c, m, 0x2b_73a8, 0xc)?;
            if got {
                c.ecx = zero(c);
                c.ecx = word(c, m, 0x2b_73b0, c.edi.wrapping_add(2))?.into();
                push_at(c, m, 0x2b_73b4, c.ecx)?;
                let value = read(c, m, 0x2b_73b5, c.edi.wrapping_add(8))?;
                push_at(c, m, 0x2b_73b5, value)?;
                let value = read(c, m, 0x2b_73b8, c.edi.wrapping_add(4))?;
                push_at(c, m, 0x2b_73b8, value)?;
                call(c, m, 0x2b_73bb, 0x2b_73dd, 0x2b_73c0)
            } else {
                c.esi = zero(c);
                beeper_show(c, m)
            }
        }
        0x2b_73c0 => {
            c.esi = c.eax;
            beeper_show(c, m)
        }
        _ => {
            c.edi = pop_at(c, m, 0x2b_73d6)?;
            c.eax = c.esi;
            c.esi = pop_at(c, m, 0x2b_73d9)?;
            ret(c, m, 0x2b_73da, 4)
        }
    }
}

fn beeper_show(c: &mut CpuAbi, m: &mut Guest) -> Out {
    if !test(c, c.esi) {
        return beeper_load(0x2b_73d6, c, m);
    }
    c.eax = read(c, m, 0x2b_73ca, c.esi)?;
    push_at(c, m, 0x2b_73cc, c.edi)?;
    c.ecx = c.esi;
    set_byte(c, m, 0x2b_73cf, c.esi.wrapping_add(0x6c), 1)?;
    let target = read(c, m, 0x2b_73d3, c.eax.wrapping_add(0x48))?;
    call(c, m, 0x2b_73d3, target, 0x2b_73d6)
}

pub(super) fn beeper_new(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    if pc == 0x2b_73dd {
        push_at(c, m, pc, c.edi)?;
        let value = stack(c, m, 0x2b_73de, 0x10)?;
        push_at(c, m, 0x2b_73de, value)?;
        c.edi = c.eax;
        for at in [0x2b_73e4, 0x2b_73e8] {
            let value = stack(c, m, at, 0x10)?;
            push_at(c, m, at, value)?;
        }
        push_at(c, m, 0x2b_73ec, 0xc0)?;
        return call(c, m, 0x2b_73f1, 0x22_f5ca, 0x2b_73f6);
    }
    let at = c.edi.wrapping_add(0x610);
    word(c, m, 0x2b_73f6, at)?;
    logic_flags(c, 0);
    set_word(c, m, 0x2b_73f6, at, 0)?;
    write(c, m, 0x2b_73fe, c.edi, 0x45_bd40)?;
    c.eax = c.edi;
    c.edi = pop_at(c, m, 0x2b_7406)?;
    ret(c, m, 0x2b_7407, 0xc)
}

pub(super) fn beeper_open(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2b_740a => {
            push_at(c, m, pc, c.ebp)?;
            c.ebp = c.esp;
            sub_flags(c, c.esp, 0x6c, 32);
            c.esp = c.esp.wrapping_sub(0x6c);
            push_at(c, m, 0x2b_7410, c.ebx)?;
            push_at(c, m, 0x2b_7411, c.esi)?;
            c.ebx = c.ecx;
            c.esi = read(c, m, 0x2b_7414, c.ebx.wrapping_add(0x70))?;
            push_at(c, m, 0x2b_7417, c.edi)?;
            call(c, m, 0x2b_7418, 0x14_80ff, 0x2b_741d)
        }
        0x2b_741d => {
            write(c, m, pc, c.ebp.wrapping_sub(4), c.eax)?;
            c.eax = zero(c);
            push_at(c, m, 0x2b_7422, 0x14)?;
            for (at, offset) in [
                (0x2b_7424, 0x6c),
                (0x2b_7427, 0x64),
                (0x2b_742a, 0x60),
                (0x2b_742d, 0x5c),
                (0x2b_7430, 0x58),
            ] {
                write(c, m, at, c.ebp.wrapping_sub(offset), c.eax)?;
            }
            c.ecx = pop_at(c, m, 0x2b_7433)?;
            write(c, m, 0x2b_7434, c.ebp.wrapping_sub(0x68), 1)?;
            c.edi = c.ebp.wrapping_sub(0x54);
            rep_stos(c, m, 0x2b_743e)?;
            c.eax = c.ebp.wrapping_sub(0x6c);
            c.ecx = c.ebx;
            call(c, m, 0x2b_7445, 0x22_f8df, 0x2b_744a)
        }
        0x2b_744a => {
            c.ecx = c.ebx;
            call(c, m, 0x2b_744c, 0x22_e315, 0x2b_7451)
        }
        0x2b_7451 => {
            push_at(c, m, pc, 8)?;
            c.eax = pop_at(c, m, 0x2b_7453)?;
            call(c, m, 0x2b_7454, 0x23_6299, 0x2b_7459)
        }
        _ => {
            c.edi = pop_at(c, m, 0x2b_7459)?;
            c.esi = pop_at(c, m, 0x2b_745a)?;
            c.ebx = pop_at(c, m, 0x2b_745b)?;
            c.eip = 0x2b_745c;
            leave(c, m)?;
            ret(c, m, 0x2b_745d, 4)
        }
    }
}

pub(super) fn set_sender(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    push_at(c, m, pc, 0x10)?;
    add_flags(c, c.ecx, 0x610);
    c.ecx = c.ecx.wrapping_add(0x610);
    c.eax = pop_at(c, m, 0x2b_7468)?;
    jump(c, 0x13_fc90)
}

pub(super) fn set_icon(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2b_746e => {
            push_at(c, m, pc, 0)?;
            push_at(c, m, 0x2b_7470, 0)?;
            push_at(c, m, 0x2b_7472, 8)?;
            call(c, m, 0x2b_7474, 0x22_edb8, 0x2b_7479)
        }
        0x2b_7479 => {
            if !test(c, c.eax) {
                return ret(c, m, 0x2b_7488, 4);
            }
            c.edx = stack(c, m, 0x2b_747d, 4)?;
            c.ecx = c.eax;
            call(c, m, 0x2b_7483, 0x2b_0a14, 0x2b_7488)
        }
        _ => ret(c, m, 0x2b_7488, 4),
    }
}

pub(super) fn beeper_update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2b_748b => {
            push_at(c, m, pc, c.esi)?;
            push_at(c, m, 0x2b_748c, c.edi)?;
            c.esi = c.ecx;
            call(c, m, 0x2b_748f, 0x22_e391, 0x2b_7494)
        }
        0x2b_7494 => {
            c.edi = c.esi.wrapping_add(0x610);
            let value = word(c, m, 0x2b_749a, c.edi)?;
            sub_flags(c, value.into(), 0, 16);
            if value == 0 {
                return beeper_update(0x2b_74c0, c, m);
            }
            push_at(c, m, 0x2b_74a0, 0)?;
            push_at(c, m, 0x2b_74a2, 1)?;
            push_at(c, m, 0x2b_74a4, 6)?;
            c.ecx = c.esi;
            call(c, m, 0x2b_74a8, 0x22_edb8, 0x2b_74ad)
        }
        0x2b_74ad => {
            if !test(c, c.eax) {
                return beeper_update(0x2b_74c0, c, m);
            }
            c.edx = read(c, m, 0x2b_74b1, c.eax)?;
            c.ecx = c.eax;
            let target = read(c, m, 0x2b_74b5, c.edx.wrapping_add(0x3c))?;
            call(c, m, 0x2b_74b5, target, 0x2b_74b8)
        }
        0x2b_74b8 => {
            c.edx = read(c, m, pc, c.eax)?;
            push_at(c, m, 0x2b_74ba, c.edi)?;
            c.ecx = c.eax;
            let target = read(c, m, 0x2b_74bd, c.edx.wrapping_add(4))?;
            call(c, m, 0x2b_74bd, target, 0x2b_74c0)
        }
        _ => {
            c.edi = pop_at(c, m, 0x2b_74c0)?;
            c.esi = pop_at(c, m, 0x2b_74c1)?;
            ret(c, m, 0x2b_74c2, 0)
        }
    }
}
