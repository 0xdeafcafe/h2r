use super::*;

// The send screen.

/// Gives the list's current row the type `row`.
pub(super) fn row_type(c: &mut CpuAbi, m: &mut Guest, pc: u32, row: u16) -> Result<(), GuestFault> {
    let at = c.ecx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(2);
    set_word(c, m, pc, at, row)
}

/// `mov ecx, [esi+0x70]; mov ecx, [ecx+0x44]`.
pub(super) fn list_rows(c: &mut CpuAbi, m: &Guest, object: u32, pc: u32) -> Result<(), GuestFault> {
    c.ecx = read(c, m, pc, object.wrapping_add(0x70))?;
    c.ecx = read(c, m, pc + 3, c.ecx.wrapping_add(0x44))?;
    Ok(())
}

pub(super) fn send_list_new(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2b_7b48 => {
            push_at(c, m, pc, c.ebx)?;
            push_at(c, m, 0x2b_7b49, c.ebp)?;
            push_at(c, m, 0x2b_7b4a, c.edi)?;
            let value = stack(c, m, 0x2b_7b4b, 0x10)?;
            push_at(c, m, 0x2b_7b4b, value)?;
            c.eax = c.esi;
            call(c, m, 0x2b_7b51, 0x24_bb00, 0x2b_7b56)
        }
        0x2b_7b56 => {
            push_at(c, m, pc, 0x24_abae)?;
            push_at(c, m, 0x2b_7b5b, 3)?;
            push_at(c, m, 0x2b_7b5d, 0x80)?;
            c.eax = c.esi.wrapping_add(0x88);
            push_at(c, m, 0x2b_7b68, c.eax)?;
            write(c, m, 0x2b_7b69, c.esi, 0x45_c068)?;
            call(c, m, 0x2b_7b6f, 0x02_0670, 0x2b_7b74)
        }
        0x2b_7b74 => send_list_fields(c, m),
        0x2b_7bef => {
            write(c, m, pc, c.esi.wrapping_add(0x70), c.eax)?;
            call(c, m, 0x2b_7bf2, 0x16_b790, 0x2b_7bf7)
        }
        0x2b_7bf7 => {
            c.eax = c.esi;
            call(c, m, 0x2b_7bf9, 0x1a_2c81, 0x2b_7bfe)
        }
        0x2b_7bfe => call(c, m, pc, 0x19_06da, 0x2b_7c03),
        0x2b_7c03 => {
            c.edx = read(c, m, pc, c.esi.wrapping_add(0x70))?;
            set_byte(c, m, 0x2b_7c06, c.esp.wrapping_add(0x10), c.eax as u8)?;
            call(c, m, 0x2b_7c0a, 0x16_b840, 0x2b_7c0f)
        }
        0x2b_7c0f => {
            list_rows(c, m, c.esi, pc)?;
            c.edi = 0xffff;
            c.eax &= c.edi;
            logic_flags(c, c.eax);
            let voice = byte(c, m, 0x2b_7c1c, c.esp.wrapping_add(0x10))?;
            sub_flags(c, voice.into(), c.ebx & 0xff, 8);
            row_type(c, m, 0x2b_7c20, c.ebx as u16)?;
            if equal(c) {
                return send_list_focus(c, m);
            }
            c.edx = read(c, m, 0x2b_7c27, c.esi.wrapping_add(0x70))?;
            call(c, m, 0x2b_7c2a, 0x16_b840, 0x2b_7c2f)
        }
        0x2b_7c2f => {
            list_rows(c, m, c.esi, pc)?;
            c.eax &= c.edi;
            logic_flags(c, c.eax);
            row_type(c, m, 0x2b_7c37, 1)?;
            c.edx = read(c, m, 0x2b_7c3e, c.esi.wrapping_add(0x70))?;
            call(c, m, 0x2b_7c41, 0x16_b840, 0x2b_7c46)
        }
        0x2b_7c46 => {
            list_rows(c, m, c.esi, pc)?;
            c.eax &= c.edi;
            logic_flags(c, c.eax);
            row_type(c, m, 0x2b_7c4e, 2)?;
            send_list_focus(c, m)
        }
        _ => {
            c.edi = pop_at(c, m, 0x2b_7c62)?;
            c.ebp = pop_at(c, m, 0x2b_7c63)?;
            c.eax = c.esi;
            c.ebx = pop_at(c, m, 0x2b_7c66)?;
            ret(c, m, 0x2b_7c67, 4)
        }
    }
}

fn send_list_fields(c: &mut CpuAbi, m: &mut Guest) -> Out {
    let at = c.esi.wrapping_add(0x418);
    read(c, m, 0x2b_7b74, at)?;
    logic_flags(c, u32::MAX);
    write(c, m, 0x2b_7b74, at, u32::MAX)?;
    c.ebx = zero(c);
    for (pc, offset) in [(0x2b_7b7d, 0x20c), (0x2b_7b83, 0x410), (0x2b_7b89, 0x414)] {
        write(c, m, pc, c.esi.wrapping_add(offset), c.ebx)?;
    }
    set_byte(c, m, 0x2b_7b8f, c.esi.wrapping_add(0x41c), c.ebx as u8)?;
    push_at(c, m, 0x2b_7b95, 4)?;
    c.edx = pop_at(c, m, 0x2b_7b97)?;
    write(c, m, 0x2b_7b98, c.esi.wrapping_add(0x208), c.edx)?;
    c.ebp = c.esi.wrapping_add(0x420);
    for (pc, offset, value) in [
        (0x2b_7ba4, 8, c.ebx),
        (0x2b_7ba7, 4, c.ebx),
        (0x2b_7baa, 0xc, c.ebx),
        (0x2b_7bad, 0, 0x45_bdb0),
        (0x2b_7bb4, 0x10, c.esi),
        (0x2b_7bb7, 0x14, 0x2b_7d40),
    ] {
        write(c, m, pc, c.ebp.wrapping_add(offset), value)?;
    }
    set_word(c, m, 0x2b_7bbe, c.esi.wrapping_add(0x210), c.ebx as u16)?;
    c.eax = zero(c);
    c.ecx = 0x1266;
    c.edi = 0x50_4948;
    rep_stos(c, m, 0x2b_7bd1)?;
    push_at(c, m, 0x2b_7bd3, c.edx)?;
    push_at(c, m, 0x2b_7bd4, 0x45_c0c0)?;
    push_at(c, m, 0x2b_7bd9, 3)?;
    set_word(c, m, 0x2b_7bdb, c.edi, c.eax as u16)?;
    c.edi = c.edi.wrapping_add(step(c, 2));
    c.eax = pop_at(c, m, 0x2b_7bdd)?;
    write(c, m, 0x2b_7bde, 0x50_4940, c.ebx)?;
    write(c, m, 0x2b_7be4, 0x50_92e4, c.ebx)?;
    call(c, m, 0x2b_7bea, 0x1a_480d, 0x2b_7bef)
}

fn send_list_focus(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = c.esi.wrapping_add(0x84);
    c.edx = c.ebp;
    call(c, m, 0x2b_7c5d, 0x22_f4cd, 0x2b_7c62)
}

pub(super) fn send_selected(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2b_7d40 => {
            push_at(c, m, pc, c.esi)?;
            c.esi = c.ecx;
            c.edx = c.esi;
            call(c, m, 0x2b_7d45, 0x22_eeee, 0x2b_7d4a)
        }
        0x2b_7d4a => {
            let busy = byte(c, m, pc, c.eax.wrapping_add(0xa4c))?;
            sub_flags(c, busy.into(), 0, 8);
            if busy != 0 {
                return send_refused(c, m);
            }
            call(c, m, 0x2b_7d53, 0x06_c7e0, 0x2b_7d58)
        }
        0x2b_7d58 => {
            if !test8(c, c.eax as u8) {
                return send_refused(c, m);
            }
            c.eax = stack(c, m, 0x2b_7d5c, 0xc)?;
            c.eax = read(c, m, 0x2b_7d60, c.eax)?;
            sub_flags(c, c.eax, u32::MAX, 32);
            if c.eax == u32::MAX {
                return send_selected(0x2b_7da2, c, m);
            }
            c.eax &= 0xffff;
            logic_flags(c, c.eax);
            sub_flags(c, c.eax, 0, 32);
            if c.eax == 0 {
                let value = stack(c, m, 0x2b_7d8f, 8)?;
                push_at(c, m, 0x2b_7d8f, value)?;
                return call(c, m, 0x2b_7d93, 0x2b_7e69, 0x2b_7d98);
            }
            c.eax = dec(c, c.eax);
            if c.eax == 0 {
                let value = stack(c, m, 0x2b_7d82, 8)?;
                push_at(c, m, 0x2b_7d82, value)?;
                c.eax = c.esi;
                return call(c, m, 0x2b_7d88, 0x2b_7da6, 0x2b_7d8d);
            }
            c.eax = dec(c, c.eax);
            if c.eax != 0 {
                return send_selected(0x2b_7da2, c, m);
            }
            c.esi = stack(c, m, 0x2b_7d77, 8)?;
            call(c, m, 0x2b_7d7b, 0x2b_7de4, 0x2b_7d80)
        }
        _ => {
            c.esi = pop_at(c, m, 0x2b_7da2)?;
            ret(c, m, 0x2b_7da3, 8)
        }
    }
}

fn send_refused(c: &mut CpuAbi, m: &mut Guest) -> Out {
    push_at(c, m, 0x2b_7d9a, 2)?;
    c.eax = pop_at(c, m, 0x2b_7d9c)?;
    call(c, m, 0x2b_7d9d, 0x23_6299, 0x2b_7da2)
}

pub(super) fn add_text(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2b_7da6 => {
            push_at(c, m, pc, c.esi)?;
            push_at(c, m, 0x2b_7da7, c.edi)?;
            c.edi = c.eax.wrapping_add(0x210);
            c.edx = zero(c);
            c.ecx = c.edi;
            c.esi = 0x100;
            loop {
                let letter = word(c, m, 0x2b_7db7, c.ecx)?;
                sub_flags(c, letter.into(), 0, 16);
                if letter == 0 {
                    break;
                }
                inc_flags(c, c.edx);
                c.edx += 1;
                for _ in 0..2 {
                    inc_flags(c, c.ecx);
                    c.ecx = c.ecx.wrapping_add(1);
                }
                sub_flags(c, c.edx, c.esi, 32);
                if c.edx >= c.esi {
                    break;
                }
            }
            if !test(c, c.edx) {
                return call(c, m, 0x2b_7dc8, 0x2b_7fc5, 0x2b_7dcd);
            }
            add_text(0x2b_7dcd, c, m)
        }
        0x2b_7dcd => {
            c.eax = stack(c, m, pc, 0xc)?;
            c.eax = read(c, m, 0x2b_7dd1, c.eax)?;
            c.ecx = read(c, m, 0x2b_7dd3, c.eax.wrapping_add(4))?;
            push_at(c, m, 0x2b_7dd6, c.esi)?;
            push_at(c, m, 0x2b_7dd7, c.edi)?;
            push_at(c, m, 0x2b_7dd8, 0xe)?;
            call(c, m, 0x2b_7dda, 0x23_8c21, 0x2b_7ddf)
        }
        _ => {
            c.edi = pop_at(c, m, 0x2b_7ddf)?;
            c.esi = pop_at(c, m, 0x2b_7de0)?;
            ret(c, m, 0x2b_7de1, 4)
        }
    }
}

/// `and dword [at], 0`.
pub(super) fn clear(c: &mut CpuAbi, m: &mut Guest, pc: u32, at: u32) -> Result<(), GuestFault> {
    read(c, m, pc, at)?;
    logic_flags(c, 0);
    write(c, m, pc, at, 0)
}

pub(super) fn add_voice(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2b_7de4 => {
            push_at(c, m, pc, c.ebp)?;
            c.ebp = c.esp;
            sub_flags(c, c.esp, 0x20, 32);
            c.esp = c.esp.wrapping_sub(0x20);
            c.eax = read(c, m, 0x2b_7dea, c.esi)?;
            c.eax = read(c, m, 0x2b_7dec, c.eax.wrapping_add(4))?;
            call(c, m, 0x2b_7def, 0x05_36b0, 0x2b_7df4)
        }
        0x2b_7df4 => {
            if !test8(c, c.eax as u8) {
                push_at(c, m, 0x2b_7e5f, 2)?;
                c.eax = pop_at(c, m, 0x2b_7e61)?;
                return call(c, m, 0x2b_7e62, 0x23_6299, 0x2b_7e67);
            }
            c.eax = read(c, m, 0x2b_7df8, c.esi)?;
            clear(c, m, 0x2b_7dfa, c.ebp.wrapping_sub(0x14))?;
            c.ecx = read(c, m, 0x2b_7dfe, c.eax.wrapping_add(4))?;
            c.edx = zero(c);
            push_at(c, m, 0x2b_7e03, 0x2c_9012)?;
            inc_flags(c, 0);
            c.edx = shl(c, 1, c.ecx);
            push_at(c, m, 0x2b_7e0b, 4)?;
            push_at(c, m, 0x2b_7e0d, 1)?;
            c.eax &= !0xffff;
            logic_flags(c, 0);
            push_at(c, m, 0x2b_7e12, c.edx)?;
            c.edx = zero(c);
            c.ecx = c.ebp.wrapping_sub(0x20);
            call(c, m, 0x2b_7e18, 0x14_9f49, 0x2b_7e1d)
        }
        0x2b_7e1d => {
            c.eax = c.ecx;
            push_at(c, m, 0x2b_7e1f, c.eax)?;
            let target = read(c, m, 0x2b_7e20, c.ebp.wrapping_sub(4))?;
            call(c, m, 0x2b_7e20, target, 0x2b_7e23)
        }
        0x2b_7e23 => {
            clear(c, m, pc, 0x50_4940)?;
            clear(c, m, 0x2b_7e2a, 0x50_92e4)?;
            if test(c, c.eax) {
                for (at, offset, value) in [
                    (0x2b_7e35, 0x61c, 0x50_4948),
                    (0x2b_7e3f, 0x620, 0x499a),
                    (0x2b_7e49, 0x624, 0x50_4940),
                    (0x2b_7e53, 0x628, 0x50_92e4),
                ] {
                    write(c, m, at, c.eax.wrapping_add(offset), value)?;
                }
                c.eip = 0x2b_7e5d;
                leave(c, m)?;
                return ret(c, m, 0x2b_7e5e, 0);
            }
            add_voice(0x2b_7e67, c, m)
        }
        _ => {
            c.eip = 0x2b_7e67;
            leave(c, m)?;
            ret(c, m, 0x2b_7e68, 0)
        }
    }
}

pub(super) fn send_update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2b_81cb => {
            push_at(c, m, pc, c.ecx)?;
            push_at(c, m, 0x2b_81cc, c.ecx)?;
            push_at(c, m, 0x2b_81cd, c.ebx)?;
            push_at(c, m, 0x2b_81ce, c.ebp)?;
            push_at(c, m, 0x2b_81cf, c.esi)?;
            push_at(c, m, 0x2b_81d0, c.edi)?;
            c.ebx = zero(c);
            push_at(c, m, 0x2b_81d3, c.ebx)?;
            push_at(c, m, 0x2b_81d4, 2)?;
            push_at(c, m, 0x2b_81d6, 6)?;
            c.esi = c.ecx;
            call(c, m, 0x2b_81da, 0x22_edb8, 0x2b_81df)
        }
        0x2b_81df => {
            push_at(c, m, pc, c.ebx)?;
            push_at(c, m, 0x2b_81e0, 6)?;
            push_at(c, m, 0x2b_81e2, 8)?;
            c.ecx = c.esi;
            c.ebp = c.eax;
            call(c, m, 0x2b_81e8, 0x22_edb8, 0x2b_81ed)
        }
        0x2b_81ed => {
            push_at(c, m, pc, c.ebx)?;
            push_at(c, m, 0x2b_81ee, 4)?;
            push_at(c, m, 0x2b_81f0, 6)?;
            c.ecx = c.esi;
            write(c, m, 0x2b_81f4, c.esp.wrapping_add(0x1c), c.eax)?;
            call(c, m, 0x2b_81f8, 0x22_edb8, 0x2b_81fd)
        }
        0x2b_81fd => send_title(c, m),
        0x2b_8277 => {
            sub_flags(c, c.ebp, c.ebx, 32);
            if c.ebp == c.ebx {
                return send_meter(c, m);
            }
            c.eax = read(c, m, 0x2b_827b, c.ebp)?;
            c.ecx = c.ebp;
            let target = read(c, m, 0x2b_8280, c.eax.wrapping_add(0x3c))?;
            call(c, m, 0x2b_8280, target, 0x2b_8283)
        }
        0x2b_8283 => {
            c.edx = read(c, m, pc, c.eax)?;
            c.ecx = c.esi.wrapping_add(0x824);
            push_at(c, m, 0x2b_828b, c.ecx)?;
            c.ecx = c.eax;
            let target = read(c, m, 0x2b_828e, c.edx.wrapping_add(4))?;
            call(c, m, 0x2b_828e, target, 0x2b_8291)
        }
        0x2b_8291 => send_meter(c, m),
        0x2b_82dc => {
            c.ecx = c.esi;
            call(c, m, 0x2b_82de, 0x22_e391, 0x2b_82e3)
        }
        0x2b_82e3 => {
            let busy = byte(c, m, pc, c.esi.wrapping_add(0xa4c))?;
            sub_flags(c, busy.into(), c.ebx & 0xff, 8);
            if equal(c) {
                return send_update(0x2b_8316, c, m);
            }
            c.eax = zero(c);
            let flags = byte(c, m, 0x2b_82ed, c.esi.wrapping_add(0x42))?;
            set_al(c, flags);
            c.eax = shr(c, c.eax, 1);
            if test(c, c.eax & 1) {
                return send_update(0x2b_8316, c, m);
            }
            c.eax = read(c, m, 0x2b_82f6, c.esi.wrapping_add(0xa2c))?;
            sub_flags(c, c.eax, u32::MAX, 32);
            if c.eax != u32::MAX {
                return call(c, m, 0x2b_8301, 0x06_b5d0, 0x2b_8306);
            }
            send_finish(c, m)
        }
        0x2b_8306 => {
            sub_flags(c, c.eax, c.ebx, 32);
            c.eax = c.eax.wrapping_sub(c.ebx);
            if c.eax == 0 {
                return send_update(0x2b_8316, c, m);
            }
            c.eax = dec(c, c.eax);
            if c.eax == 0 {
                return send_update(0x2b_8316, c, m);
            }
            send_finish(c, m)
        }
        _ => {
            c.edi = pop_at(c, m, 0x2b_8316)?;
            c.esi = pop_at(c, m, 0x2b_8317)?;
            c.ebp = pop_at(c, m, 0x2b_8318)?;
            c.ebx = pop_at(c, m, 0x2b_8319)?;
            c.ecx = pop_at(c, m, 0x2b_831a)?;
            c.ecx = pop_at(c, m, 0x2b_831b)?;
            ret(c, m, 0x2b_831c, 0)
        }
    }
}

fn send_finish(c: &mut CpuAbi, m: &mut Guest) -> Out {
    push_at(c, m, 0x2b_830d, 3)?;
    c.ecx = c.esi;
    call(c, m, 0x2b_8311, 0x22_e957, 0x2b_8316)
}

/// Picks the title string from the send screen's kind and state.
fn send_title(c: &mut CpuAbi, m: &mut Guest) -> Out {
    write(c, m, 0x2b_81fd, c.esp.wrapping_add(0x14), c.eax)?;
    c.eax = read(c, m, 0x2b_8201, c.esi.wrapping_add(0x81c))?;
    c.eax = dec(c, c.eax);
    if c.eax == 0 {
        return send_title_push(c, m, 0x2b_8267, 0x1d00_02cc);
    }
    c.eax = dec(c, c.eax);
    if c.eax == 0 {
        return send_title_push(c, m, 0x2b_8260, 0x1b00_02d1);
    }
    c.eax = dec(c, c.eax);
    let third = equal(c);
    c.eax = read(c, m, 0x2b_820e, c.esi.wrapping_add(0xa50))?;
    let ((first_at, first), (second_at, second), (other_at, other)) = if third {
        (
            (0x2b_8240, 0x2600_02cf),
            (0x2b_8252, 0x2800_02d0),
            (0x2b_8259, 0x1b00_02ce),
        )
    } else {
        (
            (0x2b_821b, 0x1f00_02d6),
            (0x2b_822d, 0x2100_02d7),
            (0x2b_8234, 0x1400_02d5),
        )
    };
    sub_flags(c, c.eax, 1, 32);
    if c.eax == 1 {
        return send_title_push(c, m, first_at, first);
    }
    sub_flags(c, c.eax, 2, 32);
    c.edi = c.esi.wrapping_add(0x80);
    if c.eax == 2 {
        push_at(c, m, second_at, second)?;
    } else {
        push_at(c, m, other_at, other)?;
    }
    send_title_text(c, m)
}

fn send_title_push(c: &mut CpuAbi, m: &mut Guest, pc: u32, id: u32) -> Out {
    push_at(c, m, pc, id)?;
    c.edi = c.esi.wrapping_add(0x80);
    send_title_text(c, m)
}

fn send_title_text(c: &mut CpuAbi, m: &mut Guest) -> Out {
    call(c, m, 0x2b_8272, 0x25_3b1a, 0x2b_8277)
}

/// The recording meter and its caption.
fn send_meter(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = stack(c, m, 0x2b_8291, 0x10)?;
    sub_flags(c, c.eax, c.ebx, 32);
    if c.eax != c.ebx {
        c.ecx = read(c, m, 0x2b_8299, 0x50_92e4)?;
        test(c, c.ecx);
        if let Some(stop) = scaled(c, m, 0x2b_829f, 0x305, 0x50_92e4, 0x2b_82a9)? {
            return Ok(stop);
        }
        let at = c.eax.wrapping_add(0x84);
        if let Some(stop) = store_float(c, m, 0x2b_82b5, at, true, 0x198)? {
            return Ok(stop);
        }
    }
    c.edi = stack(c, m, 0x2b_82bb, 0x14)?;
    sub_flags(c, c.edi, c.ebx, 32);
    if c.edi == c.ebx {
        return send_update(0x2b_82dc, c, m);
    }
    let size = read(c, m, 0x2b_82c3, 0x50_92e4)?;
    sub_flags(c, size, c.ebx, 32);
    let id = if size <= c.ebx {
        0x1100_02e2
    } else {
        0x1200_02e1
    };
    push_at(c, m, 0x2b_82cb, id)?;
    call(c, m, 0x2b_82d7, 0x25_3b1a, 0x2b_82dc)
}
