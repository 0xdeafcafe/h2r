//! AI firing positions (`0x2624d0..0x262b93`) and the clump methods over
//! floats (`0x268900`, `0x268bb0`, `0x26b6e0..0x26b895`). Each runs from its
//! entry, or a return to it, up to the next call, leaving retail's registers,
//! flags, x87 and SSE state and stack. x87 instructions run as the retail
//! bytes. See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::{
    SseOp,
    x87::{GUEST_CS, GUEST_DS},
};
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:ai_position";
pub(crate) const NAME: &str = "AI firing position and clump";

// Globals.
const ACTORS: u32 = 0x4f_55f0;
const PROPS: u32 = 0x50_241c;
const CLUMPS: u32 = 0x50_2420;
const SCENARIO: u32 = 0x4e_0350;
const TIME: u32 = 0x51_0c54;
const NO_POSITION: u32 = 0x47_0fa0;
const ZERO_VECTOR: u32 = 0x46_87a4;
const NO_POINT: u32 = 0x46_87b0;
const ZERO: u32 = 0x45_dbd8;
const ZERO_F64: u32 = 0x45_dbe0;

// Callees.
const BEGIN_AREA: u32 = 0x20_4ec0;
const NEXT_IN_AREA: u32 = 0x20_5010;
const RESOLVE_POINT: u32 = 0x21_0850;
const POSITION_VALID: u32 = 0x26_2640;
const DEFINITION: u32 = 0x26_2b40;
const SCRIPT_DEFINITION: u32 = 0x26_e030;
const FTOL: u32 = 0x32_2b0c;

/// The member walk of `0x268900`. A cycle never ends; the port hands the
/// header back to dispatch once a `0x1_0000` trips, as a lifted back-edge does.
const MEMBER_LOOP: u32 = 0x26_8940;

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;

type Step = Result<TransferAbi, GuestFault>;

// A zero-width execution fault carries #XM through the memory-only body.
fn simd_fault(pc: u32) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    }
}

fn finish(cpu: &mut CpuAbi, ctx: &mut runtime::ExecCtx, step: Step) -> Step {
    match step {
        Err(fault) if fault == simd_fault(fault.addr) => {
            cpu.eip = fault.addr;
            Ok(crate::callback_abi::finish_simd(
                cpu,
                ctx,
                TransferAbi::fault(0),
            ))
        }
        other => other,
    }
}

type Fault<T = ()> = Result<T, GuestFault>;
/// Runs from `pc`, the entry or a resume, to the next call or the return.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

struct Method {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
    hash: u64,
    /// The addresses its calls return to, and any loop header it yields at.
    resumes: &'static [u32],
    /// The functions it calls or jumps to.
    calls: &'static [u32],
    run: Run,
}

const fn method(
    entry: u32,
    len: usize,
    hash: u64,
    resumes: &'static [u32],
    calls: &'static [u32],
    run: Run,
) -> Method {
    Method {
        entry,
        len,
        hash,
        resumes,
        calls,
        run,
    }
}

#[rustfmt::skip]
static METHODS: &[Method] = &[
    method(0x26_24d0, 188, 0xb5cc_a90e_c490_bd88, &[0x26_24df, 0x26_257c],
        &[DEFINITION, RESOLVE_POINT], new_position),
    method(0x26_2590, 169, 0x2137_4915_e1c3_9f69, &[0x26_25f2, 0x26_25f9, 0x26_2611, 0x26_2620],
        &[BEGIN_AREA, NEXT_IN_AREA, POSITION_VALID], area_has_valid),
    method(0x26_2640, 106, 0xbcae_1ad8_9db0_cba7, &[], &[], position_valid),
    method(0x26_2890, 84, 0x026b_82b0_dddb_f138, &[], &[], was_discarded),
    method(0x26_2af0, 69, 0x07aa_6c35_3586_699d, &[0x26_2afe, 0x26_2b0d],
        &[DEFINITION, RESOLVE_POINT], landing_point),
    method(0x26_2b40, 83, 0x05b2_f2ea_d499_8152, &[], &[SCRIPT_DEFINITION], definition),
    method(0x26_8900, 204, 0xdb13_20c0_e6dd_79a5, &[MEMBER_LOOP], &[], clump_position),
    method(0x26_8bb0, 169, 0x8aa2_163e_98a2_0498, &[0x26_8c34], &[FTOL], clump_score),
    method(0x26_b6e0, 32, 0x7abc_ea7b_23ca_728c, &[], &[], searching_override),
    method(0x26_b700, 66, 0x9c7f_8fc5_27c8_e696, &[], &[], attacking_next),
    method(0x26_b750, 32, 0x1a2c_2329_3ee1_54b4, &[], &[], attacking_override),
    method(0x26_b7a0, 245, 0x872c_60ac_fd3e_38ac, &[], &[], sighted_prop),
];

// Operands and flags.

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn word(m: &Guest, address: u32) -> Fault<u16> {
    m.read(address).map(u16::from_le_bytes)
}

fn set_word(m: &mut Guest, address: u32, value: u32) -> Fault {
    m.write(address, (value as u16).to_le_bytes())
}

fn set_byte(m: &mut Guest, address: u32, value: u32) -> Fault {
    m.write(address, [value as u8])
}

fn low8(register: &mut u32, value: u8) {
    *register = *register & !0xff | u32::from(value);
}

fn low16(register: &mut u32, value: u16) {
    *register = *register & !0xffff | u32::from(value);
}

fn sx(value: u16) -> u32 {
    value as i16 as u32
}

fn and(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(c, a & b);
    a & b
}

fn zero(c: &mut CpuAbi) -> u32 {
    logic_flags(c, 0);
    0
}

fn test8(c: &mut CpuAbi, value: u8) {
    logic_flags(c, value as i8 as u32);
}

fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

fn cmp16(c: &mut CpuAbi, a: u16, b: u16) {
    sub_flags(c, a.into(), b.into(), 16);
}

fn even_parity(value: u32) -> u32 {
    u32::from((value as u8).count_ones() % 2 == 0) * PF
}

fn put(c: &mut CpuAbi, value: u32, written: u32, undefined: u32) {
    c.eflags = (c.eflags & !(written | undefined)) | (value & written);
    c.eflags_defined = (c.eflags_defined | written) & !undefined;
}

/// `inc word [address]`, which keeps CF.
fn inc_word(c: &mut CpuAbi, m: &mut Guest, address: u32) -> Fault {
    let value = word(m, address)?;
    let result = value.wrapping_add(1);
    set_word(m, address, result.into())?;
    let bits = even_parity(result.into())
        | u32::from(value & 0xf == 0xf) * AF
        | u32::from(result == 0) * ZF
        | u32::from(result & 0x8000 != 0) * SF
        | u32::from(value == 0x7fff) * OF;
    put(c, bits, PF | AF | ZF | SF | OF, 0);
    Ok(())
}

/// `imul r32, r/m32, imm`.
fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let lost = wide != i64::from(wide as i32);
    put(c, u32::from(lost) * (CF | OF), CF | OF, PF | AF | ZF | SF);
    wide as u32
}

/// `shl value, 4`.
fn shl4(c: &mut CpuAbi, value: u32) -> u32 {
    let result = value << 4;
    let bits = even_parity(result)
        | (value >> 28 & 1) * CF
        | u32::from(result == 0) * ZF
        | u32::from(result >> 31 != 0) * SF;
    put(c, bits, CF | PF | ZF | SF, AF | OF);
    result
}

fn set(c: &CpuAbi, flag: u32) -> bool {
    c.eflags & flag != 0
}

fn equal(c: &CpuAbi) -> bool {
    set(c, ZF)
}

fn above(c: &CpuAbi) -> bool {
    !set(c, CF) && !set(c, ZF)
}

fn less(c: &CpuAbi) -> bool {
    set(c, SF) != set(c, OF)
}

/// An unmasked x87 or SIMD exception.
fn exception(pc: u32) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 1,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    }
}

// SSE.

fn load(c: &mut CpuAbi, m: &Guest, register: usize, address: u32) -> Fault {
    c.xmm[register] = u128::from(m.u32(address)?).to_le_bytes();
    Ok(())
}

fn store(c: &CpuAbi, m: &mut Guest, address: u32, register: usize) -> Fault {
    m.set_u32(address, u128::from_le_bytes(c.xmm[register]) as u32)
}

fn sse(c: &mut CpuAbi, pc: u32, op: SseOp, register: usize, operand: u32) -> Fault {
    let a = u128::from_le_bytes(c.xmm[register]);
    let value =
        ir::interp::sse_op(&mut c.mxcsr, op, &[a, operand.into()]).map_err(|_| simd_fault(pc))?;
    c.xmm[register] = value.to_le_bytes();
    Ok(())
}

/// `comiss` or `ucomiss`, which leave the register.
fn compare(c: &mut CpuAbi, pc: u32, op: SseOp, register: usize, operand: u32) -> Fault {
    let a = u128::from_le_bytes(c.xmm[register]);
    let bits =
        ir::interp::sse_op(&mut c.mxcsr, op, &[a, operand.into()]).map_err(|_| simd_fault(pc))?;
    put(c, bits as u32, CF | PF | AF | ZF | SF | OF, 0);
    Ok(())
}

// x87.

struct Operands<'a> {
    m: &'a mut Guest,
    fault: Option<GuestFault>,
}

impl recomp::x87::Mem for Operands<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.m.read_bytes(addr, buf, 1).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }

    // Every store here is a dword.
    fn write(&mut self, addr: u32, buf: &[u8]) -> Result<(), u32> {
        let bytes: [u8; 4] = buf.try_into().map_err(|_| addr)?;
        self.m.write(addr, bytes).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }
}

/// One x87 instruction at `pc`, with its memory operand's address.
fn x87(c: &mut CpuAbi, m: &mut Guest, pc: u32, bytes: &[u8], operand: Option<u32>) -> Fault {
    let ins = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(c);
    let mut io = Operands { m, fault: None };
    if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
        return Err(io.fault.unwrap_or_else(|| exception(pc)));
    }
    interp.x87.instruction_pointer = pc;
    interp.x87.instruction_selector = GUEST_CS;
    interp.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
    if let Some(address) = operand {
        interp.x87.data_pointer = address;
        interp.x87.data_selector = GUEST_DS;
    }
    let after = lifted::cpu::from_interp(&interp);
    c.x87 = after.x87;
    c.eflags = after.eflags;
    c.eflags_defined = after.eflags_defined;
    Ok(())
}

/// `fstp st(0)`.
fn drop_top(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Fault {
    x87(c, m, pc, &[0xdd, 0xd8], None)
}

// Firing positions.

/// `0x2624d0(position)`, the record in `edi`: a fresh record for a position
/// that has a definition; `al`, `ret 4`.
fn new_position(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x26_24df => {
            c.esi = c.eax;
            cmp(c, c.esi, c.ebx);
            if equal(c) {
                c.esi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                low8(&mut c.eax, c.ebx as u8);
                c.ebx = pop(c, m)?;
                return m.ret(c, 4);
            }
            fill_position(c, m)?;
            m.call(c, RESOLVE_POINT, 0x26_257c)
        }
        0x26_257c => {
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            low8(&mut c.eax, 1);
            c.ebx = pop(c, m)?;
            m.ret(c, 4)
        }
        _ => {
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = m.u32(at(c.esp, 0xc))?;
            push(c, m, c.esi)?;
            push(c, m, c.ebp)?;
            c.ebx = zero(c);
            m.call(c, DEFINITION, 0x26_24df)
        }
    }
}

/// Copy the vector at `eax` to `edi + offset` through `edx`, `ecx` and `ebp`.
fn copy_vector(c: &mut CpuAbi, m: &mut Guest, offset: u32) -> Fault {
    c.edx = c.eax;
    c.ebp = m.u32(c.edx)?;
    c.ecx = at(c.edi, offset);
    m.set_u32(c.ecx, c.ebp)?;
    c.ebp = m.u32(at(c.edx, 4))?;
    m.set_u32(at(c.ecx, 4), c.ebp)?;
    c.edx = m.u32(at(c.edx, 8))?;
    m.set_u32(at(c.ecx, 8), c.edx)
}

fn fill_position(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.eax = m.u32(ZERO_VECTOR)?;
    load(c, m, 0, 0x44_aed4)?;
    store(c, m, at(c.edi, 0x18), 0)?;
    m.set_u32(c.edi, c.esi)?;
    m.set_u32(at(c.edi, 4), c.ebp)?;
    set_word(m, at(c.edi, 8), c.ebx)?;
    copy_vector(c, m, 0x1c)?;
    store(c, m, at(c.edi, 0x28), 0)?;
    copy_vector(c, m, 0x40)?;
    store(c, m, at(c.edi, 0x2c), 0)?;
    c.edx = m.u32(c.eax)?;
    c.xmm[0] = [0; 16];
    c.ecx = at(c.edi, 0x34);
    m.set_u32(c.ecx, c.edx)?;
    c.edx = m.u32(at(c.eax, 4))?;
    m.set_u32(at(c.ecx, 4), c.edx)?;
    c.eax = m.u32(at(c.eax, 8))?;
    m.set_u32(at(c.ecx, 8), c.eax)?;
    c.eax = at(c.edi, 0xc);
    for offset in [0x30, 0x50, 0x54] {
        store(c, m, at(c.edi, offset), 0)?;
    }
    set_byte(m, at(c.edi, 0x4c), 1)?;
    for offset in [0x4d, 0x5b, 0x5a, 0x58, 0x59] {
        set_byte(m, at(c.edi, offset), c.ebx)?;
    }
    set_word(m, at(c.edi, 0x5c), c.ebx)
}

/// `0x262590(position, flag)`, the actor in `eax`: whether the actor's area
/// holds a valid position; `al`, `ret 8`.
fn area_has_valid(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x26_25f2 => {
            c.edx = c.esi;
            m.call(c, NEXT_IN_AREA, 0x26_25f9)
        }
        0x26_25f9 => {
            cmp16(c, c.eax as u16, 0xffff);
            if equal(c) {
                return area_leave(c, m);
            }
            c.esi = m.u32(at(c.esp, 0x20))?;
            check_position(c, m)
        }
        0x26_2611 => {
            low8(&mut c.ebx, c.eax as u8);
            test8(c, c.ebx as u8);
            if !equal(c) {
                return area_leave(c, m);
            }
            c.edx = at(c.esp, 8);
            m.call(c, NEXT_IN_AREA, 0x26_2620)
        }
        0x26_2620 => {
            cmp16(c, c.eax as u16, 0xffff);
            if !equal(c) {
                return check_position(c, m);
            }
            area_leave(c, m)
        }
        _ => begin_area(c, m),
    }
}

fn check_position(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(at(c.esp, 0xa))?;
    c.ecx = m.u32(at(c.esp, 0xe))?;
    push(c, m, c.esi)?;
    m.call(c, POSITION_VALID, 0x26_2611)
}

fn area_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    area_end(c, m)
}

fn area_end(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low8(&mut c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x14);
    m.ret(c, 8)
}

fn begin_area(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(ACTORS)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, 0x888);
    c.ecx = m.u32(at(c.eax, c.edx).wrapping_add(0x30))?;
    sub_flags(c, c.esp, 0x14, 32);
    c.esp = c.esp.wrapping_sub(0x14);
    c.eax = add(c, c.eax, c.edx);
    push(c, m, c.ebx)?;
    zero(c);
    low8(&mut c.ebx, 0);
    cmp(c, c.ecx, u32::MAX);
    if equal(c) {
        return area_end(c, m);
    }
    low8(&mut c.edx, m.u8(at(c.esp, 0x20))?);
    test8(c, c.edx as u8);
    c.ecx = 4;
    if equal(c) {
        c.ecx = 5;
    }
    low8(&mut c.edx, m.u8(at(c.eax, 0x3f2))?);
    test8(c, c.edx as u8);
    if !equal(c) {
        logic_flags(c, c.ecx | 2);
        c.ecx |= 2;
    }
    push(c, m, c.esi)?;
    c.esi = m.u32(at(c.eax, 0x26c))?;
    c.edx = zero(c);
    cmp(c, c.esi, u32::MAX);
    let bit = u8::from(!equal(c));
    low8(&mut c.edx, bit);
    c.esi = at(c.esp, 8);
    push(c, m, c.edx)?;
    low16(&mut c.edx, word(m, at(c.eax, 0x30))?);
    push(c, m, c.ecx)?;
    m.call(c, BEGIN_AREA, 0x26_25f2)
}

/// `0x262640(position)`, the area in `cx` and the index in `dx`: whether the
/// position lies in the area's run; `al`, `ret 4`.
fn position_valid(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.esi)?;
    c.esi = m.u32(at(c.esp, 0xa))?;
    zero(c);
    low8(&mut c.eax, 0);
    logic_flags(c, c.esi & 0x8000);
    if equal(c) && in_run(c, m)? {
        low8(&mut c.eax, 1);
    }
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

fn in_run(c: &mut CpuAbi, m: &mut Guest) -> Fault<bool> {
    cmp16(c, c.ecx as u16, 0xffff);
    if equal(c) {
        return Ok(false);
    }
    cmp16(c, c.edx as u16, 0xffff);
    if equal(c) {
        return Ok(false);
    }
    cmp16(c, c.ecx as u16, c.esi as u16);
    if !equal(c) {
        return Ok(false);
    }
    c.eax = m.u32(SCENARIO)?;
    c.esi = m.u32(at(c.eax, 0x16c))?;
    c.ecx &= 0xffff;
    c.eax = sx(c.edx as u16);
    c.ecx = imul(c, c.ecx, 0x38);
    c.edx = m.u32(at(c.ecx, c.esi).wrapping_add(0x34))?;
    c.eax = imul(c, c.eax, 0x88);
    low16(&mut c.ecx, word(m, at(c.eax, c.edx).wrapping_add(0x38))?);
    c.eax = add(c, c.eax, c.edx);
    c.edx = m.u32(at(c.esp, 8))?;
    cmp16(c, c.edx as u16, c.ecx as u16);
    if less(c) {
        zero(c);
        low8(&mut c.eax, 0);
        return Ok(false);
    }
    c.eax = sx(word(m, at(c.eax, 0x3a))?);
    c.ecx = sx(c.ecx as u16);
    c.edx = sx(c.edx as u16);
    c.eax = add(c, c.eax, c.ecx);
    cmp(c, c.edx, c.eax);
    if !less(c) {
        zero(c);
        low8(&mut c.eax, 0);
        return Ok(false);
    }
    Ok(true)
}

/// `0x262890(position)`, the actor in `eax`: whether the position is one of
/// the actor's four discarded ones; `al`, `ret 4`.
fn was_discarded(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(ACTORS)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    c.ecx = m.u32(NO_POSITION)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, 0x888);
    push(c, m, c.esi)?;
    c.eax = add(c, c.eax, c.edx);
    push(c, m, c.edi)?;
    c.edi = m.u32(at(c.esp, 0xc))?;
    c.esi = c.eax;
    zero(c);
    low8(&mut c.eax, 0);
    cmp(c, c.edi, c.ecx);
    if !equal(c) {
        c.edx = zero(c);
        loop {
            c.ecx = sx(c.edx as u16);
            c.ecx = add(c, c.ecx, 0xab);
            c.ecx = c.ecx.wrapping_mul(3);
            cmp(c, c.edi, m.u32(at(c.esi, c.ecx.wrapping_mul(2)))?);
            if equal(c) {
                low8(&mut c.eax, 1);
                break;
            }
            let carry = (c.eflags & CF, c.eflags_defined & CF);
            add_flags(c, c.edx, 1);
            c.eflags = c.eflags & !CF | carry.0;
            c.eflags_defined = c.eflags_defined & !CF | carry.1;
            c.edx = c.edx.wrapping_add(1);
            cmp16(c, c.edx as u16, 4);
            if !less(c) {
                break;
            }
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x262af0(position, point)`, the out vector in `edi` or null: `al`, `ret 8`.
fn landing_point(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x26_2afe => {
            c.esi = c.eax;
            logic_flags(c, c.esi);
            if equal(c) {
                c.esi = pop(c, m)?;
                low8(&mut c.eax, c.ebx as u8);
                c.ebx = pop(c, m)?;
                return m.ret(c, 8);
            }
            c.eax = m.u32(at(c.esp, 0x10))?;
            m.call(c, RESOLVE_POINT, 0x26_2b0d)
        }
        0x26_2b0d => {
            logic_flags(c, c.edi);
            if !equal(c) {
                c.ecx = m.u32(NO_POINT)?;
                c.edx = m.u32(c.ecx)?;
                m.set_u32(c.edi, c.edx)?;
                c.eax = m.u32(at(c.ecx, 4))?;
                m.set_u32(at(c.edi, 4), c.eax)?;
                c.ecx = m.u32(at(c.ecx, 8))?;
                m.set_u32(at(c.edi, 8), c.ecx)?;
            }
            c.esi = pop(c, m)?;
            low8(&mut c.eax, 1);
            c.ebx = pop(c, m)?;
            m.ret(c, 8)
        }
        _ => {
            c.eax = m.u32(at(c.esp, 4))?;
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.eax)?;
            zero(c);
            low8(&mut c.ebx, 0);
            m.call(c, DEFINITION, 0x26_2afe)
        }
    }
}

/// `0x262b40(position) -> eax`: the position's definition, from the scenario
/// or, with bit 31 set, from `0x26e030`; `ret 4`.
fn definition(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(at(c.esp, 4))?;
    c.edx = m.u32(NO_POSITION)?;
    c.eax = zero(c);
    cmp(c, c.ecx, c.edx);
    if equal(c) {
        return m.ret(c, 4);
    }
    push(c, m, c.esi)?;
    c.esi = m.u32(at(c.esp, 0xa))?;
    logic_flags(c, c.esi & 0x8000);
    if !equal(c) {
        c.esi = pop(c, m)?;
        m.set_u32(at(c.esp, 4), c.ecx)?;
        return Ok(TransferAbi::jump(SCRIPT_DEFINITION));
    }
    c.edx = sx(c.ecx as u16);
    c.ecx = c.esi & 0xffff;
    c.esi = m.u32(SCENARIO)?;
    c.ecx = imul(c, c.ecx, 0x38);
    c.ecx = add(c, c.ecx, m.u32(at(c.esi, 0x16c))?);
    logic_flags(c, c.edx);
    if !less(c) {
        cmp(c, c.edx, m.u32(at(c.ecx, 0x28))?);
        if less(c) {
            c.eax = m.u32(at(c.ecx, 0x2c))?;
            c.edx <<= 5;
            c.edx = add(c, c.edx, c.eax);
            c.eax = c.edx;
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

// Clumps.

/// `0x268900`, the clump in `eax`: the mean of its members' positions.
fn clump_position(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != MEMBER_LOOP {
        push(c, m, c.ecx)?;
        c.edx = m.u32(CLUMPS)?;
        c.xmm[0] = [0; 16];
        c.eax = and(c, c.eax, 0xffff);
        c.ecx = c.eax.wrapping_mul(5);
        c.eax = m.u32(at(c.edx, 0x44))?;
        c.ecx = shl4(c, c.ecx);
        c.eax = add(c, c.eax, c.ecx);
        for offset in [4, 8, 0xc] {
            store(c, m, at(c.eax, offset), 0)?;
        }
        set_word(m, at(c.eax, 0x10), 0)?;
        c.edx = m.u32(at(c.edx, 0x44))?;
        c.edx = m.u32(at(c.edx, c.ecx).wrapping_add(0x18))?;
        push(c, m, c.esi)?;
        c.esi = m.u32(ACTORS)?;
    }
    for _ in 0..0x1_0000 {
        cmp(c, c.edx, u32::MAX);
        if equal(c) {
            return mean(c, m);
        }
        c.ecx = c.edx;
        c.edx = m.u32(at(c.esi, 0x44))?;
        c.ecx = and(c, c.ecx, 0xffff);
        c.ecx = imul(c, c.ecx, 0x888);
        load(c, m, 0, at(c.ecx, c.edx).wrapping_add(0x238))?;
        sse(c, 0x26_895f, SseOp::AddSs, 0, m.u32(at(c.eax, 4))?)?;
        c.ecx = add(c, c.ecx, c.edx);
        c.edx = m.u32(at(c.ecx, 0x80))?;
        store(c, m, at(c.eax, 4), 0)?;
        for (pc, from, to) in [(0x26_8979, 0x23c, 8), (0x26_898b, 0x240, 0xc)] {
            load(c, m, 0, at(c.ecx, from))?;
            sse(c, pc, SseOp::AddSs, 0, m.u32(at(c.eax, to))?)?;
            store(c, m, at(c.eax, to), 0)?;
        }
        inc_word(c, m, at(c.eax, 0x10))?;
    }
    Ok(TransferAbi::resume(MEMBER_LOOP))
}

fn mean(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low16(&mut c.ecx, word(m, at(c.eax, 0x10))?);
    logic_flags(c, sx(c.ecx as u16));
    c.esi = pop(c, m)?;
    if !equal(c) && !less(c) {
        c.ecx = sx(c.ecx as u16);
        m.set_u32(c.esp, c.ecx)?;
        x87(c, m, 0x26_89ab, &[0xdb, 0x04, 0x24], Some(c.esp))?;
        x87(
            c,
            m,
            0x26_89ae,
            &[0xdc, 0x3d, 0xc0, 0xdc, 0x45, 0],
            Some(0x45_dcc0),
        )?;
        for (pc, offset) in [(0x26_89b4, 4), (0x26_89bc, 8)] {
            x87(c, m, pc, &[0xd9, 0xc0], None)?;
            x87(
                c,
                m,
                pc + 2,
                &[0xd8, 0x48, offset],
                Some(at(c.eax, offset.into())),
            )?;
            x87(
                c,
                m,
                pc + 5,
                &[0xd9, 0x58, offset],
                Some(at(c.eax, offset.into())),
            )?;
        }
        x87(c, m, 0x26_89c4, &[0xd8, 0x48, 0x0c], Some(at(c.eax, 0xc)))?;
        x87(c, m, 0x26_89c7, &[0xd9, 0x58, 0x0c], Some(at(c.eax, 0xc)))?;
    }
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x268bb0(clump in eax, actor in ecx) -> st0`: how much the actor is
/// drawn to the clump, by distance and member count.
fn clump_score(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x26_8c34 {
        return score_bound(c, m);
    }
    sub_flags(c, c.esp, 8, 32);
    c.esp = c.esp.wrapping_sub(8);
    let (clump, actor) = (c.eax, c.ecx);
    for (pc, axis, from) in [
        (0x26_8bb3, 4u8, 0x238u32),
        (0x26_8bbc, 8, 0x23c),
        (0x26_8bc5, 0xc, 0x240),
    ] {
        x87(c, m, pc, &[0xd9, 0x40, axis], Some(at(clump, axis.into())))?;
        let [a, b, ..] = from.to_le_bytes();
        x87(
            c,
            m,
            pc + 3,
            &[0xd8, 0xa1, a, b, 0, 0],
            Some(at(actor, from)),
        )?;
    }
    for (pc, bytes) in [
        (0x26_8bce, [0xd9, 0xc2]),
        (0x26_8bd0, [0xde, 0xcb]),
        (0x26_8bd2, [0xd9, 0xc1]),
        (0x26_8bd4, [0xd8, 0xca]),
        (0x26_8bd6, [0xde, 0xc3]),
        (0x26_8bd8, [0xd9, 0xc0]),
        (0x26_8bda, [0xd8, 0xc9]),
        (0x26_8bdc, [0xde, 0xc3]),
        (0x26_8bde, [0xd9, 0xca]),
        (0x26_8be0, [0xd9, 0xfa]),
        (0x26_8be2, [0xdd, 0xda]),
    ] {
        x87(c, m, pc, &bytes, None)?;
    }
    drop_top(c, m, 0x26_8be4)?;
    x87(c, m, 0x26_8be6, &[0xd9, 0x14, 0x24], Some(c.esp))?;
    x87(
        c,
        m,
        0x26_8be9,
        &[0xdd, 0x05, 0x60, 0xe1, 0x45, 0],
        Some(0x45_e160),
    )?;
    x87(c, m, 0x26_8bef, &[0xd9, 0xc9], None)?;
    x87(c, m, 0x26_8bf1, &[0xdf, 0xf1], None)?;
    drop_top(c, m, 0x26_8bf3)?;
    if above(c) {
        x87(
            c,
            m,
            0x26_8bf7,
            &[0xd9, 0x05, 0xd8, 0xdb, 0x45, 0],
            Some(ZERO),
        )?;
        return score_leave(c, m);
    }
    x87(c, m, 0x26_8c01, &[0xd9, 0x04, 0x24], Some(c.esp))?;
    x87(
        c,
        m,
        0x26_8c04,
        &[0xdd, 0x05, 0x58, 0xe1, 0x45, 0],
        Some(0x45_e158),
    )?;
    x87(c, m, 0x26_8c0a, &[0xdf, 0xf1], None)?;
    drop_top(c, m, 0x26_8c0c)?;
    if above(c) {
        x87(
            c,
            m,
            0x26_8c10,
            &[0xd9, 0x05, 0xc0, 0xdb, 0x45, 0],
            Some(0x45_dbc0),
        )?;
        return score_leave(c, m);
    }
    c.eax = sx(word(m, at(c.eax, 0x10))?);
    m.set_u32(at(c.esp, 4), c.eax)?;
    x87(c, m, 0x26_8c22, &[0xdb, 0x44, 0x24, 4], Some(at(c.esp, 4)))?;
    x87(
        c,
        m,
        0x26_8c26,
        &[0xdc, 0x0d, 0x50, 0xe1, 0x45, 0],
        Some(0x45_e150),
    )?;
    x87(c, m, 0x26_8c2c, &[0xd8, 0x34, 0x24], Some(c.esp))?;
    m.call(c, FTOL, 0x26_8c34)
}

fn score_bound(c: &mut CpuAbi, m: &mut Guest) -> Step {
    const BOUND: [u8; 6] = [0xdd, 0x05, 0xc0, 0xdc, 0x45, 0];
    c.ecx = sx(c.eax as u16);
    m.set_u32(at(c.esp, 4), c.ecx)?;
    x87(c, m, 0x26_8c3b, &[0xdb, 0x44, 0x24, 4], Some(at(c.esp, 4)))?;
    x87(c, m, 0x26_8c3f, &BOUND, Some(0x45_dcc0))?;
    x87(c, m, 0x26_8c45, &[0xd9, 0xc1], None)?;
    x87(c, m, 0x26_8c47, &[0xdf, 0xf1], None)?;
    drop_top(c, m, 0x26_8c49)?;
    if above(c) {
        drop_top(c, m, 0x26_8c4d)?;
        x87(c, m, 0x26_8c4f, &BOUND, Some(0x45_dcc0))?;
    }
    score_leave(c, m)
}

fn score_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = add(c, c.esp, 8);
    m.ret(c, 0)
}

/// `fld` the zero double.
fn zero_double(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Fault {
    x87(c, m, pc, &[0xdd, 0x05, 0xe0, 0xdb, 0x45, 0], Some(ZERO_F64))
}

/// `eax` 1 above, else 0; `ret 0xc`.
fn above_answer(c: &mut CpuAbi, m: &mut Guest) -> Step {
    if above(c) {
        c.eax = 1;
    } else {
        c.eax = zero(c);
    }
    m.ret(c, 0xc)
}

/// `0x26b6e0(_, _, entry)`: whether zero is above the float at `+0xc`.
fn searching_override(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(at(c.esp, 0xc))?;
    zero_double(c, m, 0x26_b6e4)?;
    x87(c, m, 0x26_b6ea, &[0xd9, 0x40, 0x0c], Some(at(c.eax, 0xc)))?;
    x87(c, m, 0x26_b6ed, &[0xdf, 0xf1], None)?;
    drop_top(c, m, 0x26_b6ef)?;
    above_answer(c, m)
}

/// `0x26b750(_, _, entry)`: whether the float at `+0x14` is above zero.
fn attacking_override(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(at(c.esp, 0xc))?;
    zero_double(c, m, 0x26_b754)?;
    x87(c, m, 0x26_b75a, &[0xd9, 0x40, 0x14], Some(at(c.eax, 0x14)))?;
    x87(c, m, 0x26_b75d, &[0xdf, 0xf1], None)?;
    drop_top(c, m, 0x26_b75f)?;
    above_answer(c, m)
}

/// `lahf` then `test ah, 0x44`: PF is clear only for an ordered equality.
fn test_equality(c: &mut CpuAbi) {
    let ah = c.eflags & (CF | PF | AF | ZF | SF) | 2;
    c.eax = c.eax & !0xff00 | ah << 8;
    test8(c, ah as u8 & 0x44);
}

/// `0x26b700(_, _, entry) -> ax`: 1 when the float at `+8` is zero, else 2
/// when `+0x14` is, else `0xffff`; `ret 0xc`.
fn attacking_next(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(at(c.esp, 0xc))?;
    x87(c, m, 0x26_b704, &[0xd9, 0x41, 8], Some(at(c.ecx, 8)))?;
    logic_flags(c, u32::MAX);
    c.edx = u32::MAX;
    zero_double(c, m, 0x26_b70a)?;
    x87(c, m, 0x26_b710, &[0xdf, 0xe9], None)?;
    drop_top(c, m, 0x26_b712)?;
    test_equality(c);
    if !set(c, PF) {
        c.eax = 1;
        return m.ret(c, 0xc);
    }
    load(c, m, 0, at(c.ecx, 0x14))?;
    compare(c, 0x26_b727, SseOp::Ucomiss, 0, m.u32(ZERO)?)?;
    test_equality(c);
    if !set(c, PF) {
        c.eax = 2;
    } else {
        low16(&mut c.eax, c.edx as u16);
    }
    m.ret(c, 0xc)
}

/// `0x26b7a0(flag, out known, out unseen, out react)`, the prop in `eax` and
/// the clump in `ecx`: note a sighting; `ret 0x10`.
fn sighted_prop(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(CLUMPS)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, 0xc4);
    push(c, m, c.ebx)?;
    c.ebx = m.u32(at(c.edx, 0x44))?;
    c.edx = m.u32(PROPS)?;
    c.ecx = and(c, c.ecx, 0xffff);
    push(c, m, c.ebp)?;
    c.ebp = m.u32(at(c.esp, 0x14))?;
    push(c, m, c.esi)?;
    c.esi = m.u32(at(c.edx, 0x44))?;
    low8(&mut c.edx, m.u8(at(c.eax, c.esi).wrapping_add(0x23))?);
    c.ecx = c.ecx.wrapping_mul(5);
    c.eax = add(c, c.eax, c.esi);
    c.ecx = shl4(c, c.ecx);
    push(c, m, c.edi)?;
    c.edi = m.u32(TIME)?;
    c.esi = m.u32(at(c.edi, 8))?;
    c.ecx = add(c, c.ecx, c.ebx);
    c.ebx = m.u32(at(c.esp, 0x18))?;
    set_byte(m, c.ebx, c.edx)?;
    low8(&mut c.edx, m.u8(at(c.eax, 0x23))?);
    test8(c, c.edx as u8);
    let mut fresh = !equal(c);
    if fresh {
        low8(&mut c.edx, m.u8(at(c.eax, 0x30))?);
        test8(c, c.edx as u8);
        fresh = equal(c);
    }
    if !fresh {
        c.eax = m.u32(at(c.esp, 0x20))?;
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        set_byte(m, c.eax, 0)?;
        set_byte(m, c.ebp, 0)?;
        c.ebp = pop(c, m)?;
        c.ebx = pop(c, m)?;
        return m.ret(c, 0x10);
    }
    low8(&mut c.ebx, m.u8(at(c.ecx, 0x30))?);
    test8(c, c.ebx as u8);
    let bit = u8::from(equal(c));
    low8(&mut c.edx, bit);
    set_byte(m, c.ebp, c.edx)?;
    low8(&mut c.edx, m.u8(at(c.eax, 0x25))?);
    test8(c, c.edx as u8);
    low8(&mut c.ebx, 1);
    let mut forced = !equal(c);
    if !forced {
        low8(&mut c.edx, m.u8(at(c.esp, 0x14))?);
        test8(c, c.edx as u8);
        forced = !equal(c);
    }
    if forced {
        c.edx = m.u32(at(c.esp, 0x20))?;
        set_byte(m, c.edx, c.ebx)?;
        c.edi = pop(c, m)?;
        return sighted_end(c, m);
    }
    c.edx = m.u32(at(c.ecx, 0x34))?;
    cmp(c, c.edx, u32::MAX);
    if !equal(c) {
        c.ebp = c.esi;
        sub_flags(c, c.ebp, c.edx, 32);
        c.ebp = c.ebp.wrapping_sub(c.edx);
        sse(c, 0x26_b826, SseOp::Cvtsi2ss, 0, c.ebp)?;
        sse(c, 0x26_b82a, SseOp::MulSs, 0, m.u32(at(c.edi, 4))?)?;
        compare(c, 0x26_b82f, SseOp::Comiss, 0, m.u32(0x45_dbf0)?)?;
        if !above(c) {
            c.edx = m.u32(at(c.esp, 0x20))?;
            set_byte(m, c.edx, 0)?;
            c.edi = pop(c, m)?;
            return sighted_end(c, m);
        }
    }
    cmp16(c, word(m, at(c.ecx, 0x26))?, 3);
    c.edi = m.u32(at(c.esp, 0x20))?;
    let bit = u8::from(less(c));
    low8(&mut c.edx, bit);
    set_byte(m, c.edi, c.edx)?;
    c.edi = pop(c, m)?;
    sighted_end(c, m)
}

/// Stamp the tick and mark both seen, after `edi` is popped.
fn sighted_end(c: &mut CpuAbi, m: &mut Guest) -> Step {
    m.set_u32(at(c.ecx, 0x34), c.esi)?;
    c.esi = pop(c, m)?;
    set_byte(m, at(c.ecx, 0x30), c.ebx)?;
    c.ebp = pop(c, m)?;
    set_byte(m, at(c.eax, 0x30), c.ebx)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0x10)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    METHODS.iter().flat_map(|m| m.calls.iter().copied())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let index = METHODS
            .binary_search_by_key(&entry, |m| m.entry)
            .map_err(|_| anyhow::anyhow!("unknown AI position method at {entry:#x}"))?;
        let method = &METHODS[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !method.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate AI position method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected AI position method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let step = (method.run)(method.entry, cpu, &mut ctx.memory());
            finish(cpu, ctx, step)
        });
        if !method.resumes.is_empty() {
            dispatch.implement_resumes(entry, method.resumes, move |cpu, ctx, pc| {
                let step = (method.run)(pc, cpu, &mut ctx.memory());
                finish(cpu, ctx, step)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
