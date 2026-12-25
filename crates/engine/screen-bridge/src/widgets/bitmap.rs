use super::*;

// ---- scalar floats ----

pub(super) const TIME: u32 = 0x54_d5b8;
pub(super) const ONE: u32 = 0x45_dbc0;
pub(super) const UNSIGNED_BIAS: u32 = 0x45_dbb8;
pub(super) const SECONDS_PER_TICK: u32 = 0x45_dc70;

fn signal(cpu: &mut CpuAbi, pc: u32, fault: TransferAbi) -> TransferAbi {
    cpu.eip = pc;
    fault
}

/// The check a waiting instruction makes before it reads its operand, so a
/// pending exception comes before a page fault.
pub(super) fn pending(cpu: &mut CpuAbi, pc: u32) -> Option<TransferAbi> {
    (fp::wait(&mut cpu.x87) == status::MF).then(|| signal(cpu, pc, X87_EXCEPTION))
}

fn x87_signal(cpu: &mut CpuAbi, pc: u32, code: u32) -> Option<TransferAbi> {
    match code & status::MASK {
        status::MF => Some(signal(cpu, pc, X87_EXCEPTION)),
        status::UNMODELLED => Some(signal(cpu, pc, X87_UNMODELLED)),
        _ => None,
    }
}

/// Record the instruction at `pc`, and its memory operand if it has one.
fn mark(cpu: &mut CpuAbi, pc: u32, opcode: u16, operand: Option<u32>) {
    cpu.x87.instruction_pointer = pc;
    cpu.x87.instruction_selector = 8;
    cpu.x87.opcode = opcode;
    if let Some(at) = operand {
        cpu.x87.data_pointer = at;
        cpu.x87.data_selector = 0x10;
    }
}

/// Finish an x87 instruction from its helper's status.
pub(super) fn x87_done(
    cpu: &mut CpuAbi,
    pc: u32,
    code: u32,
    opcode: u16,
    operand: Option<u32>,
) -> Option<TransferAbi> {
    let stop = x87_signal(cpu, pc, code);
    if stop.is_none() {
        mark(cpu, pc, opcode, operand);
    }
    stop
}

type Float = Result<Option<TransferAbi>, GuestFault>;

/// `fild dword [at]`, and the `fadd 2^32` that follows for a count whose sign
/// bit is set.
fn load_unsigned(cpu: &mut CpuAbi, mem: &Guest, pc: u32, at: u32, fadd: u32) -> Float {
    if let Some(stop) = pending(cpu, pc) {
        return Ok(Some(stop));
    }
    let value = read(cpu, mem, pc, at)? as i32;
    let code = fp::ld_int(&mut cpu.x87, value.into());
    if let Some(stop) = x87_done(cpu, pc, code, 0x345, Some(at)) {
        return Ok(Some(stop));
    }
    if value < 0 {
        return arithmetic(cpu, mem, fadd, arith_op::ADD, 0x005, UNSIGNED_BIAS);
    }
    Ok(None)
}

/// `fadd`, `fsubr` or `fmul` with a dword operand.
fn arithmetic(
    cpu: &mut CpuAbi,
    mem: &Guest,
    pc: u32,
    operation: u32,
    opcode: u16,
    at: u32,
) -> Float {
    if let Some(stop) = pending(cpu, pc) {
        return Ok(Some(stop));
    }
    let bits = read(cpu, mem, pc, at)?;
    let code = fp::arith(&mut cpu.x87, operation, 0, src_kind::F32, bits.into());
    Ok(x87_done(cpu, pc, code, opcode, Some(at)))
}

/// `fld dword [at]`.
fn load_float(cpu: &mut CpuAbi, mem: &Guest, pc: u32, at: u32) -> Float {
    if let Some(stop) = pending(cpu, pc) {
        return Ok(Some(stop));
    }
    let bits = read(cpu, mem, pc, at)?;
    let code = fp::ld_f32(&mut cpu.x87, bits);
    Ok(x87_done(cpu, pc, code, 0x145, Some(at)))
}

/// `fstp dword [at]`. A faulting or suppressed write keeps the stack.
pub(super) fn store_float(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    at: u32,
    opcode: u16,
) -> Float {
    let (code, store) = fp::st_f32(&cpu.x87, 0);
    if let Some(stop) = x87_signal(cpu, pc, code) {
        return Ok(Some(stop));
    }
    let written = code == status::OK;
    if written {
        write(cpu, mem, pc, at, store.value)?;
    }
    fp::store_commit(&mut cpu.x87, store.status, written);
    mark(cpu, pc, opcode, Some(at));
    Ok(None)
}

/// `fistp dword [at]`.
fn store_int(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, at: u32) -> Float {
    let (code, store) = fp::st_i32(&cpu.x87, 0);
    if let Some(stop) = x87_signal(cpu, pc, code) {
        return Ok(Some(stop));
    }
    let written = code == status::OK;
    if written {
        write(cpu, mem, pc, at, store.value as u32)?;
    }
    fp::store_commit(&mut cpu.x87, store.status, written);
    mark(cpu, pc, 0x35d, Some(at));
    Ok(None)
}

fn low(cpu: &CpuAbi, register: usize) -> u32 {
    let [a, b, c, d, ..] = cpu.xmm[register];
    u32::from_le_bytes([a, b, c, d])
}

/// `movss register, value` from memory, which clears the upper lanes.
fn set_scalar(cpu: &mut CpuAbi, register: usize, value: u32) {
    cpu.xmm[register] = u128::from(value).to_le_bytes();
}

fn load_scalar(cpu: &mut CpuAbi, mem: &Guest, pc: u32, register: usize, at: u32) -> Step {
    let value = read(cpu, mem, pc, at)?;
    set_scalar(cpu, register, value);
    Ok(())
}

fn store_scalar(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, register: usize, at: u32) -> Step {
    let value = low(cpu, register);
    write(cpu, mem, pc, at, value)
}

type Scalar = fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>;

/// A scalar operation into `register`. An unmasked exception leaves it as it
/// was.
fn scalar(
    cpu: &mut CpuAbi,
    pc: u32,
    operation: Scalar,
    register: usize,
    operand: u32,
) -> Option<TransferAbi> {
    let value = u128::from_le_bytes(cpu.xmm[register]);
    let Ok(result) = operation(&mut cpu.mxcsr, value, operand) else {
        return Some(signal(cpu, pc, SIMD_EXCEPTION));
    };
    cpu.xmm[register] = result.to_le_bytes();
    None
}

/// `comiss` under MXCSR. An unmasked exception leaves EFLAGS untouched.
fn comiss(cpu: &mut CpuAbi, pc: u32, left: u32, right: u32) -> Option<TransferAbi> {
    let Ok(flags) = simd::comiss(&mut cpu.mxcsr, left, right) else {
        return Some(signal(cpu, pc, SIMD_EXCEPTION));
    };
    cpu.eflags = cpu.eflags & !STATUS | flags;
    cpu.eflags_defined |= STATUS;
    None
}

/// `ja` after `comiss`.
fn above(cpu: &CpuAbi) -> bool {
    cpu.eflags & 0x41 == 0
}

/// How far through its fade the focus state at EAX is, in XMM0 within
/// `[0, 1]`: rising from the start tick, or falling once it is leaving.
pub(super) fn fade_progress(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    push_at(cpu, mem, 0x23_0374, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    push_at(cpu, mem, 0x23_0377, cpu.ecx)?;
    let state = cpu.eax;
    let local = cpu.ebp.wrapping_sub(4);
    let flags = byte(cpu, mem, 0x23_0378, state.wrapping_add(0x42))?;
    logic8(cpu, flags & 1);
    cpu.xmm[2] = [0; 16];
    load_scalar(cpu, mem, 0x23_037f, 1, ONE)?;
    let settled = if flags & 1 != 0 {
        cpu.ecx = read(cpu, mem, 0x23_0389, TIME)?;
        let start = read(cpu, mem, 0x23_038f, state.wrapping_add(0x4c))?;
        compare(cpu, cpu.ecx, start);
        cpu.ecx = cpu.ecx.wrapping_sub(start);
        if cpu.ecx == 0 {
            cpu.xmm[0] = cpu.xmm[2];
        } else {
            logic_flags(cpu, cpu.ecx);
            write(cpu, mem, 0x23_0396, local, cpu.ecx)?;
            stop_on!(load_unsigned(cpu, mem, 0x23_0399, local, 0x23_039e));
            cpu.eax = read(cpu, mem, 0x23_03a4, state.wrapping_add(0x54))?;
            logic_flags(cpu, cpu.eax);
            write(cpu, mem, 0x23_03a9, local, cpu.eax)?;
            stop_on!(load_unsigned(cpu, mem, 0x23_03ac, local, 0x23_03b1));
            stop_on!(divide_stack(cpu, 0x23_03b7));
            stop_on!(store_float(cpu, mem, 0x23_0406, local, 0x15d));
            load_scalar(cpu, mem, 0x23_0409, 0, local)?;
        }
        true
    } else {
        cpu.ecx = u32::from(flags);
        zero(cpu);
        cpu.ecx >>= 1;
        logic8(cpu, cpu.ecx as u8 & 1);
        if cpu.ecx & 1 == 0 {
            false
        } else {
            cpu.ecx = read(cpu, mem, 0x23_03cc, TIME)?;
            let start = read(cpu, mem, 0x23_03d2, state.wrapping_add(0x4c))?;
            compare(cpu, cpu.ecx, start);
            cpu.ecx = cpu.ecx.wrapping_sub(start);
            let elapsed = cpu.ecx;
            cpu.eax = read(cpu, mem, 0x23_03d5, state.wrapping_add(0x54))?;
            let length = cpu.eax;
            if elapsed == 0 || !test(cpu, length) {
                false
            } else {
                logic_flags(cpu, elapsed);
                write(cpu, mem, 0x23_03e0, local, elapsed)?;
                stop_on!(load_unsigned(cpu, mem, 0x23_03e3, local, 0x23_03e8));
                logic_flags(cpu, length);
                write(cpu, mem, 0x23_03f0, local, length)?;
                stop_on!(load_unsigned(cpu, mem, 0x23_03f3, local, 0x23_03f8));
                stop_on!(divide_stack(cpu, 0x23_03fe));
                stop_on!(arithmetic(cpu, mem, 0x23_0400, arith_op::SUBR, 0x02d, ONE));
                stop_on!(store_float(cpu, mem, 0x23_0406, local, 0x15d));
                load_scalar(cpu, mem, 0x23_0409, 0, local)?;
                true
            }
        }
    };
    if !settled {
        cpu.xmm[0] = cpu.xmm[1];
    }
    let (value, one) = (low(cpu, 0), low(cpu, 1));
    if compare_floats!(cpu, 0x23_0413, 0, value) {
        cpu.xmm[0] = cpu.xmm[2];
        return leave_ret(cpu, mem, 0x23_041b, 0);
    }
    if compare_floats!(cpu, 0x23_041d, value, one) {
        cpu.xmm[0] = cpu.xmm[1];
    }
    leave_ret(cpu, mem, 0x23_0425, 0)
}

/// `fdivp`.
fn divide_stack(cpu: &mut CpuAbi, pc: u32) -> Float {
    if let Some(stop) = pending(cpu, pc) {
        return Ok(Some(stop));
    }
    let code = fp::arith(
        &mut cpu.x87,
        arith_op::DIV | fp::ARITH_POP,
        1,
        src_kind::ST,
        0,
    );
    Ok(x87_done(cpu, pc, code, 0x6f9, None))
}

/// Advance a bitmap widget by the ticks since its last update: its progress
/// bar or animation frame, then its scroll, wrapped into `[0, 1]`.
pub(super) fn update_bitmap(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let local = |cpu: &CpuAbi, down: u32| cpu.ebp.wrapping_sub(down);
    match pc {
        0x2b_0328 => {
            frame(cpu, mem, pc, 0x10)?;
            cpu.eax = read(cpu, mem, 0x2b_032e, TIME)?;
            pushes(cpu, mem, &[(0x2b_0333, cpu.esi), (0x2b_0334, cpu.edi)])?;
            cpu.esi = cpu.ecx;
            write(cpu, mem, 0x2b_0337, local(cpu, 8), cpu.eax)?;
            call(cpu, mem, 0x2b_033a, 0x22_e391, 0x2b_033f)
        }
        0x2b_033f => {
            cpu.edi = read(cpu, mem, pc, cpu.esi.wrapping_add(0x70))?;
            if !test(cpu, cpu.edi) {
                return bitmap_updated(cpu, mem);
            }
            let rate = cpu.edi.wrapping_add(0x24);
            load_scalar(cpu, mem, 0x2b_034a, 0, rate)?;
            let least = read(cpu, mem, 0x2b_034f, SECONDS_PER_TICK)?;
            let value = low(cpu, 0);
            compare_floats!(cpu, 0x2b_034f, value, least);
            if cpu.eflags & 1 == 0 {
                load_scalar(cpu, mem, 0x2b_0358, 0, 0x45_dccc)?;
                let rate = read(cpu, mem, 0x2b_0360, rate)?;
                if let Some(stop) = scalar(cpu, 0x2b_0360, simd::divss, 0, rate) {
                    return Ok(stop);
                }
            } else {
                cpu.xmm[0] = [0; 16];
            }
            store_scalar(cpu, mem, 0x2b_036a, 0, local(cpu, 4))?;
            stop_on!(load_float(cpu, mem, 0x2b_036f, local(cpu, 4)));
            push_at(cpu, mem, 0x2b_0372, cpu.ebx)?;
            call(cpu, mem, 0x2b_0373, 0x32_2b0c, 0x2b_0378)
        }
        0x2b_0378 => {
            cpu.ecx = read(cpu, mem, pc, local(cpu, 8))?;
            let last = read(cpu, mem, 0x2b_037b, cpu.esi.wrapping_add(0x74))?;
            compare(cpu, cpu.ecx, last);
            cpu.ecx = cpu.ecx.wrapping_sub(last);
            cpu.ebx = cpu.eax;
            cpu.eax = read(cpu, mem, 0x2b_0380, cpu.esi.wrapping_add(0x78))?;
            if test(cpu, cpu.eax) {
                cpu.edx = read(cpu, mem, 0x2b_0387, local(cpu, 8))?;
                cpu.edx = cpu.edx.wrapping_sub(cpu.eax);
                logic_flags(cpu, cpu.edx);
                write(cpu, mem, 0x2b_038e, local(cpu, 0x10), cpu.edx)?;
                stop_on!(load_unsigned(
                    cpu,
                    mem,
                    0x2b_0391,
                    local(cpu, 0x10),
                    0x2b_0396
                ));
                stop_on!(arithmetic(
                    cpu,
                    mem,
                    0x2b_039c,
                    arith_op::MUL,
                    0x00d,
                    SECONDS_PER_TICK
                ));
                cpu.xmm[2] = [0; 16];
                stop_on!(store_float(cpu, mem, 0x2b_03a5, local(cpu, 4), 0x15d));
            } else {
                cpu.xmm[2] = [0; 16];
                store_scalar(cpu, mem, 0x2b_03ad, 2, local(cpu, 4))?;
            }
            cpu.eax = cpu.esi;
            call(cpu, mem, 0x2b_03b4, 0x2b_0a68, 0x2b_03b9)
        }
        0x2b_03b9 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                return progress_bar(cpu, mem);
            }
            animate_frame(cpu, mem)
        }
        0x2b_044d => {
            let right = word(cpu, mem, pc, cpu.eax.wrapping_add(4))?;
            set_low(&mut cpu.ecx, right);
            let x = word(cpu, mem, 0x2b_0451, cpu.esi.wrapping_add(0x22))?;
            let edge = add16(cpu, right, x);
            set_low(&mut cpu.ecx, edge);
            set_word(cpu, mem, 0x2b_0455, cpu.esi.wrapping_add(0x26), edge)?;
            let y = word(cpu, mem, 0x2b_0459, cpu.esi.wrapping_add(0x20))?;
            let height = word(cpu, mem, 0x2b_045d, cpu.eax.wrapping_add(6))?;
            compare16(cpu, y, height);
            let edge = y.wrapping_sub(height);
            set_low(&mut cpu.ecx, edge);
            set_word(cpu, mem, 0x2b_0461, cpu.esi.wrapping_add(0x24), edge)?;
            call(cpu, mem, 0x2b_0465, 0x1_2360, 0x2b_046a)
        }
        _ => {
            cpu.xmm[2] = [0; 16];
            load_scalar(cpu, mem, 0x2b_046d, 0, ONE)?;
            scroll(cpu, mem)
        }
    }
}

/// Size the bar from the fill fraction at `+84h`, clamped to `[0, 1]`.
fn progress_bar(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let fill = cpu.esi.wrapping_add(0x84);
    let value = read(cpu, mem, 0x2b_03bd, fill)?;
    let zero = low(cpu, 2);
    let negative = compare_floats!(cpu, 0x2b_03bd, zero, value);
    load_scalar(cpu, mem, 0x2b_03c4, 0, ONE)?;
    if negative {
        cpu.xmm[1] = cpu.xmm[2];
    } else {
        load_scalar(cpu, mem, 0x2b_03d3, 1, fill)?;
        let (value, one) = (low(cpu, 1), low(cpu, 0));
        let over = compare_floats!(cpu, 0x2b_03db, value, one);
        cpu.xmm[1] = cpu.xmm[0];
        if !over {
            load_scalar(cpu, mem, 0x2b_03e3, 1, fill)?;
        }
    }
    let full = word(cpu, mem, 0x2b_03eb, cpu.edi.wrapping_add(0x28))?;
    cpu.eax = full as i16 as u32;
    let empty = word(cpu, mem, 0x2b_03ef, cpu.edi.wrapping_add(0xc))?;
    cpu.ecx = empty as i16 as u32;
    compare(cpu, cpu.eax, cpu.ecx);
    cpu.eax = cpu.eax.wrapping_sub(cpu.ecx);
    if let Some(stop) = scalar(cpu, 0x2b_03f5, simd::cvtsi2ss, 3, cpu.eax) {
        return Ok(stop);
    }
    let scale = low(cpu, 1);
    if let Some(stop) = scalar(cpu, 0x2b_03f9, simd::mulss, 3, scale) {
        return Ok(stop);
    }
    let local = |cpu: &CpuAbi, down: u32| cpu.ebp.wrapping_sub(down);
    store_scalar(cpu, mem, 0x2b_03fd, 3, local(cpu, 0xc))?;
    stop_on!(load_float(cpu, mem, 0x2b_0402, local(cpu, 0xc)));
    stop_on!(store_int(cpu, mem, 0x2b_0405, local(cpu, 0x10)));
    let x = word(cpu, mem, 0x2b_0408, cpu.esi.wrapping_add(0x22))?;
    set_low(&mut cpu.eax, x);
    let width = word(cpu, mem, 0x2b_040c, local(cpu, 0x10))?;
    let edge = add16(cpu, x, width);
    set_low(&mut cpu.eax, edge);
    set_word(cpu, mem, 0x2b_0410, cpu.esi.wrapping_add(0x26), edge)?;
    scroll(cpu, mem)
}

/// Pick the frame from the elapsed ticks and size the widget to it.
fn animate_frame(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = read(cpu, mem, 0x2b_0416, cpu.edi.wrapping_add(0x1c))?;
    compare(cpu, cpu.eax, u32::MAX);
    if cpu.eax == u32::MAX {
        load_scalar(cpu, mem, 0x2b_046d, 0, ONE)?;
        return scroll(cpu, mem);
    }
    if test(cpu, cpu.ebx) {
        cpu.edx = read(cpu, mem, 0x2b_0422, TAGS)?;
        cpu.eax &= 0xffff;
        logic_flags(cpu, cpu.eax);
        cpu.eax = shift4(cpu, cpu.eax, 4);
        let at = cpu.eax.wrapping_add(cpu.edx).wrapping_add(8);
        cpu.edi = read(cpu, mem, 0x2b_0430, at)?;
        cpu.edx = zero(cpu);
        cpu.eax = cpu.ecx;
        (cpu.eax, cpu.edx) = (cpu.eax / cpu.ebx, cpu.eax % cpu.ebx);
        cpu.edx = zero(cpu);
        let frames = read(cpu, mem, 0x2b_043c, cpu.edi.wrapping_add(0x44))?;
        let (Some(quotient), Some(frame)) =
            (cpu.eax.checked_div(frames), cpu.eax.checked_rem(frames))
        else {
            return Ok(signal(cpu, 0x2b_043c, DIVIDE_ERROR));
        };
        (cpu.eax, cpu.edx) = (quotient, frame);
        // `div` leaves every status flag undefined.
        cpu.eflags &= !STATUS;
        cpu.eflags_defined &= !STATUS;
        set_word(
            cpu,
            mem,
            0x2b_043f,
            cpu.esi.wrapping_add(0x88),
            frame as u16,
        )?;
    }
    cpu.eax = cpu.esi;
    call(cpu, mem, 0x2b_0448, 0x2b_0b19, 0x2b_044d)
}

/// Add the scroll speeds at `+10h` and `+14h` to the offsets, then wrap each.
fn scroll(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let elapsed = cpu.ebp.wrapping_sub(4);
    cpu.eax = read(cpu, mem, 0x2b_0475, cpu.esi.wrapping_add(0x70))?;
    let (across, down) = (cpu.esi.wrapping_add(0x7c), cpu.esi.wrapping_add(0x80));
    for (speed, offset, at) in [(0x10, across, 0x2b_0478), (0x14, down, 0x2b_048c)] {
        load_scalar(cpu, mem, at, 1, cpu.eax.wrapping_add(speed))?;
        // The second axis is eight bytes on for its wider displacement.
        let wide = u32::from(speed == 0x14);
        let step = read(cpu, mem, at + 5, elapsed)?;
        if let Some(stop) = scalar(cpu, at + 5, simd::mulss, 1, step) {
            return Ok(stop);
        }
        let old = read(cpu, mem, at + 0xa, offset)?;
        if let Some(stop) = scalar(cpu, at + 0xa, simd::addss, 1, old) {
            return Ok(stop);
        }
        store_scalar(cpu, mem, at + 0xf + 3 * wide, 1, offset)?;
    }
    load_scalar(cpu, mem, 0x2b_04a6, 1, across)?;
    let (value, one) = (low(cpu, 1), low(cpu, 0));
    let over = compare_floats!(cpu, 0x2b_04ab, value, one);
    cpu.ebx = pop_at(cpu, mem, 0x2b_04ae)?;
    if over {
        cpu.xmm[3] = cpu.xmm[1];
        stop_on!(wrap_down(cpu, 0x2b_04b4, 0x2b_04b7, 0x2b_04bb));
        store_scalar(cpu, mem, 0x2b_04c3, 3, across)?;
    }
    load_scalar(cpu, mem, 0x2b_04c8, 1, down)?;
    let (value, one) = (low(cpu, 1), low(cpu, 0));
    if compare_floats!(cpu, 0x2b_04d0, value, one) {
        cpu.xmm[3] = cpu.xmm[1];
        stop_on!(wrap_down(cpu, 0x2b_04d8, 0x2b_04db, 0x2b_04df));
        store_scalar(cpu, mem, 0x2b_04e7, 3, down)?;
    }
    for (offset, compare_at, load, add_at, again, store) in [
        (
            across, 0x2b_04ef, 0x2b_04f5, 0x2b_04fd, 0x2b_0504, 0x2b_0509,
        ),
        (down, 0x2b_050e, 0x2b_0517, 0x2b_0522, 0x2b_0529, 0x2b_052e),
    ] {
        let value = read(cpu, mem, compare_at, offset)?;
        let zero = low(cpu, 2);
        if !compare_floats!(cpu, compare_at, zero, value) {
            continue;
        }
        load_scalar(cpu, mem, load, 3, offset)?;
        loop {
            cpu.xmm[1] = cpu.xmm[3];
            let one = low(cpu, 0);
            if let Some(stop) = scalar(cpu, add_at, simd::addss, 1, one) {
                return Ok(stop);
            }
            cpu.xmm[3] = cpu.xmm[1];
            let (zero, value) = (low(cpu, 2), low(cpu, 3));
            if !compare_floats!(cpu, again, zero, value) {
                break;
            }
        }
        store_scalar(cpu, mem, store, 3, offset)?;
    }
    bitmap_updated(cpu, mem)
}

/// Take one from XMM3 while it is above one.
fn wrap_down(cpu: &mut CpuAbi, movaps: u32, subtract: u32, again: u32) -> Float {
    loop {
        cpu.eip = movaps;
        cpu.xmm[1] = cpu.xmm[3];
        let one = low(cpu, 0);
        if let Some(stop) = scalar(cpu, subtract, simd::subss, 1, one) {
            return Ok(Some(stop));
        }
        let value = low(cpu, 1);
        if let Some(stop) = comiss(cpu, again, value, one) {
            return Ok(Some(stop));
        }
        cpu.xmm[3] = cpu.xmm[1];
        if !above(cpu) {
            return Ok(None);
        }
    }
}

fn bitmap_updated(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = read(cpu, mem, 0x2b_0536, cpu.ebp.wrapping_sub(8))?;
    cpu.edi = pop_at(cpu, mem, 0x2b_0539)?;
    write(cpu, mem, 0x2b_053a, cpu.esi.wrapping_add(0x78), cpu.eax)?;
    cpu.esi = pop_at(cpu, mem, 0x2b_053d)?;
    leave_ret(cpu, mem, 0x2b_053e, 0)
}
