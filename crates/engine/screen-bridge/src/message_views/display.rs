use super::*;

// The message display.

/// The first eight flagged rows of `set_current_message`: the flag's offset below
/// `EBP`, the call for the row's index and where it returns.
const ROW_CHECKS: [(u32, u32, u32); 8] = [
    (1, 0x2c_6bff, 0x2c_6c04),
    (2, 0x2c_6c1b, 0x2c_6c20),
    (3, 0x2c_6c38, 0x2c_6c3d),
    (4, 0x2c_6c55, 0x2c_6c5a),
    (5, 0x2c_6c72, 0x2c_6c77),
    (6, 0x2c_6c8f, 0x2c_6c94),
    (7, 0x2c_6cba, 0x2c_6cbf),
    (8, 0x2c_6ce6, 0x2c_6ceb),
];
const CHECK_PCS: [u32; 8] = [
    0x2c_6bf1, 0x2c_6c12, 0x2c_6c2f, 0x2c_6c4c, 0x2c_6c69, 0x2c_6c86, 0x2c_6ca3, 0x2c_6ccf,
];

/// Adds each flagged row from `first` on, stopping at its call.
fn message_rows(c: &mut CpuAbi, m: &mut Guest, first: usize) -> Out {
    for index in first..8 {
        let (offset, call_at, resume) = ROW_CHECKS[index];
        let pc = CHECK_PCS[index];
        let flag = byte(c, m, pc, c.ebp.wrapping_sub(offset))?;
        sub_flags(c, flag.into(), 0, 8);
        if index == 0 {
            c.esi = 0xffff;
        }
        if flag == 0 {
            continue;
        }
        // The first check loads `ESI` between its compare and branch.
        let load = if index == 0 { pc + 11 } else { pc + 6 };
        c.edx = read(c, m, load, c.edi.wrapping_add(0x70))?;
        if index >= 6 {
            c.eax = zero(c);
            test8(c, c.ebx as u8);
            let clear = equal(c);
            set_al(c, clear.into());
            let base = if index == 6 { 6 } else { 7 };
            c.eax = c.eax.wrapping_mul(2).wrapping_add(base);
            write(c, m, call_at - 3, c.ebp.wrapping_sub(0x10), c.eax)?;
        }
        return call(c, m, call_at, 0x16_b840, resume);
    }
    c.edx = read(c, m, 0x2c_6cfb, c.edi.wrapping_add(0x70))?;
    call(c, m, 0x2c_6cfe, 0x16_b840, 0x2c_6d03)
}

/// After a row's call: find the row and give it `row`.
fn message_row(c: &mut CpuAbi, m: &mut Guest, pc: u32, row: u16) -> Result<(), GuestFault> {
    list_rows(c, m, c.edi, pc)?;
    c.eax &= c.esi;
    logic_flags(c, c.eax);
    row_type(c, m, pc + 8, row)
}

/// The flags at `[ebp-9]` and `[ebp-10]`, then the last row.
fn message_tail(c: &mut CpuAbi, m: &mut Guest, from: u32) -> Out {
    if from == 0x2c_6d2f {
        let flag = byte(c, m, from, c.ebp.wrapping_sub(0xa))?;
        sub_flags(c, flag.into(), 0, 8);
        if flag != 0 {
            c.edx = read(c, m, 0x2c_6d35, c.edi.wrapping_add(0x70))?;
            return call(c, m, 0x2c_6d38, 0x16_b840, 0x2c_6d3d);
        }
    }
    c.edx = read(c, m, 0x2c_6d4c, c.edi.wrapping_add(0x70))?;
    call(c, m, 0x2c_6d4f, 0x16_b840, 0x2c_6d54)
}

pub(super) fn set_current_message(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_6b65 => {
            push_at(c, m, pc, c.ebp)?;
            c.ebp = c.esp;
            sub_flags(c, c.esp, 0x10, 32);
            c.esp = c.esp.wrapping_sub(0x10);
            push_at(c, m, 0x2c_6b6b, c.ebx)?;
            push_at(c, m, 0x2c_6b6c, c.esi)?;
            c.esi = read(c, m, 0x2c_6b6d, c.edi.wrapping_add(0x70))?;
            c.ebx = c.eax;
            for offset in 1..=9 {
                let at = 0x2c_6b72 + (offset - 1) * 4;
                set_byte(c, m, at, c.ebp.wrapping_sub(offset), 0)?;
            }
            write(c, m, 0x2c_6b96, c.edi.wrapping_add(0x788), c.ebx)?;
            call(c, m, 0x2c_6b9c, 0x16_b7a0, 0x2c_6ba1)
        }
        0x2c_6ba1 => {
            let message = read(c, m, pc, c.edi.wrapping_add(0x788))?;
            sub_flags(c, message, 0, 32);
            if message == 0 {
                return message_done(c, m);
            }
            push_at(c, m, 0x2c_6bae, c.ebx)?;
            call(c, m, 0x2c_6baf, 0x19_acc6, 0x2c_6bb4)
        }
        0x2c_6bb4 => message_kind(c, m),
        0x2c_6be9 => {
            let result = al_is_zero(c, c.eax as u8);
            c.ebx = c.ebx & !0xff | u32::from(result);
            message_rows(c, m, 0)
        }
        0x2c_6c04 => {
            list_rows(c, m, c.edi, pc)?;
            c.eax &= c.esi;
            logic_flags(c, c.eax);
            let at = c.ecx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(2);
            word(c, m, 0x2c_6c0c, at)?;
            logic_flags(c, 0);
            set_word(c, m, 0x2c_6c0c, at, 0)?;
            message_rows(c, m, 1)
        }
        0x2c_6c20 => {
            message_row(c, m, pc, 1)?;
            message_rows(c, m, 2)
        }
        0x2c_6c3d => {
            message_row(c, m, pc, 2)?;
            message_rows(c, m, 3)
        }
        0x2c_6c5a => {
            message_row(c, m, pc, 3)?;
            message_rows(c, m, 4)
        }
        0x2c_6c77 => {
            message_row(c, m, pc, 4)?;
            message_rows(c, m, 5)
        }
        0x2c_6c94 => {
            message_row(c, m, pc, 5)?;
            message_rows(c, m, 6)
        }
        0x2c_6cbf | 0x2c_6ceb => {
            list_rows(c, m, c.edi, pc)?;
            c.edx = read(c, m, pc + 6, c.ebp.wrapping_sub(0x10))?;
            c.eax &= c.esi;
            logic_flags(c, c.eax);
            row_type(c, m, pc + 11, c.edx as u16)?;
            message_rows(c, m, if pc == 0x2c_6cbf { 7 } else { 8 })
        }
        0x2c_6d03 => {
            list_rows(c, m, c.edi, pc)?;
            c.eax &= c.esi;
            logic_flags(c, c.eax);
            let flag = byte(c, m, 0x2c_6d0b, c.ebp.wrapping_sub(9))?;
            sub_flags(c, flag.into(), 0, 8);
            row_type(c, m, 0x2c_6d0f, 0xa)?;
            if flag != 0 {
                c.edx = read(c, m, 0x2c_6d18, c.edi.wrapping_add(0x70))?;
                return call(c, m, 0x2c_6d1b, 0x16_b840, 0x2c_6d20);
            }
            message_tail(c, m, 0x2c_6d2f)
        }
        0x2c_6d20 => {
            message_row(c, m, pc, 0xb)?;
            message_tail(c, m, 0x2c_6d2f)
        }
        0x2c_6d3d => {
            message_row(c, m, pc, 0xc)?;
            message_tail(c, m, 0x2c_6d4c)
        }
        0x2c_6d54 => {
            message_row(c, m, pc, 0xd)?;
            message_done(c, m)
        }
        0x2c_6d6a => {
            let value = read(c, m, pc, c.edi.wrapping_add(0x14))?;
            push_at(c, m, pc, value)?;
            c.eax = read(c, m, 0x2c_6d6d, c.edi)?;
            c.ecx = c.edi;
            let target = read(c, m, 0x2c_6d71, c.eax.wrapping_add(0x1c))?;
            call(c, m, 0x2c_6d71, target, 0x2c_6d74)
        }
        _ => {
            c.esi = pop_at(c, m, 0x2c_6d74)?;
            c.ebx = pop_at(c, m, 0x2c_6d75)?;
            c.eip = 0x2c_6d76;
            leave(c, m)?;
            ret(c, m, 0x2c_6d77, 0)
        }
    }
}

fn message_done(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ebx = c.edi;
    call(c, m, 0x2c_6d65, 0x24_c0c4, 0x2c_6d6a)
}

/// Sets the row flags from the message's kind bits.
fn message_kind(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = read(c, m, 0x2c_6bb4, c.edi.wrapping_add(0x788))?;
    c.ecx = read(c, m, 0x2c_6bba, c.esi.wrapping_add(0x1c))?;
    let friend = al_is_zero(c, c.eax as u8);
    set_al(c, friend);
    let kind = c.ecx;
    let flag = |c: &mut CpuAbi, m: &mut Guest, pc, offset, value| {
        set_byte(c, m, pc, c.ebp.wrapping_sub(offset), value)
    };
    c.edx = kind;
    c.edx = shr(c, c.edx, 0xa);
    if test(c, c.edx & 1) {
        flag(c, m, 0x2c_6bd1, 3, 1)?;
        flag(c, m, 0x2c_6bd5, 2, 1)?;
        flag(c, m, 0x2c_6bd9, 1, 1)?;
        return message_attachment(c, m, true);
    }
    c.edx = c.ecx;
    c.edx = shr(c, c.edx, 0xb);
    if test(c, c.edx & 1) {
        flag(c, m, 0x2c_6d82, 7, friend)?;
        flag(c, m, 0x2c_6d85, 8, 1)?;
        return message_attachment(c, m, true);
    }
    c.eax = c.ecx;
    c.eax = shr(c, c.eax, 0xc);
    if test(c, c.eax & 1) {
        flag(c, m, 0x2c_6d97, 6, 1)?;
        flag(c, m, 0x2c_6d9b, 5, 1)?;
        flag(c, m, 0x2c_6d9f, 4, 1)?;
        return message_attachment(c, m, true);
    }
    let mut plain = false;
    for bit in [0xd, 0xe, 0xf] {
        c.eax = c.ecx;
        c.eax = shr(c, c.eax, bit);
        if test(c, c.eax & 1) {
            plain = true;
            break;
        }
    }
    if !plain {
        c.ecx = shr(c, c.ecx, 0x10);
        if test(c, c.ecx & 1) {
            flag(c, m, 0x2c_6dcb, 9, 1)?;
        }
    }
    flag(c, m, 0x2c_6dcf, 0xa, 1)?;
    message_attachment(c, m, false)
}

fn message_attachment(c: &mut CpuAbi, m: &mut Guest, unset: bool) -> Out {
    if unset {
        set_byte(c, m, 0x2c_6bdd, c.ebp.wrapping_sub(0xa), 0)?;
    }
    c.eax = read(c, m, 0x2c_6be1, c.esi.wrapping_add(0x24))?;
    call(c, m, 0x2c_6be4, 0x08_c540, 0x2c_6be9)
}

pub(super) fn message_selected(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_6ecf => message_route(c, m),
        0x2c_6f7d => {
            c.esi = pop_at(c, m, pc)?;
            message_selected_end(c, m)
        }
        _ => message_selected_end(c, m),
    }
}

fn message_selected_end(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop_at(c, m, 0x2c_6f7e)?;
    c.ebx = pop_at(c, m, 0x2c_6f7f)?;
    c.ebp = pop_at(c, m, 0x2c_6f80)?;
    ret(c, m, 0x2c_6f81, 8)
}

fn message_route(c: &mut CpuAbi, m: &mut Guest) -> Out {
    push_at(c, m, 0x2c_6ecf, c.ebp)?;
    c.ebp = c.esp;
    c.eax = read(c, m, 0x2c_6ed2, c.ebp.wrapping_add(0xc))?;
    c.eax = read(c, m, 0x2c_6ed5, c.eax)?;
    sub_flags(c, c.eax, u32::MAX, 32);
    push_at(c, m, 0x2c_6eda, c.ebx)?;
    push_at(c, m, 0x2c_6edb, c.edi)?;
    c.edx = c.ecx;
    if c.eax == u32::MAX {
        return message_selected_end(c, m);
    }
    c.ecx = read(c, m, 0x2c_6ee4, c.edx.wrapping_add(0x70))?;
    c.ecx = read(c, m, 0x2c_6ee7, c.ecx.wrapping_add(0x44))?;
    c.eax &= 0xffff;
    logic_flags(c, c.eax);
    let at = c.ecx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(2);
    c.eax = word(c, m, 0x2c_6eef, at)? as i16 as u32;
    sub_flags(c, c.eax, 0xd, 32);
    let argument = c.ebp.wrapping_add(8);
    let kind = c.eax;
    match kind {
        0 => {
            c.eax = read(c, m, 0x2c_6f04, argument)?;
            push_at(c, m, 0x2c_6f07, c.edx)?;
            call(c, m, 0x2c_6f08, 0x2c_6fcf, 0x2c_6f0d)
        }
        1 => {
            let value = read(c, m, 0x2c_6f0f, argument)?;
            push_at(c, m, 0x2c_6f0f, value)?;
            call(c, m, 0x2c_6f12, 0x2c_6fe5, 0x2c_6f17)
        }
        2 => {
            let value = read(c, m, 0x2c_6f19, argument)?;
            push_at(c, m, 0x2c_6f19, value)?;
            c.eax = c.edx;
            call(c, m, 0x2c_6f1e, 0x2c_702e, 0x2c_6f23)
        }
        3 => {
            let value = read(c, m, 0x2c_6f25, argument)?;
            push_at(c, m, 0x2c_6f25, value)?;
            c.ebx = c.edx;
            call(c, m, 0x2c_6f2a, 0x2c_705c, 0x2c_6f2f)
        }
        4 => {
            let value = read(c, m, 0x2c_6f31, argument)?;
            push_at(c, m, 0x2c_6f31, value)?;
            call(c, m, 0x2c_6f34, 0x2c_7089, 0x2c_6f39)
        }
        5 => {
            let value = read(c, m, 0x2c_6f3b, argument)?;
            push_at(c, m, 0x2c_6f3b, value)?;
            c.eax = c.edx;
            call(c, m, 0x2c_6f40, 0x2c_70e7, 0x2c_6f45)
        }
        6 | 8 => {
            c.eax = read(c, m, 0x2c_6f47, argument)?;
            call(c, m, 0x2c_6f4a, 0x2c_7165, 0x2c_6f4f)
        }
        10 => call(c, m, 0x2c_6f51, 0x2c_7215, 0x2c_6f56),
        7 | 9 | 12 => {
            c.ebx = read(c, m, 0x2c_6f58, argument)?;
            c.edi = c.edx;
            call(c, m, 0x2c_6f5d, 0x2c_71a0, 0x2c_6f62)
        }
        13 => {
            c.eax = read(c, m, 0x2c_6f64, argument)?;
            c.eax = read(c, m, 0x2c_6f67, c.eax)?;
            c.ecx = read(c, m, 0x2c_6f69, c.eax.wrapping_add(4))?;
            call(c, m, 0x2c_6f6c, 0x23_8f11, 0x2c_6f71)
        }
        11 => {
            push_at(c, m, 0x2c_6f73, c.esi)?;
            c.esi = read(c, m, 0x2c_6f74, argument)?;
            push_at(c, m, 0x2c_6f77, c.edx)?;
            call(c, m, 0x2c_6f78, 0x2c_6ea7, 0x2c_6f7d)
        }
        _ => message_selected_end(c, m),
    }
}

pub(super) fn confirm_quit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    if pc == 0x2c_712a {
        c.edx = read(c, m, pc, 0x51_ecd4)?;
        if test(c, c.edx) {
            let value = stack(c, m, 0x2c_7134, 4)?;
            push_at(c, m, 0x2c_7134, value)?;
            return call(c, m, 0x2c_7138, 0x2c_7142, 0x2c_713d);
        }
    }
    set_al(c, 1);
    ret(c, m, 0x2c_713f, 4)
}

pub(super) fn accept_invite(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    if pc != 0x2c_7165 {
        return ret(c, m, pc, 0);
    }
    c.ecx = read(c, m, pc, 0x4e_6948)?;
    let state = read(c, m, 0x2c_716b, c.ecx.wrapping_add(8))?;
    sub_flags(c, state, 1, 32);
    c.eax = read(c, m, 0x2c_716f, c.eax)?;
    if state != 1 {
        let value = read(c, m, 0x2c_7197, c.eax.wrapping_add(4))?;
        push_at(c, m, 0x2c_7197, value)?;
        return call(c, m, 0x2c_719a, 0x2c_7142, 0x2c_719f);
    }
    c.ecx = read(c, m, 0x2c_7173, c.eax.wrapping_add(4))?;
    write(c, m, 0x2c_7176, 0x51_ecd4, c.edx)?;
    push_at(c, m, 0x2c_717c, 0)?;
    c.edx = zero(c);
    push_at(c, m, 0x2c_7180, 0)?;
    inc_flags(c, 0);
    push_at(c, m, 0x2c_7183, 0x2c_712a)?;
    c.edx = shl(c, 1, c.ecx);
    push_at(c, m, 0x2c_718a, c.edx)?;
    push_at(c, m, 0x2c_718b, 4)?;
    push_at(c, m, 0x2c_718d, 9)?;
    push_at(c, m, 0x2c_718f, 1)?;
    call(c, m, 0x2c_7191, 0x19_b5af, 0x2c_7196)
}

pub(super) fn display_new(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_7224 => {
            push_at(c, m, pc, c.esi)?;
            c.esi = c.edi.wrapping_add(0x614);
            push_at(c, m, 0x2c_722b, c.esi)?;
            let value = stack(c, m, 0x2c_722c, 0x14)?;
            push_at(c, m, 0x2c_722c, value)?;
            c.eax = c.edi;
            for at in [0x2c_7232, 0x2c_7236] {
                let value = stack(c, m, at, 0x14)?;
                push_at(c, m, at, value)?;
            }
            push_at(c, m, 0x2c_723a, 0xd3)?;
            call(c, m, 0x2c_723f, 0x23_0451, 0x2c_7244)
        }
        0x2c_7244 => {
            let value = stack(c, m, pc, 0x10)?;
            push_at(c, m, pc, value)?;
            write(c, m, 0x2c_7248, c.edi, 0x45_cf98)?;
            call(c, m, 0x2c_724e, 0x2c_6aa5, 0x2c_7253)
        }
        _ => display_fields(c, m),
    }
}

fn display_fields(c: &mut CpuAbi, m: &mut Guest) -> Out {
    for (pc, offset) in [(0x2c_7253, 0x2d08), (0x2c_725a, 0x2d0c)] {
        let at = c.edi.wrapping_add(offset);
        read(c, m, pc, at)?;
        logic_flags(c, u32::MAX);
        write(c, m, pc, at, u32::MAX)?;
    }
    c.eax = zero(c);
    for (pc, offset, size) in [
        (0x2c_7263, 0xdb8, 4),
        (0x2c_7269, 0x2d04, 4),
        (0x2c_726f, 0x3510, 4),
        (0x2c_7275, 0x7eb0, 4),
        (0x2c_727b, 0x7eb4, 1),
        (0x2c_7281, 0x7eb6, 2),
        (0x2c_7288, 0x7eb8, 4),
        (0x2c_728e, 0x7ec0, 4),
        (0x2c_7294, 0x7ec4, 4),
        (0x2c_729a, 0x7ec8, 4),
        (0x2c_72a0, 0x7ecc, 1),
        (0x2c_72a6, 0x2d10, 2),
    ] {
        let at = c.edi.wrapping_add(offset);
        match size {
            1 => set_byte(c, m, pc, at, 0)?,
            2 => set_word(c, m, pc, at, 0)?,
            _ => write(c, m, pc, at, 0)?,
        }
    }
    write(c, m, 0x2c_72ad, c.edi.wrapping_add(0x2d00), 0x7d)?;
    c.eax = c.edi;
    c.esi = pop_at(c, m, 0x2c_72b9)?;
    ret(c, m, 0x2c_72ba, 0xc)
}

pub(super) fn post_initialize(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_7346 => {
            push_at(c, m, pc, c.ebx)?;
            push_at(c, m, 0x2c_7347, c.esi)?;
            c.esi = c.ecx;
            push_at(c, m, 0x2c_734a, c.edi)?;
            c.edi = c.esi.wrapping_add(0x2d00);
            push_at(c, m, 0x2c_7351, c.edi)?;
            c.ebx = c.esi.wrapping_add(0xdc0);
            push_at(c, m, 0x2c_7358, c.ebx)?;
            c.eax = c.esi;
            call(c, m, 0x2c_735b, 0x1a_2c81, 0x2c_7360)
        }
        0x2c_7360 => {
            push_at(c, m, pc, c.eax)?;
            call(c, m, 0x2c_7361, 0x08_e750, 0x2c_7366)
        }
        0x2c_7366 => {
            c.ecx = read(c, m, pc, c.edi)?;
            push_at(c, m, 0x2c_7368, 0)?;
            push_at(c, m, 0x2c_736a, 0x2c_72f0)?;
            push_at(c, m, 0x2c_736f, 0x40)?;
            c.eax = c.ebx;
            call(c, m, 0x2c_7373, 0x13_da70, 0x2c_7378)
        }
        0x2c_7378 => call(c, m, pc, 0x2c_788a, 0x2c_737d),
        0x2c_737d => {
            c.ecx = c.esi;
            call(c, m, 0x2c_737f, 0x22_f672, 0x2c_7384)
        }
        0x2c_7384 => {
            c.eax = c.esi;
            call(c, m, 0x2c_7386, 0x1a_2c81, 0x2c_738b)
        }
        0x2c_738b => {
            push_at(c, m, pc, c.eax)?;
            call(c, m, 0x2c_738c, 0x05_37f0, 0x2c_7391)
        }
        0x2c_7391 => {
            write(c, m, pc, c.esi.wrapping_add(0x7ec8), c.eax)?;
            c.eax = c.esi;
            call(c, m, 0x2c_7399, 0x1a_2c81, 0x2c_739e)
        }
        0x2c_739e => {
            push_at(c, m, pc, 3)?;
            c.esi = pop_at(c, m, 0x2c_73a0)?;
            c.edi = c.eax;
            call(c, m, 0x2c_73a3, 0x05_37b0, 0x2c_73a8)
        }
        _ => {
            c.edi = pop_at(c, m, 0x2c_73a8)?;
            c.esi = pop_at(c, m, 0x2c_73a9)?;
            c.ebx = pop_at(c, m, 0x2c_73aa)?;
            ret(c, m, 0x2c_73ab, 0)
        }
    }
}

pub(super) fn dispose(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_73ac => {
            push_at(c, m, pc, c.ebx)?;
            c.ebx = c.ecx;
            let size = read(c, m, 0x2c_73af, c.ebx.wrapping_add(0x7eb0))?;
            sub_flags(c, size, 0, 32);
            push_at(c, m, 0x2c_73b6, c.esi)?;
            push_at(c, m, 0x2c_73b7, c.edi)?;
            if size == 0 {
                return dispose(0x2c_73c8, c, m);
            }
            c.eax = c.ebx;
            call(c, m, 0x2c_73bc, 0x1a_2c81, 0x2c_73c1)
        }
        0x2c_73c1 => {
            c.esi = c.eax;
            call(c, m, 0x2c_73c3, 0x05_3940, 0x2c_73c8)
        }
        0x2c_73c8 => {
            c.eax = c.ebx;
            call(c, m, 0x2c_73ca, 0x1a_2c81, 0x2c_73cf)
        }
        0x2c_73cf => {
            c.esi = read(c, m, pc, c.ebx.wrapping_add(0x7ec8))?;
            c.edi = c.eax;
            call(c, m, 0x2c_73d7, 0x05_37b0, 0x2c_73dc)
        }
        0x2c_73dc => {
            c.esi = c.ebx.wrapping_add(0x2d0c);
            c.edi = read(c, m, 0x2c_73e2, c.esi)?;
            sub_flags(c, c.edi, u32::MAX, 32);
            if c.edi != u32::MAX {
                return call(c, m, 0x2c_73e9, 0x06_b640, 0x2c_73ee);
            }
            dispose_second(c, m)
        }
        0x2c_73ee => {
            release(c, m, 0x2c_73ee, c.esi)?;
            dispose_second(c, m)
        }
        _ => {
            release(c, m, 0x2c_7403, c.esi)?;
            dispose_tail(c, m)
        }
    }
}

/// `or dword [at], -1`.
fn release(c: &mut CpuAbi, m: &mut Guest, pc: u32, at: u32) -> Result<(), GuestFault> {
    read(c, m, pc, at)?;
    logic_flags(c, u32::MAX);
    write(c, m, pc, at, u32::MAX)
}

fn dispose_second(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = c.ebx.wrapping_add(0x2d08);
    c.edi = read(c, m, 0x2c_73f7, c.esi)?;
    sub_flags(c, c.edi, u32::MAX, 32);
    if c.edi != u32::MAX {
        return call(c, m, 0x2c_73fe, 0x06_b640, 0x2c_7403);
    }
    dispose_tail(c, m)
}

fn dispose_tail(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop_at(c, m, 0x2c_7406)?;
    c.esi = pop_at(c, m, 0x2c_7407)?;
    c.ecx = c.ebx;
    c.ebx = pop_at(c, m, 0x2c_740a)?;
    jump(c, 0x22_e335)
}

pub(super) fn display_update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_7410 => {
            push_at(c, m, pc, c.ebp)?;
            c.ebp = c.esp;
            sub_flags(c, c.esp, 0x24, 32);
            c.esp = c.esp.wrapping_sub(0x24);
            push_at(c, m, 0x2c_7416, c.ebx)?;
            push_at(c, m, 0x2c_7417, c.esi)?;
            c.ebx = zero(c);
            push_at(c, m, 0x2c_741a, c.ebx)?;
            push_at(c, m, 0x2c_741b, 6)?;
            push_at(c, m, 0x2c_741d, 8)?;
            c.esi = c.ecx;
            call(c, m, 0x2c_7421, 0x22_edb8, 0x2c_7426)
        }
        0x2c_7426 => update_meter(c, m),
        0x2c_7463 => call(c, m, pc, 0x2c_77fe, 0x2c_7468),
        0x2c_7468 => update_widgets(c, m),
        0x2c_7474 => {
            if test8(c, c.eax as u8) {
                return update_widgets(c, m);
            }
            push_at(c, m, 0x2c_7478, 0x2b_7152)?;
            push_at(c, m, 0x2c_747d, 4)?;
            push_at(c, m, 0x2c_747f, 3)?;
            c.eax = c.esi;
            write(c, m, 0x2c_7483, c.ebp.wrapping_sub(0x18), c.ebx)?;
            call(c, m, 0x2c_7486, 0x1a_2c81, 0x2c_748b)
        }
        0x2c_748b => {
            c.edx = zero(c);
            c.ecx = c.eax;
            inc_flags(c, 0);
            c.edx = shl(c, 1, c.ecx);
            c.eax &= !0xffff;
            logic_flags(c, 0);
            c.ecx = c.ebp.wrapping_sub(0x24);
            push_at(c, m, 0x2c_7498, c.edx)?;
            c.edx = zero(c);
            call(c, m, 0x2c_749b, 0x14_9f49, 0x2c_74a0)
        }
        0x2c_74a0 => update_loader(c, m),
        0x2c_74df => {
            push_at(c, m, pc, 3)?;
            c.ecx = c.esi;
            call(c, m, 0x2c_74e3, 0x22_e957, 0x2c_74e8)
        }
        0x2c_74e8 => {
            set_byte(c, m, pc, c.esi.wrapping_add(0x7ecc), c.ebx as u8)?;
            update_widgets(c, m)
        }
        _ => {
            c.esi = pop_at(c, m, 0x2c_74f5)?;
            c.ebx = pop_at(c, m, 0x2c_74f6)?;
            c.eip = 0x2c_74f7;
            leave(c, m)?;
            ret(c, m, 0x2c_74f8, 0)
        }
    }
}

fn update_widgets(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = c.esi;
    call(c, m, 0x2c_74f0, 0x22_e391, 0x2c_74f5)
}

fn update_meter(c: &mut CpuAbi, m: &mut Guest) -> Out {
    sub_flags(c, c.eax, c.ebx, 32);
    if c.eax != c.ebx {
        let at = c.esi.wrapping_add(0x7eb8);
        c.ecx = read(c, m, 0x2c_742a, at)?;
        test(c, c.ecx);
        if let Some(stop) = scaled(c, m, 0x2c_7430, 0x386, at, 0x2c_743a)? {
            return Ok(stop);
        }
        let meter = c.eax.wrapping_add(0x84);
        if let Some(stop) = store_float(c, m, 0x2c_7446, meter, true, 0x198)? {
            return Ok(stop);
        }
    }
    let done = byte(c, m, 0x2c_744c, c.esi.wrapping_add(0x7ecc))?;
    sub_flags(c, done.into(), c.ebx & 0xff, 8);
    if equal(c) {
        let message = read(c, m, 0x2c_7454, c.esi.wrapping_add(0xd9c))?;
        sub_flags(c, message, c.ebx, 32);
        if message != c.ebx {
            c.ebx = c.esi;
            return call(c, m, 0x2c_745e, 0x2c_74f9, 0x2c_7463);
        }
    }
    c.eax = c.esi;
    call(c, m, 0x2c_746f, 0x23_0265, 0x2c_7474)
}

/// Picks the beeper loader by the display's mode and runs it.
fn update_loader(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = read(c, m, 0x2c_74a0, c.esi.wrapping_add(0xdb8))?;
    sub_flags(c, c.eax, c.ebx, 32);
    c.eax = c.eax.wrapping_sub(c.ebx);
    let mut loader = (c.eax == 0).then_some((0x2c_74d1, 0x2b_7184));
    for choice in [
        (0x2c_74c8, 0x2b_7162),
        (0x2c_74bf, 0x2b_7173),
        (0x2c_74d1, 0x2b_7184),
        (0x2c_74b6, 0x2b_7195),
    ] {
        if loader.is_some() {
            break;
        }
        c.eax = dec(c, c.eax);
        if c.eax == 0 {
            loader = Some(choice);
        }
    }
    if let Some((pc, target)) = loader {
        write(c, m, pc, c.ebp.wrapping_sub(8), target)?;
    }
    c.eax = c.ebp.wrapping_sub(0x24);
    push_at(c, m, 0x2c_74db, c.eax)?;
    let target = read(c, m, 0x2c_74dc, c.ebp.wrapping_sub(8))?;
    call(c, m, 0x2c_74dc, target, 0x2c_74df)
}

pub(super) fn display_next(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_788a => {
            push_at(c, m, pc, c.ebp)?;
            c.ebp = c.esp;
            sub_flags(c, c.esp, 0x8c, 32);
            c.esp = c.esp.wrapping_sub(0x8c);
            push_at(c, m, 0x2c_7893, c.ebx)?;
            push_at(c, m, 0x2c_7894, c.edi)?;
            c.eax = c.ebp.wrapping_sub(0x8c);
            call(c, m, 0x2c_789b, 0x14_887e, 0x2c_78a0)
        }
        0x2c_78a0 => {
            c.eax = read(c, m, pc, c.ebp.wrapping_sub(0x8c))?;
            c.eax = dec(c, c.eax);
            c.edi = zero(c);
            set_word(c, m, 0x2c_78a9, c.esi.wrapping_add(0x2d10), 0)?;
            write(c, m, 0x2c_78b0, c.esi.wrapping_add(0x3510), 0)?;
            write(c, m, 0x2c_78b6, c.esi.wrapping_add(0x7eb0), 0)?;
            set_word(c, m, 0x2c_78bc, c.esi.wrapping_add(0x7eb6), 0)?;
            write(c, m, 0x2c_78c3, c.esi.wrapping_add(0x7eb8), 0)?;
            set_byte(c, m, 0x2c_78c9, c.esi.wrapping_add(0x7eb4), 0)?;
            next_candidate(c, m)
        }
        0x2c_78e0 => {
            write(c, m, pc, c.ebp.wrapping_sub(8), c.eax)?;
            c.eax = c.esi;
            call(c, m, 0x2c_78e5, 0x1a_2c81, 0x2c_78ea)
        }
        0x2c_78ea => {
            c.ebx = read(c, m, pc, c.esi.wrapping_add(0x2d04))?;
            add_flags(c, c.ebx, 0x37);
            c.ebx = c.ebx.wrapping_add(0x37);
            c.ebx = shl(c, c.ebx, 6);
            add_flags(c, c.ebx, c.esi);
            c.ebx = c.ebx.wrapping_add(c.esi);
            write(c, m, 0x2c_78f8, c.ebp.wrapping_sub(0x10), c.eax)?;
            write(c, m, 0x2c_78fb, c.ebp.wrapping_sub(0x14), c.ebx)?;
            write(c, m, 0x2c_78fe, c.ebp.wrapping_sub(0xc), c.edi)?;
            if !equal(c) {
                write(c, m, 0x2c_7903, c.ebp.wrapping_sub(0xc), c.ebx)?;
            }
            c.eax = read(c, m, 0x2c_7906, c.esi.wrapping_add(0x2d08))?;
            sub_flags(c, c.eax, u32::MAX, 32);
            if c.eax != u32::MAX {
                c.edi = c.eax;
                return call(c, m, 0x2c_7913, 0x06_b640, 0x2c_7918);
            }
            drop_second(c, m)
        }
        0x2c_7918 => {
            release(c, m, pc, c.esi.wrapping_add(0x2d08))?;
            c.edi = zero(c);
            drop_second(c, m)
        }
        0x2c_7933 => {
            release(c, m, pc, c.esi.wrapping_add(0x2d0c))?;
            c.edi = zero(c);
            check_sender(c, m)
        }
        0x2c_7944 => {
            c.ecx = read(c, m, pc, c.ebp.wrapping_sub(0xc))?;
            let result = al_is_zero(c, c.eax as u8);
            set_al(c, result);
            push_at(c, m, 0x2c_794d, c.edi)?;
            c.edx = c.ebp.wrapping_sub(0x88);
            set_byte(c, m, 0x2c_7954, c.ebp.wrapping_sub(1), result)?;
            call(c, m, 0x2c_7957, 0x06_3d00, 0x2c_795c)
        }
        0x2c_795c => screen_candidate(c, m),
        0x2c_7a42 => {
            push_at(c, m, pc, c.ebx)?;
            c.ebx = read(c, m, 0x2c_7a43, c.ebp.wrapping_sub(0x10))?;
            call(c, m, 0x2c_7a46, 0x08_e950, 0x2c_7a4b)
        }
        0x2c_7a4b => {
            write(c, m, pc, c.esi.wrapping_add(0x2d08), c.eax)?;
            c.eax = read(c, m, 0x2c_7a51, c.ebp.wrapping_sub(0x14))?;
            c.edi = c.esi.wrapping_add(0x614);
            call(c, m, 0x2c_7a5a, 0x2c_6b65, 0x2c_7a5f)
        }
        _ => {
            let at = c.esi.wrapping_add(0x2d04);
            let value = read(c, m, 0x2c_7a5f, at)?;
            inc_flags(c, value);
            write(c, m, 0x2c_7a5f, at, value.wrapping_add(1))?;
            next_done(c, m)
        }
    }
}

fn next_done(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop_at(c, m, 0x2c_79a5)?;
    c.ebx = pop_at(c, m, 0x2c_79a6)?;
    c.eip = 0x2c_79a7;
    leave(c, m)?;
    ret(c, m, 0x2c_79a8, 0)
}

/// Looks at the message at the cursor, or marks the list exhausted.
fn next_candidate(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = read(c, m, 0x2c_798c, c.esi.wrapping_add(0x2d04))?;
    let count = read(c, m, 0x2c_7992, c.esi.wrapping_add(0x2d00))?;
    sub_flags(c, c.eax, count, 32);
    if (c.eax as i32) < count as i32 {
        push_at(c, m, 0x2c_78d5, c.edi)?;
        push_at(c, m, 0x2c_78d6, c.edi)?;
        push_at(c, m, 0x2c_78d7, 6)?;
        c.ecx = c.esi;
        return call(c, m, 0x2c_78db, 0x22_edb8, 0x2c_78e0);
    }
    set_byte(c, m, 0x2c_799e, c.esi.wrapping_add(0x7ecc), 1)?;
    next_done(c, m)
}

fn drop_second(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = read(c, m, 0x2c_7921, c.esi.wrapping_add(0x2d0c))?;
    sub_flags(c, c.eax, u32::MAX, 32);
    if c.eax != u32::MAX {
        c.edi = c.eax;
        return call(c, m, 0x2c_792e, 0x06_b640, 0x2c_7933);
    }
    check_sender(c, m)
}

fn check_sender(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = read(c, m, 0x2c_793c, c.ebx.wrapping_add(0x24))?;
    call(c, m, 0x2c_793f, 0x08_c540, 0x2c_7944)
}

fn advance(c: &mut CpuAbi, m: &mut Guest) -> Out {
    let at = c.esi.wrapping_add(0x2d04);
    let value = read(c, m, 0x2c_7986, at)?;
    inc_flags(c, value);
    write(c, m, 0x2c_7986, at, value.wrapping_add(1))?;
    next_candidate(c, m)
}

/// Skips messages the screen's mode does not show, then captions this one.
fn screen_candidate(c: &mut CpuAbi, m: &mut Guest) -> Out {
    if !test8(c, c.eax as u8) {
        return advance(c, m);
    }
    c.eax = read(c, m, 0x2c_7960, c.ebx.wrapping_add(0x1c))?;
    c.ecx = c.eax;
    c.ecx = shr(c, c.ecx, 0xa);
    if test(c, c.ecx & 1) {
        let mode = read(c, m, 0x2c_796d, c.esi.wrapping_add(0xdb8))?;
        sub_flags(c, mode, 1, 32);
        if mode != 1 {
            return advance(c, m);
        }
    }
    c.eax = shr(c, c.eax, 0xc);
    if test(c, c.eax & 1) {
        let mode = read(c, m, 0x2c_797d, c.esi.wrapping_add(0xdb8))?;
        sub_flags(c, mode, 2, 32);
        if mode != 2 {
            return advance(c, m);
        }
    }
    let title = read(c, m, 0x2c_79a9, c.ebp.wrapping_sub(8))?;
    sub_flags(c, title, c.edi, 32);
    if title == c.edi {
        return display_next(0x2c_7a42, c, m);
    }
    c.eax = read(c, m, 0x2c_79b2, c.ebx.wrapping_add(0x1c))?;
    c.eax = message_title(c, m)?;
    c.edi = read(c, m, 0x2c_7a39, c.ebp.wrapping_sub(8))?;
    push_at(c, m, 0x2c_7a3c, c.eax)?;
    call(c, m, 0x2c_7a3d, 0x25_3b1a, 0x2c_7a42)
}

fn message_title(c: &mut CpuAbi, m: &Guest) -> Result<u32, GuestFault> {
    let kind = c.eax;
    c.ecx = kind;
    c.ecx = shr(c, c.ecx, 0xa);
    if test(c, c.ecx & 1) {
        return Ok(0x1d00_02cc);
    }
    c.ecx = kind;
    c.ecx = shr(c, c.ecx, 0xb);
    if test(c, c.ecx & 1) {
        let friend = byte(c, m, 0x2c_79d0, c.ebp.wrapping_sub(1))?;
        sub_flags(c, friend.into(), 0, 8);
        return Ok(if friend == 0 {
            0x1b00_02ce
        } else {
            0x1a00_02cd
        });
    }
    for (bit, id) in [
        (0xc, 0x1b00_02d1),
        (0xd, 0x2200_02d2),
        (0xe, 0x1800_02d3),
        (0xf, 0x1500_02d4),
    ] {
        c.ecx = kind;
        c.ecx = shr(c, c.ecx, bit);
        if test(c, c.ecx & 1) {
            return Ok(id);
        }
    }
    c.eax = shr(c, c.eax, 0x10);
    let low = c.eax as u8 & 1;
    set_al(c, low);
    logic_flags(c, low.into());
    sub_flags(c, 0, low.into(), 8);
    set_al(c, 0u8.wrapping_sub(low));
    let borrow = carry(c);
    sub_flags(c, 0, borrow, 32);
    c.eax = 0u32.wrapping_sub(borrow) & 0xfdff_fffd;
    logic_flags(c, c.eax);
    add_flags(c, c.eax, 0x1600_02d8);
    Ok(c.eax.wrapping_add(0x1600_02d8))
}
