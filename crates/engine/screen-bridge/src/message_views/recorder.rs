use super::*;

// The voice recorder.

pub(super) fn recorder_new(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_9054 => {
            push_at(c, m, pc, c.ebp)?;
            c.ebp = c.esp;
            push_at(c, m, 0x2c_9057, c.esi)?;
            push_at(c, m, 0x2c_9058, c.edi)?;
            let value = read(c, m, 0x2c_9059, c.ebp.wrapping_add(0x10))?;
            push_at(c, m, 0x2c_9059, value)?;
            c.edi = c.ebx;
            for (at, offset) in [(0x2c_905e, 0xc), (0x2c_9061, 8)] {
                let value = read(c, m, at, c.ebp.wrapping_add(offset))?;
                push_at(c, m, at, value)?;
            }
            push_at(c, m, 0x2c_9064, 0x24)?;
            call(c, m, 0x2c_9066, 0x22_f5ca, 0x2c_906b)
        }
        0x2c_906b => {
            let value = read(c, m, pc, c.ebp.wrapping_add(0x10))?;
            push_at(c, m, pc, value)?;
            c.edi = zero(c);
            push_at(c, m, 0x2c_9070, c.edi)?;
            c.esi = c.ebx.wrapping_add(0x630);
            write(c, m, 0x2c_9077, c.ebx, 0x45_d560)?;
            for index in 0..8 {
                let at = c.ebx.wrapping_add(0x610 + index * 4);
                write(c, m, 0x2c_907d + index * 6, at, c.edi)?;
            }
            call(c, m, 0x2c_90ad, 0x2c_8f36, 0x2c_90b2)
        }
        0x2c_90b2 => recorder_button(c, m, pc, 0x730, 1, 0x2c_90c2),
        0x2c_90c2 => recorder_button(c, m, pc, 0x830, 2, 0x2c_90d2),
        0x2c_90d2 => recorder_button(c, m, pc, 0x930, 3, 0x2c_90e2),
        0x2c_90e2 => recorder_button(c, m, pc, 0xa30, 4, 0x2c_90f2),
        _ => recorder_handlers(c, m),
    }
}

fn recorder_button(
    c: &mut CpuAbi,
    m: &mut Guest,
    pc: u32,
    offset: u32,
    index: u32,
    resume: u32,
) -> Out {
    let value = read(c, m, pc, c.ebp.wrapping_add(0x10))?;
    push_at(c, m, pc, value)?;
    c.esi = c.ebx.wrapping_add(offset);
    push_at(c, m, pc + 9, index)?;
    call(c, m, pc + 11, 0x2c_8f36, resume)
}

/// Binds the record, play and done buttons' handlers.
fn recorder_handlers(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = c.ebx.wrapping_add(0xb30);
    for (pc, offset, value) in [
        (0x2c_90f8, 8, c.edi),
        (0x2c_90fb, 4, c.edi),
        (0x2c_90fe, 0xc, c.edi),
        (0x2c_9101, 0x10, c.ebx),
        (0x2c_9104, 0x14, 0x2c_983f),
    ] {
        write(c, m, pc, c.eax.wrapping_add(offset), value)?;
    }
    c.ecx = 0x45_bdb0;
    write(c, m, 0x2c_9110, c.eax, c.ecx)?;
    for (offset, handler, lea, at) in [
        (
            0xb48,
            0x2c_988f,
            0x2c_9112,
            [
                0x2c_9118, 0x2c_911b, 0x2c_911e, 0x2c_9121, 0x2c_9123, 0x2c_9126,
            ],
        ),
        (
            0xb60,
            0x2c_98b7,
            0x2c_912d,
            [
                0x2c_9133, 0x2c_9136, 0x2c_9139, 0x2c_913c, 0x2c_913e, 0x2c_9141,
            ],
        ),
        (
            0xb78,
            0x2c_988f,
            0x2c_9148,
            [
                0x2c_914e, 0x2c_9151, 0x2c_9154, 0x2c_9157, 0x2c_9159, 0x2c_915c,
            ],
        ),
        (
            0xb90,
            0x2c_98e1,
            0x2c_9163,
            [
                0x2c_9169, 0x2c_916c, 0x2c_916f, 0x2c_9172, 0x2c_9174, 0x2c_9177,
            ],
        ),
    ] {
        c.eip = lea;
        c.eax = c.ebx.wrapping_add(offset);
        for (pc, field, value) in [
            (at[0], 8, c.edi),
            (at[1], 4, c.edi),
            (at[2], 0xc, c.edi),
            (at[3], 0, c.ecx),
            (at[4], 0x10, c.ebx),
            (at[5], 0x14, handler),
        ] {
            write(c, m, pc, c.eax.wrapping_add(field), value)?;
        }
    }
    c.eax = zero(c);
    c.edi = c.ebx.wrapping_add(0xba8);
    write(c, m, 0x2c_9186, c.edi, c.eax)?;
    c.edi = c.edi.wrapping_add(step(c, 4));
    c.edi = pop_at(c, m, 0x2c_9187)?;
    c.eax = c.ebx;
    c.esi = pop_at(c, m, 0x2c_918a)?;
    c.ebp = pop_at(c, m, 0x2c_918b)?;
    ret(c, m, 0x2c_918c, 0xc)
}

/// Stops each active controller's recording, then drops the widgets.
fn recorder_slots(c: &mut CpuAbi, m: &mut Guest) -> Out {
    loop {
        let at = c.edi.wrapping_add(c.esi).wrapping_add(0xba8);
        let active = byte(c, m, 0x2c_91b9, at)?;
        sub_flags(c, active.into(), 0, 8);
        if active != 0 {
            c.eax = c.esi;
            return call(c, m, 0x2c_91c5, 0x2c_95ac, 0x2c_91ca);
        }
        if !recorder_next_slot(c) {
            break;
        }
    }
    recorder_unbind(c, m, 0xb90, 0x2c_91f4)
}

fn recorder_next_slot(c: &mut CpuAbi) -> bool {
    c.eax = u32::MAX;
    logic_flags(c, c.eax);
    test(c, c.esi);
    if (c.esi as i32) >= 0 {
        sub_flags(c, c.esi, 3, 32);
        if (c.esi as i32) < 3 {
            c.eax = c.esi.wrapping_add(1);
        }
    }
    sub_flags(c, c.eax, u32::MAX, 32);
    c.esi = c.eax;
    c.eax != u32::MAX
}

fn recorder_unbind(c: &mut CpuAbi, m: &mut Guest, offset: u32, resume: u32) -> Out {
    c.eax = c.edi.wrapping_add(offset);
    c.ecx = c.eax.wrapping_add(4);
    unless_null(c);
    call(c, m, resume - 5, 0x22_f092, resume)
}

fn recorder_item(c: &mut CpuAbi, m: &mut Guest, offset: u32, resume: u32) -> Out {
    c.esi = c.edi.wrapping_add(offset);
    call(c, m, resume - 5, 0x19_b8b1, resume)
}

pub(super) fn recorder_drop(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_91ad => {
            push_at(c, m, pc, c.esi)?;
            push_at(c, m, 0x2c_91ae, c.edi)?;
            c.edi = c.eax;
            write(c, m, 0x2c_91b1, c.edi, 0x45_d560)?;
            c.esi = zero(c);
            recorder_slots(c, m)
        }
        0x2c_91ca => {
            if recorder_next_slot(c) {
                recorder_slots(c, m)
            } else {
                recorder_unbind(c, m, 0xb90, 0x2c_91f4)
            }
        }
        0x2c_91f4 => recorder_unbind(c, m, 0xb78, 0x2c_9208),
        0x2c_9208 => recorder_unbind(c, m, 0xb60, 0x2c_921c),
        0x2c_921c => recorder_unbind(c, m, 0xb48, 0x2c_9230),
        0x2c_9230 => recorder_unbind(c, m, 0xb30, 0x2c_9244),
        0x2c_9244 => recorder_item(c, m, 0xa30, 0x2c_924f),
        0x2c_924f => recorder_item(c, m, 0x930, 0x2c_925a),
        0x2c_925a => recorder_item(c, m, 0x830, 0x2c_9265),
        0x2c_9265 => recorder_item(c, m, 0x730, 0x2c_9270),
        0x2c_9270 => recorder_item(c, m, 0x630, 0x2c_927b),
        0x2c_927b => {
            c.esi = c.edi;
            call(c, m, 0x2c_927d, 0x14_73d0, 0x2c_9282)
        }
        _ => {
            c.edi = pop_at(c, m, 0x2c_9282)?;
            c.esi = pop_at(c, m, 0x2c_9283)?;
            ret(c, m, 0x2c_9284, 0)
        }
    }
}

fn recorder_bind(c: &mut CpuAbi, m: &mut Guest, handler: u32, widget: u32, resume: u32) -> Out {
    c.edx = c.ebx.wrapping_add(handler);
    c.ecx = c.ebx.wrapping_add(widget);
    call(c, m, resume - 5, 0x22_f4cd, resume)
}

fn recorder_end(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop_at(c, m, 0x2c_93a0)?;
    c.esi = pop_at(c, m, 0x2c_93a1)?;
    c.ebx = pop_at(c, m, 0x2c_93a2)?;
    c.eip = 0x2c_93a3;
    leave(c, m)?;
    ret(c, m, 0x2c_93a4, 4)
}

pub(super) fn recorder_open(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_9285 => {
            push_at(c, m, pc, c.ebp)?;
            c.ebp = c.esp;
            sub_flags(c, c.esp, 0x80, 32);
            c.esp = c.esp.wrapping_sub(0x80);
            push_at(c, m, 0x2c_928e, c.ebx)?;
            push_at(c, m, 0x2c_928f, c.esi)?;
            c.ebx = c.ecx;
            c.esi = read(c, m, 0x2c_9292, c.ebx.wrapping_add(0x70))?;
            push_at(c, m, 0x2c_9295, c.edi)?;
            call(c, m, 0x2c_9296, 0x14_80ff, 0x2c_929b)
        }
        0x2c_929b => recorder_request(c, m),
        0x2c_92fc => {
            c.ecx = c.ebx;
            call(c, m, 0x2c_92fe, 0x22_e315, 0x2c_9303)
        }
        0x2c_9303 => {
            let owner = read(c, m, pc, c.ebx.wrapping_add(0x640))?;
            sub_flags(c, owner, c.ebx, 32);
            c.ecx = c.ebx;
            if owner != c.ebx {
                push_at(c, m, 0x2c_9399, 3)?;
                return call(c, m, 0x2c_939b, 0x22_e957, 0x2c_93a0);
            }
            c.eax = read(c, m, 0x2c_9311, c.ebx)?;
            push_at(c, m, 0x2c_9313, c.esi)?;
            let target = read(c, m, 0x2c_9314, c.eax.wrapping_add(0x1c))?;
            call(c, m, 0x2c_9314, target, 0x2c_9317)
        }
        0x2c_9317 => {
            c.eax = c.ebx;
            call(c, m, 0x2c_9319, 0x1a_2c81, 0x2c_931e)
        }
        0x2c_931e => {
            push_at(c, m, pc, c.eax)?;
            call(c, m, 0x2c_931f, 0x05_37f0, 0x2c_9324)
        }
        0x2c_9324 => {
            write(c, m, pc, c.ebx.wrapping_add(0x62c), c.eax)?;
            c.eax = c.ebx;
            call(c, m, 0x2c_932c, 0x1a_2c81, 0x2c_9331)
        }
        0x2c_9331 => {
            push_at(c, m, pc, 3)?;
            c.esi = pop_at(c, m, 0x2c_9333)?;
            c.edi = c.eax;
            call(c, m, 0x2c_9336, 0x05_37b0, 0x2c_933b)
        }
        0x2c_933b => recorder_bind(c, m, 0xb30, 0x72c, 0x2c_934c),
        0x2c_934c => recorder_bind(c, m, 0xb48, 0x82c, 0x2c_935d),
        0x2c_935d => recorder_bind(c, m, 0xb60, 0x92c, 0x2c_936e),
        0x2c_936e => recorder_bind(c, m, 0xb78, 0xa2c, 0x2c_937f),
        0x2c_937f => recorder_bind(c, m, 0xb90, 0xb2c, 0x2c_9390),
        0x2c_9390 => {
            c.edi = c.ebx;
            call(c, m, 0x2c_9392, 0x2c_974c, 0x2c_9397)
        }
        _ => recorder_end(c, m),
    }
}

/// Builds the screen request naming the five buttons and runs it.
fn recorder_request(c: &mut CpuAbi, m: &mut Guest) -> Out {
    write(c, m, 0x2c_929b, c.ebp.wrapping_sub(4), c.eax)?;
    for (lea, store, offset, local) in [
        (0x2c_929e, 0x2c_92a4, 0x730, 0x14),
        (0x2c_92a7, 0x2c_92ad, 0x830, 0x10),
        (0x2c_92b0, 0x2c_92b6, 0x930, 0xc),
        (0x2c_92b9, 0x2c_92bf, 0xa30, 8),
    ] {
        c.eip = lea;
        c.eax = c.ebx.wrapping_add(offset);
        write(c, m, store, c.ebp.wrapping_sub(local), c.eax)?;
    }
    c.eax = zero(c);
    c.ecx = c.ebp.wrapping_sub(0x18);
    write(c, m, 0x2c_92c7, c.ebp.wrapping_sub(0x74), c.ecx)?;
    push_at(c, m, 0x2c_92ca, 0x14)?;
    for (at, offset) in [(0x2c_92cc, 0x80), (0x2c_92cf, 0x70), (0x2c_92d2, 0x6c)] {
        write(c, m, at, c.ebp.wrapping_sub(offset), c.eax)?;
    }
    c.ecx = pop_at(c, m, 0x2c_92d5)?;
    write(c, m, 0x2c_92d6, c.ebp.wrapping_sub(0x7c), 1)?;
    write(c, m, 0x2c_92dd, c.ebp.wrapping_sub(0x78), 5)?;
    c.edi = c.ebp.wrapping_sub(0x68);
    rep_stos(c, m, 0x2c_92e7)?;
    c.esi = c.ebx.wrapping_add(0x630);
    c.eax = c.ebp.wrapping_sub(0x80);
    c.ecx = c.ebx;
    write(c, m, 0x2c_92f4, c.ebp.wrapping_sub(0x18), c.esi)?;
    call(c, m, 0x2c_92f7, 0x22_f8df, 0x2c_92fc)
}

pub(super) fn progress(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_9482 => {
            push_at(c, m, pc, c.ebp)?;
            c.ebp = c.esp;
            push_at(c, m, 0x2c_9485, c.ecx)?;
            push_at(c, m, 0x2c_9486, 0)?;
            push_at(c, m, 0x2c_9488, 5)?;
            push_at(c, m, 0x2c_948a, 8)?;
            c.ecx = c.esi;
            call(c, m, 0x2c_948e, 0x22_edb8, 0x2c_9493)
        }
        _ => progress_bar(c, m),
    }
}

fn progress_bar(c: &mut CpuAbi, m: &mut Guest) -> Out {
    if test(c, c.eax) {
        c.edx = read(c, m, 0x2c_9497, c.esi.wrapping_add(0x610))?;
        c.ecx = zero(c);
        c.edx = dec(c, c.edx);
        let mut timed = c.edx == 0;
        let mut held = false;
        if !timed {
            c.edx = dec(c, c.edx);
            held = c.edx == 0;
            if !held {
                c.edx = dec(c, c.edx);
                timed = c.edx == 0;
            }
        }
        if held {
            c.ecx = read(c, m, 0x2c_94da, c.esi.wrapping_add(0x618))?;
        } else if timed {
            c.ecx = read(c, m, 0x2c_94a8, 0x54_d5b8)?;
        }
        if held || timed {
            let start = read(c, m, 0x2c_94ae, c.esi.wrapping_add(0x614))?;
            sub_flags(c, c.ecx, start, 32);
            c.ecx = c.ecx.wrapping_sub(start);
        }
        test(c, c.ecx);
        let local = c.ebp.wrapping_sub(4);
        write(c, m, 0x2c_94b6, local, c.ecx)?;
        if let Some(stop) = scaled(c, m, 0x2c_94b9, 0x345, local, 0x2c_94be)? {
            return Ok(stop);
        }
        if let Some(stop) = store_float(c, m, 0x2c_94ca, local, false, 0x155)? {
            return Ok(stop);
        }
        if let Some(stop) = compare_zero(c) {
            return Ok(stop);
        }
        // `jbe` keeps the elapsed fraction unless it is below zero.
        if c.eflags & 0x41 == 0 {
            c.xmm[1] = [0; 16];
        } else {
            let value = read(c, m, 0x2c_94e2, local)?;
            load_lane(c, 1, value);
            let limit = read(c, m, 0x2c_94e7, 0x45_dbc0)?;
            load_lane(c, 0, limit);
            if let Some(stop) = comiss(c, value, limit) {
                return Ok(stop);
            }
            if c.eflags & 0x41 == 0 {
                c.xmm[1] = c.xmm[0];
            }
        }
        let low = u32::from_le_bytes(c.xmm[1][..4].try_into().unwrap_or_default());
        write(c, m, 0x2c_94f7, c.eax.wrapping_add(0x84), low)?;
    }
    c.eip = 0x2c_94ff;
    leave(c, m)?;
    ret(c, m, 0x2c_9500, 0)
}

/// `movss xmmN, [memory]`, which clears the upper lanes.
fn load_lane(c: &mut CpuAbi, register: usize, value: u32) {
    c.xmm[register] = u128::from(value).to_le_bytes();
}

/// `fldz; fcomip st0, st1; fstp st0`.
pub(super) fn compare_zero(c: &mut CpuAbi) -> Option<TransferAbi> {
    let code = fp::ld_const(&mut c.x87, 1);
    if let Some(stop) = x87_done(c, 0x2c_94cd, code, 0x1ee, None) {
        return Some(stop);
    }
    let code = fp::cmp(&mut c.x87, 0, src_kind::ST, 1, 1, true);
    if let Some(stop) = x87_done(c, 0x2c_94cf, code, 0x7f1, None) {
        return Some(stop);
    }
    // A suppressed compare keeps ZF, PF and CF.
    if code & status::MASK == status::SUPPRESS {
        c.eflags &= !0x890;
    } else {
        c.eflags = c.eflags & !0x8d5 | code & 0x45;
    }
    c.eflags_defined |= 0x8d5;
    let code = fp::st_st(&mut c.x87, 0, true);
    x87_done(c, 0x2c_94d1, code, 0x5d8, None)
}

/// `comiss` under MXCSR. An unmasked exception leaves EFLAGS untouched.
pub(super) fn comiss(c: &mut CpuAbi, left: u32, right: u32) -> Option<TransferAbi> {
    let Ok(flags) = simd::comiss(&mut c.mxcsr, left, right) else {
        return Some(signal(c, 0x2c_94ef, SIMD_EXCEPTION));
    };
    c.eflags = c.eflags & !0x8d5 | flags;
    c.eflags_defined |= 0x8d5;
    None
}

pub(super) fn record(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_9532 => record_start(c, m),
        0x2c_957b => {
            write(c, m, pc, c.edi.wrapping_add(0x610), 1)?;
            c.eax = read(c, m, 0x2c_9585, 0x54_d5b8)?;
            clear(c, m, 0x2c_958a, c.edi.wrapping_add(0x618))?;
            write(c, m, 0x2c_9591, c.edi.wrapping_add(0x614), c.eax)?;
            c.eax = read(c, m, 0x2c_9597, c.esi.wrapping_add(4))?;
            let at = c.edi.wrapping_add(c.eax).wrapping_add(0xba8);
            set_byte(c, m, 0x2c_959a, at, 1)?;
            c.ebx = pop_at(c, m, 0x2c_95a2)?;
            call(c, m, 0x2c_95a3, 0x2c_974c, 0x2c_95a8)
        }
        _ => {
            set_al(c, 1);
            c.edi = pop_at(c, m, 0x2c_95aa)?;
            ret(c, m, 0x2c_95ab, 0)
        }
    }
}

fn record_start(c: &mut CpuAbi, m: &mut Guest) -> Out {
    push_at(c, m, 0x2c_9532, c.edi)?;
    c.edi = c.eax;
    c.edx = zero(c);
    let state = read(c, m, 0x2c_9537, c.edi.wrapping_add(0x610))?;
    sub_flags(c, state, c.edx, 32);
    if state != c.edx {
        return call(c, m, 0x2c_95a3, 0x2c_974c, 0x2c_95a8);
    }
    c.eax = read(c, m, 0x2c_953f, c.edi.wrapping_add(0x624))?;
    sub_flags(c, c.eax, c.edx, 32);
    if c.eax != c.edx {
        write(c, m, 0x2c_9549, c.eax, c.edx)?;
    }
    c.eax = c.edi.wrapping_add(0x628);
    c.ecx = read(c, m, 0x2c_9551, c.eax)?;
    sub_flags(c, c.ecx, c.edx, 32);
    if c.ecx != c.edx {
        write(c, m, 0x2c_9557, c.ecx, c.edx)?;
    }
    c.ecx = read(c, m, 0x2c_9559, c.edi.wrapping_add(0x624))?;
    c.edx = read(c, m, 0x2c_955f, c.edi.wrapping_add(0x61c))?;
    push_at(c, m, 0x2c_9565, c.ebx)?;
    let value = read(c, m, 0x2c_9566, c.eax)?;
    push_at(c, m, 0x2c_9566, value)?;
    c.ebx = read(c, m, 0x2c_9568, c.esi.wrapping_add(4))?;
    let value = read(c, m, 0x2c_956b, c.edi.wrapping_add(0x620))?;
    push_at(c, m, 0x2c_956b, value)?;
    push_at(c, m, 0x2c_9571, 0x3a98)?;
    call(c, m, 0x2c_9576, 0x05_39a0, 0x2c_957b)
}

pub(super) fn record_stop(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_95ac => {
            push_at(c, m, pc, c.ebp)?;
            c.ebp = c.esp;
            sub_flags(c, c.esp, 0x18, 32);
            c.esp = c.esp.wrapping_sub(0x18);
            let state = read(c, m, 0x2c_95b2, c.edi.wrapping_add(0x610))?;
            sub_flags(c, state, 1, 32);
            push_at(c, m, 0x2c_95b9, c.esi)?;
            c.esi = c.eax;
            if state != 1 {
                return record_stop_end(c, m);
            }
            call(c, m, 0x2c_95be, 0x05_39e0, 0x2c_95c3)
        }
        0x2c_95c3 => {
            c.ecx = c.ebp.wrapping_sub(0x18);
            call(c, m, 0x2c_95c6, 0x22_3af0, 0x2c_95cb)
        }
        0x2c_95cb => call(c, m, pc, 0x22_3b20, 0x2c_95d0),
        0x2c_95d0 | 0x2c_95d7 => {
            push_at(c, m, 0x2c_95d7, c.esi)?;
            call(c, m, 0x2c_95d8, 0x05_3970, 0x2c_95dd)
        }
        0x2c_95dd => {
            if test8(c, c.eax as u8) {
                return call(c, m, 0x2c_95d2, 0x05_3580, 0x2c_95d7);
            }
            c.ecx = c.ebp.wrapping_sub(0x18);
            call(c, m, 0x2c_95e4, 0x22_3b60, 0x2c_95e9)
        }
        _ => {
            write(c, m, 0x2c_95e9, c.edi.wrapping_add(0x610), 2)?;
            c.eax = read(c, m, 0x2c_95f3, 0x54_d5b8)?;
            write(c, m, 0x2c_95f8, c.edi.wrapping_add(0x618), c.eax)?;
            let at = c.esi.wrapping_add(c.edi).wrapping_add(0xba8);
            set_byte(c, m, 0x2c_95fe, at, 0)?;
            record_stop_end(c, m)
        }
    }
}

fn record_stop_end(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = pop_at(c, m, 0x2c_9606)?;
    c.eip = 0x2c_9607;
    leave(c, m)?;
    ret(c, m, 0x2c_9608, 0)
}

pub(super) fn play(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_961d => {
            push_at(c, m, pc, c.edi)?;
            c.edi = c.eax;
            let state = read(c, m, 0x2c_9620, c.edi.wrapping_add(0x610))?;
            sub_flags(c, state, 2, 32);
            if state != 2 {
                return call(c, m, 0x2c_966c, 0x2c_974c, 0x2c_9671);
            }
            c.eax = read(c, m, 0x2c_9629, c.edi.wrapping_add(0x624))?;
            if test(c, c.eax) {
                c.eax = read(c, m, 0x2c_9633, c.eax)?;
            } else {
                c.eax = read(c, m, 0x2c_9637, c.edi.wrapping_add(0x620))?;
            }
            push_at(c, m, 0x2c_963d, c.eax)?;
            c.eax = stack(c, m, 0x2c_963e, 0xc)?;
            let value = read(c, m, 0x2c_9642, c.edi.wrapping_add(0x61c))?;
            push_at(c, m, 0x2c_9642, value)?;
            c.eax = read(c, m, 0x2c_9648, c.eax.wrapping_add(4))?;
            call(c, m, 0x2c_964b, 0x05_38e0, 0x2c_9650)
        }
        0x2c_9650 => {
            write(c, m, pc, c.edi.wrapping_add(0x610), 3)?;
            c.eax = read(c, m, 0x2c_965a, 0x54_d5b8)?;
            clear(c, m, 0x2c_965f, c.edi.wrapping_add(0x618))?;
            write(c, m, 0x2c_9666, c.edi.wrapping_add(0x614), c.eax)?;
            call(c, m, 0x2c_966c, 0x2c_974c, 0x2c_9671)
        }
        _ => {
            set_al(c, 1);
            c.edi = pop_at(c, m, 0x2c_9673)?;
            ret(c, m, 0x2c_9674, 4)
        }
    }
}

pub(super) fn done_selected(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_988f => {
            c.eax = read(c, m, pc, c.ecx.wrapping_add(0x610))?;
            c.eax = dec(c, c.eax);
            if c.eax == 0 {
                c.eax = stack(c, m, 0x2c_98a9, 4)?;
                c.eax = read(c, m, 0x2c_98ad, c.eax)?;
                return call(c, m, 0x2c_98af, 0x2c_9609, 0x2c_98b4);
            }
            c.eax = dec(c, c.eax);
            c.eax = dec(c, c.eax);
            if c.eax == 0 {
                c.eax = stack(c, m, 0x2c_989c, 4)?;
                c.eax = read(c, m, 0x2c_98a0, c.eax)?;
                return call(c, m, 0x2c_98a2, 0x2c_9677, 0x2c_98a7);
            }
            ret(c, m, 0x2c_98b4, 8)
        }
        _ => ret(c, m, 0x2c_98b4, 8),
    }
}
