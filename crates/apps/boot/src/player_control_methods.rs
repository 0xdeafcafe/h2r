//! Player lifecycle and player control: the players' tables and their reset,
//! user and unit lookups, the live player walks, pickup and vehicle detach,
//! respawn, and the seat inputs' speed, buttons and aim. Each
//! routine runs from its entry, or a return to it, up to the next call,
//! leaving retail's registers, flags, x87 and SSE state, stack and memory.
//! x87 instructions run as the retail bytes.
//! See docs/recompiler/emit/lift-pruning.md.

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

pub(crate) const FEATURE: &str = "host:player_control";
pub(crate) const NAME: &str = "Player control";

// Globals. Pools keep their records at `+0x44`.
const OBJECTS: u32 = 0x4e_0300;
const TAGS: u32 = 0x4e_3b44;
/// Which player each local user and controller plays.
const PLAYER_GLOBALS: u32 = 0x4e_8c20;
const PLAYERS: u32 = 0x4e_8c24;
const CONTROLS: u32 = 0x4e_d284;
/// The game options: the engine kind at `+8`, the session kind at `+0xc`.
const OPTIONS: u32 = 0x4e_6948;
const ARENA_BASE: u32 = 0x4e_6080;
const ARENA_USED: u32 = 0x4e_6084;
const ARENA_CRC: u32 = 0x4e_608c;

const NONE: u32 = u32::MAX;
const PLAYER_SIZE: u32 = 0x21c;
const CONTROL_SIZE: u32 = 0x94;

// Callees named more than once, and the tail target.
const ENGINE_JOINED: u32 = 0x14_c090;
const SESSION_JOINED: u32 = 0x06_94c0;
const JOINED_TAIL: u32 = 0x15_7ed0;
const ARENA_COMMIT: u32 = 0x16_3ba0;
const OBJECTS_CHANGED: u32 = 0x1c_7fe0;
const SET_CONTROLLER: u32 = 0x14_f270;
const DETACH: u32 = 0x0b_58c0;
const CAN_INTERACT: u32 = 0x15_18f0;
const PICKUP_FIRST: u32 = 0x15_2240;
const PICKUP_NEXT: u32 = 0x15_22b0;
const NORMALIZE: u32 = 0x03_0bf0;

type Step = Result<TransferAbi, GuestFault>;
type Fault<T = ()> = Result<T, GuestFault>;
/// Runs from `pc`, the entry or a resume, to the next call or the return.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

struct Method {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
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

/// Every direct callee with the bytes of arguments it pops.
#[rustfmt::skip]
const CALLEES: &[(u32, u32)] = &[
    (NORMALIZE, 0), (0x03_f500, 0), (SESSION_JOINED, 8), (0x0a_9030, 4),
    (0x0a_90e0, 4), (DETACH, 8), (0x0b_adc0, 4), (0x0b_ae20, 4),
    (0x0c_8880, 0), (0x0c_be60, 0), (0x0c_d660, 0), (0x0c_deb0, 16),
    (0x0e_4050, 0), (0x0e_68c0, 4), (0x0e_6900, 0), (0x11_bed0, 0),
    (0x14_be90, 4), (ENGINE_JOINED, 12), (0x14_ef00, 12), (0x14_f040, 4),
    (SET_CONTROLLER, 8), (CAN_INTERACT, 4), (PICKUP_FIRST, 4), (PICKUP_NEXT, 4),
    (0x15_2f80, 8), (0x15_7be0, 0), (JOINED_TAIL, 0), (ARENA_COMMIT, 4),
    (0x16_b5f0, 12), (0x16_b7a0, 0), (0x16_b990, 0), (0x18_72d0, 0),
    (OBJECTS_CHANGED, 0), (0x1c_80f0, 0), (0x23_654b, 8), (0x32_0795, 0),
    (0x33_14b0, 0),
];

#[rustfmt::skip]
static METHODS: &[Method] = &[
    method(0x14_b4b0, 169, 0x9b0f_2d58_4455_68fa, &[0x14_b4c4, 0x14_b4e3, 0x14_b521], initialize),
    method(0x14_b580, 126, 0xad23_bb95_f58a_2394, &[0x14_b5ea, 0x14_b5ef], initialize_for_new_map),
    method(0x14_b600, 81, 0xfb6e_a416_cc47_4e9c, &[0x14_b617], dispose_from_old_map),
    method(0x14_b660, 57, 0xa0ab_5802_5b79_5d57, &[0x14_b681, 0x14_b690], console_command),
    method(0x14_bc00, 120, 0x01ed_3917_85f1_4dec, &[0x14_bc0c, 0x14_bc1c, 0x14_bc68, 0x14_bc6d, 0x14_bc74], add_player),
    method(0x14_bf80, 54, 0xfb97_9782_8d86_ad1b, &[0x14_bf89, 0x14_bfaf], joined),
    method(0x14_ddc0, 21, 0x740b_268d_442a_e0e9, &[], user_is_active),
    method(0x14_de70, 18, 0xf4e8_b399_7c1b_3734, &[], player_of_user),
    method(0x14_de90, 24, 0x6d92_9077_5a41_c2e8, &[0x14_de97], player_of_unit),
    method(0x14_deb0, 142, 0x3c60_d467_a26e_c71c, &[], unit_flagged),
    method(0x14_f0f0, 158, 0x3938_7794_1952_24d3, &[0x14_f118, 0x14_f138, 0x14_f148, 0x14_f16a, 0x14_f17c], respawn_sound),
    method(SET_CONTROLLER, 100, 0x0b40_7648_73da_c1cc, &[0x14_f2be], set_controller),
    method(0x15_02e0, 145, 0x06bb_0fbf_345d_d9be, &[0x15_0301, 0x15_032e], facing_basis),
    method(0x15_0380, 113, 0xfd08_6c2a_7645_f952, &[0x15_03e3], unit_can_respawn),
    method(0x15_0dd0, 92, 0xc6b6_569a_397e_a3f0, &[0x15_0df8, 0x15_0e18, 0x15_0e24], location_blocked),
    method(CAN_INTERACT, 70, 0xde52_05c7_e9da_f94c, &[0x15_1900], can_interact),
    method(0x15_1b80, 136, 0x9951_8a4d_4785_c095, &[0x15_1bef, 0x15_1c04], request_swap),
    method(0x15_1c10, 126, 0xe1ba_c7f2_a289_327a, &[0x15_1c3f, 0x15_1c5b, 0x15_1c7c], request_board),
    method(0x15_2000, 147, 0x9e69_007a_5ac3_4113, &[0x15_2065, 0x15_2085], grant_pickup),
    method(0x15_2140, 144, 0xaaf2_d540_32be_041d, &[0x15_21cc], vehicle_ejection_finished),
    method(PICKUP_FIRST, 111, 0x186f_ca28_bcf8_eeef, &[0x15_22ac], pickup_first),
    method(PICKUP_NEXT, 130, 0x7018_bbf4_4a48_3367, &[0x15_232f], pickup_next),
    method(0x15_2340, 128, 0x30cc_4913_15a1_049d, &[], death_status_update),
    method(0x15_23c0, 140, 0xa2c5_6733_32e7_1d0e, &[0x15_244a], store_persistent_weapons),
    method(0x15_29a0, 168, 0x5a2a_dfcd_0e65_6fcc, &[], find_profile),
    method(0x15_37a0, 73, 0x9abd_9558_eebc_7e21, &[0x15_37d3], format_identifier),
    method(0x18_5ab0, 67, 0x4a4c_40f3_350a_3b77, &[0x18_5ae6], control_initialize),
    method(0x18_5b00, 44, 0xd308_0e47_7fa1_6ed5, &[0x18_5b20], control_reset),
    method(0x18_7130, 171, 0xb2d6_d28c_895f_6bec, &[0x18_71a1], zoom_level),
    method(0x18_7420, 33, 0xfe10_5c18_dcde_0995, &[], speed),
    method(0x18_74b0, 89, 0x5bec_6561_97d1_8779, &[], aim_angles),
    method(0x18_7a40, 25, 0x026f_3772_dc31_71a6, &[], held_buttons),
];

// Operands.

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn stride(c: &CpuAbi, width: u32) -> u32 {
    if c.eflags & 0x400 == 0 {
        width
    } else {
        width.wrapping_neg()
    }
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

/// Stores `value` in the four dwords at `base`.
fn fill4(m: &mut Guest, base: u32, value: u32) -> Fault {
    for i in 0..4 {
        put(m, base, 4 * i, value)?;
    }
    Ok(())
}

fn sx(value: u16) -> u32 {
    value as i16 as u32
}

fn low8(reg: &mut u32, value: u8) {
    *reg = *reg & !0xff | u32::from(value);
}

fn low16(reg: &mut u32, value: u16) {
    *reg = *reg & !0xffff | u32::from(value);
}

/// Pushes `words` in order, then calls `target`.
fn call(c: &mut CpuAbi, m: &mut Guest, words: &[u32], target: u32, resume: u32) -> Step {
    for &word in words {
        push(c, m, word)?;
    }
    m.call(c, target, resume)
}

// Flags.

const CF: u32 = 1;
const PF: u32 = 4;
const AF: u32 = 0x10;
const ZF: u32 = 0x40;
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

/// Runs `op`, keeping CF, as `inc` and `dec` do.
fn keeping_carry<T>(c: &mut CpuAbi, op: impl FnOnce(&mut CpuAbi) -> T) -> T {
    let carry = c.eflags & CF;
    let defined = c.eflags_defined & CF;
    let result = op(c);
    c.eflags = c.eflags & !CF | carry;
    c.eflags_defined = c.eflags_defined & !CF | defined;
    result
}

fn dec(c: &mut CpuAbi, value: u32) -> u32 {
    keeping_carry(c, |c| sub(c, value, 1))
}

/// `add` on words.
fn add16(c: &mut CpuAbi, a: u16, b: u16) -> u16 {
    let (result, carry) = a.overflowing_add(b);
    test16(c, result);
    let overflow = (a ^ result) & (b ^ result) & 0x8000 != 0;
    c.eflags |= u32::from(carry) * CF
        | u32::from((a ^ b ^ result) & 0x10 != 0) * AF
        | u32::from(overflow) * OF;
    c.eflags_defined |= STATUS;
    result
}

/// `inc word`.
fn inc16(c: &mut CpuAbi, value: u16) -> u16 {
    keeping_carry(c, |c| add16(c, value, 1))
}

/// `dec word`.
fn dec16(c: &mut CpuAbi, value: u16) -> u16 {
    keeping_carry(c, |c| cmp16(c, value, 1));
    value.wrapping_sub(1)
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

/// Two- or three-operand `imul`.
fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let lost = wide != i64::from(wide as i32);
    c.eflags = c.eflags & !STATUS | if lost { CF | OF } else { 0 };
    c.eflags_defined = c.eflags_defined & !STATUS | CF | OF;
    wide as u32
}

/// `and reg, 0FFFFh` then `imul reg, stride`: a handle's record offset.
fn record(c: &mut CpuAbi, handle: u32, stride: u32) -> u32 {
    let index = logic(c, handle & 0xffff);
    imul(c, index, stride)
}

/// `jbe` and `ja`.
fn below_or_equal(c: &CpuAbi) -> bool {
    c.eflags & (CF | ZF) != 0
}

/// `lahf` then `test ah, 44h`: PF is clear after an ordered, equal `ucomiss`.
fn parity_of_compare(c: &mut CpuAbi) -> bool {
    let ah = (c.eflags as u8 & 0xd5) | 2;
    c.eax = c.eax & !0xff00 | u32::from(ah) << 8;
    test8(c, ah & 0x44);
    c.eflags & PF != 0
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

fn sse_value(c: &mut CpuAbi, pc: u32, op: SseOp, args: &[u128]) -> Fault<u128> {
    ir::interp::sse_op(&mut c.mxcsr, op, args).map_err(|_| simd_fault(pc))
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

/// The instruction at `pc` on register `n`.
fn sse(c: &mut CpuAbi, pc: u32, op: SseOp, n: usize, operand: u32) -> Fault {
    let a = u128::from_le_bytes(c.xmm[n]);
    c.xmm[n] = sse_value(c, pc, op, &[a, operand.into()])?.to_le_bytes();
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

/// `comiss` or `ucomiss`.
fn compare(c: &mut CpuAbi, pc: u32, op: SseOp, n: usize, operand: u32) -> Fault {
    let a = u128::from_le_bytes(c.xmm[n]);
    let bits = sse_value(c, pc, op, &[a, operand.into()])?;
    c.eflags = c.eflags & !STATUS | (bits as u32 & STATUS);
    c.eflags_defined |= STATUS;
    Ok(())
}

fn comiss_at(c: &mut CpuAbi, m: &Guest, pc: u32, n: usize, base: u32, offset: u32) -> Fault {
    let operand = get(m, base, offset)?;
    compare(c, pc, SseOp::Comiss, n, operand)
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
    // All these instructions wait. A pending #MF precedes the operand read.
    if c.x87.status & ir::x87::SW_ES != 0 {
        return Err(x87_fault(pc));
    }
    let ins = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(c);
    let mut io = Operands { m, fault: None };
    if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
        return Err(io.fault.unwrap_or_else(|| x87_fault(pc)));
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

/// An x87 instruction on the dword at `[esp + offset]`.
fn x87_esp(c: &mut CpuAbi, m: &mut Guest, pc: u32, opcode: [u8; 2], offset: u8) -> Fault {
    let address = at(c.esp, offset.into());
    x87(
        c,
        m,
        pc,
        &[opcode[0], opcode[1], 0x24, offset],
        Some(address),
    )
}

/// A register-only x87 instruction.
fn x87_st(c: &mut CpuAbi, m: &mut Guest, pc: u32, bytes: [u8; 2]) -> Fault {
    x87(c, m, pc, &bytes, None)
}

// The tables' lifecycle.

/// `0x14b4b0`: allocates the players' array and globals.
fn initialize(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x14_b4c4 => {
            c.esi = c.eax;
            logic(c, c.esi);
            if c.esi == 0 {
                return initialize_globals(c, m);
            }
            let words = [c.ebx, c.edi, 0x45_3984, c.esi];
            c.ecx = logic(c, 0);
            c.edx = PLAYER_SIZE;
            c.ebx = 0x10;
            call(c, m, &words, 0x16_b5f0, 0x14_b4e3)
        }
        0x14_b4e3 => {
            let flags = get8(m, c.esi, 0x2a)? | 4;
            put8(m, c.esi, 0x2a, flags)?;
            test8(c, flags);
            c.ebx = pop(c, m)?;
            initialize_globals(c, m)
        }
        0x14_b521 => {
            put16(m, c.esi, 8, 0)?;
            put16(m, c.esi, 0xa, 0)?;
            c.eax = at(c.esi, 0xc);
            c.edx = logic(c, NONE);
            put(m, c.eax, 0, c.edx)?;
            put(m, c.eax, 4, c.edx)?;
            m.set_u32(PLAYER_GLOBALS, c.esi)?;
            put(m, c.eax, 8, c.edx)?;
            c.ecx = logic(c, NONE);
            c.esi = add(c, c.esi, 0x1c);
            put(m, c.eax, 0xc, c.edx)?;
            fill4(m, c.esi, c.ecx)?;
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ecx = pop(c, m)?;
            m.ret(c, 0)
        }
        _ => {
            push(c, m, c.ecx)?;
            c.ecx = m.u32(0x51_0c2c)?;
            c.eax = get(m, c.ecx, 0)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            push(c, m, 0x2210)?;
            c.edi = c.ecx;
            let allocate = get(m, c.eax, 0)?;
            m.call(c, allocate, 0x14_b4c4)
        }
    }
}

fn initialize_globals(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(ARENA_USED)?;
    c.ecx = m.u32(ARENA_BASE)?;
    m.set_u32(PLAYERS, c.esi)?;
    c.esi = at(c.eax, c.ecx);
    c.eax = add(c, c.eax, 0x130);
    m.set_u32(ARENA_USED, c.eax)?;
    push(c, m, ARENA_CRC)?;
    c.edi = 4;
    c.eax = at(c.esp, 0xc);
    put(m, c.esp, 0xc, 0x130)?;
    m.call(c, ARENA_COMMIT, 0x14_b521)
}

/// `0x14b580`: clears the globals for a new map.
fn initialize_for_new_map(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x14_b5ea => m.call(c, OBJECTS_CHANGED, 0x14_b5ef),
        0x14_b5ef => {
            c.edx = m.u32(PLAYER_GLOBALS)?;
            put(m, c.edx, 0x98, c.edi)?;
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            m.ret(c, 0)
        }
        _ => {
            let skip = m.u8(0x4e_d39c)?;
            low8(&mut c.eax, skip);
            test8(c, skip);
            if skip != 0 {
                return m.ret(c, 0);
            }
            c.edx = m.u32(PLAYER_GLOBALS)?;
            c.eax = logic(c, 0);
            push(c, m, c.esi)?;
            c.esi = m.u32(PLAYERS)?;
            push(c, m, c.edi)?;
            c.edi = c.edx;
            c.ecx = 0x4c;
            let step = stride(c, 4);
            while c.ecx != 0 {
                put(m, c.edi, 0, c.eax)?;
                c.edi = at(c.edi, step);
                c.ecx -= 1;
            }
            put16(m, c.edx, 8, 0)?;
            put16(m, c.edx, 0xa, 0)?;
            c.edi = logic(c, NONE);
            c.ecx = at(c.edx, 0xc);
            c.eax = c.edi;
            fill4(m, c.ecx, c.eax)?;
            c.ecx = at(c.edx, 0x1c);
            fill4(m, c.ecx, c.eax)?;
            put16(m, c.edx, 0xa4, c.edi as u16)?;
            put(m, c.edx, 0xac, c.edi)?;
            put16(m, c.edx, 0x9c, 0)?;
            put8(m, c.esi, 0x29, 1)?;
            m.call(c, 0x16_b7a0, 0x14_b5ea)
        }
    }
}

/// `0x14b600`: forgets every user's and controller's player.
fn dispose_from_old_map(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x14_b617 {
        c.eax = m.u32(PLAYER_GLOBALS)?;
        put(m, c.eax, 0, 0)?;
        put16(m, c.eax, 8, 0)?;
        put16(m, c.eax, 0xa, 0)?;
        c.ecx = logic(c, NONE);
        c.edx = at(c.eax, 0xc);
        fill4(m, c.edx, c.ecx)?;
        c.ecx = logic(c, NONE);
        c.eax = add(c, c.eax, 0x1c);
        fill4(m, c.eax, c.ecx)?;
        return m.ret(c, 0);
    }
    let skip = m.u8(0x4e_d39c)?;
    low8(&mut c.eax, skip);
    test8(c, skip);
    if skip != 0 {
        return m.ret(c, 0);
    }
    c.eax = m.u32(PLAYERS)?;
    put8(m, c.eax, 0x29, 0)?;
    m.call(c, OBJECTS_CHANGED, 0x14_b617)
}

/// `0x14b660`: runs a console command when its flag asks.
fn console_command(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    const FRAME: u32 = 0xe4c;
    match pc {
        0x14_b681 => {
            c.edx = at(c.esp, 0xc);
            push(c, m, c.edx)?;
            c.eax = at(c.esp, 4);
            push(c, m, c.eax)?;
            m.call(c, 0x15_2f80, 0x14_b690)
        }
        0x14_b690 => {
            c.esp = add(c, c.esp, FRAME);
            m.ret(c, 4)
        }
        _ => {
            let flags = get8(m, c.esp, 4)?;
            low8(&mut c.eax, flags);
            c.esp = sub(c, c.esp, FRAME);
            test8(c, flags & 8);
            if flags & 8 == 0 {
                c.esp = add(c, c.esp, FRAME);
                return m.ret(c, 4);
            }
            c.eax = at(c.esp, 8);
            push(c, m, c.eax)?;
            c.ecx = at(c.esp, 4);
            push(c, m, c.ecx)?;
            c.edx = at(c.esp, 0x14);
            m.call(c, 0x23_654b, 0x14_b681)
        }
    }
}

/// `inc dword` of the globals' count, then the session's report of player ESI
/// when a session wants one: true when that called out.
fn announce(c: &mut CpuAbi, m: &mut Guest) -> Fault<Option<u32>> {
    let count = get(m, c.eax, 0)?;
    put(m, c.eax, 0, count.wrapping_add(1))?;
    inc(c, count);
    let networked = m.u8(0x4c_f770)?;
    low8(&mut c.eax, networked);
    test8(c, networked);
    if networked != 0 {
        let muted = m.u8(0x4c_f77b)?;
        low8(&mut c.eax, muted);
        test8(c, muted);
        if muted == 0 {
            return m.u32(0x4c_f77c).map(Some);
        }
    }
    Ok(None)
}

/// `0x14bc00`: finds a free player and joins it.
fn add_player(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x14_bc0c => {
            c.esi = c.eax;
            cmp(c, c.esi, NONE);
            if c.esi == NONE {
                return added(c, m);
            }
            let words = [c.ebx, 1, c.esi];
            call(c, m, &words, ENGINE_JOINED, 0x14_bc1c)
        }
        0x14_bc1c => {
            c.ecx = m.u32(PLAYERS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.eax = c.esi;
            c.eax = record(c, c.eax, PLAYER_SIZE);
            put16(m, at(c.eax, c.edx), 0x218, 0)?;
            let quiet = get8(m, c.ebx, 1)?;
            low8(&mut c.eax, quiet);
            test8(c, quiet);
            if quiet != 0 {
                return added(c, m);
            }
            c.eax = m.u32(PLAYER_GLOBALS)?;
            if let Some(session) = announce(c, m)? {
                c.eax = session;
                let words = [c.esi, c.eax];
                return call(c, m, &words, SESSION_JOINED, 0x14_bc68);
            }
            m.call(c, 0x1c_80f0, 0x14_bc6d)
        }
        0x14_bc68 => m.call(c, 0x1c_80f0, 0x14_bc6d),
        0x14_bc6d => {
            c.eax = c.esi;
            m.call(c, 0x15_7be0, 0x14_bc74)
        }
        0x14_bc74 => added(c, m),
        _ => {
            c.edx = m.u32(PLAYERS)?;
            push(c, m, c.esi)?;
            m.call(c, 0x16_b990, 0x14_bc0c)
        }
    }
}

fn added(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = c.esi;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x14bf80`: joins player ESI and tail calls the engine's join.
fn joined(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x14_bf89 => {
            c.eax = m.u32(PLAYER_GLOBALS)?;
            if let Some(session) = announce(c, m)? {
                c.ecx = session;
                let words = [c.esi, c.ecx];
                return call(c, m, &words, SESSION_JOINED, 0x14_bfaf);
            }
            c.eax = c.esi;
            Ok(TransferAbi::jump(JOINED_TAIL))
        }
        0x14_bfaf => {
            c.eax = c.esi;
            Ok(TransferAbi::jump(JOINED_TAIL))
        }
        _ => {
            let words = [c.eax, 0, c.esi];
            call(c, m, &words, ENGINE_JOINED, 0x14_bf89)
        }
    }
}

// Lookups.

/// `0x14ddc0`: whether local user ECX plays.
fn user_is_active(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    low8(&mut c.eax, 0);
    cmp(c, c.ecx, NONE);
    if c.ecx != NONE {
        c.eax = m.u32(PLAYER_GLOBALS)?;
        let player = get(m, at(c.eax, c.ecx.wrapping_mul(4)), 0xc)?;
        cmp(c, player, NONE);
        low8(&mut c.eax, u8::from(player != NONE));
    }
    m.ret(c, 0)
}

/// `0x14de70`: the player of local user ECX.
fn player_of_user(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = logic(c, NONE);
    cmp(c, c.ecx, NONE);
    if c.ecx != NONE {
        c.eax = m.u32(PLAYER_GLOBALS)?;
        c.eax = get(m, at(c.eax, c.ecx.wrapping_mul(4)), 0xc)?;
    }
    m.ret(c, 0)
}

/// `0x14de90`: the player of the unit in ECX.
fn player_of_unit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x14_de97 {
        c.ecx = logic(c, NONE);
        logic(c, c.eax);
        c.eax = if c.eax == 0 {
            c.ecx
        } else {
            get(m, c.eax, 0x13c)?
        };
        return m.ret(c, 0);
    }
    call(c, m, &[3], 0x0b_adc0, 0x14_de97)
}

/// Advances EAX, whose flags are set, to the next live player of `pool`.
/// The mask register is already live if the bitmap read faults.
fn next_player(
    c: &mut CpuAbi,
    m: &Guest,
    pool: u32,
    mask: fn(&mut CpuAbi) -> &mut u32,
) -> Fault<bool> {
    if (c.eax as i32) < 0 {
        return Ok(false);
    }
    c.esi = get(m, pool, 0x38)?;
    cmp(c, c.eax, c.esi);
    if c.eax as i32 >= c.esi as i32 {
        return Ok(false);
    }
    c.edx = get(m, pool, 0x48)?;
    loop {
        c.ecx = logic(c, c.eax & 0x1f);
        let bit = shl(c, 1, c.ecx);
        *mask(c) = bit;
        c.ecx = c.eax;
        c.ecx = shifted_right(c, c.ecx, ((c.ecx as i32) >> 5) as u32, 5);
        let word = get(m, at(c.edx, c.ecx.wrapping_mul(4)), 0)?;
        logic(c, word & bit);
        if word & bit != 0 {
            return Ok(true);
        }
        c.eax = inc(c, c.eax);
        cmp(c, c.eax, c.esi);
        if c.eax as i32 >= c.esi as i32 {
            return Ok(false);
        }
    }
}

/// The record of the player EAX in the pool at EDI, its offset in ECX.
fn player_record(c: &mut CpuAbi, m: &Guest) -> Fault<bool> {
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return Ok(false);
    }
    c.ecx = get(m, c.edi, 0x24)?;
    c.edx = get(m, c.edi, 0x44)?;
    c.ecx = imul(c, c.ecx, c.eax);
    c.ecx = add(c, c.ecx, c.edx);
    Ok(c.ecx != 0)
}

/// `0x14deb0`: writes the first player unit flagged in its body to the
/// argument.
fn unit_flagged(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    c.ebp = m.u32(OBJECTS)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.edi = m.u32(PLAYERS)?;
    c.eax = logic(c, NONE);
    let mut links = 0..0x1_0000;
    loop {
        follow(&mut links, 0x14_dec3)?;
        c.eax = inc(c, c.eax);
        if !next_player(c, m, c.edi, |c| &mut c.ebx)? || !player_record(c, m)? {
            break;
        }
        c.edx = get(m, c.ecx, 0x2c)?;
        cmp(c, c.edx, NONE);
        if c.edx == NONE {
            continue;
        }
        c.esi = get(m, c.ebp, 0x44)?;
        c.edx = logic(c, c.edx & 0xffff);
        c.edx = at(c.edx, c.edx.wrapping_mul(2));
        c.edx = get(m, at(c.esi, c.edx.wrapping_mul(4)), 8)?;
        let flags = get8(m, c.edx, 0x10a)? >> 3;
        low8(&mut c.edx, flags);
        test8(c, flags & 1);
        if flags & 1 == 0 {
            continue;
        }
        c.eax = get(m, c.ecx, 0x2c)?;
        c.ecx = get(m, c.esp, 0x14)?;
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        c.ebp = pop(c, m)?;
        put(m, c.ecx, 0, c.eax)?;
        low8(&mut c.eax, 1);
        c.ebx = pop(c, m)?;
        return m.ret(c, 4);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low8(&mut c.eax, 0);
    test8(c, 0);
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

/// Spends one of `links` at `at`. A walk retail never leaves, around records
/// that call nothing, faults instead of hanging the host.
fn follow(links: &mut std::ops::Range<u32>, at: u32) -> Fault {
    links.next().map(drop).ok_or(GuestFault {
        addr: at,
        len: 4,
        access: Access::Read,
        reason: FaultReason::InvalidOperation,
    })
}

// Respawn and controllers.

/// `0x14f0f0`: plays the respawn sound of player EAX, at most every 250 ms.
fn respawn_sound(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    const NEXT: u32 = 0x55_e738;
    match pc {
        0x14_f118 => {
            c.ebp = c.eax;
            let next = m.u32(NEXT)?;
            cmp(c, c.ebp, next);
            if below_or_equal(c) {
                return respawn_leave(c, m);
            }
            push(c, m, c.ebx)?;
            push(c, m, 0)?;
            c.ebx = at(c.esp, 0x10);
            c.eax = c.esi;
            put(m, c.esp, 0x10, NONE)?;
            m.call(c, 0x14_f040, 0x14_f138)
        }
        0x14_f138 => {
            c.eax = get(m, c.esp, 0xc)?;
            let words = [1, 0, c.eax];
            c.ecx = c.esi;
            call(c, m, &words, 0x14_ef00, 0x14_f148)
        }
        0x14_f148 => {
            cmp(c, c.eax, NONE);
            let found = c.eax != NONE;
            c.ebx = pop(c, m)?;
            if !found {
                return respawn_timed(c, m);
            }
            c.ecx = m.u32(0x4e_0350)?;
            c.esi = get(m, c.ecx, 0x104)?;
            c.edx = c.eax;
            c.edx = imul(c, c.edx, 0x34);
            c.edx = add(c, c.edx, c.esi);
            c.esi = at(c.esp, 8);
            m.call(c, 0x11_bed0, 0x14_f16a)
        }
        0x14_f16a => {
            c.eax = get(m, c.esp, 0xc)?;
            cmp16(c, c.eax as u16, 0xffff);
            if c.eax as u16 == 0xffff {
                return respawn_timed(c, m);
            }
            c.eax = sx(c.eax as u16);
            m.call(c, 0x03_f500, 0x14_f17c)
        }
        0x14_f17c => respawn_timed(c, m),
        _ => {
            c.ecx = m.u32(PLAYERS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.esp = sub(c, c.esp, 8);
            push(c, m, c.esi)?;
            c.esi = c.eax;
            c.eax = record(c, c.eax, PLAYER_SIZE);
            let state = get16(m, at(c.eax, c.edx), 0x28)?;
            cmp16(c, state, 0xffff);
            if state == 0xffff {
                c.esi = pop(c, m)?;
                c.esp = add(c, c.esp, 8);
                return m.ret(c, 0);
            }
            push(c, m, c.ebp)?;
            m.call(c, 0x33_14b0, 0x14_f118)
        }
    }
}

fn respawn_timed(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebp = add(c, c.ebp, 0xfa);
    m.set_u32(0x55_e738, c.ebp)?;
    respawn_leave(c, m)
}

fn respawn_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebp = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 0)
}

/// `0x14f270(player, controller)`: gives the player that controller.
fn set_controller(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x14_f2be {
        c.eax = m.u32(PLAYER_GLOBALS)?;
        put(m, c.esi, 0x24, c.edi)?;
        put(m, at(c.eax, c.edi.wrapping_mul(4)), 0x1c, c.ebx)?;
        let count = get16(m, c.eax, 0xa)?;
        put16(m, c.eax, 0xa, count.wrapping_add(1))?;
        inc16(c, count);
        return controller_leave(c, m);
    }
    c.eax = m.u32(PLAYERS)?;
    c.ecx = get(m, c.eax, 0x44)?;
    push(c, m, c.ebx)?;
    c.ebx = get(m, c.esp, 8)?;
    push(c, m, c.esi)?;
    c.esi = c.ebx;
    c.esi = record(c, c.esi, PLAYER_SIZE);
    c.esi = add(c, c.esi, c.ecx);
    c.ecx = get(m, c.esi, 0x24)?;
    push(c, m, c.edi)?;
    c.edi = get(m, c.esp, 0x14)?;
    cmp(c, c.ecx, c.edi);
    if c.ecx == c.edi {
        return controller_leave(c, m);
    }
    c.edx = logic(c, NONE);
    cmp(c, c.edi, c.edx);
    if c.edi != c.edx {
        let words = [c.edx, c.ebx];
        return call(c, m, &words, SET_CONTROLLER, 0x14_f2be);
    }
    c.eax = m.u32(PLAYER_GLOBALS)?;
    put(m, at(c.eax, c.ecx.wrapping_mul(4)), 0x1c, c.edx)?;
    let count = get16(m, c.eax, 0xa)?;
    put16(m, c.eax, 0xa, count.wrapping_sub(1))?;
    dec16(c, count);
    c.edi = pop(c, m)?;
    put(m, c.esi, 0x24, c.edx)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

fn controller_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1502e0`: a basis at ESI from the facing at EAX, or the one at EDI, or
/// the world's forward.
fn facing_basis(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x15_0301 => {
            c.xmm[1] = c.xmm[0];
            c.xmm[0] = [0; 16];
            let zero = lane(c, 0);
            compare(c, 0x15_0307, SseOp::Ucomiss, 1, zero)?;
            if parity_of_compare(c) {
                return basis_finish(c, m);
            }
            c.edx = get(m, c.edi, 0)?;
            c.ecx = c.esi;
            put(m, c.ecx, 0, c.edx)?;
            c.eax = get(m, c.edi, 4)?;
            put(m, c.ecx, 4, c.eax)?;
            c.edx = get(m, c.edi, 8)?;
            put(m, c.ecx, 8, c.edx)?;
            c.eax = c.esi;
            store(c, m, c.esi, 8, 0)?;
            m.call(c, NORMALIZE, 0x15_032e)
        }
        0x15_032e => {
            let zero = m.u32(0x45_dbd8)?;
            compare(c, 0x15_032e, SseOp::Ucomiss, 0, zero)?;
            c.xmm[0] = [0; 16];
            if !parity_of_compare(c) {
                c.eax = m.u32(0x46_87a8)?;
                c.edx = get(m, c.eax, 0)?;
                c.ecx = c.esi;
                put(m, c.ecx, 0, c.edx)?;
                c.edx = get(m, c.eax, 4)?;
                put(m, c.ecx, 4, c.edx)?;
                c.eax = get(m, c.eax, 8)?;
                put(m, c.ecx, 8, c.eax)?;
            }
            basis_finish(c, m)
        }
        _ => {
            c.edx = get(m, c.eax, 0)?;
            c.xmm[0] = [0; 16];
            c.ecx = c.esi;
            put(m, c.ecx, 0, c.edx)?;
            c.edx = get(m, c.eax, 4)?;
            put(m, c.ecx, 4, c.edx)?;
            c.eax = get(m, c.eax, 8)?;
            put(m, c.ecx, 8, c.eax)?;
            c.eax = c.esi;
            store(c, m, c.esi, 8, 0)?;
            m.call(c, NORMALIZE, 0x15_0301)
        }
    }
}

fn basis_finish(c: &mut CpuAbi, m: &mut Guest) -> Step {
    load(c, m, 1, c.esi, 0)?;
    c.xmm[2] = c.xmm[0];
    sse_at(c, m, 0x15_035c, SseOp::SubSs, 2, c.esi, 4)?;
    store(c, m, c.esi, 0xc, 2)?;
    store(c, m, c.esi, 0x10, 1)?;
    store(c, m, c.esi, 0x14, 0)?;
    m.ret(c, 0)
}

/// `0x150380`: whether player EAX's unit can respawn where it is.
fn unit_can_respawn(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x15_03e3 {
        let busy = c.eax as u8;
        test8(c, busy);
        if busy != 0 {
            return respawn_refused(c, m);
        }
        c.esi = pop(c, m)?;
        low8(&mut c.eax, 1);
        c.ebx = pop(c, m)?;
        return m.ret(c, 0);
    }
    c.ecx = m.u32(PLAYERS)?;
    c.edx = get(m, c.ecx, 0x44)?;
    c.eax = record(c, c.eax, PLAYER_SIZE);
    c.eax = add(c, c.eax, c.edx);
    c.ecx = c.eax;
    c.edx = get(m, c.ecx, 0x2c)?;
    low8(&mut c.eax, 0);
    cmp(c, c.edx, NONE);
    if c.edx == NONE {
        return m.ret(c, 0);
    }
    push(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    c.esi = m.u32(OBJECTS)?;
    c.esi = get(m, c.esi, 0x44)?;
    c.ecx = c.edx;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx = at(c.ecx, c.ecx.wrapping_mul(2));
    c.esi = at(c.esi, c.ecx.wrapping_mul(4));
    let kind = get8(m, c.esi, 3)?;
    low8(&mut c.ecx, kind);
    c.ebx = shl(c, 1, c.ecx);
    test8(c, c.ebx as u8 & 1);
    if c.ebx & 1 == 0 {
        c.esi = pop(c, m)?;
        c.ebx = pop(c, m)?;
        return m.ret(c, 0);
    }
    c.esi = get(m, c.esi, 8)?;
    let parent = get(m, c.esi, 0x14)?;
    cmp(c, parent, NONE);
    if parent != NONE {
        return respawn_refused(c, m);
    }
    let state = get8(m, c.esi, 0x3dc)?;
    cmp8(c, state, 1);
    if state != 1 {
        return respawn_refused(c, m);
    }
    c.eax = c.edx;
    m.call(c, 0x0e_4050, 0x15_03e3)
}

fn respawn_refused(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low8(&mut c.eax, 0);
    test8(c, 0);
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x150dd0`: whether player EAX's unit has no room to appear.
fn location_blocked(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x15_0df8 => {
            cmp16(c, c.eax as u16, 0xffff);
            if c.eax as u16 == 0xffff {
                return location_answer(c, m, 1);
            }
            c.edx = m.u32(OPTIONS)?;
            let engine = get(m, c.edx, 8)?;
            cmp(c, engine, 2);
            if engine == 2 {
                return location_clear(c, m);
            }
            c.esi = get(m, c.esi, 0x2c)?;
            c.eax = c.esi;
            m.call(c, 0x0c_be60, 0x15_0e18)
        }
        0x15_0e18 => {
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                return location_clear(c, m);
            }
            c.eax = c.esi;
            m.call(c, 0x0c_d660, 0x15_0e24)
        }
        0x15_0e24 => {
            let free = c.eax as u8;
            test8(c, free);
            if free == 0 {
                return location_answer(c, m, 1);
            }
            location_clear(c, m)
        }
        _ => {
            c.ecx = m.u32(PLAYERS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.eax = record(c, c.eax, PLAYER_SIZE);
            push(c, m, c.esi)?;
            push(c, m, 0)?;
            c.eax = add(c, c.eax, c.edx);
            push(c, m, NONE)?;
            c.esi = c.eax;
            c.eax = get(m, c.esi, 0x2c)?;
            let words = [NONE, c.eax];
            call(c, m, &words, 0x0c_deb0, 0x15_0df8)
        }
    }
}

fn location_clear(c: &mut CpuAbi, m: &mut Guest) -> Step {
    test8(c, 0);
    location_answer(c, m, 0)
}

fn location_answer(c: &mut CpuAbi, m: &mut Guest, blocked: u8) -> Step {
    low8(&mut c.eax, blocked);
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

// Interaction and pickups.

/// `0x1518f0`: whether the object of interaction EAX has a type in the mask.
fn can_interact(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x15_1900 {
        logic(c, c.eax);
        if c.eax == 0 {
            c.esi = pop(c, m)?;
            low8(&mut c.eax, c.ebx as u8);
            c.ebx = pop(c, m)?;
            return m.ret(c, 4);
        }
        c.edx = m.u32(OBJECTS)?;
        c.eax = get(m, c.edx, 0x44)?;
        c.esi = logic(c, c.esi & 0xffff);
        c.ecx = at(c.esi, c.esi.wrapping_mul(2));
        let kind = get8(m, at(c.eax, c.ecx.wrapping_mul(4)), 3)?;
        low8(&mut c.ecx, kind);
        c.eax = get(m, c.esp, 0xc)?;
        c.edx = shl(c, 1, c.ecx);
        c.esi = pop(c, m)?;
        c.ebx = pop(c, m)?;
        let found = logic(c, c.edx & c.eax) != 0;
        low8(&mut c.eax, u8::from(found));
        return m.ret(c, 4);
    }
    push(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    c.esi = get(m, c.eax, 4)?;
    push(c, m, NONE)?;
    c.eax = c.esi;
    low8(&mut c.ebx, 0);
    test8(c, 0);
    m.call(c, 0x0b_ae20, 0x15_1900)
}

/// `0x151b80`: asks for player EAX's unit to swap the weapon in the hand CL
/// picks.
fn request_swap(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x15_1bef => {
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            low8(&mut c.eax, 1);
            c.edi = pop(c, m)?;
            m.ret(c, 0)
        }
        0x15_1c04 => swap_leave(c, m),
        _ => {
            c.edx = m.u32(PLAYERS)?;
            c.eax = record(c, c.eax, PLAYER_SIZE);
            push(c, m, c.edi)?;
            let records = get(m, c.edx, 0x44)?;
            c.eax = add(c, c.eax, records);
            c.edx = c.eax;
            c.edi = get(m, c.edx, 0x2c)?;
            low8(&mut c.eax, 0);
            cmp(c, c.edi, NONE);
            if c.edi == NONE {
                c.edi = pop(c, m)?;
                return m.ret(c, 0);
            }
            push(c, m, c.ebx)?;
            c.ebx = logic(c, 0);
            let primary = c.ecx as u8 == 0;
            test8(c, c.ecx as u8);
            low8(&mut c.ebx, u8::from(primary));
            push(c, m, c.esi)?;
            c.esi = m.u32(OBJECTS)?;
            c.esi = get(m, c.esi, 0x44)?;
            c.edx = c.edi;
            c.edx = logic(c, c.edx & 0xffff);
            c.edx = at(c.edx, c.edx.wrapping_mul(2));
            c.edx = get(m, at(c.esi, c.edx.wrapping_mul(4)), 8)?;
            let slot = get8(m, at(c.edx, c.ebx), 0x212)? as i8 as u16;
            low16(&mut c.esi, slot);
            cmp16(c, slot, 0xffff);
            if slot == 0xffff {
                return swap_leave(c, m);
            }
            c.esi = sx(slot);
            let weapon = get(m, at(c.edx, c.esi.wrapping_mul(4)), 0x218)?;
            cmp(c, weapon, NONE);
            if weapon == NONE {
                return swap_leave(c, m);
            }
            c.eax = m.u32(OPTIONS)?;
            let session = get8(m, c.eax, 0xc)?;
            cmp8(c, session, 4);
            push(c, m, c.edi)?;
            if session == 4 {
                return m.call(c, 0x0a_9030, 0x15_1bef);
            }
            let hand = if c.ecx as u8 != 0 { 0xffff_fff6 } else { 0 };
            c.ecx = add(c, hand, 0x13);
            m.call(c, 0x0e_68c0, 0x15_1c04)
        }
    }
}

fn swap_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.edi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x151c10`: asks for player EAX's unit to board the interaction at ECX.
fn request_board(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x15_1c3f => {
            let allowed = c.eax as u8;
            test8(c, allowed);
            if allowed == 0 {
                return board_leave(c, m, c.ebx as u8);
            }
            c.edx = m.u32(OPTIONS)?;
            let session = get8(m, c.edx, 0xc)?;
            cmp8(c, session, 4);
            c.eax = get(m, c.esi, 4)?;
            if session == 4 {
                c.esi = get(m, c.edi, 0x2c)?;
                return call(c, m, &[c.eax], 0x0a_90e0, 0x15_1c5b);
            }
            c.ecx = get(m, c.edi, 0x2c)?;
            c.edi = at(c.esp, 0xc);
            put(m, c.esp, 0xc, 0x21)?;
            put(m, c.esp, 0x10, c.ecx)?;
            m.call(c, 0x0e_6900, 0x15_1c7c)
        }
        0x15_1c5b | 0x15_1c7c => board_leave(c, m, 1),
        _ => {
            c.eax = logic(c, c.eax & 0xffff);
            c.esp = sub(c, c.esp, 0x20);
            c.eax = imul(c, c.eax, PLAYER_SIZE);
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            c.ecx = m.u32(PLAYERS)?;
            let records = get(m, c.ecx, 0x44)?;
            c.eax = add(c, c.eax, records);
            low8(&mut c.ebx, 0);
            test8(c, 0);
            let kind = get16(m, c.esi, 0)?;
            cmp16(c, kind, 8);
            push(c, m, c.edi)?;
            c.edi = c.eax;
            if kind != 8 {
                return board_leave(c, m, c.ebx as u8);
            }
            push(c, m, 2)?;
            c.eax = c.esi;
            m.call(c, CAN_INTERACT, 0x15_1c3f)
        }
    }
}

fn board_leave(c: &mut CpuAbi, m: &mut Guest, asked: u8) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    low8(&mut c.eax, asked);
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x20);
    m.ret(c, 0)
}

/// `0x152000(amount)`: adds to player EAX's pickup count of slot SI.
fn grant_pickup(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if matches!(pc, 0x15_2065 | 0x15_2085) {
        return grant(c, m);
    }
    c.edx = m.u32(PLAYERS)?;
    c.ecx = c.eax;
    c.ecx = record(c, c.ecx, PLAYER_SIZE);
    push(c, m, c.edi)?;
    let records = get(m, c.edx, 0x44)?;
    c.ecx = add(c, c.ecx, records);
    test16(c, c.esi as u16);
    if c.esi as u16 == 0 {
        c.edx = get(m, c.ecx, 0x2c)?;
        c.edi = m.u32(OBJECTS)?;
        c.edi = get(m, c.edi, 0x44)?;
        c.edx = logic(c, c.edx & 0xffff);
        c.edx = at(c.edx, c.edx.wrapping_mul(2));
        c.edx = get(m, at(c.edi, c.edx.wrapping_mul(4)), 8)?;
        c.edx = get(m, c.edx, 0x134)?;
        c.edx >>= 3;
        test8(c, c.edx as u8 & 1);
        if c.edx & 1 != 0 {
            low8(&mut c.eax, 0);
            test8(c, 0);
            c.edi = pop(c, m)?;
            return m.ret(c, 4);
        }
    }
    c.edx = sx(c.esi as u16);
    let slot = at(c.ecx, c.edx.wrapping_mul(2));
    let held = get16(m, slot, 0x198)?;
    cmp16(c, held, 0);
    c.edi = at(slot, 0x198);
    if held == 0 {
        return call(c, m, &[c.esi], PICKUP_FIRST, 0x15_2065);
    }
    c.ecx = m.u32(OPTIONS)?;
    let engine = get(m, c.ecx, 8)?;
    cmp(c, engine, 2);
    if engine != 2 {
        return call(c, m, &[c.esi], PICKUP_NEXT, 0x15_2085);
    }
    grant(c, m)
}

fn grant(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let amount = get16(m, c.esp, 8)?;
    low16(&mut c.edx, amount);
    let held = get16(m, c.edi, 0)?;
    put16(m, c.edi, 0, held.wrapping_add(amount))?;
    add16(c, held, amount);
    low8(&mut c.eax, 1);
    c.edi = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x152140`: ends the ejection of the unit of player ECX.
fn vehicle_ejection_finished(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x15_21cc {
        return ejection_leave(c, m);
    }
    c.eax = m.u32(OPTIONS)?;
    let session = get8(m, c.eax, 0xc)?;
    low8(&mut c.edx, session);
    c.esp = sub(c, c.esp, 8);
    cmp8(c, session, 4);
    if session == 4 {
        return ejection_leave(c, m);
    }
    c.edx = m.u32(PLAYERS)?;
    c.eax = c.ecx;
    c.eax = record(c, c.eax, PLAYER_SIZE);
    push(c, m, c.esi)?;
    c.esi = get(m, c.edx, 0x44)?;
    c.edx = m.u32(0x51_0c54)?;
    let player = at(c.eax, c.esi);
    let flags = get8(m, player, 3)? | 8;
    put8(m, player, 3, flags)?;
    test8(c, flags);
    c.edx = sx(get16(m, c.edx, 2)?);
    c.eax = add(c, c.eax, c.esi);
    sse(c, 0x15_2178, SseOp::Cvtsi2ss, 0, c.edx)?;
    let scale = m.u32(0x45_dc0c)?;
    sse(c, 0x15_217c, SseOp::MulSs, 0, scale)?;
    store(c, m, c.esp, 4, 0)?;
    x87_esp(c, m, 0x15_218a, [0xd9, 0x44], 4)?;
    x87_esp(c, m, 0x15_218e, [0xdb, 0x5c], 8)?;
    let ticks = get16(m, c.esp, 8)?;
    low16(&mut c.edx, ticks);
    put16(m, c.eax, 0x180, ticks)?;
    c.eax = m.u32(0x4e_9ae8)?;
    c.edx = get(m, c.eax, 0xc14)?;
    c.esi = m.u32(at(0x55_e4d0, c.edx.wrapping_mul(4)))?;
    logic(c, c.esi);
    let listed = c.esi != 0;
    c.esi = pop(c, m)?;
    if !listed {
        return ejection_leave(c, m);
    }
    c.ecx = sx(c.ecx as u16);
    c.eax = get(m, at(c.eax, c.ecx.wrapping_mul(4)), 0x2c)?;
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return ejection_leave(c, m);
    }
    let words = [0x100, c.eax];
    call(c, m, &words, DETACH, 0x15_21cc)
}

fn ejection_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = add(c, c.esp, 8);
    m.ret(c, 0)
}

/// `0x152240(slot)`: the first pickup of a slot marks player EAX's unit.
fn pickup_first(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x15_22ac {
        return m.ret(c, 4);
    }
    let slot = get16(m, c.esp, 4)?;
    cmp16(c, slot, 0);
    if slot != 0 {
        return m.ret(c, 4);
    }
    c.ecx = m.u32(PLAYERS)?;
    c.edx = get(m, c.ecx, 0x44)?;
    c.eax = logic(c, c.eax & 0xffff);
    load(c, m, 0, 0x45_dc20, 0)?;
    c.eax = imul(c, c.eax, PLAYER_SIZE);
    c.eax = get(m, at(c.eax, c.edx), 0x2c)?;
    c.edx = m.u32(OBJECTS)?;
    c.ecx = get(m, c.edx, 0x44)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = at(c.eax, c.eax.wrapping_mul(2));
    c.eax = shl(c, c.eax, 2);
    c.ecx = get(m, at(c.ecx, c.eax), 8)?;
    let flags = get(m, c.ecx, 0x134)? | 8;
    put(m, c.ecx, 0x134, flags)?;
    logic(c, flags);
    store(c, m, c.ecx, 0x2b8, 0)?;
    c.edx = get(m, c.edx, 0x44)?;
    c.eax = get(m, at(c.edx, c.eax), 8)?;
    c.eax = get(m, c.eax, 0xd4)?;
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return m.ret(c, 4);
    }
    let words = [0x80_0000, c.eax];
    call(c, m, &words, DETACH, 0x15_22ac)
}

/// `0x1522b0(slot)`: a later pickup of a slot marks player EAX's unit.
fn pickup_next(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x15_232f {
        return m.ret(c, 4);
    }
    let slot = get16(m, c.esp, 4)?;
    cmp16(c, slot, 0);
    if slot != 0 {
        return m.ret(c, 4);
    }
    c.ecx = m.u32(PLAYERS)?;
    c.edx = get(m, c.ecx, 0x44)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = imul(c, c.eax, PLAYER_SIZE);
    c.eax = get(m, at(c.eax, c.edx), 0x2c)?;
    c.edx = m.u32(OBJECTS)?;
    load(c, m, 0, 0x45_dc20, 0)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.ecx = at(c.eax, c.eax.wrapping_mul(2));
    c.eax = get(m, c.edx, 0x44)?;
    c.ecx = shl(c, c.ecx, 2);
    c.eax = get(m, at(c.eax, c.ecx), 8)?;
    push(c, m, c.esi)?;
    c.esi = get(m, c.eax, 0x134)?;
    c.esi = logic(c, c.esi | 8);
    put(m, c.eax, 0x134, c.esi)?;
    c.esi = logic(c, c.esi | 0x10);
    put(m, c.eax, 0x134, c.esi)?;
    store(c, m, c.eax, 0x2b8, 0)?;
    c.edx = get(m, c.edx, 0x44)?;
    c.ecx = get(m, at(c.edx, c.ecx), 8)?;
    c.eax = get(m, c.ecx, 0xd4)?;
    cmp(c, c.eax, NONE);
    let attached = c.eax != NONE;
    c.esi = pop(c, m)?;
    if !attached {
        return m.ret(c, 4);
    }
    let words = [0x80_0000, c.eax];
    call(c, m, &words, DETACH, 0x15_232f)
}

/// `0x152340`: whether every player is dead, and whether any can respawn.
fn death_status_update(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    c.ebp = m.u32(PLAYER_GLOBALS)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.edi = m.u32(PLAYERS)?;
    put8(m, c.ebp, 4, 1)?;
    put8(m, c.ebp, 5, 0)?;
    c.eax = logic(c, NONE);
    let mut links = 0..0x1_0000;
    loop {
        follow(&mut links, 0x15_2360)?;
        c.eax = inc(c, c.eax);
        if !next_player(c, m, c.edi, |c| &mut c.ebx)? || !player_record(c, m)? {
            break;
        }
        let unit = get(m, c.ecx, 0x2c)?;
        cmp(c, unit, NONE);
        if unit != NONE {
            put8(m, c.ebp, 4, 0)?;
            continue;
        }
        let flags = get8(m, c.ecx, 2)? & 8;
        test8(c, flags);
        if flags != 0 {
            put8(m, c.ebp, 4, 0)?;
        } else {
            put8(m, c.ebp, 5, 1)?;
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x1523c0`: hands each player's starting profile to its weapon store.
fn store_persistent_weapons(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x15_244a {
        push(c, m, c.ebp)?;
        c.ebp = c.esp;
        c.esp = logic(c, c.esp & 0xffff_fff8);
        c.esp = sub(c, c.esp, 0x90);
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.ebp = m.u32(PLAYERS)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.ebx = logic(c, NONE);
    }
    c.eax = at(c.ebx, 1);
    logic(c, c.eax);
    let found = next_player(c, m, c.ebp, |c| &mut c.edi)?;
    if found {
        cmp(c, c.eax, NONE);
    }
    if !found || c.eax == NONE {
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        c.ebp = pop(c, m)?;
        c.ebx = pop(c, m)?;
        c.esp = c.ebp;
        c.ebp = pop(c, m)?;
        return m.ret(c, 0);
    }
    c.ecx = get(m, c.ebp, 0x24)?;
    c.ebx = get(m, c.ebp, 0x44)?;
    c.ecx = imul(c, c.ecx, c.eax);
    c.edx = sx(get16(m, c.ecx, c.ebx)?);
    c.ecx = add(c, c.ecx, c.ebx);
    c.edx = shl(c, c.edx, 0x10);
    c.edx = logic(c, c.edx | c.eax);
    c.esi = at(c.ecx, 0xd4);
    c.ebx = c.eax;
    c.ecx = 0x24;
    c.edi = at(c.esp, 0x10);
    push(c, m, c.edx)?;
    c.eax = at(c.esp, 0x14);
    let step = stride(c, 4);
    while c.ecx != 0 {
        let word = get(m, c.esi, 0)?;
        put(m, c.edi, 0, word)?;
        c.esi = at(c.esi, step);
        c.edi = at(c.edi, step);
        c.ecx -= 1;
    }
    m.call(c, 0x14_be90, 0x15_244a)
}

/// `0x1529a0`: the game variant's starting profile matching player EAX's name.
fn find_profile(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ecx)?;
    c.ecx = m.u32(PLAYERS)?;
    c.edx = get(m, c.ecx, 0x44)?;
    c.eax = record(c, c.eax, PLAYER_SIZE);
    c.eax = add(c, c.eax, c.edx);
    c.edx = m.u32(0x4e_0350)?;
    c.ecx = c.eax;
    c.eax = get(m, c.edx, 0x100)?;
    logic(c, c.eax);
    put8(m, c.esp, 3, 0)?;
    if c.eax as i32 > 0 {
        c.edx = get(m, c.edx, 0x104)?;
        c.eax = 1;
        let kind = get16(m, c.edx, 0x2c)?;
        cmp16(c, kind, 1);
        if kind == 1 {
            put8(m, c.esp, 3, 1)?;
        }
    }
    push(c, m, c.ebx)?;
    c.ebx = m.u32(OPTIONS)?;
    push(c, m, c.ebp)?;
    push(c, m, c.esi)?;
    c.ebp = logic(c, 0);
    push(c, m, c.edi)?;
    c.eax = at(c.ecx, 4);
    c.ebx = add(c, c.ebx, 0x2dc);
    loop {
        c.ecx = 0xc;
        c.edi = c.eax;
        c.esi = at(c.ebx, 0xe);
        c.edx = logic(c, 0);
        let step = stride(c, 1);
        while c.ecx != 0 {
            let (a, b) = (get8(m, c.esi, 0)?, get8(m, c.edi, 0)?);
            cmp8(c, a, b);
            c.esi = at(c.esi, step);
            c.edi = at(c.edi, step);
            c.ecx -= 1;
            if a != b {
                // `sbb edx, edx; sbb edx, -1`: the order of the names.
                c.edx = if a < b { NONE } else { 1 };
                break;
            }
        }
        logic(c, c.edx);
        if c.edx == 0 {
            break;
        }
        c.ebp = inc(c, c.ebp);
        c.ebx = add(c, c.ebx, 0xe4);
        cmp(c, c.ebp, 0x10);
        if c.ebp as i32 >= 0x10 {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.eax = logic(c, 0);
            c.ebx = pop(c, m)?;
            c.ecx = pop(c, m)?;
            return m.ret(c, 0);
        }
    }
    let first = get8(m, c.esp, 0x13)?;
    low8(&mut c.ecx, first);
    c.eax = logic(c, 0);
    test8(c, first);
    low8(&mut c.eax, u8::from(first != 0));
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.eax = imul(c, c.eax, 0x1c);
    c.eax = at(at(c.eax, c.ebx), 0xac);
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x1537a0(bytes)`: prints twelve bytes as colon separated hex.
fn format_identifier(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    const BUFFER: u32 = 0x55_eb88;
    if pc == 0x15_37d3 {
        c.esp = add(c, c.esp, 0x10);
        c.esi = inc(c, c.esi);
        c.edi = add(c, c.edi, 3);
        c.ebx = dec(c, c.ebx);
        if c.ebx == 0 {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.eax = BUFFER;
            c.ebx = pop(c, m)?;
            return m.ret(c, 4);
        }
    } else {
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.ebp = get(m, c.esp, 0xc)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.esi = logic(c, 0);
        c.edi = BUFFER;
        c.ebx = 0xc;
    }
    c.edx = get8(m, c.esi, c.ebp)?.into();
    cmp(c, c.esi, 0xb);
    let separator = u8::from(c.esi == 0xb).wrapping_sub(1) & 0x3a;
    c.eax = logic(c, separator.into());
    c.ecx = separator as i8 as u32;
    let words = [c.ecx, c.edx, 0x45_3910, c.edi];
    call(c, m, &words, 0x32_0795, 0x15_37d3)
}

// Player control.

/// `0x185ab0`: allocates the control state.
fn control_initialize(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x18_5ae6 {
        c.edi = pop(c, m)?;
        m.set_u32(CONTROLS, c.esi)?;
        put8(m, c.esi, 0, 0)?;
        c.esi = pop(c, m)?;
        c.ecx = pop(c, m)?;
        return m.ret(c, 0);
    }
    push(c, m, c.ecx)?;
    c.eax = m.u32(ARENA_USED)?;
    c.ecx = m.u32(ARENA_BASE)?;
    push(c, m, c.esi)?;
    c.esi = at(c.eax, c.ecx);
    c.eax = add(c, c.eax, 0x264);
    push(c, m, c.edi)?;
    m.set_u32(ARENA_USED, c.eax)?;
    push(c, m, ARENA_CRC)?;
    c.edi = 4;
    c.eax = at(c.esp, 0xc);
    put(m, c.esp, 0xc, 0x264)?;
    m.call(c, ARENA_COMMIT, 0x18_5ae6)
}

/// `0x185b00`: clears every user's controls.
fn control_reset(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x18_5b20 {
        c.esi = inc(c, c.esi);
        cmp(c, c.esi, 4);
        if c.esi as i32 >= 4 {
            put8(m, c.edi, 0, 1)?;
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            return m.ret(c, 0);
        }
    } else {
        push(c, m, c.esi)?;
        c.esi = logic(c, 0);
        push(c, m, c.edi)?;
        c.edi = m.u32(CONTROLS)?;
        for offset in [8, 4, 0xc, 0x10] {
            put(m, c.edi, offset, c.esi)?;
        }
    }
    c.ecx = logic(c, NONE);
    c.eax = c.esi;
    m.call(c, 0x18_72d0, 0x18_5b20)
}

/// `0x187130`: the zoom level of user EAX's unit, within its limits.
fn zoom_level(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x18_71a1 {
        let one = m.u32(0x45_dbc0)?;
        compare(c, 0x18_71a1, SseOp::Ucomiss, 0, one)?;
        let differs = parity_of_compare(c);
        c.ebx = pop(c, m)?;
        if differs {
            load(c, m, 1, c.esp, 0)?;
            sse_reg(c, 0x18_71b4, SseOp::DivSs, 1, 0)?;
            c.xmm[0] = c.xmm[1];
            comiss_at(c, m, 0x18_71bb, 0, 0x45_e25c, 0)?;
            if !below_or_equal(c) {
                load(c, m, 1, 0x45_e258, 0)?;
                let value = lane(c, 0);
                compare(c, 0x18_71cc, SseOp::Comiss, 1, value)?;
                if !below_or_equal(c) {
                    return zoom_leave(c, m);
                }
            }
        }
        load(c, m, 0, c.esp, 4)?;
        return zoom_leave(c, m);
    }
    c.ecx = m.u32(CONTROLS)?;
    c.eax = imul(c, c.eax, CONTROL_SIZE);
    load(c, m, 0, 0x54_e854, 0)?;
    c.ecx = at(at(c.eax, c.ecx), 0x14);
    c.eax = get(m, c.ecx, 0)?;
    c.esp = sub(c, c.esp, 8);
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return zoom_leave(c, m);
    }
    push(c, m, c.ebx)?;
    let weapon = get16(m, c.ecx, 0x2e)?;
    low16(&mut c.ebx, weapon);
    c.ecx = c.eax;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.edx = at(c.ecx, c.ecx.wrapping_mul(2));
    c.ecx = m.u32(OBJECTS)?;
    c.ecx = get(m, c.ecx, 0x44)?;
    c.edx = get(m, at(c.ecx, c.edx.wrapping_mul(4)), 8)?;
    c.ecx = get(m, c.edx, 0)?;
    c.edx = m.u32(TAGS)?;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    c.ecx = get(m, at(c.ecx, c.edx), 8)?;
    load(c, m, 0, c.ecx, 0xcc)?;
    store(c, m, c.esp, 4, 0)?;
    store(c, m, c.esp, 8, 0)?;
    m.call(c, 0x0c_8880, 0x18_71a1)
}

fn zoom_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = add(c, c.esp, 8);
    m.ret(c, 0)
}

/// `0x187420`: the greater of user EAX's two speeds, in XMM0.
fn speed(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(CONTROLS)?;
    c.eax = imul(c, c.eax, CONTROL_SIZE);
    load(c, m, 0, at(c.eax, c.ecx), 0x74)?;
    c.eax = add(c, c.eax, c.ecx);
    comiss_at(c, m, 0x18_7434, 0, c.eax, 0x78)?;
    if below_or_equal(c) {
        load(c, m, 0, c.eax, 0x78)?;
    }
    m.ret(c, 0)
}

/// `0x1874b0`: points user ECX's aim along the vector at EAX, as yaw and
/// pitch.
fn aim_angles(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let vector = c.eax;
    x87(c, m, 0x18_74b0, &[0xd9, 0x40, 0x04], Some(at(vector, 4)))?;
    c.edx = m.u32(CONTROLS)?;
    c.ecx = imul(c, c.ecx, CONTROL_SIZE);
    x87(c, m, 0x18_74bf, &[0xd9, 0x00], Some(vector))?;
    x87_st(c, m, 0x18_74c1, [0xd9, 0xf3])?;
    c.ecx = at(at(c.ecx, c.edx), 0x14);
    c.xmm[0] = [0; 16];
    let (yaw, pitch) = (at(c.ecx, 0x10), at(c.ecx, 0x14));
    x87(c, m, 0x18_74ca, &[0xd9, 0x59, 0x10], Some(yaw))?;
    x87(c, m, 0x18_74cd, &[0xd9, 0x40, 0x04], Some(at(vector, 4)))?;
    x87(c, m, 0x18_74d0, &[0xd9, 0x00], Some(vector))?;
    x87(c, m, 0x18_74d2, &[0xd9, 0x40, 0x08], Some(at(vector, 8)))?;
    for (pc, bytes) in [
        (0x18_74d5, [0xd9, 0xc2]),
        (0x18_74d7, [0xde, 0xcb]),
        (0x18_74d9, [0xd9, 0xc1]),
        (0x18_74db, [0xd8, 0xca]),
        (0x18_74dd, [0xde, 0xc3]),
        (0x18_74df, [0xd9, 0xca]),
        (0x18_74e1, [0xd9, 0xfa]),
        (0x18_74e3, [0xd9, 0xca]),
        (0x18_74e5, [0xd9, 0xc9]),
        (0x18_74e7, [0xd9, 0xca]),
        (0x18_74e9, [0xd9, 0xf3]),
        (0x18_74eb, [0xdd, 0xd9]),
    ] {
        x87_st(c, m, pc, bytes)?;
    }
    x87(c, m, 0x18_74ed, &[0xd9, 0x59, 0x14], Some(pitch))?;
    comiss_at(c, m, 0x18_74f0, 0, c.ecx, 0x10)?;
    if !below_or_equal(c) {
        load(c, m, 0, c.ecx, 0x10)?;
        sse_at(c, m, 0x18_74fb, SseOp::AddSs, 0, 0x43_f17c, 0)?;
        store(c, m, c.ecx, 0x10, 0)?;
    }
    m.ret(c, 0)
}

/// `0x187a40`: user ECX's held buttons, in AX.
fn held_buttons(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = logic(c, NONE);
    cmp(c, c.ecx, NONE);
    if c.ecx != NONE {
        c.eax = m.u32(CONTROLS)?;
        c.ecx = imul(c, c.ecx, CONTROL_SIZE);
        let held = get16(m, at(c.ecx, c.eax), 0x42)?;
        low16(&mut c.eax, held);
    }
    m.ret(c, 0)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.iter().map(|&(target, _)| target)
}

fn x87_fault(pc: u32) -> GuestFault {
    GuestFault {
        len: 1,
        ..simd_fault(pc)
    }
}

/// Publish FP exceptions after releasing the guest memory guard.
fn finish(cpu: &mut CpuAbi, ctx: &mut runtime::ExecCtx, step: Step) -> Step {
    match step {
        Err(fault) if fault == x87_fault(fault.addr) && cpu.x87.status & ir::x87::SW_ES != 0 => {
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
            .map_err(|_| anyhow::anyhow!("unknown player control method at {entry:#x}"))?;
        let method = &METHODS[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !method.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate player control method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected player control method at {entry:#x}"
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
