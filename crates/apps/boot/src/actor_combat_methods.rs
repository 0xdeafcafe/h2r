//! Actor combat: the gun position and weapon definition, special fire checks,
//! burst timing, grenade trajectories and their collateral damage, weapon aim
//! and target points. Each routine runs from its entry, or a return to it, up
//! to the next call, leaving retail's registers, flags, x87 and SSE state,
//! stack and memory. x87 instructions run as the retail bytes.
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

pub(crate) const FEATURE: &str = "host:actor_combat";
pub(crate) const NAME: &str = "Actor combat";

// Globals. Pools keep their records at `+0x44`.
const ACTORS: u32 = 0x4f_55f0;
const OBJECTS: u32 = 0x4e_0300;
const TAGS: u32 = 0x4e_3b44;
const TARGETS: u32 = 0x50_2418;
const PROPS: u32 = 0x50_241c;
const UNITS: u32 = 0x4e_8c24;
const CLUMPS: u32 = 0x50_44c8;
const TIME: u32 = 0x51_0c54;
const RANDOM_SEED: u32 = 0x4e_7408;
/// The game options: the engine kind at `+8`.
const OPTIONS: u32 = 0x4e_6948;
const BSP: u32 = 0x4e_034c;
const ALLEGIANCES: u32 = 0x4f_55ec;
/// Points at the up vector.
const UP: u32 = 0x46_87b0;
// Constants of the image.
const RANDOM_BIAS: u32 = 0x45_dbb8;
const ONE: u32 = 0x45_dbc0;
const ZERO: u32 = 0x45_dbd8;

const NONE: u32 = u32::MAX;
/// Handles carry 16-bit indices, so a longer walk has repeated a record.
const MAX_LINKS: u32 = 0x1_0000;

// Callees named more than once, and the tail target.
const UNIT_WEAPON: u32 = 0x1e_1f20;
const PROP_GET: u32 = 0x25_d690;
const TARGET_OF: u32 = 0x25_d700;
const WEAPON_DATUM: u32 = 0x1e_5380;
const OBJECT_MARKERS: u32 = 0x0b_8d30;
const COLLATERAL: u32 = 0x1f_f7d0;
const TRAJECTORY: u32 = 0x0f_a6a0;
const FLIGHT_TIME: u32 = 0x0f_a170;
const COMMIT_THROW: u32 = 0x1c_9290;
const COLLISION_TEST: u32 = 0x16_97c0;
const GUN_POSITION: u32 = 0x1f_c710;
const NORMALIZE: u32 = 0x03_0bf0;
/// `actor_get_gun_position` falls back to a jump into the unit's head.
const HEAD_POSITION: u32 = 0x0c_afc0;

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

/// Every callee with the bytes of arguments it pops.
#[rustfmt::skip]
const CALLEES: &[(u32, u32)] = &[
    (NORMALIZE, 0), (0x02_b400, 0), (0x03_ea30, 0), (OBJECT_MARKERS, 12),
    (0x0b_9dd0, 0), (0x0b_af80, 0), (0x0b_fe60, 4), (HEAD_POSITION, 0),
    (FLIGHT_TIME, 0), (TRAJECTORY, 0x2c), (0x10_0dd0, 0x20), (0x10_1b80, 4),
    (0x11_ce20, 0), (0x15_e020, 8), (COLLISION_TEST, 0x18), (COMMIT_THROW, 0x10),
    (0x1d_f560, 0), (UNIT_WEAPON, 0), (0x1e_4770, 4), (0x1e_47d0, 0),
    (0x1e_5280, 4), (0x1e_5300, 4), (WEAPON_DATUM, 0), (0x1e_96a0, 4),
    (GUN_POSITION, 0), (0x1f_f200, 0x24), (COLLATERAL, 8), (0x21_04b0, 4),
    (0x21_0690, 0), (0x21_0850, 0), (PROP_GET, 0), (TARGET_OF, 0),
    (0x25_d970, 0), (0x26_c2d0, 0),
];

#[rustfmt::skip]
static METHODS: &[Method] = &[
    method(0x1f_c710, 202, 0x4ac8_4abb_14fb_1409, &[0x1f_c76f, 0x1f_c7bd], gun_position),
    method(0x1f_dbf0, 225, 0x87c9_6091_32c6_f6a5, &[0x1f_dc43, 0x1f_dc7b, 0x1f_dcc1], enable_special_fire),
    method(0x1f_dce0, 167, 0x68b2_0d0f_c8fe_281e, &[0x1f_dd26, 0x1f_dd7a], allow_special_fire),
    method(0x1f_dd90, 49, 0x0189_101e_3ce9_9ca4, &[], firing_burst),
    method(0x1f_e0e0, 61, 0x99b6_86fb_6f29_9472, &[0x1f_e0e8], weapon_definition),
    method(0x1f_e1e0, 548, 0x71a9_e4f0_1b2e_a8ed, &[0x1f_e1f0, 0x1f_e218], firing_pattern),
    method(0x1f_e410, 514, 0x63f1_1638_11d2_f842, &[0x1f_e529, 0x1f_e594], nearby_target),
    method(0x1f_ee20, 275, 0xf911_ea22_af3b_216b, &[0x1f_eef4], first_burst_delay),
    method(0x1f_ef40, 206, 0x3133_fe01_1cb9_89fb, &[0x1f_ef69, 0x1f_ef85, 0x1f_efbf], retarget_grenade),
    method(0x1f_f010, 483, 0xb614_645d_8b48_86b2, &[0x1f_f039, 0x1f_f053, 0x1f_f0c4, 0x1f_f0e5, 0x1f_f16b, 0x1f_f1a0], reaim_grenade),
    method(0x1f_f200, 349, 0x1f3d_0179_eb73_ebb6, &[0x1f_f27b, 0x1f_f2dc, 0x1f_f33e], build_trajectory),
    method(0x1f_f6c0, 257, 0xa64e_26dd_ce0b_e7cc, &[0x1f_f6e7, 0x1f_f763, 0x1f_f7a2], grenade_target),
    method(0x1f_f7d0, 597, 0x9910_8348_bd42_bc36, &[0x1f_f837, 0x1f_f83e, 0x1f_f85a, 0x1f_f8b0, 0x1f_f9bd, 0x1f_f9d2], collateral_damage),
    method(0x1f_fa30, 415, 0x53d3_d01d_1d31_2f59, &[0x1f_fa59, 0x1f_fa79, 0x1f_faec, 0x1f_fb1f], plan_trajectory),
    method(0x1f_fbd0, 548, 0xf85d_8a67_a7d8_d54b, &[0x1f_fbfe, 0x1f_fcb7, 0x1f_fd91], weapon_aim),
    method(0x1f_fe00, 776, 0x1a73_c50e_aaa0_0745, &[0x1f_fe74, 0x1f_fe94, 0x1f_fece, 0x1f_ff77, 0x1f_fff9, 0x20_004a, 0x20_0064], target_marker),
    method(0x20_0110, 303, 0x76b5_628d_b71c_76dd, &[0x20_0151, 0x20_016d, 0x20_019a, 0x20_01a9, 0x20_01cc, 0x20_0217], target_point),
    method(0x20_03a0, 60, 0xa6ae_d61c_8f81_07ff, &[], firing_blocked),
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
/// that call nothing, faults instead of hanging the host.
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

// Flags.

const CF: u32 = 1;
const PF: u32 = 4;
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

/// `shr` or `sar`; `result` is the shifted value.
fn shifted_right(c: &mut CpuAbi, value: u32, result: u32, count: u32) -> u32 {
    logic(c, result);
    c.eflags |= value >> (count - 1) & 1;
    if count == 1 {
        c.eflags |= (value >> 31) << 11;
    } else {
        c.eflags_defined &= !OF;
    }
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

/// `and reg, 0FFFFh` then `imul reg, stride`: a handle's record offset.
fn record(c: &mut CpuAbi, handle: u32, stride: u32) -> u32 {
    let index = logic(c, handle & 0xffff);
    imul(c, index, stride)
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

/// The instruction at `pc` on register `n`.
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

/// `comiss` or `ucomiss`.
fn compare(c: &mut CpuAbi, pc: u32, op: SseOp, n: usize, operand: u32) -> Fault {
    let a = u128::from_le_bytes(c.xmm[n]);
    let bits =
        ir::interp::sse_op(&mut c.mxcsr, op, &[a, operand.into()]).map_err(|_| simd_fault(pc))?;
    c.eflags = c.eflags & !STATUS | (bits as u32 & STATUS);
    c.eflags_defined |= STATUS;
    Ok(())
}

fn comiss_at(c: &mut CpuAbi, m: &Guest, pc: u32, n: usize, base: u32, offset: u32) -> Fault {
    let operand = get(m, base, offset)?;
    compare(c, pc, SseOp::Comiss, n, operand)
}

fn comiss_reg(c: &mut CpuAbi, pc: u32, n: usize, source: usize) -> Fault {
    let operand = lane(c, source);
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
    let ins = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(c);
    let mut io = Operands { m, fault: None };
    if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
        return Err(io.fault.unwrap_or(GuestFault {
            addr: pc,
            len: 1,
            access: Access::Execute,
            reason: FaultReason::InvalidOperation,
        }));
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

/// An x87 instruction on the dword at the absolute `address`.
fn x87_abs(c: &mut CpuAbi, m: &mut Guest, pc: u32, opcode: [u8; 2], address: u32) -> Fault {
    let a = address.to_le_bytes();
    let bytes = [opcode[0], opcode[1], a[0], a[1], a[2], a[3]];
    x87(c, m, pc, &bytes, Some(address))
}

/// A register-only x87 instruction.
fn x87_st(c: &mut CpuAbi, m: &mut Guest, pc: u32, bytes: [u8; 2]) -> Fault {
    x87(c, m, pc, &bytes, None)
}

/// Draws from the shared generator: the new seed's high half in EAX.
fn advance_seed(c: &mut CpuAbi) {
    c.eax = imul(c, c.eax, 0x19_660d);
    c.eax = add(c, c.eax, 0x3c6e_f35f);
}

// Gun position and special fire.

/// `0x1fc710`: writes the actor in EAX's gun position to ECX.
fn gun_position(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_c76f => {
            let found = c.eax as u8;
            test8(c, found);
            if found != 0 {
                return gun_leave(c, m);
            }
            gun_head(c, m)
        }
        0x1f_c7bd => {
            let found = c.eax as u8;
            test8(c, found);
            if found != 0 {
                return gun_leave(c, m);
            }
            gun_actor(c, m)
        }
        _ => {
            c.eax = record(c, c.eax, 0x888);
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            c.ecx = m.u32(ACTORS)?;
            let records = get(m, c.ecx, 0x44)?;
            c.eax = add(c, c.eax, records);
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.eax = get(m, c.edi, 0x274)?;
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.eax = logic(c, c.eax & 0xffff);
                c.edx = at(c.eax, c.eax.wrapping_mul(2));
                c.eax = m.u32(OBJECTS)?;
                c.ecx = get(m, c.eax, 0x44)?;
                c.eax = get(m, at(c.ecx, c.edx.wrapping_mul(4)), 8)?;
                let index = get8(m, c.eax, 0x212)? as i8 as u16;
                low16(&mut c.ecx, index);
                cmp16(c, index, 0xffff);
                if index != 0xffff {
                    c.edx = sx(index);
                    c.eax = get(m, at(c.eax, c.edx.wrapping_mul(4)), 0x218)?;
                    cmp(c, c.eax, NONE);
                    if c.eax != NONE {
                        push(c, m, 0)?;
                        c.ecx = c.eax;
                        return m.call(c, 0x10_1b80, 0x1f_c76f);
                    }
                }
                return gun_head(c, m);
            }
            c.eax = get(m, c.edi, 0x18)?;
            c.ecx = m.u32(OBJECTS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = at(c.eax, c.eax.wrapping_mul(2));
            c.eax = get(m, at(c.edx, c.eax.wrapping_mul(4)), 8)?;
            let index = get8(m, c.eax, 0x212)? as i8 as u16;
            low16(&mut c.ecx, index);
            cmp16(c, index, 0xffff);
            if index != 0xffff {
                c.ecx = sx(index);
                c.eax = get(m, at(c.eax, c.ecx.wrapping_mul(4)), 0x218)?;
                cmp(c, c.eax, NONE);
                if c.eax != NONE {
                    push(c, m, 0)?;
                    c.ecx = c.eax;
                    return m.call(c, 0x10_1b80, 0x1f_c7bd);
                }
            }
            gun_actor(c, m)
        }
    }
}

/// The mounted case without a marker: the unit's head position.
fn gun_head(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = get(m, c.edi, 0x18)?;
    c.edi = pop(c, m)?;
    c.eax = c.esi;
    c.esi = pop(c, m)?;
    Ok(TransferAbi::jump(HEAD_POSITION))
}

fn gun_actor(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = add(c, c.edi, 0x22c);
    c.edx = get(m, c.edi, 0)?;
    put(m, c.esi, 0, c.edx)?;
    c.eax = get(m, c.edi, 4)?;
    put(m, c.esi, 4, c.eax)?;
    c.ecx = get(m, c.edi, 8)?;
    put(m, c.esi, 8, c.ecx)?;
    gun_leave(c, m)
}

fn gun_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x1fdbf0`: whether the actor in EAX may start special fire situation arg 1.
fn enable_special_fire(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_dc43 => {
            logic(c, c.eax);
            if c.eax == 0 {
                return special_refused(c, m);
            }
            let kind = get16(m, c.eax, 0)?;
            cmp16(c, kind, 6);
            if (kind as i16) < 6 {
                return special_refused(c, m);
            }
            let flag = get8(m, c.esi, 0x268)?;
            low8(&mut c.eax, flag);
            test8(c, flag);
            if flag == 0 {
                return special_refused(c, m);
            }
            special_enabled(c, m)
        }
        0x1f_dc7b => {
            logic(c, c.eax);
            if c.eax == 0 {
                return special_refused(c, m);
            }
            let kind = get16(m, c.eax, 0)?;
            cmp16(c, kind, 4);
            if (kind as i16) < 4 {
                return special_refused(c, m);
            }
            c.edx = m.u32(TIME)?;
            let ticks = get(m, c.esi, 0x350)?;
            sse(c, 0x1f_dc8b, SseOp::Cvtsi2ss, 0, ticks)?;
            sse_at(c, m, 0x1f_dc93, SseOp::MulSs, 0, c.edx, 4)?;
            comiss_at(c, m, 0x1f_dc98, 0, 0x45_dbf4, 0)?;
            if below(c) {
                return special_refused(c, m);
            }
            special_enabled(c, m)
        }
        0x1f_dcc1 => {
            logic(c, c.eax);
            if c.eax == 0 {
                return special_refused(c, m);
            }
            let kind = get16(m, c.eax, 0)?;
            cmp16(c, kind, 6);
            if kind as i16 >= 6 {
                return special_enabled(c, m);
            }
            special_refused(c, m)
        }
        _ => {
            c.ecx = m.u32(ACTORS)?;
            c.eax = record(c, c.eax, 0x888);
            push(c, m, c.esi)?;
            c.esi = get(m, c.ecx, 0x44)?;
            c.ecx = sx(get16(m, c.esp, 8)?);
            c.eax = add(c, c.eax, c.esi);
            c.esi = c.eax;
            low8(&mut c.eax, 0);
            test8(c, 0);
            c.ecx = dec(c, c.ecx);
            let (wanted, resume) = if c.ecx == 0 {
                (1, 0x1f_dcc1)
            } else {
                c.ecx = dec(c, c.ecx);
                if c.ecx == 0 {
                    (0, 0x1f_dc7b)
                } else {
                    c.ecx = dec(c, c.ecx);
                    if c.ecx != 0 {
                        c.esi = pop(c, m)?;
                        return m.ret(c, 4);
                    }
                    (1, 0x1f_dc43)
                }
            };
            let state = get16(m, c.esi, 0x722)?;
            cmp16(c, state, wanted);
            if state != wanted {
                return special_refused(c, m);
            }
            c.ecx = get(m, c.esi, 0x338)?;
            cmp(c, c.ecx, NONE);
            if c.ecx == NONE {
                return special_refused(c, m);
            }
            m.call(c, TARGET_OF, resume)
        }
    }
}

fn special_enabled(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low8(&mut c.eax, 1);
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

fn special_refused(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low8(&mut c.eax, 0);
    test8(c, 0);
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x1fdce0`: whether situation arg 1 is safe enough for the actor in EDI.
fn allow_special_fire(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_dd26 => {
            let held = get(m, c.eax, 0x3c)?;
            cmp(c, held, NONE);
            if held != NONE {
                low8(&mut c.eax, 1);
                c.esi = pop(c, m)?;
                return m.ret(c, 4);
            }
            c.ecx = get(m, c.esi, 8)?;
            c.edx = m.u32(PROPS)?;
            c.edx = get(m, c.edx, 0x44)?;
            c.ecx = record(c, c.ecx, 0xc4);
            let busy = get8(m, at(c.ecx, c.edx), 0x25)?;
            cmp8(c, busy, 0);
            if busy != 0 {
                low8(&mut c.eax, 0);
                test8(c, 0);
                c.esi = pop(c, m)?;
                return m.ret(c, 4);
            }
            c.xmm[2] = [0; 16];
            load(c, m, 1, 0x45_dbfc, 0)?;
            c.ecx = at(c.esp, 8);
            c.eax = add(c, c.eax, 4);
            push(c, m, c.ecx)?;
            push(c, m, c.eax)?;
            c.eax = c.edi;
            put(m, c.esp, 0x10, 0)?;
            m.call(c, COLLATERAL, 0x1f_dd7a)
        }
        0x1f_dd7a => {
            let count = get16(m, c.esp, 8)?;
            cmp16(c, count, 3);
            c.esi = pop(c, m)?;
            low8(&mut c.eax, u8::from(count as i16 >= 3));
            m.ret(c, 4)
        }
        _ => {
            let situation = get16(m, c.esp, 4)?;
            cmp16(c, situation, 3);
            low8(&mut c.eax, 1);
            if situation != 3 {
                return m.ret(c, 4);
            }
            c.ecx = m.u32(ACTORS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.eax = c.edi;
            c.eax = record(c, c.eax, 0x888);
            push(c, m, c.esi)?;
            c.esi = get(m, at(c.eax, c.edx), 0x724)?;
            c.eax = m.u32(TARGETS)?;
            c.edx = get(m, c.eax, 0x44)?;
            c.esi = record(c, c.esi, 0x3c);
            c.esi = add(c, c.esi, c.edx);
            c.ecx = c.esi;
            m.call(c, PROP_GET, 0x1f_dd26)
        }
    }
}

/// `0x1fdd90`: whether the actor in EAX is in the burst itself.
fn firing_burst(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(ACTORS)?;
    c.edx = get(m, c.ecx, 0x44)?;
    c.eax = record(c, c.eax, 0x888);
    c.eax = add(c, c.eax, c.edx);
    low8(&mut c.ecx, 0);
    test8(c, 0);
    let ticks = get16(m, c.eax, 0x722)?;
    cmp16(c, ticks, 0);
    if ticks as i16 > 0 {
        let state = get16(m, c.eax, 0x6fe)?;
        cmp16(c, state, 2);
        low8(&mut c.eax, u8::from(state == 2));
    } else {
        low8(&mut c.eax, c.ecx as u8);
    }
    m.ret(c, 0)
}

/// `0x1fe0e0`: the definition of the weapon the unit holds.
fn weapon_definition(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1f_e0e8 {
        push(c, m, c.esi)?;
        c.esi = logic(c, 0);
        return m.call(c, UNIT_WEAPON, 0x1f_e0e8);
    }
    cmp(c, c.eax, NONE);
    if c.eax != NONE {
        c.ecx = m.u32(OBJECTS)?;
        c.edx = get(m, c.ecx, 0x44)?;
        c.eax = logic(c, c.eax & 0xffff);
        c.eax = at(c.eax, c.eax.wrapping_mul(2));
        c.eax = get(m, at(c.edx, c.eax.wrapping_mul(4)), 8)?;
        c.ecx = get(m, c.eax, 0)?;
        c.edx = m.u32(TAGS)?;
        c.ecx = logic(c, c.ecx & 0xffff);
        c.ecx = shl(c, c.ecx, 4);
        c.eax = get(m, at(c.ecx, c.edx), 8)?;
    } else {
        c.eax = c.esi;
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x1fe1e0`: blends the weapon's two firing patterns by XMM1 into EAX.
fn firing_pattern(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_e1f0 => {
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                return pattern_missing(c, m);
            }
            c.ecx = m.u32(OBJECTS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = at(c.eax, c.eax.wrapping_mul(2));
            c.eax = get(m, at(c.edx, c.eax.wrapping_mul(4)), 8)?;
            c.ecx = get(m, c.eax, 0)?;
            push(c, m, c.ecx)?;
            c.ecx = c.esi;
            m.call(c, 0x1e_5300, 0x1f_e218)
        }
        0x1f_e218 => {
            logic(c, c.eax);
            if c.eax == 0 {
                return pattern_missing(c, m);
            }
            c.ecx = get(m, c.eax, 8)?;
            logic(c, c.ecx);
            if c.ecx as i32 <= 0 {
                return pattern_missing(c, m);
            }
            cmp(c, c.ecx, 2);
            c.esi = get(m, c.eax, 0xc)?;
            low8(&mut c.eax, 1);
            if (c.ecx as i32) < 2 {
                c.ecx = 0x10;
                let step: u32 = if c.eflags & 0x400 == 0 {
                    4
                } else {
                    4u32.wrapping_neg()
                };
                while c.ecx != 0 {
                    let word = m.u32(c.esi)?;
                    m.set_u32(c.edi, word)?;
                    c.esi = at(c.esi, step);
                    c.edi = at(c.edi, step);
                    c.ecx -= 1;
                }
            } else {
                blend_patterns(c, m)?;
            }
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            m.ret(c, 0)
        }
        _ => {
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.esi = c.ecx;
            c.edi = c.eax;
            c.eax = c.esi;
            low8(&mut c.ebx, 0);
            test8(c, 0);
            m.call(c, UNIT_WEAPON, 0x1f_e1f0)
        }
    }
}

fn blend_patterns(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    load(c, m, 2, c.esi, 0x40)?;
    load(c, m, 3, c.esi, 0)?;
    sse_reg(c, 0x1f_e249, SseOp::MulSs, 2, 1)?;
    load(c, m, 0, ONE, 0)?;
    sse_reg(c, 0x1f_e255, SseOp::SubSs, 0, 1)?;
    sse_reg(c, 0x1f_e259, SseOp::MulSs, 3, 0)?;
    sse_reg(c, 0x1f_e25d, SseOp::AddSs, 2, 3)?;
    store(c, m, c.edi, 0, 2)?;
    for i in 1..15 {
        let pc = 0x1f_e265 + (i - 1) * 0x1b;
        load(c, m, 2, c.esi, i * 4)?;
        load(c, m, 3, c.esi, 0x40 + i * 4)?;
        sse_reg(c, pc + 10, SseOp::MulSs, 2, 0)?;
        sse_reg(c, pc + 14, SseOp::MulSs, 3, 1)?;
        sse_reg(c, pc + 18, SseOp::AddSs, 2, 3)?;
        store(c, m, c.edi, i * 4, 2)?;
    }
    load(c, m, 2, c.esi, 0x3c)?;
    sse_reg(c, 0x1f_e3e4, SseOp::MulSs, 2, 0)?;
    load(c, m, 0, c.esi, 0x7c)?;
    sse_reg(c, 0x1f_e3ed, SseOp::MulSs, 0, 1)?;
    sse_reg(c, 0x1f_e3f1, SseOp::AddSs, 2, 0)?;
    store(c, m, c.edi, 0x3c, 2)
}

fn pattern_missing(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    low8(&mut c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x1fe410`: moves the point at ESI to a random spot near it that stays in
/// sight and on the ground.
fn nearby_target(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_e529 => {
            let hit = c.eax as u8;
            test8(c, hit);
            if hit != 0 {
                c.edx = c.esi;
                c.eax = get(m, c.edx, 0)?;
                c.ecx = get(m, c.edx, 4)?;
                c.edx = get(m, c.edx, 8)?;
                put(m, c.esp, 0, c.eax)?;
                put(m, c.esp, 4, c.ecx)?;
                put(m, c.esp, 8, c.edx)?;
            }
            drop_test(c, m)
        }
        0x1f_e594 => {
            let hit = c.eax as u8;
            test8(c, hit);
            if hit != 0 {
                settle_on_ground(c, m)?;
            }
            c.eax = get(m, c.esp, 0xc)?;
            c.ecx = get(m, c.esp, 0x10)?;
            c.edx = get(m, c.esp, 0x14)?;
            put(m, c.esi, 0, c.eax)?;
            put(m, c.esi, 4, c.ecx)?;
            put(m, c.esi, 8, c.edx)?;
            c.esp = add(c, c.esp, 0x90);
            m.ret(c, 4)
        }
        _ => random_spot(c, m),
    }
}

fn random_spot(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x90);
    c.eax = m.u32(UP)?;
    load(c, m, 0, c.eax, 0)?;
    load(c, m, 1, c.eax, 4)?;
    load(c, m, 2, c.eax, 8)?;
    c.ecx = m.u32(RANDOM_SEED)?;
    c.eax = get(m, c.ecx, 0)?;
    load(c, m, 3, 0x43_ff08, 0)?;
    advance_seed(c);
    sse_reg(c, 0x1f_e444, SseOp::MulSs, 0, 3)?;
    sse_at(c, m, 0x1f_e448, SseOp::AddSs, 0, c.esi, 0)?;
    sse_reg(c, 0x1f_e44c, SseOp::MulSs, 1, 3)?;
    sse_at(c, m, 0x1f_e450, SseOp::AddSs, 1, c.esi, 4)?;
    sse_reg(c, 0x1f_e455, SseOp::MulSs, 2, 3)?;
    sse_at(c, m, 0x1f_e459, SseOp::AddSs, 2, c.esi, 8)?;
    put(m, c.ecx, 0, c.eax)?;
    c.eax = shr(c, c.eax, 0x10);
    logic(c, c.eax);
    put(m, c.esp, 0x30, c.eax)?;
    x87_esp(c, m, 0x1f_e469, [0xdb, 0x44], 0x30)?;
    store(c, m, c.esp, 0, 0)?;
    store(c, m, c.esp, 4, 1)?;
    store(c, m, c.esp, 8, 2)?;
    if c.eflags & SF != 0 {
        x87_abs(c, m, 0x1f_e480, [0xd8, 0x05], RANDOM_BIAS)?;
    }
    x87_abs(c, m, 0x1f_e486, [0xd8, 0x0d], 0x45_dc50)?;
    load(c, m, 3, c.esp, 0x94)?;
    c.eax = at(c.esp, 0x34);
    push(c, m, c.eax)?;
    x87_abs(c, m, 0x1f_e49a, [0xd8, 0x0d], 0x43_f17c)?;
    push(c, m, NONE)?;
    push(c, m, NONE)?;
    x87_abs(c, m, 0x1f_e4a4, [0xd8, 0x25], 0x45_dddc)?;
    c.ecx = at(c.esp, 0x24);
    push(c, m, c.ecx)?;
    push(c, m, c.esi)?;
    x87_st(c, m, 0x1f_e4b0, [0xd9, 0xc0])?;
    x87_st(c, m, 0x1f_e4b2, [0xd9, 0xff])?;
    push(c, m, 0x1580_8c2f)?;
    put16(m, c.esp, 0x70, 0xffff)?;
    x87_esp(c, m, 0x1f_e4c0, [0xd9, 0x5c], 0x3c)?;
    load(c, m, 4, c.esp, 0x3c)?;
    x87_st(c, m, 0x1f_e4ca, [0xd9, 0xfe])?;
    sse_reg(c, 0x1f_e4cc, SseOp::MulSs, 4, 3)?;
    sse_reg(c, 0x1f_e4d0, SseOp::AddSs, 4, 0)?;
    sse_at(c, m, 0x1f_e4d4, SseOp::SubSs, 0, c.esi, 0)?;
    store(c, m, c.esp, 0x24, 4)?;
    store(c, m, c.esp, 0x30, 0)?;
    x87_esp(c, m, 0x1f_e4e4, [0xd9, 0x5c], 0x40)?;
    load(c, m, 4, c.esp, 0x40)?;
    sse_reg(c, 0x1f_e4ee, SseOp::MulSs, 4, 3)?;
    sse_at(c, m, 0x1f_e4f2, SseOp::MulSs, 3, ZERO, 0)?;
    sse_reg(c, 0x1f_e4fa, SseOp::AddSs, 4, 1)?;
    sse_at(c, m, 0x1f_e4fe, SseOp::SubSs, 1, c.esi, 4)?;
    sse_reg(c, 0x1f_e503, SseOp::AddSs, 3, 2)?;
    sse_at(c, m, 0x1f_e507, SseOp::SubSs, 2, c.esi, 8)?;
    store(c, m, c.esp, 0x28, 4)?;
    store(c, m, c.esp, 0x2c, 3)?;
    store(c, m, c.esp, 0x34, 1)?;
    store(c, m, c.esp, 0x38, 2)?;
    m.call(c, COLLISION_TEST, 0x1f_e529)
}

/// Casts down from the spot.
fn drop_test(c: &mut CpuAbi, m: &mut Guest) -> Step {
    load(c, m, 0, c.esp, 0xc)?;
    sse_at(c, m, 0x1f_e548, SseOp::SubSs, 0, c.esp, 0)?;
    c.eax = at(c.esp, 0x34);
    push(c, m, c.eax)?;
    push(c, m, NONE)?;
    store(c, m, c.esp, 0x20, 0)?;
    load(c, m, 0, c.esp, 0x18)?;
    sse_at(c, m, 0x1f_e560, SseOp::SubSs, 0, c.esp, 0xc)?;
    push(c, m, NONE)?;
    c.ecx = at(c.esp, 0x24);
    push(c, m, c.ecx)?;
    c.edx = at(c.esp, 0x10);
    store(c, m, c.esp, 0x2c, 0)?;
    load(c, m, 0, c.esp, 0x24)?;
    sse_at(c, m, 0x1f_e57d, SseOp::SubSs, 0, c.esp, 0x18)?;
    push(c, m, c.edx)?;
    push(c, m, 0x0580_8c2f)?;
    store(c, m, c.esp, 0x38, 0)?;
    m.call(c, COLLISION_TEST, 0x1f_e594)
}

fn settle_on_ground(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    load(c, m, 0, c.esp, 0x38)?;
    sse_at(c, m, 0x1f_e59e, SseOp::MulSs, 0, c.esp, 0x94)?;
    sse_at(c, m, 0x1f_e5a7, SseOp::SubSs, 0, 0x45_dc68, 0)?;
    c.xmm[2] = [0; 16];
    comiss_reg(c, 0x1f_e5b2, 2, 0)?;
    if !below_or_equal(c) {
        c.xmm[0] = c.xmm[2];
    }
    load(c, m, 1, c.esp, 0x24)?;
    sse_reg(c, 0x1f_e5c0, SseOp::MulSs, 1, 0)?;
    sse_at(c, m, 0x1f_e5c4, SseOp::AddSs, 1, c.esp, 0)?;
    store(c, m, c.esp, 0xc, 1)?;
    load(c, m, 1, c.esp, 0x28)?;
    sse_reg(c, 0x1f_e5d5, SseOp::MulSs, 1, 0)?;
    sse_at(c, m, 0x1f_e5d9, SseOp::AddSs, 1, c.esp, 4)?;
    sse_reg(c, 0x1f_e5df, SseOp::MulSs, 0, 2)?;
    sse_at(c, m, 0x1f_e5e3, SseOp::AddSs, 0, c.esp, 8)?;
    store(c, m, c.esp, 0x10, 1)?;
    store(c, m, c.esp, 0x14, 0)
}

/// `0x1fee20`: sets the delay before the actor's first burst from the range
/// at ECX; `al` when there is none.
fn first_burst_delay(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1f_eef4 {
        c.ecx = m.u32(TIME)?;
        c.edx = sx(get16(m, c.ecx, 2)?);
        sse_at(c, m, 0x1f_eefe, SseOp::MulSs, 0, c.esp, 8)?;
        sse(c, 0x1f_ef04, SseOp::Cvtsi2ss, 1, c.edx)?;
        sse_reg(c, 0x1f_ef08, SseOp::MulSs, 0, 1)?;
        store(c, m, c.esp, 8, 0)?;
        x87_esp(c, m, 0x1f_ef12, [0xd9, 0x44], 8)?;
        x87_esp(c, m, 0x1f_ef16, [0xdb, 0x5c], 0xc)?;
        let ticks = get16(m, c.esp, 0xc)?;
        low16(&mut c.eax, ticks);
        put16(m, c.esi, 0x700, ticks)?;
        c.eax = logic(c, 0);
        return delay_leave(c, m);
    }
    c.edx = m.u32(ACTORS)?;
    c.eax = record(c, c.eax, 0x888);
    c.esp = sub(c, c.esp, 8);
    push(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    let records = get(m, c.edx, 0x44)?;
    c.eax = add(c, c.eax, records);
    c.esi = c.eax;
    let ready = get8(m, c.esi, 0x48b)?;
    low8(&mut c.ebx, ready);
    c.edx = 1;
    let state = get16(m, c.esi, 0x722)?;
    cmp16(c, state, 1);
    if state == 1 {
        c.eax = get(m, c.esi, 0x724)?;
        c.eax = record(c, c.eax, 0x3c);
        push(c, m, c.edi)?;
        c.edi = m.u32(TARGETS)?;
        c.edi = get(m, c.edi, 0x44)?;
        let kind = get16(m, at(c.eax, c.edi), 0x24)?;
        cmp16(c, kind, 3);
        c.edi = pop(c, m)?;
        if kind as i16 >= 3 {
            low8(&mut c.ebx, c.edx as u8);
            return delay_none(c, m);
        }
    }
    let ready = c.ebx as u8;
    test8(c, ready);
    if ready != 0 {
        return delay_none(c, m);
    }
    logic(c, c.ecx);
    if c.ecx == 0 {
        return delay_none(c, m);
    }
    let high = at(c.ecx, 0x4c);
    x87(c, m, 0x1f_ee90, &[0xd9, 0x41, 0x4c], Some(high))?;
    let low = at(c.ecx, 0x48);
    x87(c, m, 0x1f_ee93, &[0xd9, 0x41, 0x48], Some(low))?;
    c.ecx = m.u32(RANDOM_SEED)?;
    c.eax = get(m, c.ecx, 0)?;
    advance_seed(c);
    put(m, c.ecx, 0, c.eax)?;
    c.eax = shr(c, c.eax, 0x10);
    logic(c, c.eax);
    put(m, c.esp, 0xc, c.eax)?;
    x87_esp(c, m, 0x1f_eeb4, [0xdb, 0x44], 0xc)?;
    if c.eflags & SF != 0 {
        x87_abs(c, m, 0x1f_eeba, [0xd8, 0x05], RANDOM_BIAS)?;
    }
    x87_abs(c, m, 0x1f_eec0, [0xd8, 0x0d], 0x45_dc50)?;
    c.eax = m.u32(OPTIONS)?;
    c.ecx = get(m, c.eax, 8)?;
    x87_st(c, m, 0x1f_eece, [0xd9, 0xca])?;
    cmp(c, c.ecx, c.edx);
    let campaign = c.ecx == c.edx;
    x87_st(c, m, 0x1f_eed2, [0xd8, 0xe1])?;
    x87_st(c, m, 0x1f_eed4, [0xde, 0xca])?;
    x87_st(c, m, 0x1f_eed6, [0xd9, 0xc9])?;
    x87_st(c, m, 0x1f_eed8, [0xd8, 0xc1])?;
    x87_esp(c, m, 0x1f_eeda, [0xd9, 0x5c], 8)?;
    x87_st(c, m, 0x1f_eede, [0xdd, 0xd8])?;
    c.ecx = if campaign {
        sx(get16(m, c.eax, 0x132)?)
    } else {
        c.edx
    };
    push(c, m, 0xd)?;
    m.call(c, 0x1e_96a0, 0x1f_eef4)
}

fn delay_none(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = logic(c, 0);
    put16(m, c.esi, 0x700, 0)?;
    delay_leave(c, m)
}

fn delay_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let ready = c.ebx as u8;
    test8(c, ready);
    c.esi = pop(c, m)?;
    low8(&mut c.eax, u8::from(ready == 0));
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 0)
}

// Grenades.

/// `0x1fef40`: retargets the actor in EBX's throw at the point at arg 1 when
/// it spares enough allies.
fn retarget_grenade(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_ef69 => {
            c.ecx = c.eax;
            c.eax = logic(c, 0);
            let object = get16(m, c.ebp, 0xc)?;
            low16(&mut c.eax, object);
            cmp16(c, object, 0xffff);
            put(m, c.esp, 0x1c, c.ecx)?;
            if object != 0xffff {
                push(c, m, c.ebp)?;
                c.edi = at(c.esp, 0x10);
                return m.call(c, 0x21_04b0, 0x1f_ef85);
            }
            c.edx = c.ebp;
            c.eax = get(m, c.edx, 0)?;
            put(m, c.esp, 0xc, c.eax)?;
            c.eax = get(m, c.edx, 4)?;
            c.edx = get(m, c.edx, 8)?;
            put(m, c.esp, 0x10, c.eax)?;
            put(m, c.esp, 0x14, c.edx)?;
            retarget_check(c, m)
        }
        0x1f_ef85 => {
            let found = c.eax as u8;
            test8(c, found);
            if found == 0 {
                c.ecx = c.ebp;
                c.edx = get(m, c.ecx, 0)?;
                c.eax = get(m, c.ecx, 4)?;
                c.ecx = get(m, c.ecx, 8)?;
                put(m, c.esp, 0xc, c.edx)?;
                put(m, c.esp, 0x10, c.eax)?;
                put(m, c.esp, 0x14, c.ecx)?;
            }
            c.ecx = get(m, c.esp, 0x1c)?;
            retarget_check(c, m)
        }
        0x1f_efbf => {
            let safe = c.eax as u8;
            test8(c, safe);
            if safe == 0 {
                return retarget_refused(c, m);
            }
            c.ecx = get(m, c.ebp, 0)?;
            c.esi = add(c, c.esi, 0x7d0);
            put(m, c.esi, 0, c.ecx)?;
            c.edx = get(m, c.ebp, 4)?;
            put(m, c.esi, 4, c.edx)?;
            c.eax = get(m, c.ebp, 8)?;
            put(m, c.esi, 8, c.eax)?;
            c.ecx = get(m, c.ebp, 0xc)?;
            c.edi = pop(c, m)?;
            put(m, c.esi, 0xc, c.ecx)?;
            c.esi = pop(c, m)?;
            low8(&mut c.eax, 1);
            retarget_leave(c, m)
        }
        _ => {
            c.esp = sub(c, c.esp, 0xc);
            c.eax = m.u32(ACTORS)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x14)?;
            push(c, m, c.esi)?;
            c.esi = c.ebx;
            c.esi = record(c, c.esi, 0x888);
            push(c, m, c.edi)?;
            c.edi = get(m, c.eax, 0x44)?;
            c.ecx = c.ebx;
            c.esi = add(c, c.esi, c.edi);
            m.call(c, WEAPON_DATUM, 0x1f_ef69)
        }
    }
}

fn retarget_check(c: &mut CpuAbi, m: &mut Guest) -> Step {
    logic(c, c.ecx);
    if c.ecx == 0 {
        return retarget_refused(c, m);
    }
    load(c, m, 2, c.ecx, 0x20)?;
    load(c, m, 1, c.ecx, 0xc)?;
    push(c, m, 0)?;
    c.eax = at(c.esp, 0x10);
    push(c, m, c.eax)?;
    c.eax = c.ebx;
    m.call(c, COLLATERAL, 0x1f_efbf)
}

fn retarget_refused(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    low8(&mut c.eax, 0);
    test8(c, 0);
    retarget_leave(c, m)
}

fn retarget_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0xc);
    m.ret(c, 4)
}

/// `0x1ff010`: aims the actor at arg 1's pending throw again.
fn reaim_grenade(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_f039 => {
            c.ebp = c.eax;
            logic(c, c.ebp);
            if c.ebp == 0 {
                c.edi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                low8(&mut c.eax, c.ebx as u8);
                return reaim_leave(c, m);
            }
            push(c, m, c.esi)?;
            c.esi = at(c.edi, 0x7d0);
            c.eax = at(c.esp, 0x30);
            m.call(c, 0x21_0850, 0x1f_f053)
        }
        0x1f_f053 => reaim_solve(c, m),
        0x1f_f0c4 => {
            let solved = c.eax as u8;
            test8(c, solved);
            if solved == 0 {
                c.esi = pop(c, m)?;
                c.edi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                low8(&mut c.eax, c.ebx as u8);
                return reaim_leave(c, m);
            }
            c.edx = get(m, c.esp, 0x28)?;
            c.ebx = get(m, c.esp, 0x24)?;
            c.eax = at(c.esp, 0x14);
            put(m, c.esp, 0x14, c.ebx)?;
            put(m, c.esp, 0x18, c.edx)?;
            m.call(c, 0x02_b400, 0x1f_f0e5)
        }
        0x1f_f0e5 => reaim_facing(c, m),
        0x1f_f16b => {
            store(c, m, c.esp, 0x14, 0)?;
            reaim_commit(c, m)
        }
        0x1f_f1a0 => {
            let thrown = c.eax as u8;
            test8(c, thrown);
            if thrown == 0 {
                return reaim_refused(c, m);
            }
            c.ecx = get(m, c.esp, 0x28)?;
            load(c, m, 0, c.esp, 0x1c)?;
            c.edx = get(m, c.esp, 0x2c)?;
            c.edi = add(c, c.edi, 0x7e8);
            put(m, c.edi, 0, c.ebx)?;
            put(m, c.edi, 4, c.ecx)?;
            store(c, m, c.esi, 0, 0)?;
            c.esi = pop(c, m)?;
            put(m, c.edi, 8, c.edx)?;
            c.edi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            low8(&mut c.eax, 1);
            reaim_leave(c, m)
        }
        _ => {
            c.ecx = get(m, c.esp, 4)?;
            c.eax = m.u32(ACTORS)?;
            c.edx = get(m, c.eax, 0x44)?;
            c.esp = sub(c, c.esp, 0x2c);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.edi)?;
            c.edi = c.ecx;
            c.edi = record(c, c.edi, 0x888);
            low8(&mut c.ebx, 0);
            test8(c, 0);
            c.edi = add(c, c.edi, c.edx);
            m.call(c, WEAPON_DATUM, 0x1f_f039)
        }
    }
}

/// Asks for a trajectory to the throw's point.
fn reaim_solve(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(BSP)?;
    c.eax = get(m, c.ecx, 0x100)?;
    logic(c, c.eax);
    if c.eax != 0 {
        c.eax = sx(get16(m, c.ebp, 4)?);
        c.edx = get(m, c.ecx, 0x104)?;
        c.eax = imul(c, c.eax, 0x2c);
        c.eax = add(c, c.eax, c.edx);
    } else {
        c.eax = logic(c, 0);
    }
    c.ebp = logic(c, NONE);
    logic(c, c.eax);
    if c.eax != 0 {
        c.eax = get(m, c.eax, 0x28)?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            c.ebp = c.eax;
        }
    }
    c.ecx = at(c.esp, 0x13);
    push(c, m, c.ecx)?;
    push(c, m, 0)?;
    c.edx = at(c.esp, 0x28);
    push(c, m, c.edx)?;
    c.edx = logic(c, 0);
    let arc = get8(m, c.edi, 0x7c6)?;
    low8(&mut c.edx, arc);
    c.eax = at(c.esp, 0x28);
    push(c, m, c.eax)?;
    c.ecx = at(c.esp, 0x34);
    push(c, m, c.ecx)?;
    c.ecx = get(m, c.esp, 0x58)?;
    c.esi = at(c.edi, 0x7f4);
    push(c, m, c.edx)?;
    push(c, m, c.esi)?;
    push(c, m, 0)?;
    push(c, m, 0)?;
    c.eax = at(c.esp, 0x54);
    push(c, m, c.eax)?;
    push(c, m, c.ecx)?;
    c.ecx = logic(c, 0);
    c.eax = c.ebp;
    m.call(c, TRAJECTORY, 0x1f_f0c4)
}

/// Rejects a throw behind the actor's facing.
fn reaim_facing(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.xmm[1] = [0; 16];
    comiss_reg(c, 0x1f_f0e8, 0, 1)?;
    if below_or_equal(c) {
        return reaim_refused(c, m);
    }
    load(c, m, 0, c.edi, 0x294)?;
    load(c, m, 2, c.esp, 0x14)?;
    sse_at(c, m, 0x1f_f0ff, SseOp::MulSs, 0, c.esp, 0x18)?;
    sse_at(c, m, 0x1f_f105, SseOp::MulSs, 2, c.edi, 0x290)?;
    sse_reg(c, 0x1f_f10d, SseOp::AddSs, 0, 2)?;
    comiss_at(c, m, 0x1f_f111, 0, 0x45_dfd8, 0)?;
    if below_or_equal(c) {
        return reaim_refused(c, m);
    }
    load(c, m, 0, c.esp, 0x1c)?;
    load(c, m, 2, c.esp, 0x24)?;
    let high = get8(m, c.esp, 0x13)?;
    low8(&mut c.eax, high);
    test8(c, high);
    sse_reg(c, 0x1f_f130, SseOp::MulSs, 2, 0)?;
    store(c, m, c.esp, 0x30, 2)?;
    load(c, m, 2, c.esp, 0x28)?;
    sse_reg(c, 0x1f_f140, SseOp::MulSs, 2, 0)?;
    store(c, m, c.esp, 0x34, 2)?;
    load(c, m, 2, c.esp, 0x2c)?;
    sse_reg(c, 0x1f_f150, SseOp::MulSs, 2, 0)?;
    store(c, m, c.esp, 0x38, 2)?;
    if high == 0 {
        c.eax = c.ebp;
        return m.call(c, FLIGHT_TIME, 0x1f_f16b);
    }
    store(c, m, c.esp, 0x14, 1)?;
    reaim_commit(c, m)
}

fn reaim_commit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = get(m, c.edi, 0x26c)?;
    c.ecx = get(m, c.edi, 0x7e4)?;
    cmp(c, c.edx, NONE);
    let seen = c.edx != NONE;
    c.edx = get(m, c.esp, 0x14)?;
    low8(&mut c.eax, u8::from(seen));
    push(c, m, c.eax)?;
    c.eax = get(m, c.esp, 0x24)?;
    push(c, m, c.ecx)?;
    c.ecx = get(m, c.esp, 0x48)?;
    push(c, m, c.edx)?;
    c.edx = get(m, c.esp, 0x50)?;
    push(c, m, c.eax)?;
    c.eax = at(c.esp, 0x40);
    m.call(c, COMMIT_THROW, 0x1f_f1a0)
}

fn reaim_refused(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low8(&mut c.eax, 0);
    test8(c, 0);
    reaim_leave(c, m)
}

fn reaim_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x2c);
    m.ret(c, 8)
}

/// `0x1ff200`: solves a grenade arc, retrying slower, and reports its velocity
/// and flight time.
fn build_trajectory(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_f27b => {
            let solved = c.eax as u8;
            test8(c, solved);
            if solved != 0 {
                return trajectory_found(c, m);
            }
            load(c, m, 0, c.esp, 0x2c)?;
            comiss_at(c, m, 0x1f_f285, 0, ZERO, 0)?;
            if below_or_equal(c) {
                return trajectory_failed(c, m);
            }
            load(c, m, 1, c.esp, 0x1c)?;
            comiss_reg(c, 0x1f_f298, 1, 0)?;
            if below_or_equal(c) {
                return trajectory_failed(c, m);
            }
            c.ecx = get(m, c.esp, 0x28)?;
            c.edx = get(m, c.esp, 0x24)?;
            sse_at(c, m, 0x1f_f2a9, SseOp::AddSs, 0, 0x45_dc7c, 0)?;
            c.eax = at(c.esp, 0x14);
            push(c, m, c.eax)?;
            c.eax = get(m, c.esp, 0x24)?;
            push(c, m, 0)?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            push(c, m, c.ecx)?;
            c.ecx = get(m, c.esp, 0x30)?;
            push(c, m, 0)?;
            push(c, m, c.edx)?;
            push(c, m, 0)?;
            push(c, m, c.eax)?;
            push(c, m, c.ecx)?;
            c.ecx = at(c.esp, 0x58);
            c.eax = c.edi;
            store(c, m, c.esp, 0x58, 0)?;
            m.call(c, TRAJECTORY, 0x1f_f2dc)
        }
        0x1f_f2dc => {
            let solved = c.eax as u8;
            test8(c, solved);
            if solved == 0 {
                return trajectory_failed(c, m);
            }
            trajectory_found(c, m)
        }
        0x1f_f33e => {
            store(c, m, c.esi, 0, 0)?;
            trajectory_leave(c, m)
        }
        _ => {
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x24)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            c.ecx = m.u32(BSP)?;
            c.ebx = c.eax;
            c.eax = get(m, c.ecx, 0x100)?;
            low8(&mut c.edx, 0);
            test8(c, 0);
            logic(c, c.eax);
            push(c, m, c.edi)?;
            if c.eax != 0 {
                c.eax = sx(get16(m, c.esp, 0x14)?);
                c.edi = get(m, c.ecx, 0x104)?;
                c.eax = imul(c, c.eax, 0x2c);
                c.eax = add(c, c.eax, c.edi);
            } else {
                c.eax = logic(c, 0);
            }
            logic(c, c.eax);
            if c.eax == 0 {
                return trajectory_unknown(c, m);
            }
            c.edi = get(m, c.eax, 0x28)?;
            cmp(c, c.edi, NONE);
            if c.edi == NONE {
                return trajectory_unknown(c, m);
            }
            c.ecx = get(m, c.esp, 0x28)?;
            c.edx = get(m, c.esp, 0x24)?;
            c.eax = at(c.esp, 0x14);
            push(c, m, c.eax)?;
            push(c, m, 0)?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            push(c, m, c.ecx)?;
            c.ecx = get(m, c.esp, 0x38)?;
            push(c, m, 0)?;
            push(c, m, c.edx)?;
            c.edx = get(m, c.esp, 0x38)?;
            c.eax = at(c.esp, 0x4c);
            push(c, m, c.eax)?;
            push(c, m, c.ecx)?;
            push(c, m, c.edx)?;
            c.ecx = at(c.esp, 0x48);
            c.eax = c.edi;
            put8(m, c.esp, 0x40, 0)?;
            m.call(c, TRAJECTORY, 0x1f_f27b)
        }
    }
}

fn trajectory_found(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 0x30)?;
    logic(c, c.eax);
    low8(&mut c.ebx, 1);
    if c.eax != 0 {
        load(c, m, 0, c.ebp, 0)?;
        for (axis, pc) in [(0, 0x1f_f2f3), (4, 0x1f_f300), (8, 0x1f_f30e)] {
            load(c, m, 1, c.esi, axis)?;
            sse_reg(c, pc, SseOp::MulSs, 1, 0)?;
            store(c, m, c.eax, axis, 1)?;
        }
    }
    c.esi = get(m, c.esp, 0x34)?;
    logic(c, c.esi);
    if c.esi == 0 {
        return trajectory_leave(c, m);
    }
    let high = get8(m, c.esp, 0x14)?;
    low8(&mut c.eax, high);
    test8(c, high);
    if high == 0 {
        c.eax = c.edi;
        return m.call(c, FLIGHT_TIME, 0x1f_f33e);
    }
    c.xmm[0] = [0; 16];
    c.edi = pop(c, m)?;
    store(c, m, c.esi, 0, 0)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low8(&mut c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    m.ret(c, 0x24)
}

fn trajectory_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low8(&mut c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    m.ret(c, 0x24)
}

fn trajectory_failed(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low8(&mut c.eax, 0);
    test8(c, 0);
    c.ebx = pop(c, m)?;
    m.ret(c, 0x24)
}

fn trajectory_unknown(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low8(&mut c.eax, c.edx as u8);
    c.ebx = pop(c, m)?;
    m.ret(c, 0x24)
}

/// `0x1ff6c0`: whether the target in EAX is in the actor's grenade range,
/// writing its object to arg 2.
fn grenade_target(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_f6e7 => grenade_range(c, m),
        0x1f_f763 => {
            c.edx = get(m, c.edi, 8)?;
            c.edx = record(c, c.edx, 0xc4);
            c.esi = c.eax;
            c.eax = m.u32(PROPS)?;
            c.ecx = get(m, c.eax, 0x44)?;
            let seen = get8(m, at(c.edx, c.ecx), 0x23)?;
            low8(&mut c.eax, seen);
            test8(c, seen);
            if seen == 0 {
                return grenade_refused(c, m);
            }
            let flag = get8(m, c.esi, 0x5e)?;
            low8(&mut c.eax, flag);
            test8(c, flag);
            if flag != 0 {
                return grenade_refused(c, m);
            }
            let kind = get16(m, c.edi, 0x24)?;
            low16(&mut c.eax, kind);
            cmp16(c, kind, 1);
            if kind as i16 >= 1 {
                cmp16(c, kind, 2);
                if kind as i16 <= 2 {
                    return grenade_object(c, m);
                }
            }
            c.eax = c.edi;
            m.call(c, 0x25_d970, 0x1f_f7a2)
        }
        0x1f_f7a2 => {
            let valid = c.eax as u8;
            test8(c, valid);
            if valid == 0 {
                return grenade_refused(c, m);
            }
            grenade_object(c, m)
        }
        _ => {
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0xc)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            c.esi = record(c, c.esi, 0x888);
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.eax = m.u32(ACTORS)?;
            let records = get(m, c.eax, 0x44)?;
            c.esi = add(c, c.esi, records);
            low8(&mut c.ebx, 0);
            test8(c, 0);
            m.call(c, WEAPON_DATUM, 0x1f_f6e7)
        }
    }
}

fn grenade_range(c: &mut CpuAbi, m: &mut Guest) -> Step {
    logic(c, c.eax);
    if c.eax == 0 {
        return grenade_refused(c, m);
    }
    // The distance from the actor to the point, on the x87 stack.
    for (i, (load_pc, sub_pc)) in [
        (0x1f_f6ef, 0x1f_f6f2),
        (0x1f_f6f8, 0x1f_f6fb),
        (0x1f_f701, 0x1f_f704),
    ]
    .into_iter()
    .enumerate()
    {
        let axis = 4 * i as u32;
        let point = at(c.ebp, axis);
        x87(c, m, load_pc, &[0xd9, 0x45, axis as u8], Some(point))?;
        let own = at(c.esi, 0x238 + axis);
        let offset = (0x238 + axis).to_le_bytes();
        let bytes = [0xd8, 0xa6, offset[0], offset[1], 0, 0];
        x87(c, m, sub_pc, &bytes, Some(own))?;
    }
    for (pc, bytes) in [
        (0x1f_f70a, [0xd9, 0xc2]),
        (0x1f_f70c, [0xde, 0xcb]),
        (0x1f_f70e, [0xd9, 0xc0]),
        (0x1f_f710, [0xd8, 0xc9]),
        (0x1f_f712, [0xde, 0xc3]),
        (0x1f_f714, [0xd9, 0xc1]),
        (0x1f_f716, [0xd8, 0xca]),
        (0x1f_f718, [0xde, 0xc3]),
        (0x1f_f71a, [0xd9, 0xca]),
        (0x1f_f71c, [0xd9, 0xfa]),
        (0x1f_f71e, [0xdd, 0xda]),
        (0x1f_f720, [0xdd, 0xd8]),
    ] {
        x87_st(c, m, pc, bytes)?;
    }
    x87_esp(c, m, 0x1f_f722, [0xd9, 0x5c], 0x14)?;
    let near = at(c.eax, 0x18);
    x87(c, m, 0x1f_f726, &[0xd9, 0x40, 0x18], Some(near))?;
    x87_esp(c, m, 0x1f_f729, [0xd9, 0x44], 0x14)?;
    x87_st(c, m, 0x1f_f72d, [0xdf, 0xf1])?;
    x87_st(c, m, 0x1f_f72f, [0xdd, 0xd8])?;
    if below_or_equal(c) {
        return grenade_refused(c, m);
    }
    load(c, m, 0, c.eax, 0x1c)?;
    comiss_at(c, m, 0x1f_f73c, 0, c.esp, 0x14)?;
    if below_or_equal(c) {
        return grenade_refused(c, m);
    }
    cmp(c, c.edi, NONE);
    if c.edi == NONE {
        return grenade_accepted(c, m);
    }
    c.ecx = m.u32(TARGETS)?;
    c.edx = get(m, c.ecx, 0x44)?;
    c.edi = record(c, c.edi, 0x3c);
    c.edi = add(c, c.edi, c.edx);
    c.ecx = c.edi;
    m.call(c, PROP_GET, 0x1f_f763)
}

fn grenade_object(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = get(m, c.esi, 0x3c)?;
    c.eax = get(m, c.esp, 0x18)?;
    put(m, c.eax, 0, c.edx)?;
    grenade_accepted(c, m)
}

fn grenade_accepted(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low8(&mut c.eax, 1);
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

fn grenade_refused(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low8(&mut c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1ff7d0`: whether a blast at arg 1 spares allies: XMM1 and XMM2 are the
/// radii for allies and players, and the allies in range go to arg 2.
fn collateral_damage(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_f837 => {
            c.edi = c.eax;
            m.call(c, 0x1e_47d0, 0x1f_f83e)
        }
        0x1f_f83e | 0x1f_f8b0 => {
            c.edi = c.eax;
            logic(c, c.edi);
            if c.edi != 0 {
                ally(c, m)
            } else {
                blast_players(c, m)
            }
        }
        0x1f_f85a => {
            let ally_of = c.eax as u8;
            test8(c, ally_of);
            if ally_of == 0 {
                return ally_close(c, m);
            }
            load(c, m, 0, c.esp, 0x14)?;
            comiss_at(c, m, 0x1f_f864, 0, c.esp, 0x70)?;
            if !below_or_equal(c) {
                c.eax = get(m, c.edi, 0x1c)?;
                cmp(c, c.eax, NONE);
                if c.eax != NONE {
                    c.edx = m.u32(CLUMPS)?;
                    c.ecx = get(m, c.edx, 0x44)?;
                    c.eax = record(c, c.eax, 0x34);
                    let members = get16(m, at(c.eax, c.ecx), 0x14)?;
                    low16(&mut c.edx, members);
                    let count = get16(m, c.esp, 0x10)?;
                    put16(m, c.esp, 0x10, count.wrapping_add(members))?;
                    add16_flags(c, count, members);
                } else {
                    let count = get(m, c.esp, 0x10)?;
                    let count = inc(c, count);
                    put(m, c.esp, 0x10, count)?;
                }
            }
            next_ally(c, m)
        }
        0x1f_f9bd => {
            let al = c.eax as u8;
            let set = u8::from(al != 0);
            cmp8(c, 0, set);
            let carried = 0u8.wrapping_sub(set);
            inc_flags(c, carried as i8 as u32);
            low8(&mut c.eax, carried.wrapping_add(1));
            player_allied(c, m)
        }
        0x1f_f9d2 => player_allied(c, m),
        _ => {
            c.esp = sub(c, c.esp, 0x64);
            c.ecx = m.u32(ACTORS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.eax = record(c, c.eax, 0x888);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x70)?;
            c.eax = add(c, c.eax, c.edx);
            comiss_reg(c, 0x1f_f7ef, 1, 2)?;
            push(c, m, c.esi)?;
            c.ebx = c.eax;
            push(c, m, c.edi)?;
            put(m, c.esp, 0x20, c.ebx)?;
            c.xmm[0] = c.xmm[1];
            if below_or_equal(c) {
                c.xmm[0] = c.xmm[2];
            }
            let clump = get16(m, c.ebx, 0x24)?;
            low16(&mut c.edx, clump);
            sse_reg(c, 0x1f_f806, SseOp::MulSs, 1, 1)?;
            store(c, m, c.esp, 0x14, 1)?;
            c.xmm[1] = c.xmm[2];
            sse_reg(c, 0x1f_f813, SseOp::MulSs, 1, 2)?;
            push(c, m, 2)?;
            c.ecx = c.ebp;
            c.eax = at(c.esp, 0x28);
            store(c, m, c.esp, 0x20, 1)?;
            put8(m, c.esp, 0x7c, 1)?;
            put(m, c.esp, 0x14, 0)?;
            m.call(c, 0x1e_4770, 0x1f_f837)
        }
    }
}

/// `add word [mem], reg16`'s flags.
fn add16_flags(c: &mut CpuAbi, a: u16, b: u16) {
    let result = a.wrapping_add(b);
    logic_flags(c, sx(result));
    c.eflags &= !(CF | 0x10 | OF);
    c.eflags_defined |= STATUS;
    let carry = u32::from(u32::from(a) + u32::from(b) > 0xffff);
    let adjust = u32::from((a ^ b ^ result) & 0x10);
    let overflow = u32::from((!(a ^ b) & (a ^ result)) & 0x8000 != 0);
    c.eflags |= carry | adjust | overflow << 11;
}

/// Tests the actor in EDI against the actor's own clump.
fn ally(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = logic(c, 0);
    let own = get16(m, c.ebx, 0x24)?;
    low16(&mut c.ecx, own);
    c.esi = logic(c, 0);
    let other = get16(m, c.edi, 0x24)?;
    low16(&mut c.esi, other);
    cmp16(c, own, other);
    if own == other {
        return ally_close(c, m);
    }
    m.call(c, 0x1d_f560, 0x1f_f85a)
}

/// A blast near the actor's own side refuses the throw.
fn ally_close(c: &mut CpuAbi, m: &mut Guest) -> Step {
    load(c, m, 0, c.esp, 0x1c)?;
    comiss_at(c, m, 0x1f_f89c, 0, c.esp, 0x70)?;
    if !below_or_equal(c) {
        return blast_refused(c, m);
    }
    next_ally(c, m)
}

fn next_ally(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = at(c.esp, 0x24);
    m.call(c, 0x1e_47d0, 0x1f_f8b0)
}

fn blast_players(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = m.u32(UNITS)?;
    c.esi = logic(c, NONE);
    blast_next_player(c, m)
}

/// The players after ESI, up to the next one that needs a team test.
fn blast_next_player(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let mut links = 0..MAX_LINKS;
    loop {
        follow(&mut links, c.edi)?;
        c.eax = at(c.esi, 1);
        logic(c, c.eax);
        if (c.eax as i32) < 0 {
            break;
        }
        c.esi = get(m, c.edi, 0x38)?;
        cmp(c, c.eax, c.esi);
        if c.eax as i32 >= c.esi as i32 {
            break;
        }
        c.edx = get(m, c.edi, 0x48)?;
        if !next_set_bit(c, m)? {
            break;
        }
        cmp(c, c.eax, NONE);
        if c.eax == NONE {
            break;
        }
        c.ecx = get(m, c.edi, 0x24)?;
        c.edx = get(m, c.edi, 0x44)?;
        c.ecx = imul(c, c.ecx, c.eax);
        c.ecx = add(c, c.ecx, c.edx);
        c.esi = c.eax;
        if c.ecx == 0 {
            break;
        }
        c.eax = get(m, c.ecx, 0x2c)?;
        cmp(c, c.eax, NONE);
        if c.eax == NONE {
            continue;
        }
        c.eax = logic(c, c.eax & 0xffff);
        c.edx = at(c.eax, c.eax.wrapping_mul(2));
        c.eax = m.u32(OBJECTS)?;
        c.ecx = get(m, c.eax, 0x44)?;
        c.eax = get(m, at(c.ecx, c.edx.wrapping_mul(4)), 8)?;
        load(c, m, 2, c.eax, 0x34)?;
        sse_at(c, m, 0x1f_f93d, SseOp::SubSs, 2, c.ebp, 4)?;
        load(c, m, 1, c.eax, 0x30)?;
        load(c, m, 0, c.eax, 0x38)?;
        sse_at(c, m, 0x1f_f94c, SseOp::SubSs, 0, c.ebp, 8)?;
        sse_at(c, m, 0x1f_f951, SseOp::SubSs, 1, c.ebp, 0)?;
        c.edx = get(m, c.esp, 0x20)?;
        c.eax = add(c, c.eax, 0x30);
        let team = get16(m, c.edx, 0x24)?;
        low16(&mut c.eax, team);
        cmp16(c, team, 1);
        c.xmm[3] = c.xmm[2];
        sse_reg(c, 0x1f_f968, SseOp::MulSs, 3, 2)?;
        sse_reg(c, 0x1f_f96c, SseOp::MulSs, 0, 0)?;
        c.xmm[2] = c.xmm[1];
        sse_reg(c, 0x1f_f973, SseOp::AddSs, 0, 3)?;
        sse_reg(c, 0x1f_f977, SseOp::MulSs, 2, 1)?;
        sse_reg(c, 0x1f_f97b, SseOp::AddSs, 0, 2)?;
        store(c, m, c.esp, 0x18, 0)?;
        if team == 1 {
            if player_in_range(c, m)? {
                return blast_refused(c, m);
            }
            continue;
        }
        cmp16(c, team, 0xffff);
        if team != 0xffff {
            c.ecx = m.u32(OPTIONS)?;
            c.ecx = get(m, c.ecx, 8)?;
            cmp(c, c.ecx, 1);
            if c.ecx == 1 {
                test16(c, team);
                if (team as i16) >= 0 {
                    cmp16(c, team, 0x10);
                    if (team as i16) < 0x10 {
                        c.edx = sx(team);
                        c.eax = m.u32(ALLEGIANCES)?;
                        c.edx = shl(c, c.edx, 4);
                        c.eax = add(c, c.eax, 0xc4);
                        c.edx = inc(c, c.edx);
                        push(c, m, c.eax)?;
                        return m.call(c, 0x0b_fe60, 0x1f_f9bd);
                    }
                }
            } else {
                cmp(c, c.ecx, 2);
                if c.ecx == 2 {
                    return call(c, m, &[1, c.eax], 0x15_e020, 0x1f_f9d2);
                }
            }
        }
        count_near_ally(c, m)?;
    }
    blast_report(c, m)
}

/// A player on a tested team: an ally in range refuses unless AL is set.
fn player_allied(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let hostile = c.eax as u8;
    test8(c, hostile);
    load(c, m, 0, c.esp, 0x18)?;
    if hostile == 0 {
        if player_in_range(c, m)? {
            return blast_refused(c, m);
        }
    } else {
        count_near_ally(c, m)?;
    }
    blast_next_player(c, m)
}

fn player_in_range(c: &mut CpuAbi, m: &mut Guest) -> Fault<bool> {
    load(c, m, 1, c.esp, 0x1c)?;
    comiss_reg(c, 0x1f_f9fa, 1, 0)?;
    Ok(!below_or_equal(c))
}

fn count_near_ally(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    load(c, m, 1, c.esp, 0x14)?;
    comiss_reg(c, 0x1f_f9e2, 1, 0)?;
    if !below_or_equal(c) {
        let count = get(m, c.esp, 0x10)?;
        let count = inc(c, count);
        put(m, c.esp, 0x10, count)?;
    }
    Ok(())
}

/// Scans the bit array at EDX from EAX below ESI.
fn next_set_bit(c: &mut CpuAbi, m: &Guest) -> Fault<bool> {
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

fn blast_refused(c: &mut CpuAbi, m: &mut Guest) -> Step {
    put8(m, c.esp, 0x78, 0)?;
    blast_report(c, m)
}

fn blast_report(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 0x7c)?;
    logic(c, c.eax);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    if c.eax != 0 {
        let count = get16(m, c.esp, 0)?;
        low16(&mut c.ecx, count);
        put16(m, c.eax, 0, count)?;
    }
    let spared = get8(m, c.esp, 0x68)?;
    low8(&mut c.eax, spared);
    c.esp = add(c, c.esp, 0x64);
    m.ret(c, 8)
}

/// `0x1ffa30`: plans and commits the actor in EBX's throw at arg 1.
fn plan_trajectory(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_fa59 => {
            c.ecx = c.eax;
            c.eax = logic(c, 0);
            let object = get16(m, c.ebp, 0xc)?;
            low16(&mut c.eax, object);
            cmp16(c, object, 0xffff);
            put(m, c.esp, 0x48, c.ecx)?;
            if object != 0xffff {
                push(c, m, c.ebp)?;
                c.edi = at(c.esp, 0x18);
                return m.call(c, 0x21_04b0, 0x1f_fa79);
            }
            c.edx = c.ebp;
            c.eax = get(m, c.edx, 0)?;
            put(m, c.esp, 0x14, c.eax)?;
            c.eax = get(m, c.edx, 4)?;
            c.edx = get(m, c.edx, 8)?;
            put(m, c.esp, 0x18, c.eax)?;
            put(m, c.esp, 0x1c, c.edx)?;
            plan_solve(c, m)
        }
        0x1f_fa79 => {
            let found = c.eax as u8;
            test8(c, found);
            if found == 0 {
                c.ecx = c.ebp;
                c.edx = get(m, c.ecx, 0)?;
                c.eax = get(m, c.ecx, 4)?;
                c.ecx = get(m, c.ecx, 8)?;
                put(m, c.esp, 0x14, c.edx)?;
                put(m, c.esp, 0x18, c.eax)?;
                put(m, c.esp, 0x1c, c.ecx)?;
            }
            c.ecx = get(m, c.esp, 0x48)?;
            plan_solve(c, m)
        }
        0x1f_faec => {
            let solved = c.eax as u8;
            test8(c, solved);
            if solved == 0 {
                return plan_refused(c, m);
            }
            c.eax = get(m, c.esi, 0x26c)?;
            c.edi = get(m, c.esp, 0x50)?;
            c.ecx = get(m, c.esp, 0xc)?;
            cmp(c, c.eax, NONE);
            let seen = c.eax != NONE;
            c.eax = get(m, c.esp, 0x48)?;
            low8(&mut c.edx, u8::from(seen));
            push(c, m, c.edx)?;
            push(c, m, c.edi)?;
            push(c, m, c.eax)?;
            push(c, m, c.ecx)?;
            c.eax = at(c.esp, 0x48);
            c.edx = at(c.esp, 0x30);
            c.ecx = c.ebx;
            m.call(c, COMMIT_THROW, 0x1f_fb1f)
        }
        0x1f_fb1f => plan_commit(c, m),
        _ => {
            c.esp = sub(c, c.esp, 0x38);
            c.eax = m.u32(ACTORS)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x40)?;
            push(c, m, c.esi)?;
            c.esi = c.ebx;
            c.esi = record(c, c.esi, 0x888);
            push(c, m, c.edi)?;
            c.edi = get(m, c.eax, 0x44)?;
            c.ecx = c.ebx;
            c.esi = add(c, c.esi, c.edi);
            m.call(c, WEAPON_DATUM, 0x1f_fa59)
        }
    }
}

fn plan_solve(c: &mut CpuAbi, m: &mut Guest) -> Step {
    logic(c, c.ecx);
    if c.ecx == 0 {
        return plan_refused(c, m);
    }
    c.eax = at(c.esi, 0x22c);
    c.edx = get(m, c.eax, 0)?;
    put(m, c.esp, 0x20, c.edx)?;
    c.edx = get(m, c.eax, 4)?;
    c.eax = get(m, c.eax, 8)?;
    put(m, c.esp, 0x24, c.edx)?;
    put(m, c.esp, 0x28, c.eax)?;
    c.edx = at(c.esp, 0x48);
    push(c, m, c.edx)?;
    c.eax = at(c.esp, 0x3c);
    push(c, m, c.eax)?;
    c.edx = at(c.esp, 0x18);
    push(c, m, c.edx)?;
    c.edx = get(m, c.ecx, 0x14)?;
    c.ecx = sx(get16(m, c.ecx, 4)?);
    push(c, m, 0)?;
    push(c, m, 0)?;
    c.eax = at(c.esp, 0x28);
    push(c, m, c.eax)?;
    push(c, m, c.edx)?;
    c.eax = at(c.esp, 0x3c);
    push(c, m, c.eax)?;
    push(c, m, c.ecx)?;
    c.eax = at(c.esp, 0x30);
    c.ecx = at(c.esp, 0x50);
    m.call(c, 0x1f_f200, 0x1f_faec)
}

fn plan_commit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let thrown = c.eax as u8;
    test8(c, thrown);
    if thrown == 0 {
        return plan_refused(c, m);
    }
    c.edx = m.u32(TIME)?;
    let rate = get16(m, c.edx, 2)?;
    low16(&mut c.eax, rate);
    load(c, m, 0, c.esp, 0x10)?;
    put16(m, c.esi, 0x7c4, rate)?;
    c.edx = get(m, c.ebp, 0)?;
    c.ecx = at(c.esi, 0x7d0);
    put(m, c.ecx, 0, c.edx)?;
    c.eax = get(m, c.ebp, 4)?;
    put(m, c.ecx, 4, c.eax)?;
    c.edx = get(m, c.ebp, 8)?;
    put(m, c.ecx, 8, c.edx)?;
    c.eax = get(m, c.ebp, 0xc)?;
    put(m, c.ecx, 0xc, c.eax)?;
    c.ecx = get(m, c.esp, 0x4c)?;
    c.eax = get(m, c.esp, 0x2c)?;
    c.edx = at(c.esi, 0x7e8);
    put(m, c.esi, 0x7e0, c.ecx)?;
    c.ecx = get(m, c.esp, 0x30)?;
    put(m, c.edx, 0, c.eax)?;
    c.eax = get(m, c.esp, 0x34)?;
    put(m, c.edx, 4, c.ecx)?;
    let arc = get8(m, c.esp, 0x54)?;
    low8(&mut c.ecx, arc);
    put(m, c.esi, 0x7e4, c.edi)?;
    c.edi = pop(c, m)?;
    store(c, m, c.esi, 0x7f4, 0)?;
    put8(m, c.esi, 0x7c6, 0)?;
    put8(m, c.esi, 0x7cc, arc)?;
    c.esi = pop(c, m)?;
    put(m, c.edx, 8, c.eax)?;
    low8(&mut c.eax, 1);
    plan_leave(c, m)
}

fn plan_refused(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    low8(&mut c.eax, 0);
    test8(c, 0);
    plan_leave(c, m)
}

fn plan_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0x38);
    m.ret(c, 0x10)
}

// Aim and target points.

/// `0x1ffbd0`: aims the weapon of the unit in EAX, easing the error by range.
fn weapon_aim(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_fbfe => aim_barrel(c, m),
        0x1f_fcb7 => aim_error(c, m),
        0x1f_fd91 => aim_leave(c, m),
        _ => {
            c.ecx = m.u32(OBJECTS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.esp = sub(c, c.esp, 0x10);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x1c)?;
            push(c, m, c.esi)?;
            c.esi = c.eax;
            c.eax = c.ebp;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = at(c.eax, c.eax.wrapping_mul(2));
            c.eax = get(m, at(c.edx, c.eax.wrapping_mul(4)), 8)?;
            push(c, m, c.edi)?;
            c.edi = get(m, c.eax, 0)?;
            push(c, m, c.edi)?;
            c.ecx = c.esi;
            m.call(c, 0x1e_5280, 0x1f_fbfe)
        }
    }
}

fn aim_barrel(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = c.eax;
    low8(&mut c.eax, 0);
    test8(c, 0);
    logic(c, c.ebx);
    if c.ebx == 0 {
        return aim_leave(c, m);
    }
    c.edx = m.u32(TAGS)?;
    c.xmm[0] = [0; 16];
    c.edi = logic(c, c.edi & 0xffff);
    c.edi = shl(c, c.edi, 4);
    c.edi = get(m, at(c.edi, c.edx), 8)?;
    c.edx = get(m, c.esp, 0x28)?;
    low8(&mut c.ecx, 0);
    test8(c, 0);
    test16(c, c.edx as u16);
    store(c, m, c.esp, 0x24, 0)?;
    if (c.edx as u16 as i16) < 0 {
        return aim_leave(c, m);
    }
    c.edx = sx(c.edx as u16);
    let barrels = get(m, c.edi, 0x2d0)?;
    cmp(c, c.edx, barrels);
    if c.edx as i32 >= barrels as i32 {
        return aim_leave(c, m);
    }
    c.eax = get(m, c.edi, 0x2d4)?;
    c.edx = imul(c, c.edx, 0xec);
    c.esi = record(c, c.esi, 0x888);
    c.edx = add(c, c.edx, c.eax);
    c.eax = m.u32(ACTORS)?;
    c.edi = get(m, c.eax, 0x44)?;
    c.eax = get(m, c.edx, 0x90)?;
    c.esi = add(c, c.esi, c.edi);
    cmp(c, c.eax, NONE);
    if c.eax != NONE {
        c.edx = m.u32(TAGS)?;
        c.eax = logic(c, c.eax & 0xffff);
        c.eax = shl(c, c.eax, 4);
        c.edi = get(m, at(c.eax, c.edx), 8)?;
        c.eax = get(m, c.edi, 0xbc)?;
        c.eax = shr(c, c.eax, 1);
        let flag = c.eax as u8 & 1;
        test8(c, flag);
        if flag != 0 {
            load(c, m, 1, c.edi, 0x164)?;
            comiss_reg(c, 0x1f_fca1, 1, 0)?;
            if !below_or_equal(c) {
                c.eax = get(m, c.esp, 0x30)?;
                c.ecx = get(m, c.esp, 0x2c)?;
                return m.call(c, 0x03_ea30, 0x1f_fcb7);
            }
        }
    }
    let target = get(m, c.esi, 0x26c)?;
    cmp(c, target, NONE);
    if target != NONE {
        return aim_call(c, m);
    }
    aim_from_actor(c, m)
}

/// The error scale at the range the callee left on the x87 stack.
fn aim_error(c: &mut CpuAbi, m: &mut Guest) -> Step {
    x87_esp(c, m, 0x1f_fcb7, [0xd9, 0x5c], 0x10)?;
    c.xmm[2] = [0; 16];
    comiss_at(c, m, 0x1f_fcbe, 2, c.ebx, 0x44)?;
    load(c, m, 0, ONE, 0)?;
    if !below_or_equal(c) {
        c.xmm[3] = c.xmm[2];
    } else {
        load(c, m, 1, c.ebx, 0x44)?;
        comiss_reg(c, 0x1f_fcd6, 1, 0)?;
        c.xmm[3] = c.xmm[0];
        if below_or_equal(c) {
            c.xmm[3] = c.xmm[1];
        }
    }
    comiss_at(c, m, 0x1f_fce1, 2, c.ebx, 0x40)?;
    c.xmm[1] = c.xmm[0];
    sse_reg(c, 0x1f_fce8, SseOp::SubSs, 1, 3)?;
    if below_or_equal(c) {
        load(c, m, 2, c.ebx, 0x40)?;
        comiss_reg(c, 0x1f_fcf3, 2, 0)?;
        c.xmm[2] = c.xmm[0];
        if below_or_equal(c) {
            load(c, m, 2, c.ebx, 0x40)?;
        }
    }
    sse_reg(c, 0x1f_fd00, SseOp::SubSs, 0, 2)?;
    c.xmm[2] = c.xmm[0];
    load(c, m, 0, c.esp, 0x10)?;
    comiss_at(c, m, 0x1f_fd0d, 0, c.ebx, 0x3c)?;
    if !below(c) {
        store(c, m, c.esp, 0x24, 1)?;
    } else {
        load(c, m, 3, c.ebx, 0x38)?;
        comiss_reg(c, 0x1f_fd20, 3, 0)?;
        if !below(c) {
            store(c, m, c.esp, 0x24, 2)?;
        } else {
            sse_at(c, m, 0x1f_fd2d, SseOp::SubSs, 0, c.ebx, 0x38)?;
            sse_reg(c, 0x1f_fd32, SseOp::SubSs, 1, 2)?;
            sse_reg(c, 0x1f_fd36, SseOp::MulSs, 0, 1)?;
            load(c, m, 1, c.ebx, 0x3c)?;
            sse_at(c, m, 0x1f_fd3f, SseOp::SubSs, 1, c.ebx, 0x38)?;
            sse_reg(c, 0x1f_fd44, SseOp::DivSs, 0, 1)?;
            sse_reg(c, 0x1f_fd48, SseOp::AddSs, 0, 2)?;
            store(c, m, c.esp, 0x24, 0)?;
        }
    }
    low8(&mut c.ecx, 1);
    aim_call(c, m)
}

/// Aims with the caller's vector, passing the error when CL is set.
fn aim_call(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 0x48)?;
    c.edx = get(m, c.esp, 0x3c)?;
    push(c, m, c.eax)?;
    c.eax = get(m, c.esp, 0x3c)?;
    push(c, m, c.edx)?;
    c.edx = get(m, c.esp, 0x3c)?;
    let scaled = c.ecx as u8 != 0;
    // `neg cl` leaves CF for the `sbb` that builds the pointer mask.
    let byte_value = 0u8.wrapping_sub(c.ecx as u8);
    low8(&mut c.ecx, byte_value);
    push(c, m, c.eax)?;
    push(c, m, c.edx)?;
    c.edx = get(m, c.esp, 0x3c)?;
    c.eax = at(c.esp, 0x34);
    c.ecx = if scaled { NONE } else { 0 };
    c.ecx = logic(c, c.ecx & c.eax);
    c.eax = get(m, c.esp, 0x38)?;
    push(c, m, c.ecx)?;
    c.ecx = get(m, c.esp, 0x44)?;
    push(c, m, c.ecx)?;
    push(c, m, c.edx)?;
    push(c, m, c.eax)?;
    aim_finish(c, m)
}

/// Aims from the actor's head when the weapon has no error and no target.
fn aim_from_actor(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = add(c, c.esi, 0x238);
    c.ecx = get(m, c.esi, 0)?;
    c.edx = get(m, c.esi, 4)?;
    c.eax = get(m, c.esi, 8)?;
    put(m, c.esp, 0x18, c.edx)?;
    c.edx = get(m, c.esp, 0x48)?;
    push(c, m, c.edx)?;
    c.edx = get(m, c.esp, 0x38)?;
    put(m, c.esp, 0x18, c.ecx)?;
    c.ecx = get(m, c.esp, 0x30)?;
    load(c, m, 0, c.ecx, 8)?;
    c.ecx = get(m, c.esp, 0x3c)?;
    put(m, c.esp, 0x20, c.eax)?;
    c.eax = get(m, c.esp, 0x40)?;
    push(c, m, c.eax)?;
    c.eax = get(m, c.esp, 0x38)?;
    push(c, m, c.ecx)?;
    push(c, m, c.edx)?;
    c.edx = get(m, c.esp, 0x38)?;
    push(c, m, 0)?;
    push(c, m, c.eax)?;
    c.ecx = at(c.esp, 0x2c);
    push(c, m, c.ecx)?;
    store(c, m, c.esp, 0x38, 0)?;
    push(c, m, c.edx)?;
    aim_finish(c, m)
}

fn aim_finish(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = get(m, c.esp, 0x60)?;
    c.eax = get(m, c.esp, 0x64)?;
    c.ecx = c.ebp;
    m.call(c, 0x10_0dd0, 0x1f_fd91)
}

fn aim_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x10);
    m.ret(c, 0x28)
}

/// `0x1ffe00`: picks the marker of the target at arg 2 that actor arg 1 can
/// hit most directly.
fn target_marker(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_fe74 => {
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.eax = logic(c, c.eax & 0xffff);
                c.ecx = at(c.eax, c.eax.wrapping_mul(2));
                c.edx = get(m, at(c.esi, c.ecx.wrapping_mul(4)), 8)?;
                c.eax = get(m, c.edx, 0)?;
                c.ecx = get(m, c.esp, 0xb4)?;
                push(c, m, c.eax)?;
                return m.call(c, 0x1e_5280, 0x1f_fe94);
            }
            marker_eligible(c, m)
        }
        0x1f_fe94 => {
            put(m, c.esp, 0x14, c.eax)?;
            marker_eligible(c, m)
        }
        0x1f_fece => marker_in_range(c, m),
        0x1f_ff77 => {
            c.eax = get(m, c.ebx, 0x68)?;
            logic(c, c.eax);
            put(m, c.esp, 0x18, 0)?;
            if c.eax as i32 <= 0 {
                return marker_none(c, m);
            }
            c.eax = logic(c, 0);
            next_marker(c, m)
        }
        0x1f_fff9 => {
            test16(c, c.eax as u16);
            if c.eax as u16 == 0 {
                return marker_step(c, m);
            }
            for (from, own, pc) in [
                (0x34, 0xa0, 0x20_0008),
                (0x38, 0xa4, 0x20_001d),
                (0x3c, 0xa8, 0x20_0032),
            ] {
                load(c, m, 0, c.esp, from)?;
                sse_at(c, m, pc, SseOp::SubSs, 0, c.esp, own)?;
                if from < 0x3c {
                    store(c, m, c.esp, from - 0x14, 0)?;
                }
            }
            c.eax = at(c.esp, 0x20);
            store(c, m, c.esp, 0x28, 0)?;
            m.call(c, NORMALIZE, 0x20_004a)
        }
        0x20_004a => {
            let zero = m.u32(ZERO)?;
            compare(c, 0x20_004a, SseOp::Ucomiss, 0, zero)?;
            // `lahf`
            c.eax = c.eax & !0xff00 | (c.eflags & 0xd5 | 2) << 8;
            test8(c, (c.eax >> 8) as u8 & 0x44);
            if c.eflags & PF == 0 {
                return marker_step(c, m);
            }
            c.ecx = at(c.esp, 0x20);
            c.edx = at(c.esp, 0x7c);
            m.call(c, 0x11_ce20, 0x20_0064)
        }
        0x20_0064 => marker_score(c, m),
        _ => {
            c.esp = sub(c, c.esp, 0xa0);
            c.ecx = get(m, c.esp, 0xa4)?;
            c.eax = m.u32(ACTORS)?;
            c.edx = m.u32(OBJECTS)?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.eax, 0x44)?;
            c.eax = get(m, c.esp, 0xb0)?;
            push(c, m, c.esi)?;
            c.esi = get(m, c.edx, 0x44)?;
            c.edx = m.u32(TAGS)?;
            push(c, m, c.edi)?;
            c.edi = c.ecx;
            c.edi = record(c, c.edi, 0x888);
            c.eax = logic(c, c.eax & 0xffff);
            c.edi = add(c, c.edi, c.ebp);
            c.ebp = at(c.eax, c.eax.wrapping_mul(2));
            c.ebp = shl(c, c.ebp, 2);
            c.ebx = get(m, at(c.esi, c.ebp), 8)?;
            c.eax = get(m, c.ebx, 0)?;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = shl(c, c.eax, 4);
            c.eax = get(m, at(c.eax, c.edx), 8)?;
            put(m, c.esp, 0x18, c.eax)?;
            c.eax = c.ecx;
            put8(m, c.esp, 0x13, 0)?;
            put(m, c.esp, 0x14, 0)?;
            m.call(c, UNIT_WEAPON, 0x1f_fe74)
        }
    }
}

fn marker_eligible(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let kind = get8(m, c.ebx, 0xaa)?;
    low8(&mut c.ecx, kind);
    c.xmm[0] = [0; 16];
    c.eax = logic(c, NONE);
    test8(c, kind);
    store(c, m, c.esp, 0x2c, 0)?;
    put(m, c.esp, 0x1c, c.eax)?;
    if kind == 0 {
        let parent = get(m, c.ebx, 0x13c)?;
        cmp(c, parent, c.eax);
        if parent != c.eax {
            return marker_none(c, m);
        }
    }
    c.eax = get(m, c.esp, 0xb8)?;
    c.esi = at(c.esp, 0x20);
    m.call(c, 0x0b_9dd0, 0x1f_fece)
}

fn marker_in_range(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 0x14)?;
    logic(c, c.eax);
    if c.eax == 0 {
        return marker_none(c, m);
    }
    load(c, m, 2, c.esp, 0x28)?;
    sse_at(c, m, 0x1f_fee0, SseOp::SubSs, 2, c.edi, 0x240)?;
    load(c, m, 0, c.esp, 0x20)?;
    sse_at(c, m, 0x1f_feee, SseOp::SubSs, 0, c.edi, 0x238)?;
    load(c, m, 1, c.esp, 0x24)?;
    sse_at(c, m, 0x1f_fefc, SseOp::SubSs, 1, c.edi, 0x23c)?;
    load(c, m, 3, c.eax, 0x20)?;
    c.xmm[4] = c.xmm[2];
    sse_reg(c, 0x1f_ff0c, SseOp::MulSs, 4, 2)?;
    c.xmm[2] = c.xmm[0];
    sse_reg(c, 0x1f_ff13, SseOp::MulSs, 2, 0)?;
    c.xmm[0] = c.xmm[1];
    sse_reg(c, 0x1f_ff1a, SseOp::MulSs, 0, 1)?;
    sse_reg(c, 0x1f_ff1e, SseOp::AddSs, 4, 2)?;
    sse_reg(c, 0x1f_ff22, SseOp::AddSs, 4, 0)?;
    c.xmm[0] = c.xmm[3];
    sse_reg(c, 0x1f_ff29, SseOp::MulSs, 0, 3)?;
    comiss_reg(c, 0x1f_ff2d, 0, 4)?;
    if below_or_equal(c) {
        return marker_none(c, m);
    }
    c.ecx = get(m, c.esp, 0x18)?;
    c.eax = get(m, c.ecx, 0x38)?;
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return marker_none(c, m);
    }
    c.edx = m.u32(TAGS)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.ebx = get(m, at(c.eax, c.edx), 8)?;
    c.eax = get(m, c.ebx, 0x68)?;
    logic(c, c.eax);
    put(m, c.esp, 0x30, c.ebx)?;
    if c.eax as i32 <= 0 {
        return marker_none(c, m);
    }
    c.eax = get(m, c.esp, 0xb4)?;
    c.ecx = at(c.esp, 0x34);
    m.call(c, GUN_POSITION, 0x1f_ff77)
}

/// The markers from EAX, up to the next one the object still has.
fn next_marker(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let mut links = 0..MAX_LINKS;
    loop {
        follow(&mut links, c.ebx)?;
        c.edx = get(m, c.ebx, 0x6c)?;
        c.eax = imul(c, c.eax, 0x1c);
        c.eax = add(c, c.eax, c.edx);
        c.esi = c.eax;
        c.eax = get(m, c.esi, 0)?;
        put(m, c.esp, 0x14, c.eax)?;
        let region = get16(m, c.esi, 0xc)?;
        low16(&mut c.eax, region);
        test16(c, region);
        let mut present = true;
        if (region as i16) >= 0 {
            c.ecx = m.u32(OBJECTS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.ecx = get(m, at(c.edx, c.ebp), 8)?;
            c.edx = sx(get16(m, c.ecx, 0x120)?);
            c.eax = sx(region);
            c.edx = shr(c, c.edx, 3);
            cmp(c, c.eax, c.edx);
            present = (c.eax as i32) < c.edx as i32;
            if present {
                c.edx = sx(get16(m, c.ecx, 0x122)?);
                c.edx = add(c, c.edx, c.ecx);
                let state = get8(m, at(c.edx, c.eax.wrapping_mul(8)), 2)?;
                cmp8(c, state, 0xff);
                present = state != 0xff;
            }
        }
        if present {
            c.eax = get(m, c.esp, 0x14)?;
            c.ecx = get(m, c.esp, 0xb8)?;
            push(c, m, 1)?;
            push(c, m, c.eax)?;
            push(c, m, c.ecx)?;
            low8(&mut c.ecx, 0);
            test8(c, 0);
            c.ebx = at(c.esp, 0x4c);
            return m.call(c, OBJECT_MARKERS, 0x1f_fff9);
        }
        if !advance_marker(c, m)? {
            return marker_chosen(c, m);
        }
    }
}

/// Counts to the next marker; false after the last.
fn advance_marker(c: &mut CpuAbi, m: &mut Guest) -> Fault<bool> {
    c.eax = get(m, c.esp, 0x18)?;
    c.ecx = get(m, c.ebx, 0x68)?;
    c.eax = inc(c, c.eax);
    put(m, c.esp, 0x18, c.eax)?;
    c.eax = sx(c.eax as u16);
    cmp(c, c.eax, c.ecx);
    Ok((c.eax as i32) < c.ecx as i32)
}

/// Moves on from a marker whose test called out, reloading the tag.
fn marker_step(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = get(m, c.esp, 0x30)?;
    if advance_marker(c, m)? {
        next_marker(c, m)
    } else {
        marker_chosen(c, m)
    }
}

/// Keeps the marker most in line, favouring the one already chosen.
fn marker_score(c: &mut CpuAbi, m: &mut Guest) -> Step {
    load(c, m, 1, 0x41_23ec, 0)?;
    comiss_reg(c, 0x20_006c, 1, 0)?;
    if !below_or_equal(c) {
        load(c, m, 1, c.esi, 8)?;
        comiss_reg(c, 0x20_0076, 1, 0)?;
        if !below_or_equal(c) {
            c.eax = get(m, c.esp, 0x14)?;
            let chosen = get(m, c.edi, 0x33c)?;
            cmp(c, c.eax, chosen);
            sse_at(c, m, 0x20_0085, SseOp::MulSs, 0, 0x45_e26c, 0)?;
            load(c, m, 1, ONE, 0)?;
            sse_reg(c, 0x20_0095, SseOp::SubSs, 1, 0)?;
            if c.eax == chosen {
                sse_at(c, m, 0x20_009b, SseOp::AddSs, 1, 0x44_ae90, 0)?;
            }
            comiss_at(c, m, 0x20_00a3, 1, c.esp, 0x2c)?;
            if !below_or_equal(c) {
                store(c, m, c.esp, 0x2c, 1)?;
                put(m, c.esp, 0x1c, c.eax)?;
            }
        }
    }
    marker_step(c, m)
}

fn marker_chosen(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 0x1c)?;
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return marker_none(c, m);
    }
    put(m, c.edi, 0x33c, c.eax)?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low8(&mut c.eax, 1);
    marker_leave(c, m)
}

fn marker_none(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let found = get8(m, c.esp, 0x13)?;
    low8(&mut c.eax, found);
    put(m, c.edi, 0x33c, 0)?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    marker_leave(c, m)
}

fn marker_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0xa0);
    m.ret(c, 8)
}

/// `0x200110`: the point the actor in EAX aims at on the target in ECX.
fn target_point(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x20_0151 => {
            c.ebp = c.eax;
            c.eax = get(m, c.esp, 0x9c)?;
            logic(c, c.eax);
            put(m, c.esp, 0x14, NONE)?;
            if c.eax != 0 {
                c.eax = c.ebx;
                return m.call(c, 0x26_c2d0, 0x20_016d);
            }
            point_source(c, m)
        }
        0x20_016d => {
            let region = get16(m, c.ebp, 0x54)?;
            low16(&mut c.eax, region);
            put16(m, c.esp, 0x14, region)?;
            point_source(c, m)
        }
        0x20_019a => {
            push(c, m, 1)?;
            push(c, m, c.edi)?;
            push(c, m, c.eax)?;
            low8(&mut c.ecx, 0);
            test8(c, 0);
            c.ebx = at(c.esp, 0x30);
            m.call(c, OBJECT_MARKERS, 0x20_01a9)
        }
        0x20_01a9 => {
            test16(c, c.eax as u16);
            if c.eax as u16 == 0 {
                c.ecx = c.esi;
                return m.call(c, PROP_GET, 0x20_01cc);
            }
            c.ecx = get(m, c.esp, 0x84)?;
            c.edx = get(m, c.esp, 0x88)?;
            c.esi = get(m, c.esp, 0x8c)?;
            point_report(c, m)
        }
        0x20_01cc => {
            c.eax = add(c, c.eax, 0x10);
            c.ecx = get(m, c.eax, 0)?;
            c.edx = get(m, c.eax, 4)?;
            c.esi = get(m, c.eax, 8)?;
            point_report(c, m)
        }
        0x20_0217 => {
            let found = c.eax as u8;
            test8(c, found);
            if found != 0 {
                c.edi = pop(c, m)?;
                put16(m, c.ebx, 0xc, c.esi as u16)?;
                c.esi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                low8(&mut c.eax, 1);
                return point_leave(c, m);
            }
            let found = get8(m, c.esp, 0x13)?;
            low8(&mut c.eax, found);
            point_restore(c, m)
        }
        _ => {
            c.esp = sub(c, c.esp, 0x84);
            c.edx = m.u32(TARGETS)?;
            c.eax = record(c, c.eax, 0x888);
            push(c, m, c.ebx)?;
            c.ebx = c.ecx;
            c.ecx = m.u32(ACTORS)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = get(m, c.ecx, 0x44)?;
            c.ecx = get(m, c.edx, 0x44)?;
            c.eax = add(c, c.eax, c.esi);
            c.esi = c.ebx;
            c.esi = record(c, c.esi, 0x3c);
            c.esi = add(c, c.esi, c.ecx);
            push(c, m, c.edi)?;
            c.ecx = c.esi;
            c.edi = c.eax;
            m.call(c, PROP_GET, 0x20_0151)
        }
    }
}

/// Uses the actor's chosen marker on the target, else the prop's position.
fn point_source(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let marked = get8(m, c.edi, 0x340)?;
    low8(&mut c.eax, marked);
    test8(c, marked);
    if marked != 0 {
        let target = get(m, c.edi, 0x338)?;
        cmp(c, c.ebx, target);
        if c.ebx == target {
            c.edi = get(m, c.edi, 0x33c)?;
            logic(c, c.edi);
            if c.edi != 0 {
                c.ecx = get(m, c.esi, 0x20)?;
                return m.call(c, 0x0b_af80, 0x20_019a);
            }
        }
    }
    c.ecx = c.esi;
    m.call(c, PROP_GET, 0x20_01cc)
}

fn point_report(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = get(m, c.esp, 0x98)?;
    logic(c, c.edi);
    put(m, c.esp, 0x18, c.ecx)?;
    put(m, c.esp, 0x1c, c.edx)?;
    put(m, c.esp, 0x20, c.esi)?;
    low8(&mut c.eax, 1);
    if c.edi != 0 {
        put(m, c.edi, 0, c.ecx)?;
        put(m, c.edi, 4, c.edx)?;
        put(m, c.edi, 8, c.esi)?;
    }
    c.ebx = get(m, c.esp, 0x9c)?;
    logic(c, c.ebx);
    if c.ebx == 0 {
        return point_restore(c, m);
    }
    c.esi = get(m, c.esp, 0x14)?;
    c.ecx = at(c.esp, 0x18);
    c.eax = c.esi;
    put8(m, c.esp, 0x13, 0)?;
    m.call(c, 0x21_0690, 0x20_0217)
}

fn point_restore(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    point_leave(c, m)
}

fn point_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x84);
    m.ret(c, 8)
}

/// `0x2003a0`: whether the actor in EAX is still blocked from firing.
fn firing_blocked(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(ACTORS)?;
    c.edx = get(m, c.ecx, 0x44)?;
    c.ecx = m.u32(TIME)?;
    c.eax = record(c, c.eax, 0x888);
    c.eax = add(c, c.eax, c.edx);
    let until = get16(m, c.eax, 0x706)?;
    low16(&mut c.edx, until);
    let now = get16(m, c.ecx, 2)?;
    cmp16(c, until, now);
    if until as i16 > now as i16 {
        c.eax = 1;
        return m.ret(c, 0);
    }
    let count = get16(m, c.eax, 0x720)?;
    cmp16(c, count, 6);
    if count as i16 > 6 {
        c.eax = 1;
    } else {
        c.eax = logic(c, 0);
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

/// An unmasked SSE exception becomes its guest event; other faults pass.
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

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let index = METHODS
            .binary_search_by_key(&entry, |m| m.entry)
            .map_err(|_| anyhow::anyhow!("unknown actor combat method at {entry:#x}"))?;
        let method = &METHODS[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !method.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate actor combat method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected actor combat method at {entry:#x}"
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
