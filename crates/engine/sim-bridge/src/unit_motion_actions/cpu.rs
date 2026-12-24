//! The instruction effects these ports share. An undefined flag reads zero
//! and loses its validity bit, as the lift has it. Memory is read before a
//! register or flag changes, a store converts before it writes and commits
//! after, and an exception leaves its destination alone, so a fault stops
//! with retail's state.

use super::{GuestException, Trap};
use runtime::{CpuAbi, Guest};
pub(super) use sim_collision_bridge::glue::{add_flags, logic_flags, sub_flags};
use x87::abi::{self as fp, ARITH_POP, arith_op, src_kind, status, unary_op};

pub(super) const OBJECTS: u32 = 0x004e_0300;
pub(super) const TAGS: u32 = 0x004e_3b44;

pub(super) type Fault<T = ()> = Result<T, Trap>;

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;
const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

fn put(c: &mut CpuAbi, value: u32, written: u32, undefined: u32) {
    c.eflags = (c.eflags & !(written | undefined)) | (value & written);
    c.eflags_defined = (c.eflags_defined | written) & !undefined;
}

fn szp(r: u32, bits: u32) -> u32 {
    (u32::from(r >> (bits - 1) & 1 != 0) * SF)
        | (u32::from(r == 0) * ZF)
        | (u32::from((r as u8).count_ones() % 2 == 0) * PF)
}

pub(super) fn sx16(v: u16) -> u32 {
    v as i16 as i32 as u32
}

pub(super) fn low8(reg: u32, value: u32) -> u32 {
    reg & !0xff | value & 0xff
}

pub(super) fn low16(reg: u32, value: u32) -> u32 {
    reg & !0xffff | value & 0xffff
}

pub(super) fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

pub(super) fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(c, a, b, 32);
    a.wrapping_sub(b)
}

pub(super) fn cmp(c: &mut CpuAbi, a: u32, b: u32, bits: u32) {
    sub_flags(c, a, b, bits);
}

/// `and`, `or`, `xor` and `test` at 32 bits.
pub(super) fn logic(c: &mut CpuAbi, v: u32) -> u32 {
    logic_flags(c, v);
    v
}

/// The same at 8 bits.
pub(super) fn logic8(c: &mut CpuAbi, v: u32) -> u32 {
    let v = v & 0xff;
    put(c, szp(v, 8), STATUS & !AF, AF);
    v
}

/// `shr` of a `bits` wide operand by `0 < n < bits`; only a count of one
/// defines OF.
pub(super) fn shr(c: &mut CpuAbi, a: u32, n: u32, bits: u32) -> u32 {
    let a = a & (u32::MAX >> (32 - bits));
    let r = a >> n;
    let one = if n == 1 { OF } else { 0 };
    let overflow = a >> (bits - 1) & 1;
    put(
        c,
        szp(r, bits) | (a >> (n - 1) & 1) | overflow * OF,
        CF | PF | ZF | SF | one,
        AF | (OF & !one),
    );
    r
}

/// `shl` of a dword by `1 < n < 32`.
pub(super) fn shl(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    let r = a << n;
    put(
        c,
        szp(r, 32) | (a >> (32 - n) & 1),
        CF | PF | ZF | SF,
        AF | OF,
    );
    r
}

/// Two-operand `imul`.
pub(super) fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let lost = wide != i64::from(wide as i32);
    put(c, u32::from(lost) * (CF | OF), CF | OF, PF | AF | ZF | SF);
    wide as u32
}

pub(super) fn zero_flag(c: &CpuAbi) -> bool {
    c.eflags & ZF != 0
}

/// `ja` after a compare.
pub(super) fn above(c: &CpuAbi) -> bool {
    c.eflags & (CF | ZF) == 0
}

/// `jle` after a compare.
pub(super) fn less_or_equal(c: &CpuAbi) -> bool {
    zero_flag(c) || (c.eflags & SF != 0) != (c.eflags & OF != 0)
}

pub(super) fn push(c: &mut CpuAbi, m: &mut Guest, value: u32) -> Fault {
    let esp = c.esp.wrapping_sub(4);
    m.set_u32(esp, value)?;
    c.esp = esp;
    Ok(())
}

pub(super) fn pop(c: &mut CpuAbi, m: &Guest) -> Fault<u32> {
    let value = m.u32(c.esp)?;
    c.esp = c.esp.wrapping_add(4);
    Ok(value)
}

pub(super) fn field(m: &Guest, base: u32, off: u32) -> Fault<u32> {
    m.u32(base.wrapping_add(off)).map_err(Into::into)
}

pub(super) fn set_field(m: &mut Guest, base: u32, off: u32, v: u32) -> Fault {
    m.set_u32(base.wrapping_add(off), v).map_err(Into::into)
}

pub(super) fn byte(m: &Guest, base: u32, off: u32) -> Fault<u32> {
    Ok(u32::from(m.u8(base.wrapping_add(off))?))
}

pub(super) fn half(m: &Guest, base: u32, off: u32) -> Fault<u16> {
    m.u16(base.wrapping_add(off)).map_err(Into::into)
}

/// The dword at `esp + off`.
pub(super) fn local(c: &CpuAbi, m: &Guest, off: u32) -> Fault<u32> {
    field(m, c.esp, off)
}

pub(super) fn set_local(c: &CpuAbi, m: &mut Guest, off: u32, v: u32) -> Fault {
    set_field(m, c.esp, off, v)
}

// ---- SSE ----

pub(super) fn low_ss(c: &CpuAbi, r: usize) -> u32 {
    u128::from_le_bytes(c.xmm[r]) as u32
}

/// `movss` from memory: the upper lanes clear.
pub(super) fn load_ss(c: &mut CpuAbi, m: &Guest, r: usize, base: u32, off: u32) -> Fault {
    let bits = field(m, base, off)?;
    c.xmm[r] = u128::from(bits).to_le_bytes();
    Ok(())
}

pub(super) fn store_ss(c: &CpuAbi, m: &mut Guest, r: usize, base: u32, off: u32) -> Fault {
    set_field(m, base, off, low_ss(c, r))
}

pub(super) type Scalar = fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>;

/// A scalar operation, or `cvtsi2ss`; the upper lanes stay.
pub(super) fn ss(c: &mut CpuAbi, pc: u32, op: Scalar, r: usize, source: u32) -> Fault {
    let value = op(&mut c.mxcsr, u128::from_le_bytes(c.xmm[r]), source)
        .map_err(|_| Trap::Exception(pc, GuestException::SimdException))?;
    c.xmm[r] = value.to_le_bytes();
    Ok(())
}

// ---- x87 ----

/// Run `body` on the x87 state as the helpers hold it.
fn x87<T>(c: &mut CpuAbi, body: impl FnOnce(&mut fp::X87Abi) -> T) -> T {
    let r = &mut c.x87;
    let mut x = fp::X87Abi {
        st: r.st,
        control: r.control,
        status: r.status,
        tag: r.tag,
        opcode: r.opcode,
        instruction_pointer: r.instruction_pointer,
        data_pointer: r.data_pointer,
        instruction_selector: r.instruction_selector,
        data_selector: r.data_selector,
    };
    let result = body(&mut x);
    (r.st, r.control, r.status, r.tag, r.opcode) = (x.st, x.control, x.status, x.tag, x.opcode);
    (r.instruction_pointer, r.data_pointer) = (x.instruction_pointer, x.data_pointer);
    (r.instruction_selector, r.data_selector) = (x.instruction_selector, x.data_selector);
    result
}

/// Retail instruction address and the low eleven opcode bits (FOP).
type Site = (u32, u16);

fn pending(c: &CpuAbi, pc: u32) -> Trap {
    Trap::Exception(
        pc,
        GuestException::FpError {
            status: c.x87.status,
        },
    )
}

/// The wait on a memory-source instruction precedes its load.
fn operand(c: &CpuAbi, m: &Guest, site: Site, at: u32) -> Fault<u32> {
    if c.x87.status & 0x80 != 0 {
        return Err(pending(c, site.0));
    }
    Ok(m.u32(at)?)
}

/// A suppressed operation still records its instruction. Register operands
/// leave the last data pointer intact.
fn mark(c: &mut CpuAbi, (pc, opcode): Site, at: Option<u32>, code: u32) -> Fault {
    match code & status::MASK {
        status::OK | status::SUPPRESS => {}
        status::MF => return Err(pending(c, pc)),
        _ => return Err(Trap::Unmodelled(pc)),
    }
    let x = &mut c.x87;
    (x.instruction_pointer, x.instruction_selector, x.opcode) = (pc, 8, opcode);
    if let Some(at) = at {
        (x.data_pointer, x.data_selector) = (at, 0x10);
    }
    Ok(())
}

/// `fld dword ptr`.
pub(super) fn fld(c: &mut CpuAbi, site: Site, m: &Guest, base: u32, off: u32) -> Fault {
    let at = base.wrapping_add(off);
    let bits = operand(c, m, site, at)?;
    let code = x87(c, |x| fp::ld_f32(x, bits));
    mark(c, site, Some(at), code)
}

/// `fild dword ptr`.
pub(super) fn fild(c: &mut CpuAbi, site: Site, m: &Guest, base: u32, off: u32) -> Fault {
    let at = base.wrapping_add(off);
    let value = operand(c, m, site, at)? as i32;
    let code = x87(c, |x| fp::ld_int(x, i64::from(value)));
    mark(c, site, Some(at), code)
}

fn arith(
    c: &mut CpuAbi,
    site: Site,
    at: Option<u32>,
    op: u32,
    to: u32,
    kind: u32,
    source: u32,
) -> Fault {
    let code = x87(c, |x| fp::arith(x, op, to, kind, u64::from(source)));
    mark(c, site, at, code)
}

/// `fadd dword ptr`.
pub(super) fn fadd_m(c: &mut CpuAbi, site: Site, m: &Guest, base: u32, off: u32) -> Fault {
    let at = base.wrapping_add(off);
    let bits = operand(c, m, site, at)?;
    arith(c, site, Some(at), arith_op::ADD, 0, src_kind::F32, bits)
}

/// `fmul dword ptr`.
pub(super) fn fmul_m(c: &mut CpuAbi, site: Site, m: &Guest, base: u32, off: u32) -> Fault {
    let at = base.wrapping_add(off);
    let bits = operand(c, m, site, at)?;
    arith(c, site, Some(at), arith_op::MUL, 0, src_kind::F32, bits)
}

/// `fcomip st, st(1)`.
pub(super) fn fcomip(c: &mut CpuAbi, site: Site) -> Fault {
    let bits = x87(c, |x| fp::cmp(x, 0, src_kind::ST, 1, 1, true));
    mark(c, site, None, bits)?;
    let flags = if bits & status::MASK == status::SUPPRESS {
        c.eflags & (ZF | PF | CF)
    } else {
        bits
    };
    put(c, flags, STATUS, 0);
    Ok(())
}

/// Convert ST(0), write it, then commit and maybe pop: a faulting write leaves the
/// x87 state untouched.
fn store(c: &mut CpuAbi, site: Site, m: &mut Guest, at: u32, integer: bool, pop: bool) -> Fault {
    let (code, value, word) = x87(c, |x| {
        if integer {
            let (code, store) = fp::st_i32(x, 0);
            (code, store.value as u32, store.status)
        } else {
            let (code, store) = fp::st_f32(x, 0);
            (code, store.value, store.status)
        }
    });
    match code {
        status::OK => {
            m.set_u32(at, value)?;
            x87(c, |x| fp::store_commit(x, word, pop));
        }
        status::SUPPRESS => x87(c, |x| fp::store_commit(x, word, false)),
        _ => {}
    }
    mark(c, site, Some(at), code)
}

/// `fstp dword ptr`.
pub(super) fn fstp(c: &mut CpuAbi, site: Site, m: &mut Guest, base: u32, off: u32) -> Fault {
    store(c, site, m, base.wrapping_add(off), false, true)
}

/// `fld st(i)`.
pub(super) fn fld_st(c: &mut CpuAbi, site: Site, i: u32) -> Fault {
    let code = x87(c, |x| fp::ld_st(x, i));
    mark(c, site, None, code)
}

/// `fst dword ptr`.
pub(super) fn fst(c: &mut CpuAbi, site: Site, m: &mut Guest, base: u32, off: u32) -> Fault {
    store(c, site, m, base.wrapping_add(off), false, false)
}

/// `fsub dword ptr`.
pub(super) fn fsub_m(c: &mut CpuAbi, site: Site, m: &Guest, base: u32, off: u32) -> Fault {
    let at = base.wrapping_add(off);
    let bits = operand(c, m, site, at)?;
    arith(c, site, Some(at), arith_op::SUB, 0, src_kind::F32, bits)
}

/// `fdivr dword ptr`.
pub(super) fn fdivr_m(c: &mut CpuAbi, site: Site, m: &Guest, base: u32, off: u32) -> Fault {
    let at = base.wrapping_add(off);
    let bits = operand(c, m, site, at)?;
    arith(c, site, Some(at), arith_op::DIVR, 0, src_kind::F32, bits)
}

/// `fmul st, st(i)`.
pub(super) fn fmul_st(c: &mut CpuAbi, site: Site, i: u32) -> Fault {
    arith(c, site, None, arith_op::MUL, 0, src_kind::ST, i)
}

/// `faddp st(1), st`.
pub(super) fn faddp(c: &mut CpuAbi, site: Site) -> Fault {
    arith(c, site, None, arith_op::ADD | ARITH_POP, 1, src_kind::ST, 0)
}

pub(super) fn fsqrt(c: &mut CpuAbi, site: Site) -> Fault {
    let code = x87(c, |x| fp::unary(x, unary_op::SQRT));
    mark(c, site, None, code)
}

pub(super) fn fabs(c: &mut CpuAbi, site: Site) -> Fault {
    let code = x87(c, |x| fp::unary(x, unary_op::ABS));
    mark(c, site, None, code)
}

/// `fxch st(1)`.
pub(super) fn fxch(c: &mut CpuAbi, site: Site) -> Fault {
    let code = x87(c, |x| fp::xch(x, 1));
    mark(c, site, None, code)
}

/// `fstp st(i)`.
pub(super) fn fstp_st(c: &mut CpuAbi, site: Site, i: u32) -> Fault {
    let code = x87(c, |x| fp::st_st(x, i, true));
    mark(c, site, None, code)
}

/// `[a + 4k] - [b + 4k]` for k in 0..3, pushed in order.
pub(super) fn difference(c: &mut CpuAbi, pc: u32, m: &Guest, a: u32, b: u32) -> Fault {
    let stack = pc == 0xc91a9;
    let size = if stack { 4 } else { 3 };
    for i in 0..3 {
        let load = pc + i * (size + 4);
        fld(c, (load, if stack { 0x144 } else { 0x140 }), m, a, 4 * i)?;
        fsub_m(c, (load + size, 0x064), m, b, 4 * i)?;
    }
    Ok(())
}

/// Replaces the three components on the stack by their length.
pub(super) fn length3(c: &mut CpuAbi, pc: u32) -> Fault {
    fld_st(c, (pc, 0x1c0), 0)?;
    fmul_st(c, (pc + 2, 0xc9), 1)?;
    fld_st(c, (pc + 4, 0x1c2), 2)?;
    fmul_st(c, (pc + 6, 0xcb), 3)?;
    faddp(c, (pc + 8, 0x6c1))?;
    fld_st(c, (pc + 10, 0x1c3), 3)?;
    fmul_st(c, (pc + 12, 0xcc), 4)?;
    faddp(c, (pc + 14, 0x6c1))?;
    fsqrt(c, (pc + 16, 0x1fa))?;
    fstp_st(c, (pc + 18, 0x5db), 3)?;
    fstp_st(c, (pc + 20, 0x5d8), 0)?;
    fstp_st(c, (pc + 22, 0x5d8), 0)
}

/// Copies the three dwords at `[from]` to `[to]`, the k-th through `via[k]`.
pub(super) fn copy3(c: &mut CpuAbi, m: &mut Guest, from: u32, to: u32, via: [Reg; 3]) -> Fault {
    for (i, register) in via.into_iter().enumerate() {
        let off = 4 * i as u32;
        let value = field(m, from, off)?;
        *register(c) = value;
        set_field(m, to, off, value)?;
    }
    Ok(())
}

/// A general register.
pub(super) type Reg = fn(&mut CpuAbi) -> &mut u32;

pub(super) fn eax(c: &mut CpuAbi) -> &mut u32 {
    &mut c.eax
}

pub(super) fn ebx(c: &mut CpuAbi) -> &mut u32 {
    &mut c.ebx
}

pub(super) fn ecx(c: &mut CpuAbi) -> &mut u32 {
    &mut c.ecx
}

pub(super) fn edx(c: &mut CpuAbi) -> &mut u32 {
    &mut c.edx
}

pub(super) fn movaps(c: &mut CpuAbi, to: usize, from: usize) {
    c.xmm[to] = c.xmm[from];
}

/// `xorps r, r`.
pub(super) fn clear(c: &mut CpuAbi, r: usize) {
    c.xmm[r] = [0; 16];
}

pub(super) type Compare = fn(&mut u32, u32, u32) -> Result<u32, simd::Xm>;

/// `comiss` or `ucomiss`: ZF, PF and CF compare; OF, SF and AF clear.
pub(super) fn compare(c: &mut CpuAbi, pc: u32, op: Compare, r: usize, source: u32) -> Fault {
    let a = low_ss(c, r);
    let bits = op(&mut c.mxcsr, a, source)
        .map_err(|_| Trap::Exception(pc, GuestException::SimdException))?;
    put(c, bits, STATUS, 0);
    Ok(())
}

/// `lahf; test ah, 44h`; true when the parity is even (`jp`).
pub(super) fn lahf_parity(c: &mut CpuAbi) -> bool {
    let ah = c.eflags & (CF | PF | AF | ZF | SF) | 2;
    c.eax = c.eax & !0xff00 | ah << 8;
    logic8(c, ah & 0x44);
    c.eflags & PF != 0
}

/// `jb` after a compare.
pub(super) fn below(c: &CpuAbi) -> bool {
    c.eflags & CF != 0
}
