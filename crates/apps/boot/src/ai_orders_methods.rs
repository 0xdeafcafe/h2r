//! AI squad orders and triggers, mission dialogue role filling and flocks.
//! Each runs from its entry, or a return to it, up to the next call, leaving
//! retail's registers, flags, x87 and SSE state, stack and memory. x87
//! instructions run as the retail bytes.
//! See docs/recompiler/emit/lift-pruning.md.

use std::ops::Range;

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::{
    SseOp,
    x87::{GUEST_CS, GUEST_DS},
};
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:ai_orders";
pub(crate) const NAME: &str = "AI orders, dialogue and flocks";

// Globals. Pools keep their records at `+0x44`.
const SCENARIO: u32 = 0x4e_0350;
const OBJECTS: u32 = 0x4e_0300;
const ACTORS: u32 = 0x4f_55f0;
const UNITS: u32 = 0x4e_8c24;
const FLOCKS: u32 = 0x51_ecb4;
const SQUADS: u32 = 0x51_e9d8;
const GROUPS: u32 = 0x51_e9dc;
const GAME: u32 = 0x4f_55d0;
const TIME: u32 = 0x51_0c54;
/// One bit for each trigger that has fired.
const FIRED: u32 = 0x50_44cc;
/// The handle a trigger's script runs for.
const SCRIPT_ACTOR: u32 = 0x50_242c;
const TAGS: u32 = 0x4e_3b44;
const RANDOM_SEED: u32 = 0x4e_7408;
/// Points at the zero vector.
const ORIGIN: u32 = 0x46_87a4;
// Constants of the image.
const ONE: u32 = 0x45_dbc0;
const HALF: u32 = 0x45_dbd4;
const ZERO: u32 = 0x45_dbd8;

const NONE: u32 = u32::MAX;
/// Handles carry 16-bit indices, so a longer walk has repeated a record.
const MAX_LINKS: u32 = 0x1_0000;

// Callees named more than once.
const RUN_SCRIPT: u32 = 0x20_9490;
const IN_VOLUME: u32 = 0x29_1670;
const GROUP_CONDITION: u32 = 0x29_12c0;
const SQUAD_CONDITION: u32 = 0x29_0f60;
const ACTOR_NEXT: u32 = 0x27_2e20;
const SQUAD_NEXT: u32 = 0x20_4e10;
const NORMALIZE: u32 = 0x03_0bf0;
const VOLUME_TEST: u32 = 0x29_5490;
/// `flock_delete` ends in a jump to the flock's datum delete.
const DELETE_DATUM: u32 = 0x16_ba40;

type Step = Result<TransferAbi, GuestFault>;
type Fault<T = ()> = Result<T, GuestFault>;
/// Runs from `pc`, the entry or a resume, to the next call or the return.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

struct Method {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body, shared epilogues included.
    hash: u64,
    /// The addresses its calls return to.
    resumes: &'static [u32],
    run: Run,
}

const fn method(entry: u32, len: usize, hash: u64, resumes: &'static [u32], run: Run) -> Method {
    Method {
        entry,
        len,
        hash,
        resumes,
        run,
    }
}

/// Every callee with the bytes of arguments it pops.
#[rustfmt::skip]
const CALLEES: &[(u32, u32)] = &[
    (NORMALIZE, 0), (0x0b_8540, 4), (0x0b_9dd0, 0), (0x11_c380, 0),
    (0x11_c470, 0), (0x14_69f0, 4), (DELETE_DATUM, 0), (0x16_b840, 0),
    (0x20_3240, 0), (0x20_32b0, 0), (0x20_4db0, 0), (SQUAD_NEXT, 0),
    (RUN_SCRIPT, 4), (0x20_e190, 0), (0x22_6190, 0), (0x27_2d90, 0),
    (ACTOR_NEXT, 0), (0x27_65e0, 0), (0x29_0d90, 4), (0x29_0e20, 8),
    (SQUAD_CONDITION, 0), (GROUP_CONDITION, 12), (IN_VOLUME, 8), (0x29_1800, 16),
    (0x29_19e0, 36), (0x29_3070, 4), (VOLUME_TEST, 8), (0x32_0504, 0),
];

#[rustfmt::skip]
static METHODS: &[Method] = &[
    method(0x29_0cd0, 181, 0x9406_46a1_0eb2_04a0, &[0x29_0d17], order_next_order),
    method(0x29_0d90, 137, 0xafa3_f7c8_8d8d_805e, &[0x29_0ddd], orders_complete),
    method(0x29_0e20, 311, 0x45e0_1a90_eedd_bb41, &[0x29_0ebb, 0x29_0ed1, 0x29_0ee7], trigger_test),
    method(0x29_0f60, 739, 0x5ab3_8b47_6823_bb39, &[0x29_0fa4, 0x29_10d7, 0x29_111b, 0x29_113a, 0x29_1153, 0x29_11a0, 0x29_11b3, 0x29_11fb, 0x29_121d, 0x29_1230], squad_condition),
    method(0x29_12c0, 820, 0xe54c_cfcf_b7e7_9cf9, &[0x29_12dd, 0x29_13ee, 0x29_142c, 0x29_144d, 0x29_1474, 0x29_14c9, 0x29_14d9, 0x29_14ea, 0x29_1505, 0x29_1510, 0x29_1521, 0x29_153c, 0x29_1543, 0x29_1563, 0x29_159f, 0x29_15c4, 0x29_15d7], group_condition),
    method(0x29_1670, 205, 0x55ed_b710_3af5_bb9a, &[0x29_1714], players_in_volume),
    method(0x29_1790, 107, 0x29ca_97e4_46ce_b793, &[0x29_17d7], trigger_by_name),
    method(0x29_1800, 474, 0x9055_2245_38a2_9d86, &[0x29_198a], actor_can_fill_role),
    method(0x29_19e0, 347, 0xaafa_0894_3141_a76f, &[0x29_1a53, 0x29_1a58, 0x29_1a8a, 0x29_1b15, 0x29_1b29], fill_roles),
    method(0x29_3070, 73, 0xaf4f_f275_3785_f554, &[0x29_307c], flock_new),
    method(0x29_30c0, 99, 0xbecd_6b63_ff9b_8c3d, &[0x29_30f5], flock_place),
    method(0x29_36b0, 91, 0x7ab3_c268_da56_d08d, &[], flock_add_creature),
    method(0x29_3710, 137, 0x5db5_48b7_54cf_5ded, &[], flock_remove_creature),
    method(0x29_37a0, 136, 0x687a_14a0_a47e_416f, &[0x29_3817], flock_delete),
    method(0x29_3d30, 787, 0x46ac_2d6d_63f8_ff5d, &[0x29_3dbd, 0x29_402c], boundary_force),
    method(0x29_4050, 813, 0xe599_3201_d326_8241, &[0x29_4129, 0x29_4177, 0x29_430a], danger_vector),
    method(0x29_5320, 359, 0x4019_99e0_7fc9_856d, &[0x29_5422], weapon_detonation),
    method(0x29_5490, 283, 0xfdb1_3112_ae98_8543, &[0x29_54f5], volume_test_point),
    method(0x29_55b0, 67, 0x2bfd_114c_aa04_4f09, &[], boid_iterator_next),
    method(0x29_5600, 598, 0xe928_2209_9a4c_3377, &[], perlin_update),
    method(0x29_5860, 64, 0xe0b2_4a22_5981_afd7, &[], definition_by_name),
    method(0x29_58a0, 193, 0xac54_86ba_ae67_3306, &[], flock_by_name),
];

// Operands.

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// `[base + offset]`.
fn get(m: &Guest, base: u32, offset: u32) -> Fault<u32> {
    m.u32(at(base, offset))
}

fn get16(m: &Guest, base: u32, offset: u32) -> Fault<u16> {
    m.read(at(base, offset)).map(u16::from_le_bytes)
}

fn get8(m: &Guest, base: u32, offset: u32) -> Fault<u8> {
    m.u8(at(base, offset))
}

fn put(m: &mut Guest, base: u32, offset: u32, value: u32) -> Fault {
    m.set_u32(at(base, offset), value)
}

fn put16(m: &mut Guest, base: u32, offset: u32, value: u16) -> Fault {
    m.write(at(base, offset), value.to_le_bytes())
}

fn put8(m: &mut Guest, base: u32, offset: u32, value: u8) -> Fault {
    m.set_u8(at(base, offset), value)
}

/// Sign-extends a word, as `movsx`.
fn sx(value: u16) -> u32 {
    value as i16 as u32
}

fn low8(reg: &mut u32, value: u8) {
    *reg = *reg & !0xff | u32::from(value);
}

fn low16(reg: &mut u32, value: u16) {
    *reg = *reg & !0xffff | u32::from(value);
}

/// Spends one of `links` at `at`. A walk retail never leaves, around records
/// that call nothing, runs out and faults instead of hanging the host.
fn follow(links: &mut Range<u32>, at: u32) -> Fault {
    links.next().map(drop).ok_or(GuestFault {
        addr: at,
        len: 4,
        access: Access::Read,
        reason: FaultReason::InvalidOperation,
    })
}

/// Pushes `words` in order, then calls `target`.
fn call(c: &mut CpuAbi, m: &mut Guest, words: &[u32], target: u32, resume: u32) -> Step {
    for &word in words {
        push(c, m, word)?;
    }
    m.call(c, target, resume)
}

/// The step of a string instruction.
fn stride(c: &CpuAbi) -> u32 {
    if c.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    }
}

// Flags.

const CF: u32 = 1;
const ZF: u32 = 0x40;
const SF: u32 = 0x80;
const OF: u32 = 0x800;
const STATUS: u32 = 0x8d5;

fn logic(c: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(c, value);
    value
}

fn test8(c: &mut CpuAbi, value: u8) {
    logic_flags(c, value as i8 as u32);
}

fn test16(c: &mut CpuAbi, value: u16) {
    logic_flags(c, sx(value));
}

fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(c, a, b, 32);
    a.wrapping_sub(b)
}

fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

fn cmp16(c: &mut CpuAbi, a: u16, b: u16) {
    sub_flags(c, a.into(), b.into(), 16);
}

fn cmp8(c: &mut CpuAbi, a: u8, b: u8) {
    sub_flags(c, a.into(), b.into(), 8);
}

fn inc(c: &mut CpuAbi, value: u32) -> u32 {
    inc_flags(c, value);
    value.wrapping_add(1)
}

/// `dec`, which keeps CF.
fn dec(c: &mut CpuAbi, value: u32) -> u32 {
    let carry = c.eflags & CF;
    let defined = c.eflags_defined & CF;
    let result = sub(c, value, 1);
    c.eflags = c.eflags & !CF | carry;
    c.eflags_defined = c.eflags_defined & !CF | defined;
    result
}

/// `inc word [address]`.
fn inc_word(c: &mut CpuAbi, m: &mut Guest, address: u32) -> Fault {
    let value = get16(m, address, 0)?;
    put16(m, address, 0, value.wrapping_add(1))?;
    inc_flags(c, sx(value));
    if value == 0x7fff {
        c.eflags |= SF | OF;
    }
    Ok(())
}

/// `dec word [address]`.
fn dec_word(c: &mut CpuAbi, m: &mut Guest, address: u32) -> Fault {
    let value = get16(m, address, 0)?;
    put16(m, address, 0, value.wrapping_sub(1))?;
    dec(c, sx(value));
    if value == 0x8000 {
        c.eflags = c.eflags & !SF | OF;
    }
    Ok(())
}

/// `shl value, count`: CF is the last bit out, OF is defined for one bit only,
/// and a zero count leaves the flags.
fn shl(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return value;
    }
    let result = logic(c, value << count);
    let carry = value >> (32 - count) & 1;
    c.eflags |= carry;
    if count == 1 {
        c.eflags |= (result >> 31 ^ carry) << 11;
    } else {
        c.eflags_defined &= !OF;
    }
    result
}

/// `shr` or `sar` by more than one bit; `result` is the shifted value.
fn shifted_right(c: &mut CpuAbi, value: u32, result: u32, count: u32) -> u32 {
    logic(c, result);
    c.eflags |= value >> (count - 1) & 1;
    c.eflags_defined &= !OF;
    result
}

fn shr(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    shifted_right(c, value, value >> count, count)
}

fn sar(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    shifted_right(c, value, ((value as i32) >> count) as u32, count)
}

/// Two- or three-operand `imul`.
fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let lost = wide != i64::from(wide as i32);
    c.eflags = c.eflags & !STATUS | if lost { CF | OF } else { 0 };
    c.eflags_defined = c.eflags_defined & !STATUS | CF | OF;
    wide as u32
}

/// `neg reg8; sbb reg8, reg8; inc reg8`: the byte becomes whether it was zero.
fn is_zero8(c: &mut CpuAbi, value: u8) -> u8 {
    let set = u8::from(value != 0);
    cmp8(c, 0, set);
    let carried = 0u8.wrapping_sub(set);
    inc_flags(c, carried as i8 as u32);
    carried.wrapping_add(1)
}

/// `jbe` and `ja`.
fn below_or_equal(c: &CpuAbi) -> bool {
    c.eflags & (CF | ZF) != 0
}

fn below(c: &CpuAbi) -> bool {
    c.eflags & CF != 0
}

// SSE.

/// A zero-width execution fault carries #XM through the memory-only body.
fn simd_fault(pc: u32) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    }
}

/// The low lane of register `n`.
fn lane(c: &CpuAbi, n: usize) -> u32 {
    u128::from_le_bytes(c.xmm[n]) as u32
}

/// `movss xmmN, [base + offset]`.
fn load(c: &mut CpuAbi, m: &Guest, n: usize, base: u32, offset: u32) -> Fault {
    c.xmm[n] = u128::from(get(m, base, offset)?).to_le_bytes();
    Ok(())
}

/// `movss [base + offset], xmmN`.
fn store(c: &CpuAbi, m: &mut Guest, base: u32, offset: u32, n: usize) -> Fault {
    put(m, base, offset, lane(c, n))
}

/// The arithmetic instruction at `pc` on register `n`.
fn sse(c: &mut CpuAbi, pc: u32, op: SseOp, n: usize, operand: u32) -> Fault {
    let a = u128::from_le_bytes(c.xmm[n]);
    let value =
        ir::interp::sse_op(&mut c.mxcsr, op, &[a, operand.into()]).map_err(|_| simd_fault(pc))?;
    c.xmm[n] = value.to_le_bytes();
    Ok(())
}

/// `op xmmN, [base + offset]`.
fn sse_at(
    c: &mut CpuAbi,
    m: &Guest,
    pc: u32,
    op: SseOp,
    n: usize,
    base: u32,
    offset: u32,
) -> Fault {
    let operand = get(m, base, offset)?;
    sse(c, pc, op, n, operand)
}

/// `op xmmN, xmmS`.
fn sse_reg(c: &mut CpuAbi, pc: u32, op: SseOp, n: usize, source: usize) -> Fault {
    let operand = lane(c, source);
    sse(c, pc, op, n, operand)
}

/// `comiss xmmN, operand`.
fn comiss(c: &mut CpuAbi, pc: u32, n: usize, operand: u32) -> Fault {
    let a = u128::from_le_bytes(c.xmm[n]);
    let bits = ir::interp::sse_op(&mut c.mxcsr, SseOp::Comiss, &[a, operand.into()])
        .map_err(|_| simd_fault(pc))?;
    c.eflags = c.eflags & !STATUS | (bits as u32 & STATUS);
    c.eflags_defined |= STATUS;
    Ok(())
}

fn comiss_at(c: &mut CpuAbi, m: &Guest, pc: u32, n: usize, base: u32, offset: u32) -> Fault {
    let operand = get(m, base, offset)?;
    comiss(c, pc, n, operand)
}

fn comiss_reg(c: &mut CpuAbi, pc: u32, n: usize, source: usize) -> Fault {
    let operand = lane(c, source);
    comiss(c, pc, n, operand)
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

/// The x87 instruction `bytes` at `pc`, with its memory operand's address.
fn x87(c: &mut CpuAbi, m: &mut Guest, pc: u32, bytes: &[u8], operand: Option<u32>) -> Fault {
    // Every x87 instruction in these bodies waits. #MF takes priority over
    // a fault on the operand, which exec would otherwise read first.
    if c.x87.status & ir::x87::SW_ES != 0 {
        return Err(pending_x87(pc));
    }
    let ins = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(c);
    let mut io = Operands { m, fault: None };
    if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
        return Err(io.fault.unwrap_or_else(|| pending_x87(pc)));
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

// Orders.

/// `0x290cd0`: the style of the last of the order's transitions that applies.
fn order_next_order(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x29_0d17 {
        c.esp = sub(c, c.esp, 8);
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        push(c, m, c.esi)?;
        c.esi = sx(c.eax as u16);
        c.eax = m.u32(SCENARIO)?;
        c.esi = imul(c, c.esi, 0x7c);
        c.ecx = get(m, c.eax, 0x244)?;
        c.eax = get(m, at(c.esi, c.ecx), 0x74)?;
        c.esi = add(c, c.esi, c.ecx);
        c.ebp = logic(c, NONE);
        c.ebx = logic(c, 0);
        logic(c, c.eax);
        if c.eax as i32 <= 0 {
            return order_done(c, m);
        }
        c.eax = logic(c, 0);
        push(c, m, c.edi)?;
        return order_transition(c, m);
    }
    let taken = c.eax as u8;
    test8(c, taken);
    if taken != 0 {
        c.ecx = get(m, c.esp, 0x28)?;
        logic(c, c.ecx);
        c.ebp = sx(get16(m, c.edi, 0)?);
        if c.ecx != 0 {
            let style = get16(m, c.edi, 8)?;
            low16(&mut c.eax, style);
            test16(c, style);
            if style == 0 {
                c.eax = NONE;
            } else {
                c.eax = add(c, c.eax, 0x6e);
            }
            put16(m, c.ecx, 0, c.eax as u16)?;
        }
        c.eax = get(m, c.esp, 0x24)?;
        logic(c, c.eax);
        if c.eax != 0 {
            c.ecx = m.u32(TIME)?;
            c.edx = sx(get16(m, c.ecx, 2)?);
            sse(c, 0x29_0d4e, SseOp::Cvtsi2ss, 0, c.edx)?;
            sse_at(c, m, 0x29_0d52, SseOp::MulSs, 0, c.edi, 4)?;
            store(c, m, c.esp, 0x10, 0)?;
            let source = at(c.esp, 0x10);
            x87(c, m, 0x29_0d5d, &[0xd9, 0x44, 0x24, 0x10], Some(source))?;
            let target = at(c.esp, 0x14);
            x87(c, m, 0x29_0d61, &[0xdb, 0x5c, 0x24, 0x14], Some(target))?;
            let ticks = get16(m, c.esp, 0x14)?;
            low16(&mut c.ecx, ticks);
            put16(m, c.eax, 0, ticks)?;
        }
    }
    c.ecx = get(m, c.esi, 0x74)?;
    c.ebx = inc(c, c.ebx);
    c.eax = sx(c.ebx as u16);
    cmp(c, c.eax, c.ecx);
    if (c.eax as i32) < c.ecx as i32 {
        return order_transition(c, m);
    }
    c.edi = pop(c, m)?;
    order_done(c, m)
}

fn order_transition(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = get(m, c.esi, 0x78)?;
    c.ecx = at(c.eax, c.eax.wrapping_mul(4));
    c.eax = get(m, c.esp, 0x1c)?;
    push(c, m, c.eax)?;
    c.eax = get(m, c.esp, 0x24)?;
    c.edi = at(c.edx, c.ecx.wrapping_mul(4));
    m.call(c, 0x29_0d90, 0x29_0d17)
}

fn order_done(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    low16(&mut c.eax, c.ebp as u16);
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 0x10)
}

/// `0x290d90`: whether enough of the transition's triggers hold.
fn orders_complete(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x29_0ddd {
        c.ecx = get(m, c.esi, 0)?;
        c.ecx = logic(c, c.ecx & 1);
        cmp8(c, c.eax as u8, c.ecx as u8);
        if c.eax as u8 != c.ecx as u8 {
            c.eax = get(m, c.esp, 0x10)?;
            c.eax = inc(c, c.eax);
            let needed = get16(m, c.esp, 0xc)?;
            cmp16(c, c.eax as u16, needed);
            put(m, c.esp, 0x10, c.eax)?;
            if c.eax as u16 as i16 >= needed as i16 {
                return orders_counted(c, m);
            }
        }
        c.ecx = get(m, c.edi, 0xc)?;
        c.ebp = inc(c, c.ebp);
        c.eax = sx(c.ebp as u16);
        cmp(c, c.eax, c.ecx);
        if c.eax as i32 >= c.ecx as i32 {
            return orders_counted(c, m);
        }
        return orders_trigger(c, m);
    }
    c.esp = sub(c, c.esp, 8);
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    c.ebp = logic(c, 0);
    let rule = get16(m, c.edi, 2)?;
    cmp16(c, rule, 0);
    c.ebx = c.eax;
    put(m, c.esp, 0xc, 0)?;
    if rule == 0 {
        put(m, c.esp, 8, 1)?;
    } else {
        let needed = get16(m, c.edi, 0xc)?;
        low16(&mut c.eax, needed);
        put16(m, c.esp, 8, needed)?;
    }
    let count = get(m, c.edi, 0xc)?;
    cmp(c, count, 0);
    if count as i32 <= 0 {
        return orders_answer(c, m);
    }
    c.eax = logic(c, 0);
    push(c, m, c.esi)?;
    orders_trigger(c, m)
}

/// The triggers from EAX, up to the next one that names a trigger.
fn orders_trigger(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let mut links = 0..MAX_LINKS;
    loop {
        follow(&mut links, c.edi)?;
        c.ecx = get(m, c.edi, 0x10)?;
        c.esi = at(c.ecx, c.eax.wrapping_mul(8));
        c.eax = logic(c, 0);
        let trigger = get16(m, c.esi, 4)?;
        low16(&mut c.eax, trigger);
        cmp16(c, trigger, 0xffff);
        if trigger != 0xffff {
            c.edx = get(m, c.esp, 0x18)?;
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            return m.call(c, 0x29_0e20, 0x29_0ddd);
        }
        c.ecx = get(m, c.edi, 0xc)?;
        c.ebp = inc(c, c.ebp);
        c.eax = sx(c.ebp as u16);
        cmp(c, c.eax, c.ecx);
        if c.eax as i32 >= c.ecx as i32 {
            return orders_counted(c, m);
        }
    }
}

fn orders_counted(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    orders_answer(c, m)
}

fn orders_answer(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let needed = get16(m, c.esp, 8)?;
    low16(&mut c.edx, needed);
    c.eax = logic(c, 0);
    let held = get16(m, c.esp, 0xc)?;
    cmp16(c, held, needed);
    c.ebp = pop(c, m)?;
    low8(&mut c.eax, u8::from(held as i16 >= needed as i16));
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 4)
}

/// `0x290e20`: whether enough of a trigger's conditions hold, remembering it
/// when the trigger latches.
fn trigger_test(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x29_0ebb => {
            let held = c.eax as u8;
            test8(c, held);
            if held != 0 {
                trigger_count(c, m)
            } else {
                trigger_squad(c, m)
            }
        }
        0x29_0ed1 | 0x29_0ee7 => {
            let held = c.eax as u8;
            test8(c, held);
            if held != 0 {
                trigger_count(c, m)
            } else {
                trigger_step(c, m)
            }
        }
        _ => {
            c.ecx = m.u32(SCENARIO)?;
            c.edx = get(m, c.ecx, 0x24c)?;
            c.esp = sub(c, c.esp, 0xc);
            push(c, m, c.ebp)?;
            c.ebp = sx(get16(m, c.esp, 0x14)?);
            push(c, m, c.esi)?;
            c.esi = at(c.ebp, c.ebp.wrapping_mul(2));
            c.esi = shl(c, c.esi, 4);
            let flags = get8(m, at(c.esi, c.edx), 0x20)?;
            low8(&mut c.ecx, flags);
            c.esi = add(c, c.esi, c.edx);
            c.eax = logic(c, 0);
            test8(c, flags & 1);
            push(c, m, c.edi)?;
            if flags & 1 != 0 {
                c.edi = m.u32(FIRED)?;
                c.ecx = c.ebp;
                c.ecx = logic(c, c.ecx & 0x1f);
                c.edx = 1;
                c.edx = shl(c, c.edx, c.ecx);
                c.ecx = c.ebp;
                c.ecx = sar(c, c.ecx, 5);
                let fired = get(m, c.edi, c.ecx.wrapping_mul(4))?;
                logic(c, fired & c.edx);
                if fired & c.edx != 0 {
                    c.edi = pop(c, m)?;
                    c.esi = pop(c, m)?;
                    low8(&mut c.eax, 1);
                    c.ebp = pop(c, m)?;
                    c.esp = add(c, c.esp, 0xc);
                    return m.ret(c, 8);
                }
            }
            let rule = get16(m, c.esi, 0x24)?;
            cmp16(c, rule, c.eax as u16);
            put(m, c.esp, 0xc, c.eax)?;
            put8(m, c.esp, 0x1c, c.eax as u8)?;
            if rule == c.eax as u16 {
                put(m, c.esp, 0x10, 1)?;
            } else {
                let needed = get16(m, c.esi, 0x28)?;
                low16(&mut c.edx, needed);
                put16(m, c.esp, 0x10, needed)?;
            }
            let count = get(m, c.esi, 0x28)?;
            cmp(c, count, c.eax);
            put(m, c.esp, 0x14, c.eax)?;
            if count as i32 <= c.eax as i32 {
                return trigger_total(c, m);
            }
            trigger_condition(c, m)
        }
    }
}

/// Tests condition EAX for the group or the squad.
fn trigger_condition(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = get(m, c.esi, 0x2c)?;
    c.eax = imul(c, c.eax, 0x38);
    c.eax = add(c, c.eax, c.ecx);
    cmp(c, c.ebx, NONE);
    c.edi = c.eax;
    if c.ebx != NONE {
        c.eax = at(c.esp, 0x1c);
        push(c, m, c.eax)?;
        push(c, m, c.ebx)?;
        push(c, m, c.edi)?;
        return m.call(c, GROUP_CONDITION, 0x29_0ebb);
    }
    trigger_squad(c, m)
}

fn trigger_squad(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = get(m, c.esp, 0x20)?;
    cmp(c, c.ecx, NONE);
    if c.ecx != NONE {
        c.eax = at(c.esp, 0x1c);
        return m.call(c, SQUAD_CONDITION, 0x29_0ed1);
    }
    cmp(c, c.ebx, NONE);
    if c.ebx != NONE {
        return trigger_step(c, m);
    }
    c.eax = at(c.esp, 0x1c);
    c.ecx = logic(c, c.ecx | c.ebx);
    m.call(c, SQUAD_CONDITION, 0x29_0ee7)
}

fn trigger_count(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 0xc)?;
    c.eax = inc(c, c.eax);
    let needed = get16(m, c.esp, 0x10)?;
    cmp16(c, c.eax as u16, needed);
    put(m, c.esp, 0xc, c.eax)?;
    if c.eax as u16 as i16 >= needed as i16 {
        return trigger_met(c, m);
    }
    trigger_step(c, m)
}

fn trigger_step(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 0x14)?;
    c.ecx = get(m, c.esi, 0x28)?;
    c.eax = inc(c, c.eax);
    put(m, c.esp, 0x14, c.eax)?;
    c.eax = sx(c.eax as u16);
    cmp(c, c.eax, c.ecx);
    if (c.eax as i32) < c.ecx as i32 {
        return trigger_condition(c, m);
    }
    trigger_total(c, m)
}

fn trigger_total(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let held = get16(m, c.esp, 0xc)?;
    low16(&mut c.ecx, held);
    let needed = get16(m, c.esp, 0x10)?;
    cmp16(c, held, needed);
    if (held as i16) < needed as i16 {
        low8(&mut c.eax, 0);
        test8(c, 0);
        return trigger_leave(c, m);
    }
    trigger_met(c, m)
}

fn trigger_met(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let flags = get8(m, c.esi, 0x20)?;
    low8(&mut c.ecx, flags);
    low8(&mut c.eax, 1);
    test8(c, 1 & flags);
    if flags & 1 == 0 {
        return trigger_leave(c, m);
    }
    c.ecx = m.u32(FIRED)?;
    c.edx = c.ebp;
    c.edx = sar(c, c.edx, 5);
    c.edx = at(c.ecx, c.edx.wrapping_mul(4));
    c.ecx = c.ebp;
    c.ecx = logic(c, c.ecx & 0x1f);
    c.esi = 1;
    c.esi = shl(c, c.esi, c.ecx);
    c.ecx = get(m, c.edx, 0)?;
    c.edi = pop(c, m)?;
    c.ecx = logic(c, c.ecx | c.esi);
    c.esi = pop(c, m)?;
    put(m, c.edx, 0, c.ecx)?;
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0xc);
    m.ret(c, 8)
}

fn trigger_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0xc);
    m.ret(c, 8)
}

/// The condition types a group condition without a squad still tests.
fn needs_no_squad(kind: u32) -> u32 {
    u32::from(matches!(kind, 5 | 7..=10))
}

/// `0x290f60`: one condition against the squad in ECX.
fn squad_condition(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x29_0fa4 => {
            c.ebx = pop(c, m)?;
            return m.ret(c, 0);
        }
        0x29_10d7 | 0x29_113a | 0x29_1153 | 0x29_11a0 | 0x29_11b3 | 0x29_11fb | 0x29_1230 => {
            return squad_answer(c, m);
        }
        0x29_111b => {
            let al = is_zero8(c, c.eax as u8);
            low8(&mut c.eax, al);
            return squad_answer(c, m);
        }
        0x29_121d => {
            let since = get(m, c.esi, 0x36c)?;
            c.edx = sub(c, c.edx, since);
            cmp(c, c.edx, c.eax);
            if c.edx as i32 <= c.eax as i32 {
                return squad_false(c, m);
            }
            low8(&mut c.eax, 1);
            return squad_answer(c, m);
        }
        _ => {}
    }
    let squad = get16(m, c.edi, 2)?;
    low16(&mut c.edx, squad);
    push(c, m, c.ebx)?;
    c.ebx = c.eax;
    low8(&mut c.eax, 0);
    test8(c, 0);
    cmp16(c, squad, 0xffff);
    if squad == 0xffff {
        let group = get16(m, c.edi, 4)?;
        cmp16(c, group, 0xffff);
        if group != 0xffff {
            let words = [c.ebx, NONE, c.edi];
            return call(c, m, &words, GROUP_CONDITION, 0x29_0fa4);
        }
    } else {
        c.ecx = sx(squad);
    }
    cmp(c, c.ecx, NONE);
    push(c, m, c.ebp)?;
    push(c, m, c.esi)?;
    if c.ecx != NONE {
        c.esi = m.u32(SQUADS)?;
        c.ebp = get(m, c.esi, 0x44)?;
        c.edx = c.ecx;
        c.edx = logic(c, c.edx & 0xffff);
        c.edx = imul(c, c.edx, 0x98);
        c.edx = add(c, c.edx, c.ebp);
    } else {
        c.edx = logic(c, 0);
    }
    c.esi = sx(get16(m, c.edi, 0)?);
    cmp(c, c.esi, 0x12);
    if c.esi <= 0x12 {
        c.ebp = needs_no_squad(c.esi);
        if c.ebp == 0 {
            logic(c, c.edx);
            if c.edx == 0 {
                return squad_leave(c, m);
            }
            let flags = get8(m, c.edx, 2)?;
            test8(c, flags & 4);
            if flags & 4 == 0 {
                return squad_leave(c, m);
            }
        }
    }
    cmp(c, c.esi, 0x14);
    if c.esi > 0x14 {
        return squad_false(c, m);
    }
    squad_test(c, m)
}

/// The test for condition type ESI.
fn squad_test(c: &mut CpuAbi, m: &mut Guest) -> Step {
    match c.esi {
        0..=5 => {
            logic(c, c.edx);
            if c.edx == 0 {
                return squad_false(c, m);
            }
            let failed = match c.esi {
                0 | 1 => {
                    let count = get16(m, c.edx, 0xa)?;
                    low16(if c.esi == 0 { &mut c.eax } else { &mut c.ecx }, count);
                    let wanted = get16(m, c.edi, 6)?;
                    cmp16(c, count, wanted);
                    if c.esi == 0 {
                        (count as i16) < wanted as i16
                    } else {
                        count as i16 > wanted as i16
                    }
                }
                2 => {
                    load(c, m, 0, c.edx, 0x10)?;
                    comiss_at(c, m, 0x29_1027, 0, c.edi, 8)?;
                    below(c)
                }
                3 => {
                    load(c, m, 0, c.edi, 8)?;
                    comiss_at(c, m, 0x29_1045, 0, c.edx, 0x10)?;
                    below(c)
                }
                4 => {
                    let flags = get8(m, c.edx, 2)?;
                    test8(c, flags & 0x10);
                    flags & 0x10 == 0
                }
                _ => {
                    c.eax = sx(get16(m, c.edi, 6)?);
                    c.esi = get(m, c.edx, 0x2c)?;
                    c.ecx = m.u32(TIME)?;
                    c.edx = get(m, c.ecx, 8)?;
                    c.eax = add(c, c.eax, c.esi);
                    cmp(c, c.edx, c.eax);
                    c.edx as i32 <= c.eax as i32
                }
            };
            if failed {
                return squad_false(c, m);
            }
            low8(&mut c.eax, 1);
        }
        7 | 8 => {
            logic(c, c.edx);
            if c.edx == 0 {
                return squad_false(c, m);
            }
            let script = get16(m, c.edi, 0x30)?;
            low16(&mut c.eax, script);
            cmp16(c, script, 0xffff);
            if script == 0xffff {
                return squad_false(c, m);
            }
            let resume = if c.esi == 7 { 0x29_10d7 } else { 0x29_111b };
            c.eax = sx(script);
            c.edx = at(c.eax, c.eax.wrapping_mul(4));
            c.eax = m.u32(SCENARIO)?;
            c.eax = get(m, c.eax, 0x1bc)?;
            c.ecx = logic(c, c.ecx & 0xffff);
            c.eax = at(c.eax, c.edx.wrapping_mul(8));
            m.set_u32(SCRIPT_ACTOR, c.ecx)?;
            c.ecx = get(m, c.eax, 0x24)?;
            push(c, m, c.ecx)?;
            return m.call(c, RUN_SCRIPT, resume);
        }
        9 | 10 => {
            c.ecx = logic(c, 0);
            let volume = get16(m, c.edi, 0xc)?;
            low16(&mut c.ecx, volume);
            cmp16(c, volume, 0xffff);
            if volume == 0xffff {
                put8(m, c.ebx, 0, 1)?;
            } else {
                let (all, resume) = if c.esi == 9 {
                    (0, 0x29_113a)
                } else {
                    (1, 0x29_1153)
                };
                let words = [all, c.ecx];
                return call(c, m, &words, IN_VOLUME, resume);
            }
        }
        11 | 12 => {
            logic(c, c.edx);
            if c.edx != 0 {
                let level = get8(m, c.edx, 0x26)? as i8 as u16;
                low16(if c.esi == 11 { &mut c.edx } else { &mut c.eax }, level);
                let wanted = get16(m, c.edi, 6)?;
                cmp16(c, level, wanted);
                let holds = if c.esi == 11 {
                    level as i16 >= wanted as i16
                } else {
                    level as i16 <= wanted as i16
                };
                low8(&mut c.eax, u8::from(holds));
            }
        }
        13 | 14 => {
            cmp(c, c.ecx, NONE);
            if c.ecx != NONE {
                return if c.esi == 13 {
                    m.call(c, 0x20_3240, 0x29_11a0)
                } else {
                    m.call(c, 0x20_32b0, 0x29_11b3)
                };
            }
        }
        15 => {
            logic(c, c.edx);
            if c.edx != 0 {
                c.eax = logic(c, 0);
                let flags = get8(m, c.edx, 2)?;
                low8(&mut c.eax, flags);
                c.eax = shr(c, c.eax, 3);
                let byte_value = c.eax as u8 & 1;
                low8(&mut c.eax, byte_value);
                test8(c, c.eax as u8);
            }
        }
        16 | 17 => {
            logic(c, c.edx);
            if c.edx != 0 {
                let count = get16(m, c.edx, 0x16)?;
                low16(if c.esi == 16 { &mut c.ecx } else { &mut c.edx }, count);
                let wanted = get16(m, c.edi, 6)?;
                cmp16(c, count, wanted);
                let holds = if c.esi == 16 {
                    count as i16 >= wanted as i16
                } else {
                    count as i16 <= wanted as i16
                };
                low8(&mut c.eax, u8::from(holds));
            }
        }
        18 => {
            logic(c, c.edx);
            if c.edx != 0 {
                load(c, m, 3, c.edi, 8)?;
                c.ecx = logic(c, c.ecx & 0xffff);
                return m.call(c, 0x27_65e0, 0x29_11fb);
            }
        }
        19 => {
            c.esi = m.u32(GAME)?;
            let since = get(m, c.esi, 0x36c)?;
            cmp(c, since, NONE);
            if since != NONE {
                c.ecx = get(m, c.edi, 8)?;
                c.eax = m.u32(TIME)?;
                c.edx = get(m, c.eax, 8)?;
                push(c, m, c.ecx)?;
                return m.call(c, 0x14_69f0, 0x29_121d);
            }
            low8(&mut c.eax, 1);
        }
        20 => return m.call(c, 0x22_6190, 0x29_1230),
        _ => {}
    }
    squad_answer(c, m)
}

fn squad_false(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low8(&mut c.eax, 0);
    test8(c, 0);
    squad_answer(c, m)
}

/// Inverts the answer in AL when the condition asks.
fn squad_answer(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let flags = get8(m, c.edi, 0x34)?;
    test8(c, flags & 1);
    if flags & 1 != 0 {
        let al = c.eax as u8;
        test8(c, al);
        low8(&mut c.eax, u8::from(al == 0));
    }
    squad_leave(c, m)
}

fn squad_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x2912c0`: one condition against the group at arg 2.
fn group_condition(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x29_12dd => {
            c.edi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            c.esp = add(c, c.esp, 0x14);
            m.ret(c, 0xc)
        }
        0x29_13ee | 0x29_144d | 0x29_1474 | 0x29_159f | 0x29_15d7 => {
            low8(&mut c.ebx, c.eax as u8);
            group_answer(c, m)
        }
        0x29_142c => {
            c.ebx = c.eax;
            let bl = is_zero8(c, c.ebx as u8);
            low8(&mut c.ebx, bl);
            group_answer(c, m)
        }
        0x29_14c9 => {
            low8(&mut c.ebx, 1);
            c.ecx = at(c.esp, 0x10);
            m.call(c, SQUAD_NEXT, 0x29_14d9)
        }
        0x29_1505 => {
            low8(&mut c.ebx, 1);
            c.ecx = at(c.esp, 0x10);
            m.call(c, SQUAD_NEXT, 0x29_1510)
        }
        0x29_14d9 | 0x29_1510 => {
            logic(c, c.eax);
            if c.eax == 0 {
                return group_answer(c, m);
            }
            c.ecx = get(m, c.esp, 0x18)?;
            if pc == 0x29_14d9 {
                m.call(c, 0x20_3240, 0x29_14ea)
            } else {
                m.call(c, 0x20_32b0, 0x29_1521)
            }
        }
        0x29_14ea | 0x29_1521 => {
            let both = c.ebx as u8 & c.eax as u8;
            low8(&mut c.ebx, both);
            test8(c, both);
            if both == 0 {
                return group_answer(c, m);
            }
            c.ecx = at(c.esp, 0x10);
            let resume = if pc == 0x29_14ea {
                0x29_14d9
            } else {
                0x29_1510
            };
            m.call(c, SQUAD_NEXT, resume)
        }
        0x29_153c => {
            low8(&mut c.ebx, 0);
            test8(c, 0);
            m.call(c, SQUAD_NEXT, 0x29_1543)
        }
        0x29_1543 | 0x29_1563 => {
            logic(c, c.eax);
            if c.eax == 0 {
                return group_answer(c, m);
            }
            let flags = get8(m, c.eax, 2)?;
            test8(c, flags & 8);
            if flags & 8 != 0 {
                low8(&mut c.ebx, 1);
                return group_answer(c, m);
            }
            c.ecx = at(c.esp, 0x10);
            m.call(c, SQUAD_NEXT, 0x29_1563)
        }
        0x29_15c4 => {
            let since = get(m, c.esi, 0x36c)?;
            c.edx = sub(c, c.edx, since);
            cmp(c, c.edx, c.eax);
            if c.edx as i32 <= c.eax as i32 {
                return group_false(c, m);
            }
            low8(&mut c.ebx, 1);
            group_answer(c, m)
        }
        _ => group_entry(c, m),
    }
}

fn group_entry(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x14);
    push(c, m, c.ebx)?;
    push(c, m, c.edi)?;
    c.edi = get(m, c.esp, 0x20)?;
    c.ecx = logic(c, NONE);
    low8(&mut c.ebx, 0);
    test8(c, 0);
    let squad = get16(m, c.edi, 2)?;
    cmp16(c, squad, c.ecx as u16);
    if squad != c.ecx as u16 {
        c.eax = get(m, c.esp, 0x28)?;
        return m.call(c, SQUAD_CONDITION, 0x29_12dd);
    }
    let group = get16(m, c.edi, 4)?;
    low16(&mut c.eax, group);
    cmp16(c, group, c.ecx as u16);
    c.eax = sx(group);
    if group == c.ecx as u16 {
        c.eax = get(m, c.esp, 0x24)?;
    }
    c.ecx = c.eax;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.edx = c.ecx;
    c.edx = imul(c, c.edx, 0x38);
    push(c, m, c.ebp)?;
    push(c, m, c.esi)?;
    c.esi = m.u32(GROUPS)?;
    c.ebp = get(m, c.esi, 0x44)?;
    c.esi = sx(get16(m, c.edi, 0)?);
    c.edx = add(c, c.edx, c.ebp);
    cmp(c, c.esi, 0x12);
    if c.esi <= 0x12 {
        c.ebp = needs_no_squad(c.esi);
        if c.ebp == 0 {
            logic(c, c.edx);
            if c.edx == 0 {
                return group_leave(c, m);
            }
            let alive = get8(m, c.edx, 0x23)?;
            cmp8(c, alive, 0);
            if alive == 0 {
                return group_leave(c, m);
            }
        }
    }
    cmp(c, c.esi, 0x14);
    if c.esi > 0x14 {
        return group_false(c, m);
    }
    group_test(c, m)
}

/// The test for condition type ESI, leaving the answer in BL.
fn group_test(c: &mut CpuAbi, m: &mut Guest) -> Step {
    match c.esi {
        0 | 1 => {
            let count = get16(m, c.edx, 0x24)?;
            low16(if c.esi == 0 { &mut c.eax } else { &mut c.ecx }, count);
            let wanted = get16(m, c.edi, 6)?;
            cmp16(c, count, wanted);
            let holds = if c.esi == 0 {
                count as i16 >= wanted as i16
            } else {
                count as i16 <= wanted as i16
            };
            low8(&mut c.ebx, u8::from(holds));
        }
        2 | 3 => {
            if c.esi == 2 {
                load(c, m, 0, c.edx, 0x30)?;
                comiss_at(c, m, 0x29_136c, 0, c.edi, 8)?;
            } else {
                load(c, m, 0, c.edi, 8)?;
                comiss_at(c, m, 0x29_1382, 0, c.edx, 0x30)?;
            }
            if below(c) {
                return group_false(c, m);
            }
            low8(&mut c.ebx, 1);
        }
        4 => low8(&mut c.ebx, get8(m, c.edx, 0x28)?),
        5 => {
            c.eax = sx(get16(m, c.edi, 6)?);
            c.esi = get(m, c.edx, 0x18)?;
            c.ecx = m.u32(TIME)?;
            c.edx = get(m, c.ecx, 8)?;
            c.eax = add(c, c.eax, c.esi);
            cmp(c, c.edx, c.eax);
            low8(&mut c.ebx, u8::from(c.edx as i32 > c.eax as i32));
        }
        7 | 8 => {
            let script = get16(m, c.edi, 0x30)?;
            low16(&mut c.eax, script);
            cmp16(c, script, 0xffff);
            if script == 0xffff {
                return group_false(c, m);
            }
            let resume = if c.esi == 7 { 0x29_13ee } else { 0x29_142c };
            c.eax = sx(script);
            c.edx = at(c.eax, c.eax.wrapping_mul(4));
            c.eax = m.u32(SCENARIO)?;
            c.eax = get(m, c.eax, 0x1bc)?;
            c.ecx = logic(c, c.ecx | 0x4000_0000);
            c.eax = at(c.eax, c.edx.wrapping_mul(8));
            m.set_u32(SCRIPT_ACTOR, c.ecx)?;
            c.ecx = get(m, c.eax, 0x24)?;
            push(c, m, c.ecx)?;
            return m.call(c, RUN_SCRIPT, resume);
        }
        9 | 10 => {
            c.eax = logic(c, 0);
            let volume = get16(m, c.edi, 0xc)?;
            low16(&mut c.eax, volume);
            cmp16(c, volume, 0xffff);
            if volume != 0xffff {
                let (all, resume) = if c.esi == 9 {
                    (0, 0x29_144d)
                } else {
                    (1, 0x29_1474)
                };
                let words = [all, c.eax];
                return call(c, m, &words, IN_VOLUME, resume);
            }
            let out = get(m, c.esp, 0x30)?;
            if c.esi == 9 {
                c.edx = out;
            } else {
                c.eax = out;
            }
            put8(m, out, 0, 1)?;
        }
        11 | 12 | 16 | 17 => {
            logic(c, c.edx);
            if c.edx != 0 {
                let offset = if c.esi <= 12 { 0x34 } else { 0x2c };
                let count = get16(m, c.edx, offset)?;
                let register = match c.esi {
                    11 => &mut c.ecx,
                    12 => &mut c.edx,
                    16 => &mut c.eax,
                    _ => &mut c.ecx,
                };
                low16(register, count);
                let wanted = get16(m, c.edi, 6)?;
                cmp16(c, count, wanted);
                let holds = if matches!(c.esi, 11 | 16) {
                    count as i16 >= wanted as i16
                } else {
                    count as i16 <= wanted as i16
                };
                low8(&mut c.ebx, u8::from(holds));
            }
        }
        13..=15 => {
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.ecx = at(c.esp, 0x10);
                let resume = match c.esi {
                    13 => 0x29_14c9,
                    14 => 0x29_1505,
                    _ => 0x29_153c,
                };
                return m.call(c, 0x20_4db0, resume);
            }
        }
        18 => {
            logic(c, c.edx);
            if c.edx != 0 {
                load(c, m, 3, c.edi, 8)?;
                c.ecx = logic(c, c.ecx | 0x4000_0000);
                return m.call(c, 0x27_65e0, 0x29_159f);
            }
        }
        19 => {
            c.esi = m.u32(GAME)?;
            let since = get(m, c.esi, 0x36c)?;
            cmp(c, since, NONE);
            if since != NONE {
                c.eax = get(m, c.edi, 8)?;
                c.edx = m.u32(TIME)?;
                c.edx = get(m, c.edx, 8)?;
                push(c, m, c.eax)?;
                return m.call(c, 0x14_69f0, 0x29_15c4);
            }
            low8(&mut c.ebx, 1);
        }
        20 => return m.call(c, 0x22_6190, 0x29_15d7),
        _ => {}
    }
    group_answer(c, m)
}

fn group_false(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low8(&mut c.ebx, 0);
    test8(c, 0);
    group_answer(c, m)
}

fn group_answer(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let flags = get8(m, c.edi, 0x34)?;
    test8(c, flags & 1);
    if flags & 1 != 0 {
        let bl = c.ebx as u8;
        test8(c, bl);
        low8(&mut c.ebx, u8::from(bl == 0));
    }
    group_leave(c, m)
}

fn group_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.edi = pop(c, m)?;
    low8(&mut c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x14);
    m.ret(c, 0xc)
}

/// `0x291670`: whether any player, or with arg 2 every player, stands in the
/// trigger volume at arg 1.
fn players_in_volume(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x29_1714 {
        let inside = c.eax as u8;
        test8(c, inside);
        if inside != 0 {
            low8(&mut c.ebx, 1);
        }
        if player_judged(c, m)? {
            return volume_leave(c, m);
        }
    } else {
        push(c, m, c.ecx)?;
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.ebp = m.u32(UNITS)?;
        push(c, m, c.esi)?;
        low8(&mut c.ebx, 0);
        test8(c, 0);
        push(c, m, c.edi)?;
        put8(m, c.esp, 0x13, 0)?;
        c.esi = logic(c, NONE);
    }
    let mut links = 0..MAX_LINKS;
    loop {
        if pc == 0x29_1714 || links.start != 0 {
            let all = get8(m, c.esp, 0x13)?;
            low8(&mut c.ebx, all);
        }
        follow(&mut links, c.esp)?;
        c.eax = at(c.esi, 1);
        logic(c, c.eax);
        if (c.eax as i32) < 0 {
            break;
        }
        c.esi = get(m, c.ebp, 0x38)?;
        cmp(c, c.eax, c.esi);
        if c.eax as i32 >= c.esi as i32 {
            break;
        }
        c.edx = get(m, c.ebp, 0x48)?;
        if !next_set_bit(c, m)? {
            break;
        }
        cmp(c, c.eax, NONE);
        if c.eax == NONE {
            break;
        }
        c.ecx = get(m, c.ebp, 0x24)?;
        c.edx = get(m, c.ebp, 0x44)?;
        c.ecx = imul(c, c.ecx, c.eax);
        c.ecx = add(c, c.ecx, c.edx);
        c.esi = c.eax;
        if c.ecx == 0 {
            break;
        }
        c.eax = get(m, c.ecx, 0x2c)?;
        low8(&mut c.ebx, 0);
        test8(c, 0);
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            c.eax = logic(c, c.eax & 0xffff);
            c.edx = at(c.eax, c.eax.wrapping_mul(2));
            c.eax = m.u32(OBJECTS)?;
            c.ecx = get(m, c.eax, 0x44)?;
            c.edi = get(m, at(c.ecx, c.edx.wrapping_mul(4)), 8)?;
            c.eax = sx(get16(m, c.esp, 0x18)?);
            c.edi = add(c, c.edi, 0x30);
            return m.call(c, 0x11_c470, 0x29_1714);
        }
        if player_judged(c, m)? {
            break;
        }
    }
    volume_leave(c, m)
}

/// Scans the bit array at EDX from EAX below ESI, leaving EAX at a set bit.
fn next_set_bit(c: &mut CpuAbi, m: &Guest) -> Fault<bool> {
    let mut links = 0..MAX_LINKS * 32;
    loop {
        follow(&mut links, c.edx)?;
        c.ecx = c.eax;
        c.ecx = logic(c, c.ecx & 0x1f);
        c.edi = 1;
        c.edi = shl(c, c.edi, c.ecx);
        c.ecx = c.eax;
        c.ecx = sar(c, c.ecx, 5);
        let word = get(m, c.edx, c.ecx.wrapping_mul(4))?;
        logic(c, word & c.edi);
        if word & c.edi != 0 {
            return Ok(true);
        }
        c.eax = inc(c, c.eax);
        cmp(c, c.eax, c.esi);
        if c.eax as i32 >= c.esi as i32 {
            return Ok(false);
        }
    }
}

/// Folds the player's BL into the answer; true when it is settled.
fn player_judged(c: &mut CpuAbi, m: &mut Guest) -> Fault<bool> {
    let all = get8(m, c.esp, 0x1c)?;
    low8(&mut c.eax, all);
    test8(c, all);
    if all != 0 {
        let both = get8(m, c.esp, 0x13)? & c.ebx as u8;
        put8(m, c.esp, 0x13, both)?;
        test8(c, both);
        return Ok(false);
    }
    test8(c, c.ebx as u8);
    Ok(c.ebx as u8 != 0)
}

fn volume_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low8(&mut c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x291790`: the index of the scenario trigger named EBX.
fn trigger_by_name(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x29_17d7 {
        c.esp = add(c, c.esp, 0xc);
        logic(c, c.eax);
        if c.eax == 0 {
            c.edi = pop(c, m)?;
            low16(&mut c.eax, c.esi as u16);
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            return m.ret(c, 0);
        }
        c.ecx = get(m, c.edi, 0)?;
        c.esi = inc(c, c.esi);
        c.eax = sx(c.esi as u16);
        cmp(c, c.eax, c.ecx);
        if (c.eax as i32) < c.ecx as i32 {
            c.ecx = m.u32(SCENARIO)?;
            return trigger_compare(c, m);
        }
    } else {
        c.ecx = m.u32(SCENARIO)?;
        push(c, m, c.ebp)?;
        c.ebp = logic(c, NONE);
        logic(c, c.ecx);
        if c.ecx == 0 {
            low16(&mut c.eax, c.ebp as u16);
            c.ebp = pop(c, m)?;
            return m.ret(c, 0);
        }
        c.eax = get(m, c.ecx, 0x248)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.edi = at(c.ecx, 0x248);
        c.esi = logic(c, 0);
        logic(c, c.eax);
        if c.eax as i32 > 0 {
            c.eax = logic(c, 0);
            return trigger_compare(c, m);
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    low16(&mut c.eax, c.ebp as u16);
    c.ebp = pop(c, m)?;
    m.ret(c, 0)
}

fn trigger_compare(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = get(m, c.ecx, 0x24c)?;
    c.eax = at(c.eax, c.eax.wrapping_mul(2));
    c.eax = shl(c, c.eax, 4);
    push(c, m, 0x20)?;
    c.eax = add(c, c.eax, c.edx);
    push(c, m, c.ebx)?;
    push(c, m, c.eax)?;
    m.call(c, 0x32_0504, 0x29_17d7)
}

// Mission dialogue.

/// `0x291800`: scores the actor in EAX for the role in ECX, naming the line.
fn actor_can_fill_role(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x29_198a {
        return role_scored(c, m);
    }
    c.edx = get(m, c.esp, 0x10)?;
    c.xmm[0] = [0; 16];
    c.esp = sub(c, c.esp, 0x10);
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.edi = c.ecx;
    c.ecx = get(m, c.esp, 0x2c)?;
    put(m, c.ecx, 0, 0)?;
    put16(m, c.edx, 0, 0xffff)?;
    let taken = get16(m, c.esp, 0x28)?;
    low16(&mut c.edx, taken);
    c.ecx = logic(c, 0);
    test16(c, taken);
    let mut links = 0..MAX_LINKS;
    if taken as i16 > 0 {
        loop {
            follow(&mut links, c.esp)?;
            c.esi = get(m, c.esp, 0x24)?;
            c.ebx = sx(c.ecx as u16);
            let actor = get(m, c.esi, c.ebx.wrapping_mul(4))?;
            cmp(c, actor, c.eax);
            if actor == c.eax {
                return role_leave(c, m);
            }
            c.ecx = inc(c, c.ecx);
            cmp16(c, c.ecx as u16, taken);
            if c.ecx as u16 as i16 >= taken as i16 {
                break;
            }
        }
    } else {
        c.esi = get(m, c.esp, 0x24)?;
    }
    c.ecx = m.u32(ACTORS)?;
    c.ebx = get(m, c.ecx, 0x44)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = imul(c, c.eax, 0x888);
    c.eax = add(c, c.eax, c.ebx);
    put(m, c.esp, 0x18, c.eax)?;
    c.eax = get(m, c.eax, 0x18)?;
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return role_leave(c, m);
    }
    c.ebp = get(m, c.edi, 8)?;
    logic(c, c.ebp);
    put(m, c.esp, 0x10, c.ebp)?;
    if c.ebp as i32 <= 0 {
        return role_unnamed(c, m);
    }
    c.ecx = m.u32(OBJECTS)?;
    c.ecx = get(m, c.ecx, 0x44)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = at(c.eax, c.eax.wrapping_mul(2));
    c.eax = get(m, at(c.ecx, c.eax.wrapping_mul(4)), 8)?;
    c.ecx = sx(get16(m, c.eax, 0x342)?);
    c.ecx = add(c, c.ecx, c.eax);
    let voice = get(m, c.ecx, 0)?;
    cmp(c, voice, NONE);
    if voice == NONE {
        return role_leave(c, m);
    }
    c.eax = logic(c, 0);
    test16(c, c.edx as u16);
    let mut used = false;
    if c.edx as u16 as i16 > 0 {
        c.edx = get(m, c.ecx, 4)?;
        loop {
            follow(&mut links, c.esp)?;
            c.ebx = sx(c.eax as u16);
            let other = get(m, c.esi, c.ebx.wrapping_mul(4).wrapping_add(0x50))?;
            cmp(c, other, c.edx);
            if other == c.edx {
                used = true;
                break;
            }
            c.eax = inc(c, c.eax);
            let taken = get16(m, c.esp, 0x28)?;
            cmp16(c, c.eax as u16, taken);
            if c.eax as u16 as i16 >= taken as i16 {
                break;
            }
        }
    }
    if !used {
        c.edx = logic(c, 0);
        logic(c, c.ebp);
        if c.ebp as i32 > 0 {
            c.esi = get(m, c.edi, 0xc)?;
            c.ecx = get(m, c.ecx, 4)?;
            c.eax = logic(c, 0);
            loop {
                follow(&mut links, c.esp)?;
                let name = get(m, c.esi, c.eax.wrapping_mul(4))?;
                cmp(c, name, c.ecx);
                if name == c.ecx {
                    c.edx = get(m, c.esp, 0x2c)?;
                    put(m, c.edx, 0, c.ecx)?;
                    return role_unnamed(c, m);
                }
                c.edx = inc(c, c.edx);
                c.eax = sx(c.edx as u16);
                cmp(c, c.eax, c.ebp);
                if c.eax as i32 >= c.ebp as i32 {
                    break;
                }
            }
        }
    }
    role_variants(c, m, links)
}

/// Looks for one of the role's lines in the actor's dialogue tag.
fn role_variants(c: &mut CpuAbi, m: &mut Guest, mut links: Range<u32>) -> Step {
    c.eax = get(m, c.esp, 0x18)?;
    c.ecx = get(m, c.eax, 0x54)?;
    c.edx = m.u32(TAGS)?;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    c.eax = get(m, at(c.ecx, c.edx), 8)?;
    c.ebx = get(m, c.eax, 0x2c)?;
    c.edx = logic(c, 0);
    cmp(c, c.ebx, c.edx);
    put(m, c.esp, 0x1c, c.eax)?;
    if c.ebx as i32 <= 0 {
        return role_leave(c, m);
    }
    cmp(c, c.ebp, c.edx);
    put(m, c.esp, 0x14, c.edx)?;
    if c.ebp as i32 <= 0 {
        return role_leave(c, m);
    }
    c.edi = get(m, c.edi, 0xc)?;
    loop {
        c.eax = logic(c, 0);
        let taken = get16(m, c.esp, 0x28)?;
        cmp16(c, taken, 0);
        let mut used = false;
        if taken as i16 > 0 {
            c.ecx = get(m, c.edi, c.edx.wrapping_mul(4))?;
            loop {
                follow(&mut links, c.esp)?;
                c.ebp = get(m, c.esp, 0x24)?;
                c.esi = sx(c.eax as u16);
                let other = get(m, c.ebp, c.esi.wrapping_mul(4).wrapping_add(0x50))?;
                cmp(c, other, c.ecx);
                if other == c.ecx {
                    used = true;
                    break;
                }
                c.eax = inc(c, c.eax);
                let taken = get16(m, c.esp, 0x28)?;
                cmp16(c, c.eax as u16, taken);
                if c.eax as u16 as i16 >= taken as i16 {
                    c.ebp = get(m, c.esp, 0x10)?;
                    break;
                }
            }
        }
        if !used {
            c.esi = logic(c, 0);
            logic(c, c.ebx);
            if c.ebx as i32 > 0 {
                c.ecx = get(m, c.esp, 0x1c)?;
                c.ecx = get(m, c.ecx, 0x30)?;
                c.edx = get(m, c.edi, c.edx.wrapping_mul(4))?;
                c.eax = logic(c, 0);
                loop {
                    follow(&mut links, c.esp)?;
                    c.eax = at(c.eax, c.eax.wrapping_mul(2));
                    let name = get(m, at(c.ecx, c.eax.wrapping_mul(4)), 8)?;
                    cmp(c, name, c.edx);
                    c.eax = at(c.ecx, c.eax.wrapping_mul(4));
                    if name == c.edx {
                        c.ecx = get(m, c.eax, 8)?;
                        c.edx = get(m, c.esp, 0x2c)?;
                        put(m, c.edx, 0, c.ecx)?;
                        let line = get16(m, c.eax, 4)?;
                        low16(&mut c.eax, line);
                        c.ecx = get(m, c.esp, 0x30)?;
                        put16(m, c.ecx, 0, line)?;
                        low8(&mut c.ebx, 0);
                        test8(c, 0);
                        return role_found(c, m);
                    }
                    c.esi = inc(c, c.esi);
                    c.eax = sx(c.esi as u16);
                    cmp(c, c.eax, c.ebx);
                    if c.eax as i32 >= c.ebx as i32 {
                        break;
                    }
                }
            }
        } else {
            c.ebp = get(m, c.esp, 0x10)?;
        }
        follow(&mut links, c.esp)?;
        c.eax = get(m, c.esp, 0x14)?;
        c.eax = inc(c, c.eax);
        c.edx = sx(c.eax as u16);
        cmp(c, c.edx, c.ebp);
        put(m, c.esp, 0x14, c.eax)?;
        if c.edx as i32 >= c.ebp as i32 {
            return role_leave(c, m);
        }
    }
}

/// The role names no line of its own.
fn role_unnamed(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low8(&mut c.ebx, 1);
    role_found(c, m)
}

fn role_found(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = get(m, c.esp, 0x18)?;
    c.eax = get(m, c.edx, 0x18)?;
    m.call(c, 0x20_e190, 0x29_198a)
}

/// Adds one to the score of a role that names no line.
fn role_scored(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let unnamed = c.ebx as u8;
    test8(c, unnamed);
    if unnamed != 0 {
        sse_at(c, m, 0x29_198e, SseOp::AddSs, 0, ONE, 0)?;
    }
    role_leave(c, m)
}

fn role_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x10);
    m.ret(c, 0x10)
}

/// `0x2919e0`: collects candidates for each role of the scene, recursing for
/// the next role when the roles must differ.
fn fill_roles(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x29_1a53 => m.call(c, ACTOR_NEXT, 0x29_1a58),
        0x29_1a58 => {
            logic(c, c.eax);
            if c.eax == 0 {
                return roles_leave(c, m);
            }
            roles_candidate(c, m)
        }
        0x29_1a8a => roles_scored(c, m),
        0x29_1b15 => {
            c.ebp = sx(get16(m, c.ebx, 0)?);
            c.ebp = imul(c, c.ebp, 0x8c);
            c.ebp = add(c, c.ebp, c.edi);
            roles_advance(c, m)
        }
        0x29_1b29 => {
            logic(c, c.eax);
            if c.eax != 0 {
                roles_candidate(c, m)
            } else {
                roles_leave(c, m)
            }
        }
        _ => {
            c.esp = sub(c, c.esp, 0x3c);
            c.ecx = sx(get16(m, c.esp, 0x50)?);
            c.edx = get(m, c.esp, 0x40)?;
            push(c, m, c.ebx)?;
            c.ebx = get(m, c.esp, 0x4c)?;
            push(c, m, c.ebp)?;
            c.ebp = sx(get16(m, c.ebx, 0)?);
            c.ebp = imul(c, c.ebp, 0x8c);
            push(c, m, c.esi)?;
            c.esi = get(m, c.edx, 0x14)?;
            c.edx = sx(get16(m, c.esp, 0x60)?);
            c.eax = c.ecx;
            c.eax = shl(c, c.eax, 4);
            c.eax = add(c, c.eax, c.esi);
            push(c, m, c.edi)?;
            c.edi = get(m, c.esp, 0x54)?;
            c.ebp = add(c, c.ebp, c.edi);
            put(m, c.esp, 0x14, c.eax)?;
            c.eax = sx(get16(m, c.eax, 4)?);
            c.ecx = inc(c, c.ecx);
            cmp(c, c.ecx, c.edx);
            put8(m, c.esp, 0x58, u8::from(c.ecx as i32 >= c.edx as i32))?;
            c.eax = sub(c, c.eax, 0);
            let argument = if c.eax == 0 {
                0x68
            } else {
                c.eax = dec(c, c.eax);
                if c.eax == 0 {
                    0x6c
                } else {
                    c.eax = dec(c, c.eax);
                    if c.eax != 0 {
                        return roles_leave(c, m);
                    }
                    0x70
                }
            };
            c.ecx = get(m, c.esp, argument)?;
            cmp(c, c.ecx, NONE);
            if c.ecx == NONE {
                return roles_leave(c, m);
            }
            c.esi = at(c.esp, 0x1c);
            m.call(c, 0x27_2d90, 0x29_1a53)
        }
    }
}

fn roles_candidate(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = get(m, c.esp, 0x5c)?;
    let count = get16(m, c.ebx, 0)?;
    cmp16(c, count, c.esi as u16);
    if count as i16 >= c.esi as u16 as i16 {
        return roles_leave(c, m);
    }
    c.edx = get(m, c.esp, 0x60)?;
    c.eax = at(c.esp, 0x10);
    push(c, m, c.eax)?;
    c.eax = get(m, c.esp, 0x28)?;
    c.ecx = at(c.esp, 0x1c);
    push(c, m, c.ecx)?;
    c.ecx = get(m, c.esp, 0x1c)?;
    push(c, m, c.edx)?;
    push(c, m, c.ebp)?;
    m.call(c, 0x29_1800, 0x29_1a8a)
}

/// Keeps a candidate that scored.
fn roles_scored(c: &mut CpuAbi, m: &mut Guest) -> Step {
    comiss_at(c, m, 0x29_1a8a, 0, ZERO, 0)?;
    if below_or_equal(c) {
        return roles_advance(c, m);
    }
    c.edx = get(m, c.esp, 0x24)?;
    c.ecx = get(m, c.esp, 0x60)?;
    c.eax = sx(c.ecx as u16);
    put(m, c.ebp, c.eax.wrapping_mul(4), c.edx)?;
    c.edx = get(m, c.esp, 0x18)?;
    put(m, c.ebp, c.eax.wrapping_mul(4).wrapping_add(0x50), c.edx)?;
    let line = get16(m, c.esp, 0x10)?;
    low16(&mut c.edx, line);
    store(c, m, c.ebp, c.eax.wrapping_mul(4).wrapping_add(0x28), 0)?;
    put16(m, c.ebp, c.eax.wrapping_mul(2).wrapping_add(0x78), line)?;
    let last = get8(m, c.esp, 0x58)?;
    low8(&mut c.eax, last);
    test8(c, last);
    if last != 0 {
        inc_word(c, m, c.ebx)?;
        let count = get16(m, c.ebx, 0)?;
        low16(&mut c.eax, count);
        cmp16(c, count, c.esi as u16);
        if count as i16 >= c.esi as u16 as i16 {
            return roles_leave(c, m);
        }
        c.eax = sx(count);
        c.eax = imul(c, c.eax, 0x8c);
        c.ebp = at(c.eax, c.edi);
        c.esi = at(c.ebp, 0x8cu32.wrapping_neg());
        c.ecx = 0x23;
        c.edi = c.ebp;
        let step = stride(c);
        while c.ecx != 0 {
            let word = m.u32(c.esi)?;
            m.set_u32(c.edi, word)?;
            c.esi = at(c.esi, step);
            c.edi = at(c.edi, step);
            c.ecx -= 1;
        }
        c.edi = get(m, c.esp, 0x54)?;
        return roles_advance(c, m);
    }
    c.edx = get(m, c.esp, 0x70)?;
    c.eax = get(m, c.esp, 0x6c)?;
    push(c, m, c.edx)?;
    c.edx = get(m, c.esp, 0x6c)?;
    push(c, m, c.eax)?;
    c.eax = get(m, c.esp, 0x6c)?;
    push(c, m, c.edx)?;
    push(c, m, c.eax)?;
    c.ecx = inc(c, c.ecx);
    push(c, m, c.ecx)?;
    c.ecx = get(m, c.esp, 0x64)?;
    let words = [c.esi, c.ebx, c.edi, c.ecx];
    call(c, m, &words, 0x29_19e0, 0x29_1b15)
}

fn roles_advance(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = at(c.esp, 0x1c);
    m.call(c, ACTOR_NEXT, 0x29_1b29)
}

fn roles_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x3c);
    m.ret(c, 0x24)
}

// Flocks.

/// `0x293070`: a new flock of the definition at arg 1.
fn flock_new(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x29_307c {
        c.edx = m.u32(FLOCKS)?;
        push(c, m, c.esi)?;
        return m.call(c, 0x16_b840, 0x29_307c);
    }
    c.esi = logic(c, NONE);
    cmp(c, c.eax, c.esi);
    if c.eax != c.esi {
        c.edx = get(m, c.edx, 0x44)?;
        c.ecx = c.eax;
        c.ecx = logic(c, c.ecx & 0xffff);
        c.ecx = at(c.ecx, c.ecx.wrapping_mul(4));
        c.ecx = at(c.edx, c.ecx.wrapping_mul(8));
        c.edx = logic(c, 0);
        put(m, c.ecx, 4, c.esi)?;
        put16(m, c.ecx, 0xa, c.esi as u16)?;
        let definition = get16(m, c.esp, 8)?;
        low16(&mut c.esi, definition);
        put16(m, c.ecx, 8, 0)?;
        put16(m, c.ecx, 2, definition)?;
        put16(m, c.ecx, 0x24, 0)?;
        put8(m, c.ecx, 0xc, 0)?;
        put8(m, c.ecx, 0xe, 1)?;
    }
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x2930c0`: places the scenario flock at EAX; `al`.
fn flock_place(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x29_30f5 {
        c.ecx = m.u32(SCENARIO)?;
        push(c, m, c.ebx)?;
        c.ebx = logic(c, 0);
        cmp(c, c.eax, c.ebx);
        if c.eax as i32 >= 0 {
            let count = get(m, c.ecx, 0x350)?;
            cmp(c, c.eax, count);
            if (c.eax as i32) < count as i32 {
                c.edx = get(m, c.ecx, 0x354)?;
                push(c, m, c.esi)?;
                c.esi = c.eax;
                c.esi = imul(c, c.esi, 0x84);
                c.ecx = get(m, at(c.esi, c.edx), 0x2c)?;
                c.esi = add(c, c.esi, c.edx);
                cmp(c, c.ecx, NONE);
                if c.ecx == NONE {
                    return flock_unplaced(c, m);
                }
                push(c, m, c.eax)?;
                return m.call(c, 0x29_3070, 0x29_30f5);
            }
        }
        low8(&mut c.eax, c.ebx as u8);
        c.ebx = pop(c, m)?;
        return m.ret(c, 0);
    }
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return flock_unplaced(c, m);
    }
    let flags = get8(m, c.esi, 6)?;
    test8(c, flags & 2);
    if flags & 2 != 0 {
        c.ecx = m.u32(FLOCKS)?;
        c.edx = get(m, c.ecx, 0x44)?;
        c.eax = logic(c, c.eax & 0xffff);
        c.eax = at(c.eax, c.eax.wrapping_mul(4));
        put8(m, at(c.edx, c.eax.wrapping_mul(8)), 0xe, c.ebx as u8)?;
    }
    c.esi = pop(c, m)?;
    low8(&mut c.eax, 1);
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

fn flock_unplaced(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    low8(&mut c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x2936b0`: links the creature in EDI at the head of the flock in EBX.
fn flock_add_creature(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(FLOCKS)?;
    c.edx = get(m, c.edx, 0x44)?;
    c.ecx = c.ebx;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx = at(c.ecx, c.ecx.wrapping_mul(4));
    c.edx = at(c.edx, c.ecx.wrapping_mul(8));
    push(c, m, c.esi)?;
    c.esi = m.u32(OBJECTS)?;
    c.esi = get(m, c.esi, 0x44)?;
    c.ecx = c.edi;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx = at(c.ecx, c.ecx.wrapping_mul(2));
    c.ecx = get(m, at(c.esi, c.ecx.wrapping_mul(4)), 8)?;
    c.esi = get(m, c.ecx, 0x134)?;
    low8(&mut c.eax, 0);
    test8(c, 0);
    cmp(c, c.esi, 1);
    if c.esi == 1 {
        c.esi = sx(get16(m, c.ecx, 0x13a)?);
        c.esi = add(c, c.esi, c.ecx);
        if c.esi != 0 {
            c.eax = get(m, c.edx, 4)?;
            put(m, c.esi, 8, c.eax)?;
            put(m, c.esi, 0, c.ebx)?;
            inc_word(c, m, at(c.edx, 8))?;
            put(m, c.edx, 4, c.edi)?;
            low8(&mut c.eax, 1);
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x293710`: unlinks the creature at arg 1 from the flock in ECX; `al`.
fn flock_remove_creature(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(FLOCKS)?;
    c.edx = get(m, c.edx, 0x44)?;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx = at(c.ecx, c.ecx.wrapping_mul(4));
    push(c, m, c.ebx)?;
    c.ebx = at(c.edx, c.ecx.wrapping_mul(8));
    c.ecx = get(m, c.ebx, 4)?;
    c.edx = at(c.ebx, 4);
    low8(&mut c.eax, 0);
    test8(c, 0);
    cmp(c, c.ecx, NONE);
    if c.ecx == NONE {
        c.ebx = pop(c, m)?;
        return m.ret(c, 4);
    }
    c.eax = m.u32(OBJECTS)?;
    push(c, m, c.ebp)?;
    c.ebp = get(m, c.eax, 0x44)?;
    push(c, m, c.esi)?;
    c.eax = 1;
    push(c, m, c.edi)?;
    let mut links = 0..MAX_LINKS;
    loop {
        follow(&mut links, c.edx)?;
        c.edi = get(m, c.edx, 0)?;
        c.ecx = c.edi;
        c.ecx = logic(c, c.ecx & 0xffff);
        c.ecx = at(c.ecx, c.ecx.wrapping_mul(2));
        c.ecx = get(m, at(c.ebp, c.ecx.wrapping_mul(4)), 8)?;
        let kind = get(m, c.ecx, 0x134)?;
        cmp(c, kind, c.eax);
        if kind == c.eax {
            c.esi = sx(get16(m, c.ecx, 0x13a)?);
            c.esi = add(c, c.esi, c.ecx);
        } else {
            c.esi = logic(c, 0);
        }
        let wanted = get(m, c.esp, 0x14)?;
        cmp(c, c.edi, wanted);
        if c.edi == wanted {
            break;
        }
        c.ecx = get(m, c.esi, 8)?;
        cmp(c, c.ecx, NONE);
        c.edx = at(c.esi, 8);
        if c.ecx == NONE {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            low8(&mut c.eax, 0);
            test8(c, 0);
            c.ebx = pop(c, m)?;
            return m.ret(c, 4);
        }
    }
    c.ecx = get(m, c.esi, 8)?;
    put(m, c.edx, 0, c.ecx)?;
    c.edi = pop(c, m)?;
    put(m, c.esi, 0, NONE)?;
    dec_word(c, m, at(c.ebx, 8))?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x2937a0`: deletes the flock in EBX and its creatures.
fn flock_delete(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x29_3817 {
        c.ecx = m.u32(FLOCKS)?;
        c.edx = get(m, c.ecx, 0x44)?;
        c.eax = c.ebx;
        c.eax = logic(c, c.eax & 0xffff);
        push(c, m, c.esi)?;
        c.eax = at(c.eax, c.eax.wrapping_mul(4));
        c.esi = get(m, at(c.edx, c.eax.wrapping_mul(8)), 4)?;
        push(c, m, c.edi)?;
    }
    cmp(c, c.esi, NONE);
    c.edi = c.esi;
    if c.esi == NONE {
        c.edx = m.u32(FLOCKS)?;
        c.edi = pop(c, m)?;
        c.eax = c.ebx;
        c.esi = pop(c, m)?;
        return Ok(TransferAbi::jump(DELETE_DATUM));
    }
    c.ecx = m.u32(OBJECTS)?;
    c.edx = get(m, c.ecx, 0x44)?;
    c.esi = logic(c, c.esi & 0xffff);
    c.eax = at(c.esi, c.esi.wrapping_mul(2));
    c.eax = get(m, at(c.edx, c.eax.wrapping_mul(4)), 8)?;
    c.edx = get(m, c.eax, 0x134)?;
    cmp(c, c.edx, 1);
    let mut next = false;
    if c.edx == 1 {
        c.ecx = sx(get16(m, c.eax, 0x13a)?);
        c.ecx = add(c, c.ecx, c.eax);
        if c.ecx != 0 {
            c.esi = get(m, c.ecx, 8)?;
            next = true;
        }
    }
    if !next {
        c.esi = logic(c, NONE);
    }
    cmp(c, c.edx, 1);
    if c.edx == 1 {
        c.ecx = sx(get16(m, c.eax, 0x13a)?);
        c.ecx = add(c, c.ecx, c.eax);
        if c.ecx != 0 {
            put(m, c.ecx, 0, NONE)?;
        }
    }
    push(c, m, c.edi)?;
    m.call(c, 0x0b_8540, 0x29_3817)
}

/// `0x2955b0`: the flock member at the iterator in EDX, stepping it.
fn boid_iterator_next(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = get(m, c.edx, 0)?;
    c.eax = logic(c, 0);
    cmp(c, c.ecx, NONE);
    put(m, c.edx, 4, c.ecx)?;
    if c.ecx != NONE {
        c.ecx = logic(c, c.ecx & 0xffff);
        c.eax = at(c.ecx, c.ecx.wrapping_mul(2));
        c.ecx = m.u32(OBJECTS)?;
        c.ecx = get(m, c.ecx, 0x44)?;
        c.eax = get(m, at(c.ecx, c.eax.wrapping_mul(4)), 8)?;
        let kind = get(m, c.eax, 0x134)?;
        cmp(c, kind, 1);
        if kind == 1 {
            c.ecx = sx(get16(m, c.eax, 0x13a)?);
            c.ecx = add(c, c.ecx, c.eax);
            if c.ecx != 0 {
                c.ecx = get(m, c.ecx, 8)?;
                put(m, c.edx, 0, c.ecx)?;
                return m.ret(c, 0);
            }
        }
        put(m, c.edx, 0, NONE)?;
    }
    m.ret(c, 0)
}

/// `0x295860`: the index of the scenario flock named EBX.
fn definition_by_name(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(SCENARIO)?;
    push(c, m, c.esi)?;
    c.esi = get(m, c.ecx, 0x350)?;
    c.eax = logic(c, NONE);
    c.edx = logic(c, 0);
    logic(c, c.esi);
    if c.esi as i32 > 0 {
        push(c, m, c.edi)?;
        c.edi = get(m, c.ecx, 0x354)?;
        c.ecx = logic(c, 0);
        let mut links = 0..MAX_LINKS;
        loop {
            follow(&mut links, c.edi)?;
            c.ecx = imul(c, c.ecx, 0x84);
            let name = get(m, at(c.ecx, c.edi), 0x80)?;
            cmp(c, name, c.ebx);
            if name == c.ebx {
                low16(&mut c.eax, c.edx as u16);
                break;
            }
            c.edx = inc(c, c.edx);
            c.ecx = sx(c.edx as u16);
            cmp(c, c.ecx, c.esi);
            if c.ecx as i32 >= c.esi as i32 {
                break;
            }
        }
        c.edi = pop(c, m)?;
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x2958a0`: the handle of the flock whose definition is named arg 1.
fn flock_by_name(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x18);
    c.eax = m.u32(GAME)?;
    let active = get8(m, c.eax, 1)?;
    low8(&mut c.eax, active);
    test8(c, active);
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    put8(m, c.esp, 0x13, active)?;
    if active != 0 {
        c.edi = m.u32(FLOCKS)?;
        c.edx = logic(c, NONE);
    } else {
        c.edx = get(m, c.esp, 0x20)?;
        c.edi = get(m, c.esp, 0x18)?;
    }
    let mut links = 0..MAX_LINKS;
    loop {
        follow(&mut links, c.edi)?;
        c.ebp = logic(c, 0);
        test8(c, c.eax as u8);
        if c.eax as u8 == 0 {
            break;
        }
        c.edx = inc(c, c.edx);
        let mut found = false;
        if c.edx as i32 >= 0 {
            c.ebx = get(m, c.edi, 0x38)?;
            cmp(c, c.edx, c.ebx);
            if (c.edx as i32) < c.ebx as i32 {
                c.esi = get(m, c.edi, 0x48)?;
                found = next_flock_bit(c, m)?;
            }
        }
        if found {
            cmp(c, c.edx, NONE);
            found = c.edx != NONE;
        }
        if found {
            c.ecx = get(m, c.edi, 0x24)?;
            c.ebp = get(m, c.edi, 0x44)?;
            c.ecx = imul(c, c.ecx, c.edx);
            c.esi = sx(get16(m, at(c.ecx, c.ebp), 0)?);
            c.ecx = add(c, c.ecx, c.ebp);
            c.esi = shl(c, c.esi, 0x10);
            c.esi = logic(c, c.esi | c.edx);
            c.ebp = c.ecx;
        } else {
            c.edx = get(m, c.edi, 0x20)?;
            c.esi = logic(c, NONE);
        }
        logic(c, c.ebp);
        if c.ebp == 0 {
            break;
        }
        c.eax = sx(get16(m, c.ebp, 2)?);
        c.ecx = m.u32(SCENARIO)?;
        c.eax = imul(c, c.eax, 0x84);
        c.ecx = get(m, c.ecx, 0x354)?;
        c.eax = get(m, at(c.eax, c.ecx), 0x80)?;
        let name = get(m, c.esp, 0x2c)?;
        cmp(c, c.eax, name);
        if c.eax == name {
            c.edi = pop(c, m)?;
            c.eax = c.esi;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
            c.esp = add(c, c.esp, 0x18);
            return m.ret(c, 4);
        }
        let active = get8(m, c.esp, 0x13)?;
        low8(&mut c.eax, active);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.eax = logic(c, NONE);
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x18);
    m.ret(c, 4)
}

/// Scans the bit array at ESI from EDX below EBX.
fn next_flock_bit(c: &mut CpuAbi, m: &Guest) -> Fault<bool> {
    let mut links = 0..MAX_LINKS * 32;
    loop {
        follow(&mut links, c.esi)?;
        c.ecx = c.edx;
        c.ecx = logic(c, c.ecx & 0x1f);
        c.eax = 1;
        c.eax = shl(c, c.eax, c.ecx);
        c.ecx = c.edx;
        c.ecx = sar(c, c.ecx, 5);
        let word = get(m, c.esi, c.ecx.wrapping_mul(4))?;
        logic(c, word & c.eax);
        if word & c.eax != 0 {
            return Ok(true);
        }
        c.edx = inc(c, c.edx);
        cmp(c, c.edx, c.ebx);
        if c.edx as i32 >= c.ebx as i32 {
            return Ok(false);
        }
    }
}

/// `0x295320`: scares every live flock within reach of the blast at arg 1.
fn weapon_detonation(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x29_5422 {
        let inside = c.eax as u8;
        test8(c, inside);
        if inside != 0 {
            c.edx = m.u32(TIME)?;
            c.eax = sx(get16(m, c.edx, 2)?);
            sse(c, 0x29_5434, SseOp::Cvtsi2ss, 0, c.eax)?;
            sse_at(c, m, 0x29_5438, SseOp::MulSs, 0, HALF, 0)?;
            store(c, m, c.esp, 0x10, 0)?;
            let source = at(c.esp, 0x10);
            x87(c, m, 0x29_5446, &[0xd9, 0x44, 0x24, 0x10], Some(source))?;
            let target = at(c.esp, 0x14);
            x87(c, m, 0x29_544a, &[0xdb, 0x5c, 0x24, 0x14], Some(target))?;
            let ticks = get16(m, c.esp, 0x14)?;
            low16(&mut c.ecx, ticks);
            load(c, m, 0, 0x45_dc0c, 0)?;
            put16(m, c.edi, 0x24, ticks)?;
            c.eax = get(m, c.ebp, 0)?;
            c.edx = at(c.edi, 0x14);
            put(m, c.edx, 0, c.eax)?;
            c.ecx = get(m, c.ebp, 4)?;
            put(m, c.edx, 4, c.ecx)?;
            c.eax = get(m, c.ebp, 8)?;
            put(m, c.edx, 8, c.eax)?;
            store(c, m, c.edi, 0x20, 0)?;
        }
    } else {
        c.eax = m.u32(GAME)?;
        let active = get8(m, c.eax, 1)?;
        low8(&mut c.ecx, active);
        c.esp = sub(c, c.esp, 0x1c);
        test8(c, active);
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        if active != 0 {
            c.ebx = m.u32(FLOCKS)?;
            c.esi = logic(c, NONE);
        } else {
            c.esi = get(m, c.esp, 0x24)?;
            c.ebx = get(m, c.esp, 0x1c)?;
        }
    }
    let mut links = 0..MAX_LINKS;
    loop {
        follow(&mut links, c.ebx)?;
        c.ecx = m.u32(GAME)?;
        let active = get8(m, c.ecx, 1)?;
        low8(&mut c.eax, active);
        c.edi = logic(c, 0);
        test8(c, active);
        if active == 0 {
            break;
        }
        c.edx = at(c.esi, 1);
        logic(c, c.edx);
        let mut found = false;
        if c.edx as i32 >= 0 {
            c.esi = get(m, c.ebx, 0x38)?;
            cmp(c, c.edx, c.esi);
            if (c.edx as i32) < c.esi as i32 {
                c.eax = get(m, c.ebx, 0x48)?;
                found = next_scared_bit(c, m)?;
            }
        }
        if found {
            cmp(c, c.edx, NONE);
            found = c.edx != NONE;
        }
        if found {
            c.ecx = get(m, c.ebx, 0x24)?;
            c.eax = get(m, c.ebx, 0x44)?;
            c.ecx = imul(c, c.ecx, c.edx);
            c.ecx = add(c, c.ecx, c.eax);
            c.eax = sx(get16(m, c.ecx, 0)?);
            c.eax = shl(c, c.eax, 0x10);
            c.esi = c.edx;
            c.eax = logic(c, c.eax | c.edx);
            c.edi = c.ecx;
        } else {
            c.esi = get(m, c.ebx, 0x20)?;
            c.eax = logic(c, NONE);
        }
        logic(c, c.edi);
        if c.edi == 0 {
            break;
        }
        let live = get8(m, c.edi, 0xc)?;
        low8(&mut c.ecx, live);
        test8(c, live);
        if live == 0 {
            continue;
        }
        let definition = get16(m, c.edi, 2)?;
        low16(&mut c.ecx, definition);
        test16(c, definition);
        if (definition as i16) < 0 {
            continue;
        }
        c.edx = m.u32(SCENARIO)?;
        c.ebp = get(m, c.edx, 0x350)?;
        c.ecx = sx(definition);
        cmp(c, c.ecx, c.ebp);
        if c.ecx as i32 >= c.ebp as i32 {
            continue;
        }
        c.ebp = get(m, c.edx, 0x354)?;
        c.ecx = imul(c, c.ecx, 0x84);
        load(c, m, 1, at(c.ecx, c.ebp), 0x6c)?;
        load(c, m, 0, HALF, 0)?;
        c.ecx = add(c, c.ecx, c.ebp);
        comiss_at(c, m, 0x29_53fe, 1, ZERO, 0)?;
        if !below_or_equal(c) {
            c.xmm[0] = c.xmm[1];
        }
        sse_at(c, m, 0x29_540a, SseOp::AddSs, 0, ONE, 0)?;
        c.ebp = get(m, c.esp, 0x30)?;
        push(c, m, c.ecx)?;
        store(c, m, c.esp, 0, 0)?;
        push(c, m, c.ebp)?;
        return m.call(c, VOLUME_TEST, 0x29_5422);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x1c);
    m.ret(c, 4)
}

/// Scans the bit array at EAX from EDX below ESI.
fn next_scared_bit(c: &mut CpuAbi, m: &Guest) -> Fault<bool> {
    let mut links = 0..MAX_LINKS * 32;
    loop {
        follow(&mut links, c.eax)?;
        c.ecx = c.edx;
        c.ecx = logic(c, c.ecx & 0x1f);
        c.ebp = 1;
        c.ebp = shl(c, c.ebp, c.ecx);
        c.ecx = c.edx;
        c.ecx = sar(c, c.ecx, 5);
        let word = get(m, c.eax, c.ecx.wrapping_mul(4))?;
        logic(c, word & c.ebp);
        if word & c.ebp != 0 {
            return Ok(true);
        }
        c.edx = inc(c, c.edx);
        cmp(c, c.edx, c.esi);
        if c.edx as i32 >= c.esi as i32 {
            return Ok(false);
        }
    }
}

/// `0x295490`: whether the sphere at arg 1 with radius arg 2 reaches the
/// volume of the flock in EAX.
fn volume_test_point(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x29_54f5 {
        c.esp = sub(c, c.esp, 0x34);
        c.ecx = m.u32(FLOCKS)?;
        c.edx = get(m, c.ecx, 0x44)?;
        push(c, m, c.ebx)?;
        c.eax = logic(c, c.eax & 0xffff);
        push(c, m, c.ebp)?;
        c.ebp = get(m, c.esp, 0x40)?;
        push(c, m, c.esi)?;
        c.eax = at(c.eax, c.eax.wrapping_mul(4));
        c.esi = sx(get16(m, at(c.edx, c.eax.wrapping_mul(8)), 2)?);
        c.esi = imul(c, c.esi, 0x84);
        push(c, m, c.edi)?;
        c.edi = m.u32(SCENARIO)?;
        c.ebx = get(m, c.edi, 0x354)?;
        let volume = get16(m, at(c.esi, c.ebx), 4)?;
        low16(&mut c.ecx, volume);
        c.esi = add(c, c.esi, c.ebx);
        low8(&mut c.eax, 0);
        test8(c, 0);
        test16(c, volume);
        put8(m, c.esp, 0x48, 0)?;
        if (volume as i16) < 0 {
            return volume_test_leave(c, m);
        }
        c.edx = get(m, c.edi, 0x108)?;
        c.ecx = sx(volume);
        cmp(c, c.ecx, c.edx);
        if c.ecx as i32 >= c.edx as i32 {
            return volume_test_leave(c, m);
        }
        c.ebx = at(c.esp, 0x10);
        c.eax = c.ecx;
        return m.call(c, 0x11_c380, 0x29_54f5);
    }
    let found = c.eax as u8;
    test8(c, found);
    if found == 0 {
        let default = get8(m, c.esp, 0x48)?;
        low8(&mut c.eax, default);
        return volume_test_leave(c, m);
    }
    c.eax = sx(get16(m, c.esi, 4)?);
    c.ecx = get(m, c.edi, 0x10c)?;
    c.eax = imul(c, c.eax, 0x44);
    load(c, m, 1, c.ebp, 0)?;
    load(c, m, 2, c.ebp, 4)?;
    load(c, m, 3, c.ebp, 8)?;
    c.xmm[4] = [0; 16];
    load(c, m, 5, c.esp, 0x4c)?;
    sse_at(c, m, 0x29_5522, SseOp::SubSs, 1, c.esp, 0x38)?;
    sse_at(c, m, 0x29_5528, SseOp::SubSs, 2, c.esp, 0x3c)?;
    sse_at(c, m, 0x29_552e, SseOp::SubSs, 3, c.esp, 0x40)?;
    c.edi = at(at(c.eax, c.ecx), 0x30);
    low8(&mut c.eax, 1);
    c.esi = logic(c, 0);
    sse_reg(c, 0x29_553c, SseOp::SubSs, 4, 5)?;
    loop {
        c.edx = sx(c.esi as u16);
        c.ecx = at(c.edx, c.edx.wrapping_mul(2));
        let row = at(c.esp, c.ecx.wrapping_mul(4));
        load(c, m, 0, row, 0x1c)?;
        load(c, m, 6, row, 0x18)?;
        c.ecx = at(row, 0x14);
        sse_reg(c, 0x29_5556, SseOp::MulSs, 6, 2)?;
        sse_reg(c, 0x29_555a, SseOp::MulSs, 0, 3)?;
        sse_reg(c, 0x29_555e, SseOp::AddSs, 0, 6)?;
        c.xmm[6] = c.xmm[1];
        sse_at(c, m, 0x29_5565, SseOp::MulSs, 6, c.ecx, 0)?;
        sse_reg(c, 0x29_5569, SseOp::AddSs, 0, 6)?;
        comiss_reg(c, 0x29_556d, 4, 0)?;
        let mut outside = !below_or_equal(c);
        if !outside {
            load(c, m, 6, c.edi, c.edx.wrapping_mul(4))?;
            sse_reg(c, 0x29_5577, SseOp::AddSs, 6, 5)?;
            comiss_reg(c, 0x29_557b, 0, 6)?;
            outside = !below_or_equal(c);
        }
        if outside {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            low8(&mut c.eax, 0);
            test8(c, 0);
            c.ebx = pop(c, m)?;
            c.esp = add(c, c.esp, 0x34);
            return m.ret(c, 8);
        }
        c.esi = inc(c, c.esi);
        cmp16(c, c.esi as u16, 3);
        if c.esi as u16 as i16 >= 3 {
            break;
        }
    }
    volume_test_leave(c, m)
}

fn volume_test_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x34);
    m.ret(c, 8)
}

// Boid forces.

/// `0x293d30`: the push back into the flock's bounding volume.
fn boundary_force(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x29_3dbd => boundary_planes(c, m),
        0x29_402c => {
            c.ecx = get(m, c.esp, 0x5c)?;
            load(c, m, 0, c.esp, 0xc)?;
            store(c, m, c.ecx, 0, 0)?;
            boundary_leave(c, m)
        }
        _ => {
            c.esp = sub(c, c.esp, 0x4c);
            load(c, m, 0, ONE, 0)?;
            c.edx = m.u32(ORIGIN)?;
            push(c, m, c.ebx)?;
            c.ecx = m.u32(SCENARIO)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x5c)?;
            push(c, m, c.edi)?;
            c.edi = c.eax;
            let hard = get8(m, c.edi, 6)?;
            low8(&mut c.eax, hard & 1);
            test8(c, hard & 1);
            put8(m, c.esp, 0x60, hard & 1)?;
            c.eax = get(m, c.esp, 0x5c)?;
            store(c, m, c.esp, 0x10, 0)?;
            c.xmm[0] = [0; 16];
            store(c, m, c.eax, 0, 0)?;
            c.ebx = get(m, c.edx, 0)?;
            c.eax = c.ebp;
            put(m, c.eax, 0, c.ebx)?;
            c.ebx = get(m, c.edx, 4)?;
            put(m, c.eax, 4, c.ebx)?;
            c.edx = get(m, c.edx, 8)?;
            put(m, c.eax, 8, c.edx)?;
            c.eax = get(m, c.esp, 0x68)?;
            put8(m, c.eax, 0, 0)?;
            load(c, m, 1, c.edi, 8)?;
            comiss_reg(c, 0x29_3d88, 1, 0)?;
            if !below_or_equal(c) {
                c.xmm[0] = c.xmm[1];
                store(c, m, c.esp, 0x10, 0)?;
            }
            let volume = get16(m, c.edi, 4)?;
            low16(&mut c.eax, volume);
            test16(c, volume);
            if (volume as i16) < 0 {
                return boundary_leave(c, m);
            }
            c.edx = get(m, c.ecx, 0x108)?;
            c.eax = sx(volume);
            cmp(c, c.eax, c.edx);
            if c.eax as i32 >= c.edx as i32 {
                return boundary_leave(c, m);
            }
            c.ebx = at(c.esp, 0x24);
            m.call(c, 0x11_c380, 0x29_3dbd)
        }
    }
}

/// Pushes away from each near plane of the volume's two or three axes.
fn boundary_planes(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let found = c.eax as u8;
    test8(c, found);
    if found == 0 {
        return boundary_leave(c, m);
    }
    c.ecx = sx(get16(m, c.edi, 4)?);
    c.eax = m.u32(SCENARIO)?;
    c.ecx = imul(c, c.ecx, 0x44);
    c.edx = get(m, c.eax, 0x10c)?;
    let flat = get8(m, c.esp, 0x64)?;
    low8(&mut c.eax, flat);
    load(c, m, 0, c.esi, 8)?;
    c.xmm[4] = [0; 16];
    load(c, m, 6, c.esi, 0)?;
    load(c, m, 7, c.esi, 4)?;
    sse_at(c, m, 0x29_3dec, SseOp::SubSs, 0, c.esp, 0x54)?;
    sse_at(c, m, 0x29_3df2, SseOp::SubSs, 6, c.esp, 0x4c)?;
    sse_at(c, m, 0x29_3df8, SseOp::SubSs, 7, c.esp, 0x50)?;
    c.edi = at(at(c.ecx, c.edx), 0x30);
    c.ecx = logic(c, 0);
    cmp8(c, 0, flat);
    low8(&mut c.eax, 0u8.wrapping_sub(flat));
    store(c, m, c.esp, 0xc, 4)?;
    store(c, m, c.esp, 0x20, 0)?;
    put(m, c.esp, 0x14, 0)?;
    let carry = u32::from(flat != 0);
    cmp(c, 0, carry);
    c.eax = 0u32.wrapping_sub(carry);
    c.eax = add(c, c.eax, 3);
    c.edx = c.eax;
    cmp(c, c.edx, c.ecx);
    if c.edx as i32 > c.ecx as i32 {
        load(c, m, 5, HALF, 0)?;
        loop {
            boundary_plane(c, m)?;
            c.eax = get(m, c.esp, 0x14)?;
            c.eax = inc(c, c.eax);
            c.ecx = sx(c.eax as u16);
            cmp(c, c.ecx, c.edx);
            put(m, c.esp, 0x14, c.eax)?;
            if c.ecx as i32 >= c.edx as i32 {
                break;
            }
            load(c, m, 0, c.esp, 0x20)?;
        }
    }
    c.eax = c.ebp;
    m.call(c, NORMALIZE, 0x29_402c)
}

/// The two sides of axis ECX.
fn boundary_plane(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    load(c, m, 3, c.esp, 0x10)?;
    c.eax = at(c.ecx, c.ecx.wrapping_mul(2));
    let row = at(c.esp, c.eax.wrapping_mul(4));
    load(c, m, 2, row, 0x30)?;
    c.eax = at(row, 0x28);
    sse_reg(c, 0x29_3e53, SseOp::MulSs, 2, 0)?;
    load(c, m, 0, c.eax, 4)?;
    sse_reg(c, 0x29_3e5c, SseOp::MulSs, 0, 7)?;
    sse_reg(c, 0x29_3e60, SseOp::AddSs, 2, 0)?;
    load(c, m, 0, c.eax, 0)?;
    sse_reg(c, 0x29_3e68, SseOp::MulSs, 0, 6)?;
    sse_reg(c, 0x29_3e6c, SseOp::AddSs, 2, 0)?;
    comiss_reg(c, 0x29_3e70, 3, 2)?;
    if !below(c) {
        boundary_near(c, m)?;
    }
    load(c, m, 0, c.edi, c.ecx.wrapping_mul(4))?;
    sse_reg(c, 0x29_3f35, SseOp::SubSs, 0, 3)?;
    comiss_reg(c, 0x29_3f39, 2, 0)?;
    if !below(c) {
        boundary_far(c, m)?;
    }
    Ok(())
}

/// The side at distance zero.
fn boundary_near(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.xmm[0] = c.xmm[3];
    sse_reg(c, 0x29_3e7c, SseOp::SubSs, 0, 2)?;
    comiss_reg(c, 0x29_3e80, 4, 0)?;
    if !below_or_equal(c) {
        c.xmm[0] = c.xmm[4];
    } else {
        comiss_reg(c, 0x29_3e8a, 0, 3)?;
        if !below_or_equal(c) {
            c.xmm[0] = c.xmm[3];
        }
    }
    load(c, m, 1, c.eax, 0)?;
    sse_reg(c, 0x29_3e96, SseOp::DivSs, 0, 3)?;
    sse_reg(c, 0x29_3e9a, SseOp::MulSs, 0, 5)?;
    comiss_at(c, m, 0x29_3e9e, 0, c.esp, 0xc)?;
    sse_reg(c, 0x29_3ea3, SseOp::MulSs, 1, 0)?;
    sse_at(c, m, 0x29_3ea7, SseOp::AddSs, 1, c.ebp, 0)?;
    store(c, m, c.ebp, 0, 1)?;
    load(c, m, 1, c.eax, 4)?;
    sse_reg(c, 0x29_3eb6, SseOp::MulSs, 1, 0)?;
    sse_at(c, m, 0x29_3eba, SseOp::AddSs, 1, c.ebp, 4)?;
    store(c, m, c.ebp, 4, 1)?;
    load(c, m, 1, c.eax, 8)?;
    sse_reg(c, 0x29_3ec9, SseOp::MulSs, 1, 0)?;
    sse_at(c, m, 0x29_3ecd, SseOp::AddSs, 1, c.ebp, 8)?;
    store(c, m, c.ebp, 8, 1)?;
    if !below_or_equal(c) {
        store(c, m, c.esp, 0xc, 0)?;
    }
    let hard = get8(m, c.esp, 0x60)?;
    low8(&mut c.ebx, hard);
    test8(c, hard);
    if hard == 0 {
        return Ok(());
    }
    comiss_reg(c, 0x29_3ee7, 4, 2)?;
    if below_or_equal(c) {
        return Ok(());
    }
    load(c, m, 1, c.eax, 0)?;
    c.ebx = get(m, c.esp, 0x68)?;
    c.xmm[0] = c.xmm[4];
    sse_reg(c, 0x29_3ef7, SseOp::SubSs, 0, 2)?;
    sse_reg(c, 0x29_3efb, SseOp::MulSs, 1, 0)?;
    sse_at(c, m, 0x29_3eff, SseOp::AddSs, 1, c.esi, 0)?;
    store(c, m, c.esi, 0, 1)?;
    load(c, m, 1, c.eax, 4)?;
    sse_reg(c, 0x29_3f0c, SseOp::MulSs, 1, 0)?;
    sse_at(c, m, 0x29_3f10, SseOp::AddSs, 1, c.esi, 4)?;
    store(c, m, c.esi, 4, 1)?;
    load(c, m, 1, c.eax, 8)?;
    sse_reg(c, 0x29_3f1f, SseOp::MulSs, 1, 0)?;
    sse_at(c, m, 0x29_3f23, SseOp::AddSs, 1, c.esi, 8)?;
    store(c, m, c.esi, 8, 1)?;
    put8(m, c.ebx, 0, 1)
}

/// The side at the volume's extent.
fn boundary_far(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    load(c, m, 1, c.edi, c.ecx.wrapping_mul(4))?;
    sse_reg(c, 0x29_3f47, SseOp::SubSs, 1, 2)?;
    comiss_reg(c, 0x29_3f4b, 4, 1)?;
    if !below_or_equal(c) {
        c.xmm[1] = c.xmm[4];
    } else {
        comiss_reg(c, 0x29_3f55, 1, 3)?;
        if !below_or_equal(c) {
            c.xmm[1] = c.xmm[3];
        }
    }
    load(c, m, 0, ONE, 0)?;
    sse_reg(c, 0x29_3f65, SseOp::DivSs, 1, 3)?;
    load(c, m, 3, c.eax, 0)?;
    sse_reg(c, 0x29_3f6d, SseOp::SubSs, 0, 1)?;
    sse_reg(c, 0x29_3f71, SseOp::MulSs, 0, 5)?;
    comiss_at(c, m, 0x29_3f75, 0, c.esp, 0xc)?;
    c.xmm[1] = c.xmm[4];
    sse_reg(c, 0x29_3f7d, SseOp::SubSs, 1, 0)?;
    sse_reg(c, 0x29_3f81, SseOp::MulSs, 3, 1)?;
    sse_at(c, m, 0x29_3f85, SseOp::AddSs, 3, c.ebp, 0)?;
    store(c, m, c.ebp, 0, 3)?;
    load(c, m, 3, c.eax, 4)?;
    sse_reg(c, 0x29_3f94, SseOp::MulSs, 3, 1)?;
    sse_at(c, m, 0x29_3f98, SseOp::AddSs, 3, c.ebp, 4)?;
    store(c, m, c.ebp, 4, 3)?;
    load(c, m, 3, c.eax, 8)?;
    sse_reg(c, 0x29_3fa7, SseOp::MulSs, 3, 1)?;
    sse_at(c, m, 0x29_3fab, SseOp::AddSs, 3, c.ebp, 8)?;
    store(c, m, c.ebp, 8, 3)?;
    if !below_or_equal(c) {
        store(c, m, c.esp, 0xc, 0)?;
    }
    let hard = get8(m, c.esp, 0x60)?;
    low8(&mut c.ebx, hard);
    test8(c, hard);
    if hard == 0 {
        return Ok(());
    }
    comiss_at(c, m, 0x29_3fc5, 2, c.edi, c.ecx.wrapping_mul(4))?;
    if below_or_equal(c) {
        return Ok(());
    }
    load(c, m, 0, c.edi, c.ecx.wrapping_mul(4))?;
    load(c, m, 1, c.eax, 0)?;
    sse_reg(c, 0x29_3fd4, SseOp::SubSs, 0, 2)?;
    sse_reg(c, 0x29_3fd8, SseOp::MulSs, 1, 0)?;
    sse_at(c, m, 0x29_3fdc, SseOp::AddSs, 1, c.esi, 0)?;
    store(c, m, c.esi, 0, 1)?;
    load(c, m, 1, c.eax, 4)?;
    sse_reg(c, 0x29_3fe9, SseOp::MulSs, 1, 0)?;
    sse_at(c, m, 0x29_3fed, SseOp::AddSs, 1, c.esi, 4)?;
    store(c, m, c.esi, 4, 1)?;
    load(c, m, 1, c.eax, 8)?;
    c.eax = get(m, c.esp, 0x68)?;
    sse_reg(c, 0x29_4000, SseOp::MulSs, 1, 0)?;
    sse_at(c, m, 0x29_4004, SseOp::AddSs, 1, c.esi, 8)?;
    store(c, m, c.esi, 8, 1)?;
    put8(m, c.eax, 0, 1)
}

fn boundary_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x4c);
    m.ret(c, 0x10)
}

/// `0x294050`: the flight from nearby players and from the flock's scare.
fn danger_vector(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x29_4129 => danger_scare(c, m),
        0x29_4177 => {
            danger_player(c, m)?;
            danger_players(c, m)
        }
        0x29_430a => danger_scale(c, m),
        _ => {
            c.esp = sub(c, c.esp, 0x24);
            c.eax = m.u32(ORIGIN)?;
            c.edx = get(m, c.eax, 0)?;
            c.xmm[5] = [0; 16];
            load(c, m, 6, HALF, 0)?;
            c.ecx = c.edi;
            put(m, c.ecx, 0, c.edx)?;
            c.edx = get(m, c.eax, 4)?;
            put(m, c.ecx, 4, c.edx)?;
            c.eax = get(m, c.eax, 8)?;
            put(m, c.ecx, 8, c.eax)?;
            c.eax = get(m, c.esp, 0x2c)?;
            load(c, m, 0, c.eax, 0x6c)?;
            comiss_reg(c, 0x29_407e, 0, 5)?;
            store(c, m, c.esp, 0, 5)?;
            store(c, m, c.esp, 4, 6)?;
            if !below_or_equal(c) {
                store(c, m, c.esp, 4, 0)?;
                c.xmm[6] = c.xmm[0];
            }
            c.ecx = get(m, c.esp, 0x28)?;
            let flee = get16(m, c.ecx, 0x12)?;
            cmp16(c, flee, 0);
            push(c, m, c.esi)?;
            if flee as i16 <= 0 {
                return danger_blast(c, m);
            }
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = m.u32(UNITS)?;
            c.ebx = logic(c, NONE);
            danger_players(c, m)
        }
    }
}

/// The players after EBX, up to the next one with a unit.
fn danger_players(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let mut links = 0..MAX_LINKS;
    loop {
        follow(&mut links, c.ebp)?;
        c.eax = at(c.ebx, 1);
        logic(c, c.eax);
        if (c.eax as i32) < 0 {
            break;
        }
        c.esi = get(m, c.ebp, 0x38)?;
        cmp(c, c.eax, c.esi);
        if c.eax as i32 >= c.esi as i32 {
            break;
        }
        c.edx = get(m, c.ebp, 0x48)?;
        if !next_danger_bit(c, m)? {
            break;
        }
        cmp(c, c.eax, NONE);
        if c.eax == NONE {
            break;
        }
        c.ecx = get(m, c.ebp, 0x24)?;
        c.edx = get(m, c.ebp, 0x44)?;
        c.ecx = imul(c, c.ecx, c.eax);
        c.ecx = add(c, c.ecx, c.edx);
        c.ebx = c.eax;
        if c.ecx == 0 {
            break;
        }
        c.eax = get(m, c.ecx, 0x2c)?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            c.esi = at(c.esp, 0x24);
            return m.call(c, 0x0b_9dd0, 0x29_4177);
        }
    }
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    danger_blast(c, m)
}

/// Scans the bit array at EDX from EAX below ESI.
fn next_danger_bit(c: &mut CpuAbi, m: &Guest) -> Fault<bool> {
    let mut links = 0..MAX_LINKS * 32;
    loop {
        follow(&mut links, c.edx)?;
        c.ecx = c.eax;
        c.ecx = logic(c, c.ecx & 0x1f);
        c.ebx = 1;
        c.ebx = shl(c, c.ebx, c.ecx);
        c.ecx = c.eax;
        c.ecx = sar(c, c.ecx, 5);
        let word = get(m, c.edx, c.ecx.wrapping_mul(4))?;
        logic(c, word & c.ebx);
        if word & c.ebx != 0 {
            return Ok(true);
        }
        c.eax = inc(c, c.eax);
        cmp(c, c.eax, c.esi);
        if c.eax as i32 >= c.esi as i32 {
            return Ok(false);
        }
    }
}

/// An x87 instruction of `danger_player` with its operand at `base + offset`.
fn x87_at(c: &mut CpuAbi, m: &mut Guest, pc: u32, bytes: &[u8], address: u32) -> Fault {
    x87(c, m, pc, bytes, Some(address))
}

/// Adds the flight from the player at the position `b9dd0` returned.
fn danger_player(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    x87_at(c, m, 0x29_4177, &[0xd9, 0x44, 0x24, 0x24], at(c.esp, 0x24))?;
    c.eax = get(m, c.esp, 0x3c)?;
    x87_at(c, m, 0x29_417f, &[0xd8, 0x20], c.eax)?;
    x87_at(c, m, 0x29_4181, &[0xd9, 0x5c, 0x24, 0x18], at(c.esp, 0x18))?;
    x87_at(c, m, 0x29_4185, &[0xd9, 0x44, 0x24, 0x28], at(c.esp, 0x28))?;
    x87_at(c, m, 0x29_4189, &[0xd8, 0x60, 0x04], at(c.eax, 4))?;
    x87_at(c, m, 0x29_418c, &[0xd9, 0x5c, 0x24, 0x1c], at(c.esp, 0x1c))?;
    load(c, m, 1, c.esp, 0x1c)?;
    x87_at(c, m, 0x29_4196, &[0xd9, 0x44, 0x24, 0x2c], at(c.esp, 0x2c))?;
    x87_at(c, m, 0x29_419a, &[0xd8, 0x60, 0x08], at(c.eax, 8))?;
    x87_at(c, m, 0x29_419d, &[0xd9, 0x54, 0x24, 0x20], at(c.esp, 0x20))?;
    load(c, m, 0, c.esp, 0x20)?;
    x87_at(c, m, 0x29_41a7, &[0xd8, 0x4c, 0x24, 0x20], at(c.esp, 0x20))?;
    x87_at(c, m, 0x29_41ab, &[0xd9, 0x44, 0x24, 0x1c], at(c.esp, 0x1c))?;
    x87_at(c, m, 0x29_41af, &[0xd8, 0x4c, 0x24, 0x1c], at(c.esp, 0x1c))?;
    x87(c, m, 0x29_41b3, &[0xde, 0xc1], None)?;
    x87_at(c, m, 0x29_41b5, &[0xd9, 0x44, 0x24, 0x18], at(c.esp, 0x18))?;
    x87_at(c, m, 0x29_41b9, &[0xd8, 0x4c, 0x24, 0x18], at(c.esp, 0x18))?;
    x87(c, m, 0x29_41bd, &[0xde, 0xc1], None)?;
    x87(c, m, 0x29_41bf, &[0xd9, 0xfa], None)?;
    x87_at(c, m, 0x29_41c1, &[0xd9, 0x54, 0x24, 0x14], at(c.esp, 0x14))?;
    x87(c, m, 0x29_41c5, &[0xd9, 0xe1], None)?;
    x87_at(
        c,
        m,
        0x29_41c7,
        &[0xd9, 0x05, 0xdc, 0xdb, 0x45, 0x00],
        0x45_dbdc,
    )?;
    x87(c, m, 0x29_41cd, &[0xdf, 0xf1], None)?;
    x87(c, m, 0x29_41cf, &[0xdd, 0xd8], None)?;
    if below_or_equal(c) {
        load(c, m, 2, ONE, 0)?;
        load(c, m, 3, c.esp, 0x14)?;
        sse_reg(c, 0x29_41e1, SseOp::DivSs, 2, 3)?;
        c.xmm[4] = c.xmm[2];
        sse_at(c, m, 0x29_41e8, SseOp::MulSs, 4, c.esp, 0x18)?;
        sse_reg(c, 0x29_41ee, SseOp::MulSs, 1, 2)?;
        sse_reg(c, 0x29_41f2, SseOp::MulSs, 0, 2)?;
    } else {
        load(c, m, 4, c.esp, 0x18)?;
        c.xmm[3] = c.xmm[5];
    }
    comiss_reg(c, 0x29_4201, 6, 3)?;
    if !below_or_equal(c) {
        load(c, m, 3, ONE, 0)?;
    } else {
        c.xmm[2] = c.xmm[6];
        sse_at(c, m, 0x29_4213, SseOp::MulSs, 2, 0x45_dc0c, 0)?;
        comiss_reg(c, 0x29_421b, 2, 3)?;
        if below_or_equal(c) {
            return Ok(());
        }
        sse_reg(c, 0x29_4224, SseOp::SubSs, 2, 3)?;
        sse_reg(c, 0x29_4228, SseOp::DivSs, 2, 6)?;
        c.xmm[3] = c.xmm[2];
        comiss_reg(c, 0x29_422f, 3, 5)?;
        if below_or_equal(c) {
            return Ok(());
        }
    }
    comiss_at(c, m, 0x29_4238, 3, c.esp, 0xc)?;
    c.xmm[2] = c.xmm[5];
    sse_reg(c, 0x29_4240, SseOp::SubSs, 2, 3)?;
    c.xmm[7] = c.xmm[2];
    sse_reg(c, 0x29_4247, SseOp::MulSs, 7, 4)?;
    sse_at(c, m, 0x29_424b, SseOp::AddSs, 7, c.edi, 0)?;
    sse_reg(c, 0x29_424f, SseOp::MulSs, 1, 2)?;
    sse_at(c, m, 0x29_4253, SseOp::AddSs, 1, c.edi, 4)?;
    sse_reg(c, 0x29_4258, SseOp::MulSs, 0, 2)?;
    sse_at(c, m, 0x29_425c, SseOp::AddSs, 0, c.edi, 8)?;
    store(c, m, c.edi, 0, 7)?;
    store(c, m, c.edi, 4, 1)?;
    store(c, m, c.edi, 8, 0)?;
    if !below_or_equal(c) {
        store(c, m, c.esp, 0xc, 3)?;
    }
    Ok(())
}

/// Measures the flock's own scare, while it lasts.
fn danger_blast(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = get(m, c.esp, 0x2c)?;
    let ticks = get16(m, c.esi, 0x24)?;
    cmp16(c, ticks, 0);
    if ticks as i16 <= 0 {
        return danger_finish(c, m);
    }
    c.eax = get(m, c.esp, 0x34)?;
    for (axis, pc) in [(0u32, 0x29_40f6), (4, 0x29_4105), (8, 0x29_4115)] {
        load(c, m, 0, c.esi, 0x14 + axis)?;
        sse_at(c, m, pc, SseOp::SubSs, 0, c.eax, axis)?;
        if axis < 8 {
            store(c, m, c.esp, 0x10 + axis, 0)?;
        }
    }
    c.eax = at(c.esp, 0x10);
    store(c, m, c.esp, 0x18, 0)?;
    m.call(c, NORMALIZE, 0x29_4129)
}

/// Adds the flight from the scare at distance XMM0.
fn danger_scare(c: &mut CpuAbi, m: &mut Guest) -> Step {
    load(c, m, 2, c.esp, 8)?;
    sse_at(c, m, 0x29_412f, SseOp::MulSs, 2, c.esi, 0x20)?;
    comiss_reg(c, 0x29_4134, 2, 0)?;
    let mut near = !below_or_equal(c);
    if near {
        load(c, m, 1, ONE, 0)?;
    } else {
        c.xmm[1] = c.xmm[2];
        sse_at(c, m, 0x29_4283, SseOp::MulSs, 1, 0x45_dc0c, 0)?;
        comiss_reg(c, 0x29_428b, 1, 0)?;
        if !below_or_equal(c) {
            sse_reg(c, 0x29_4290, SseOp::SubSs, 1, 0)?;
            sse_reg(c, 0x29_4294, SseOp::DivSs, 1, 2)?;
            comiss_at(c, m, 0x29_4298, 1, ZERO, 0)?;
            near = !below_or_equal(c);
        }
    }
    if near {
        sse_at(c, m, 0x29_42a1, SseOp::MulSs, 1, c.esi, 0x20)?;
        comiss_at(c, m, 0x29_42a6, 1, c.esp, 4)?;
        c.xmm[0] = [0; 16];
        load(c, m, 2, c.esp, 0x10)?;
        sse_reg(c, 0x29_42b4, SseOp::SubSs, 0, 1)?;
        sse_reg(c, 0x29_42b8, SseOp::MulSs, 2, 0)?;
        sse_at(c, m, 0x29_42bc, SseOp::AddSs, 2, c.edi, 0)?;
        store(c, m, c.edi, 0, 2)?;
        load(c, m, 2, c.esp, 0x14)?;
        sse_reg(c, 0x29_42ca, SseOp::MulSs, 2, 0)?;
        sse_at(c, m, 0x29_42ce, SseOp::AddSs, 2, c.edi, 4)?;
        store(c, m, c.edi, 4, 2)?;
        load(c, m, 2, c.esp, 0x18)?;
        sse_reg(c, 0x29_42de, SseOp::MulSs, 2, 0)?;
        sse_at(c, m, 0x29_42e2, SseOp::AddSs, 2, c.edi, 8)?;
        store(c, m, c.edi, 8, 2)?;
        if !below_or_equal(c) {
            store(c, m, c.esp, 4, 1)?;
        }
    }
    c.xmm[5] = [0; 16];
    danger_finish(c, m)
}

fn danger_finish(c: &mut CpuAbi, m: &mut Guest) -> Step {
    load(c, m, 0, c.esp, 4)?;
    comiss_reg(c, 0x29_42fd, 0, 5)?;
    c.esi = pop(c, m)?;
    if below_or_equal(c) {
        return danger_leave(c, m);
    }
    c.eax = c.edi;
    m.call(c, NORMALIZE, 0x29_430a)
}

/// Scales the unit direction and reports the strength and speed.
fn danger_scale(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 0x2c)?;
    load(c, m, 0, c.eax, 0x70)?;
    load(c, m, 1, c.esp, 0)?;
    load(c, m, 2, c.edi, 0)?;
    c.edx = get(m, c.esp, 0x34)?;
    sse_reg(c, 0x29_4320, SseOp::MulSs, 0, 1)?;
    sse_reg(c, 0x29_4324, SseOp::MulSs, 2, 0)?;
    store(c, m, c.edi, 0, 2)?;
    load(c, m, 2, c.edi, 4)?;
    sse_reg(c, 0x29_4331, SseOp::MulSs, 2, 0)?;
    store(c, m, c.edi, 4, 2)?;
    load(c, m, 2, c.edi, 8)?;
    sse_reg(c, 0x29_433f, SseOp::MulSs, 2, 0)?;
    load(c, m, 0, ONE, 0)?;
    comiss_reg(c, 0x29_434b, 1, 0)?;
    store(c, m, c.edi, 8, 2)?;
    store(c, m, c.edx, 0, 1)?;
    if !below_or_equal(c) {
        c.xmm[1] = c.xmm[0];
    }
    load(c, m, 0, c.eax, 0x58)?;
    sse_at(c, m, 0x29_4361, SseOp::SubSs, 0, c.eax, 0x54)?;
    sse_reg(c, 0x29_4366, SseOp::MulSs, 0, 1)?;
    sse_at(c, m, 0x29_436a, SseOp::AddSs, 0, c.eax, 0x54)?;
    c.eax = get(m, c.esp, 0x38)?;
    store(c, m, c.eax, 0, 0)?;
    danger_leave(c, m)
}

fn danger_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = add(c, c.esp, 0x24);
    m.ret(c, 0x14)
}

/// Draws the next 16 bits of the shared generator into EDX.
fn random(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.edx = get(m, c.ecx, 0)?;
    c.edx = imul(c, c.edx, 0x19_660d);
    c.edx = add(c, c.edx, 0x3c6e_f35f);
    put(m, c.ecx, 0, c.edx)?;
    c.edx = shr(c, c.edx, 0x10);
    logic(c, c.edx);
    Ok(())
}

/// `fild dword [esp + offset]`, made unsigned, then scaled to a fraction.
fn fraction(c: &mut CpuAbi, m: &mut Guest, offset: u8, pcs: [u32; 3], test_between: bool) -> Fault {
    let source = at(c.esp, offset.into());
    x87_at(c, m, pcs[0], &[0xdb, 0x44, 0x24, offset], source)?;
    if c.eflags & SF != 0 {
        let bytes = [0xd8, 0x05, 0xb8, 0xdb, 0x45, 0x00];
        x87_at(c, m, pcs[1], &bytes, 0x45_dbb8)?;
    }
    if test_between {
        test8(c, c.ebx as u8);
    }
    let bytes = [0xd8, 0x0d, 0x50, 0xdc, 0x45, 0x00];
    x87_at(c, m, pcs[2], &bytes, 0x45_dc50)
}

/// `0x295600`: steps the noise at EAX and writes its vector at EDI.
fn perlin_update(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.xmm[3] = [0; 16];
    c.esp = sub(c, c.esp, 0xc);
    inc_word(c, m, at(c.eax, 2))?;
    let step = get16(m, c.eax, 2)?;
    low16(&mut c.ecx, step);
    let period = get16(m, c.eax, 0)?;
    cmp16(c, step, period);
    if step as i16 > period as i16 {
        perlin_next(c, m)?;
    }
    perlin_blend(c, m)
}

/// Picks the next target vector and the period to reach it in.
fn perlin_next(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    push(c, m, c.ebp)?;
    push(c, m, c.esi)?;
    c.esi = at(c.eax, 4);
    c.edx = c.esi;
    c.ebp = get(m, c.edx, 0)?;
    c.ecx = at(c.eax, 0x10);
    put(m, c.ecx, 0, c.ebp)?;
    c.ebp = get(m, c.edx, 4)?;
    c.edx = get(m, c.edx, 8)?;
    put(m, c.ecx, 4, c.ebp)?;
    put(m, c.ecx, 8, c.edx)?;
    c.ecx = m.u32(RANDOM_SEED)?;
    random(c, m)?;
    c.xmm[0] = c.xmm[3];
    sse_at(c, m, 0x29_564f, SseOp::SubSs, 0, c.esp, 0x18)?;
    put(m, c.esp, 0x10, c.edx)?;
    let source = at(c.esp, 0x10);
    x87_at(c, m, 0x29_5659, &[0xdb, 0x44, 0x24, 0x10], source)?;
    store(c, m, c.esp, 0xc, 0)?;
    store(c, m, c.esp, 8, 0)?;
    if c.eflags & SF != 0 {
        let bytes = [0xd8, 0x05, 0xb8, 0xdb, 0x45, 0x00];
        x87_at(c, m, 0x29_566b, &bytes, 0x45_dbb8)?;
    }
    let scale = [0xd8, 0x0d, 0x50, 0xdc, 0x45, 0x00];
    x87_at(c, m, 0x29_5671, &scale, 0x45_dc50)?;
    x87_at(c, m, 0x29_5677, &[0xd9, 0x44, 0x24, 0x18], at(c.esp, 0x18))?;
    x87_at(c, m, 0x29_567b, &[0xd8, 0x64, 0x24, 0x08], at(c.esp, 8))?;
    x87(c, m, 0x29_567f, &[0xde, 0xc9], None)?;
    x87_at(c, m, 0x29_5681, &[0xd8, 0x44, 0x24, 0x08], at(c.esp, 8))?;
    store(c, m, c.esp, 8, 0)?;
    x87_at(c, m, 0x29_568b, &[0xd9, 0x1e], c.esi)?;
    random(c, m)?;
    put(m, c.esp, 0x10, c.edx)?;
    fraction(c, m, 0x10, [0x29_56a6, 0x29_56ac, 0x29_56b4], true)?;
    x87_at(c, m, 0x29_56ba, &[0xd9, 0x44, 0x24, 0x18], at(c.esp, 0x18))?;
    c.esi = pop(c, m)?;
    x87_at(c, m, 0x29_56bf, &[0xd8, 0x64, 0x24, 0x04], at(c.esp, 4))?;
    c.ebp = pop(c, m)?;
    x87(c, m, 0x29_56c4, &[0xde, 0xc9], None)?;
    x87_at(c, m, 0x29_56c6, &[0xd8, 0x04, 0x24], c.esp)?;
    x87_at(c, m, 0x29_56c9, &[0xd9, 0x58, 0x08], at(c.eax, 8))?;
    if c.eflags & ZF == 0 {
        store(c, m, c.eax, 0xc, 3)?;
    } else {
        c.edx = get(m, c.ecx, 0)?;
        x87_at(c, m, 0x29_56d7, &[0xd9, 0x44, 0x24, 0x04], at(c.esp, 4))?;
        random(c, m)?;
        put(m, c.esp, 8, c.edx)?;
        fraction(c, m, 8, [0x29_56f2, 0x29_56f8, 0x29_56fe], false)?;
        x87_at(c, m, 0x29_5704, &[0xd9, 0x44, 0x24, 0x10], at(c.esp, 0x10))?;
        x87(c, m, 0x29_5708, &[0xd8, 0xe2], None)?;
        x87(c, m, 0x29_570a, &[0xde, 0xc9], None)?;
        x87(c, m, 0x29_570c, &[0xd8, 0xc1], None)?;
        x87_at(c, m, 0x29_570e, &[0xd9, 0x58, 0x0c], at(c.eax, 0xc))?;
        x87(c, m, 0x29_5711, &[0xdd, 0xd8], None)?;
    }
    random(c, m)?;
    put(m, c.esp, 0x10, c.edx)?;
    fraction(c, m, 0x10, [0x29_572c, 0x29_5732, 0x29_5738], false)?;
    c.ecx = m.u32(TIME)?;
    x87_at(c, m, 0x29_5744, &[0xd9, 0x44, 0x24, 0x18], at(c.esp, 0x18))?;
    c.edx = sx(get16(m, c.ecx, 2)?);
    x87_at(c, m, 0x29_574c, &[0xd8, 0x64, 0x24, 0x14], at(c.esp, 0x14))?;
    x87(c, m, 0x29_5750, &[0xde, 0xc9], None)?;
    x87_at(c, m, 0x29_5752, &[0xd8, 0x44, 0x24, 0x14], at(c.esp, 0x14))?;
    put(m, c.esp, 0x14, c.edx)?;
    x87_at(c, m, 0x29_575a, &[0xd9, 0x5c, 0x24, 0x10], at(c.esp, 0x10))?;
    x87_at(c, m, 0x29_575e, &[0xdb, 0x44, 0x24, 0x14], at(c.esp, 0x14))?;
    x87_at(c, m, 0x29_5762, &[0xd8, 0x4c, 0x24, 0x10], at(c.esp, 0x10))?;
    x87_at(c, m, 0x29_5766, &[0xd9, 0x5c, 0x24, 0x14], at(c.esp, 0x14))?;
    x87_at(c, m, 0x29_576a, &[0xd9, 0x44, 0x24, 0x14], at(c.esp, 0x14))?;
    x87_at(c, m, 0x29_576e, &[0xdb, 0x5c, 0x24, 0x18], at(c.esp, 0x18))?;
    let ticks = get(m, c.esp, 0x18)?;
    cmp(c, ticks, 1);
    if (ticks as i32) < 1 {
        c.ecx = 1;
    } else {
        c.ecx = sx(get16(m, c.ecx, 2)?);
        sse(c, 0x29_5784, SseOp::Cvtsi2ss, 0, c.ecx)?;
        sse_at(c, m, 0x29_5788, SseOp::MulSs, 0, c.esp, 0x10)?;
        store(c, m, c.esp, 0x10, 0)?;
        x87_at(c, m, 0x29_5794, &[0xd9, 0x44, 0x24, 0x10], at(c.esp, 0x10))?;
        x87_at(c, m, 0x29_5798, &[0xdb, 0x5c, 0x24, 0x14], at(c.esp, 0x14))?;
        c.ecx = get(m, c.esp, 0x14)?;
    }
    put16(m, c.eax, 0, c.ecx as u16)?;
    put16(m, c.eax, 2, 0)
}

/// Writes the eased blend from the last vector to the next.
fn perlin_blend(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let period = get16(m, c.eax, 0)?;
    low16(&mut c.ecx, period);
    test16(c, period);
    if period as i16 > 0 {
        c.edx = sx(get16(m, c.eax, 2)?);
        put(m, c.esp, 0x10, c.edx)?;
        c.ecx = sx(period);
        x87_at(c, m, 0x29_57bc, &[0xdb, 0x44, 0x24, 0x10], at(c.esp, 0x10))?;
        put(m, c.esp, 0x10, c.ecx)?;
        x87_at(c, m, 0x29_57c4, &[0xda, 0x74, 0x24, 0x10], at(c.esp, 0x10))?;
        let half_turn = [0xd8, 0x0d, 0xdc, 0xdd, 0x45, 0x00];
        x87_at(c, m, 0x29_57c8, &half_turn, 0x45_dddc)?;
        x87(c, m, 0x29_57ce, &[0xd9, 0xff], None)?;
        let scale = [0xd8, 0x0d, 0xbc, 0xdb, 0x45, 0x00];
        x87_at(c, m, 0x29_57d0, &scale, 0x45_dbbc)?;
        let bias = [0xd8, 0x05, 0xbc, 0xdb, 0x45, 0x00];
        x87_at(c, m, 0x29_57d6, &bias, 0x45_dbbc)?;
        x87_at(c, m, 0x29_57dc, &[0xd9, 0x5c, 0x24, 0x10], at(c.esp, 0x10))?;
        load(c, m, 2, c.esp, 0x10)?;
    } else {
        c.xmm[2] = c.xmm[3];
    }
    test8(c, c.ebx as u8);
    load(c, m, 0, ONE, 0)?;
    load(c, m, 1, c.eax, 8)?;
    sse_at(c, m, 0x29_57fa, SseOp::SubSs, 1, c.eax, 0x14)?;
    sse_reg(c, 0x29_57ff, SseOp::SubSs, 0, 2)?;
    load(c, m, 2, c.eax, 4)?;
    sse_at(c, m, 0x29_5808, SseOp::SubSs, 2, c.eax, 0x10)?;
    sse_reg(c, 0x29_580d, SseOp::MulSs, 2, 0)?;
    sse_at(c, m, 0x29_5811, SseOp::AddSs, 2, c.eax, 0x10)?;
    store(c, m, c.edi, 0, 2)?;
    c.xmm[2] = c.xmm[0];
    sse_reg(c, 0x29_581d, SseOp::MulSs, 2, 1)?;
    sse_at(c, m, 0x29_5821, SseOp::AddSs, 2, c.eax, 0x14)?;
    store(c, m, c.edi, 4, 2)?;
    if c.eflags & ZF == 0 {
        store(c, m, c.edi, 8, 3)?;
    } else {
        load(c, m, 1, c.eax, 0xc)?;
        sse_at(c, m, 0x29_583d, SseOp::SubSs, 1, c.eax, 0x18)?;
        sse_reg(c, 0x29_5842, SseOp::MulSs, 1, 0)?;
        sse_at(c, m, 0x29_5846, SseOp::AddSs, 1, c.eax, 0x18)?;
        store(c, m, c.edi, 8, 1)?;
    }
    c.esp = add(c, c.esp, 0xc);
    m.ret(c, 0xc)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.iter().map(|&(target, _)| target)
}

fn pending_x87(pc: u32) -> GuestFault {
    GuestFault {
        len: 1,
        ..simd_fault(pc)
    }
}

/// Publish exceptions after releasing the guest memory guard.
fn finish(cpu: &mut CpuAbi, ctx: &mut runtime::ExecCtx, step: Step) -> Step {
    match step {
        Err(fault) if fault == pending_x87(fault.addr) && cpu.x87.status & ir::x87::SW_ES != 0 => {
            let pc = fault.addr;
            cpu.eip = pc;
            let event = runtime::Event::GuestException {
                pc,
                saved_eip: pc,
                exception: runtime::events::GuestException::FpError {
                    status: cpu.x87.status,
                },
                backtrace: ctx.backtrace(pc),
            };
            Ok(TransferAbi::fault(ctx.emit(event)))
        }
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

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let index = METHODS
            .binary_search_by_key(&entry, |m| m.entry)
            .map_err(|_| anyhow::anyhow!("unknown AI orders method at {entry:#x}"))?;
        let method = &METHODS[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !method.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate AI orders method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected AI orders method at {entry:#x}"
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
