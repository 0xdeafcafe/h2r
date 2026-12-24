//! Sound state: the sound classes, the sound manager's and the game sound's
//! map resets, script sound times, the gain and direction math they use, the
//! sound cache's requests and the DirectSound driver's flush and disposal.
//! Each runs natively with retail's registers, flags, SSE and x87 state,
//! stack bytes and calls, in retail's order, so a memory fault leaves the
//! state retail would.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv32, imul, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::{
    SseOp::{self, AddSs, Comiss, Cvtsi2ss, Cvttss2si, DivSs, MulSs, SubSs, Ucomiss},
    x87::{GUEST_CS, GUEST_DS, SW_ES},
};
use runtime::events::ShimEvent;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:sound_state";
pub(crate) const NAME: &str = "Sound state";

const NONE: u32 = u32::MAX;
/// Silence, -64 dB.
const SILENCE: u32 = 0xc280_0000;
const ONE: u32 = 0x0045_dbc0;
const TICKS_PER_SECOND: u32 = 0x0045_dcfc;
const MILLISECONDS: u32 = 0x0045_dc70;
const TAGS: u32 = 0x004e_3b44;
const ARENA: u32 = 0x004e_6080;
const ARENA_SIZE: u32 = 0x004e_6084;
const ARENA_CHECKSUM: u32 = 0x004e_608c;
const GAME_SOUND: u32 = 0x004e_d28c;
const SCRIPT_SOUND: u32 = 0x004e_d288;
const TIME: u32 = 0x0051_0c54;
/// The sound manager, its driver and the sound cache.
const MANAGER: u32 = 0x004e_6380;
const DRIVER: u32 = 0x0051_ebe4;
const CACHE: u32 = 0x0050_2104;
const CACHE_MEMORY: u32 = 0x0050_2108;
const CACHE_PAGES: u32 = 0x0050_210c;
/// The 54 sound classes' rows, their flag and their names.
const CLASSES: u32 = 0x0050_2118;
const CLASSES_LIVE: u32 = 0x0050_211c;
const CLASS_NAMES: u32 = 0x0047_0090;

enum Trap {
    Memory(GuestFault),
    /// The guest exception or stop the instruction at `pc` raises, as the
    /// shim event generated code reports.
    Event {
        pc: u32,
        code: u32,
        arg: u32,
    },
}

impl From<GuestFault> for Trap {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

type Out = Result<TransferAbi, Trap>;
/// A step that can raise an SSE or x87 exception.
type Step = Result<(), Trap>;
/// A step that only touches memory.
type Access = Result<(), GuestFault>;
type Body = fn(&mut CpuAbi, &mut Guest, u32) -> Out;

struct Port {
    entry: u32,
    len: usize,
    hash: u32,
    resumes: &'static [u32],
    calls: &'static [u32],
    run: Body,
}

const fn port(
    entry: u32,
    len: usize,
    hash: u32,
    resumes: &'static [u32],
    calls: &'static [u32],
    run: Body,
) -> Port {
    Port {
        entry,
        len,
        hash,
        resumes,
        calls,
        run,
    }
}

#[rustfmt::skip]
static PORTS: &[Port] = &[
    port(0x12_5690, 279, 0x4da8_d7b5, &[0x12_56e3, 0x12_576e, 0x12_5773], &[0x33_14b0, 0x12_5df0, 0x19_1270], manager_new_map),
    port(0x12_aff0, 125, 0x7d91_a457, &[], &[], linear_between),
    port(0x18_8870, 203, 0x513e_959c, &[0x18_888e, 0x18_8931], &[0x16_b7a0, 0x22_0fd0, 0x18_8d60], game_sound_new_map),
    port(0x18_8980, 73, 0x2b5a_3493, &[0x18_8994], &[0x18_bb80], game_sound_new_bsp),
    port(0x18_8dd0, 197, 0x824d_4bef, &[], &[], quantize_normal),
    port(0x18_a1c0, 115, 0x9fb6_8ac6, &[0x18_a209], &[0x18_a2f0], scripted_time_legacy),
    port(0x18_a240, 161, 0xbf91_33fb, &[0x18_a286], &[0x20_b3c0], scripted_language_time),
    port(0x18_a2f0, 129, 0x4109_ca6d, &[], &[], scripted_time),
    port(0x18_c9b0, 106, 0x94ea_e649, &[0x18_c9c8], &[0x0b_adc0], mouth_aperture),
    port(0x20_b3c0, 144, 0xb077_8246, &[0x20_b413, 0x20_b42d], &[0x21_8c60, 0x21_8ca0], playing_time),
    port(0x20_b450, 364, 0x8efe_3527, &[0x20_b4b9, 0x20_b4cf], &[0x21_9430, 0x13_e3c0], reset_timer),
    port(0x21_85d0, 212, 0xfbd2_5d24, &[0x21_85e3, 0x21_8602, 0x21_861e, 0x21_8644, 0x21_8693],
        &[0x16_b5f0, 0x13_d170, 0x2d_15da, 0x21_89a0, 0x21_89e0], cache_new),
    port(0x21_86b0, 61, 0x38ab_cc43, &[0x21_86d2, 0x21_86e0], &[], cache_delete),
    port(0x21_86f0, 284, 0x4abb_27fc, &[0x21_86fc, 0x21_87ad, 0x21_87c9, 0x21_87d4, 0x21_8801],
        &[0x33_14b0, 0x2d_63fa, 0x2d_62c4, 0x13_d830], cache_close),
    port(0x21_8850, 255, 0x65e0_4661, &[0x21_8898, 0x21_88f5], &[0x21_8a10, 0x2d_2084], cache_request),
    port(0x21_8950, 79, 0x51d2_bd02, &[], &[], hardware_lock),
    port(0x21_89a0, 52, 0x46b0_f5b3, &[], &[], block_locked),
    port(0x21_89e0, 45, 0xb05a_ac1e, &[0x21_8a09], &[0x16_ba40], block_deleted),
    port(0x21_8a10, 168, 0xbf01_3a36, &[0x21_8a28, 0x21_8a69, 0x21_8ab2], &[0x13_d370, 0x16_b910, 0x21_3760], start_loading),
    port(0x21_e230, 61, 0xaeec_59d9, &[0x21_e249], &[0x12_aff0], add_mixbin_volume),
    port(0x21_eae0, 217, 0x2b6c_aef5, &[0x21_eae9, 0x21_eb13, 0x21_eb58, 0x21_eb6d, 0x21_eb91, 0x21_eba7],
        &[0x21_f290, 0x37_9f45, 0x37_9f2a, 0x2a_e170], driver_dispose),
    port(0x21_f290, 206, 0x1a67_4dd4,
        &[0x21_f2c6, 0x21_f2cf, 0x21_f2d7, 0x21_f2e1, 0x21_f303, 0x21_f30c, 0x21_f314, 0x21_f31e],
        &[0x2a_e8e0], driver_flush),
    port(0x21_f6d0, 74, 0x55b1_5613, &[0x21_f715], &[0x21_e3b0], set_global_mixes),
    port(0x22_1850, 75, 0xb4ff_a985, &[0x22_1886], &[0x16_3ba0], classes_initialize),
    port(0x22_18a0, 49, 0x4605_9847, &[], &[], classes_new_map),
    port(0x22_18e0, 8, 0xc5fb_9b8e, &[], &[], classes_old_map),
    port(0x22_1980, 150, 0x3a0e_e958, &[0x22_19a1], &[0x32_17c0], class_gain),
    port(0x22_1a20, 77, 0x2fd8_993c, &[0x22_1a42], &[0x32_17c0], class_ducker),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    PORTS.iter().flat_map(|port| port.calls.iter().copied())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let port = PORTS
            .iter()
            .find(|port| port.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown sound state method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && !port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate sound state method at {entry:#x}"
        );
        ensure!(
            fnv32(x.bytes_at(entry, port.len)?) == port.hash,
            "unexpected sound state method at {entry:#x}"
        );
        let run = port.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let outcome = run(cpu, &mut ctx.memory(), entry);
            finish(cpu, ctx, outcome)
        });
        if !port.resumes.is_empty() {
            dispatch.implement_resumes(entry, port.resumes, move |cpu, ctx, pc| {
                let outcome = run(cpu, &mut ctx.memory(), pc);
                finish(cpu, ctx, outcome)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

fn finish(cpu: &mut CpuAbi, ctx: &mut ExecCtx, outcome: Out) -> Result<TransferAbi, GuestFault> {
    let (pc, code, arg) = match outcome {
        Ok(transfer) => return Ok(transfer),
        Err(Trap::Memory(fault)) => return Err(fault),
        Err(Trap::Event { pc, code, arg }) => (pc, code, arg),
    };
    cpu.eip = pc;
    let backtrace = ctx.backtrace(pc);
    Ok(match ShimEvent::decode(code, arg) {
        ShimEvent::Exception(exception) => TransferAbi::fault(ctx.emit(Event::GuestException {
            pc,
            saved_eip: pc,
            exception,
            backtrace,
        })),
        ShimEvent::Stop(reason) => TransferAbi::stop(ctx.emit(Event::GeneratedStop {
            pc,
            saved_eip: pc,
            reason,
            backtrace,
        })),
        ShimEvent::Unknown { .. } => TransferAbi::fault(code),
    })
}

fn ret(c: &mut CpuAbi, m: &mut Guest, pop: u32) -> Out {
    Ok(m.ret(c, pop)?)
}

fn call(c: &mut CpuAbi, m: &mut Guest, target: u32, resume: u32) -> Out {
    Ok(m.call(c, target, resume)?)
}

// Integer effects.

const CF: u32 = 1;
const PF: u32 = 4;
const ZF: u32 = 0x40;
const DF: u32 = 0x400;
const OF: u32 = 0x800;
const STATUS: u32 = 0x8d5;

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// `[esp + offset]`.
fn stack(c: &CpuAbi, m: &Guest, offset: u32) -> Result<u32, GuestFault> {
    m.u32(at(c.esp, offset))
}

fn store(c: &CpuAbi, m: &mut Guest, offset: u32, value: u32) -> Access {
    m.set_u32(at(c.esp, offset), value)
}

fn low8(reg: u32, byte: u8) -> u32 {
    reg & !0xff | u32::from(byte)
}

fn low16(reg: u32, word: u16) -> u32 {
    reg & !0xffff | u32::from(word)
}

fn sx8(byte: u8) -> u32 {
    byte as i8 as u32
}

fn sx16(word: u16) -> u32 {
    word as i16 as u32
}

fn logic(c: &mut CpuAbi, v: u32) -> u32 {
    logic_flags(c, v);
    v
}

/// A byte's logic flags: those of its sign extension.
fn logic8(c: &mut CpuAbi, v: u8) -> u8 {
    logic_flags(c, sx8(v));
    v
}

fn zero(c: &mut CpuAbi) -> u32 {
    logic(c, 0)
}

fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

fn cmp8(c: &mut CpuAbi, a: u8, b: u8) {
    sub_flags(c, a.into(), b.into(), 8);
}

fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(c, a, b, 32);
    a.wrapping_sub(b)
}

fn sub_esp(c: &mut CpuAbi, bytes: u32) {
    c.esp = sub(c, c.esp, bytes);
}

fn add_esp(c: &mut CpuAbi, bytes: u32) {
    c.esp = add(c, c.esp, bytes);
}

fn inc(c: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(c, a);
    a.wrapping_add(1)
}

/// `dec`, which keeps CF.
fn dec(c: &mut CpuAbi, a: u32) -> u32 {
    let (carry, defined) = (c.eflags & CF, c.eflags_defined & CF);
    sub_flags(c, a, 1, 32);
    c.eflags = (c.eflags & !CF) | carry;
    c.eflags_defined = (c.eflags_defined & !CF) | defined;
    a.wrapping_sub(1)
}

/// A shift's flags over its result's: OF is defined only for a count of one.
fn shifted(c: &mut CpuAbi, carry: u32, overflow: u32, count: u32) {
    c.eflags = (c.eflags & !(CF | OF)) | carry;
    c.eflags_defined |= CF;
    if count == 1 {
        c.eflags |= overflow << 11;
        c.eflags_defined |= OF;
    } else {
        c.eflags_defined &= !OF;
    }
}

/// `shl`; a zero count leaves the flags.
fn shl(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return value;
    }
    let (result, carry) = (value << count, (value >> (32 - count)) & 1);
    logic_flags(c, result);
    shifted(c, carry, (result >> 31) ^ carry, count);
    result
}

/// `shr` by a fixed count of 1 to 31.
fn shr(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = value >> count;
    logic_flags(c, result);
    shifted(c, (value >> (count - 1)) & 1, value >> 31, count);
    result
}

/// `sar` by a fixed count of 1 to 31.
fn sar(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = ((value as i32) >> count) as u32;
    logic_flags(c, result);
    shifted(c, (value >> (count - 1)) & 1, 0, count);
    result
}

/// `and reg, 0xffff; shl reg, 4`: a tag's or a block's row offset.
fn row16(c: &mut CpuAbi, handle: u32) -> u32 {
    let index = logic(c, handle & 0xffff);
    shl(c, index, 4)
}

/// `op byte [address], operand`: a faulting store leaves the flags.
fn byte_op(c: &mut CpuAbi, m: &mut Guest, address: u32, op: impl FnOnce(u8) -> u8) -> Access {
    let result = op(m.u8(address)?);
    m.set_u8(address, result)?;
    logic8(c, result);
    Ok(())
}

/// `inc byte [address]`, which keeps CF.
fn inc8(c: &mut CpuAbi, value: u8) -> u8 {
    let carry = c.eflags & CF;
    let defined = c.eflags_defined & CF;
    let result = value.wrapping_add(1);
    logic_flags(c, sx8(result));
    c.eflags = c.eflags & !(CF | OF | 0x10) | carry;
    c.eflags |= u32::from(value == 0x7f) << 11 | u32::from(value & 0xf == 0xf) << 4;
    c.eflags_defined = (c.eflags_defined & !CF) | defined | OF | 0x10;
    result
}

/// `test byte [address], mask` or `test reg8, reg8`: whether any bit is set.
fn test8(c: &mut CpuAbi, value: u8) -> bool {
    logic8(c, value) != 0
}

fn step(c: &CpuAbi) -> u32 {
    if c.eflags & DF != 0 {
        4_u32.wrapping_neg()
    } else {
        4
    }
}

/// `rep stosd`.
fn fill(c: &mut CpuAbi, m: &mut Guest) -> Access {
    while c.ecx != 0 {
        m.set_u32(c.edi, c.eax)?;
        c.edi = at(c.edi, step(c));
        c.ecx -= 1;
    }
    Ok(())
}

/// `rep movsd`.
fn copy(c: &mut CpuAbi, m: &mut Guest) -> Access {
    while c.ecx != 0 {
        let value = m.u32(c.esi)?;
        m.set_u32(c.edi, value)?;
        c.esi = at(c.esi, step(c));
        c.edi = at(c.edi, step(c));
        c.ecx -= 1;
    }
    Ok(())
}

// SSE and x87 effects.

fn sse_value(c: &mut CpuAbi, pc: u32, op: SseOp, args: &[u128]) -> Result<u128, Trap> {
    ir::interp::sse_op(&mut c.mxcsr, op, args).map_err(|_| Trap::Event {
        pc,
        code: ShimEvent::SIMD_EXCEPTION,
        arg: 0,
    })
}

fn low(c: &CpuAbi, register: usize) -> u32 {
    u128::from_le_bytes(c.xmm[register]) as u32
}

/// `op xmm, source` at `pc`.
fn sse(c: &mut CpuAbi, pc: u32, op: SseOp, register: usize, source: u32) -> Step {
    let value = u128::from_le_bytes(c.xmm[register]);
    let result = sse_value(c, pc, op, &[value, source.into()])?;
    c.xmm[register] = result.to_le_bytes();
    Ok(())
}

/// `movss xmm, [address]`.
fn load(c: &mut CpuAbi, m: &Guest, register: usize, address: u32) -> Access {
    c.xmm[register] = u128::from(m.u32(address)?).to_le_bytes();
    Ok(())
}

/// `movss [address], xmm`.
fn save(c: &CpuAbi, m: &mut Guest, register: usize, address: u32) -> Access {
    m.set_u32(address, low(c, register))
}

fn movaps(c: &mut CpuAbi, to: usize, from: usize) {
    c.xmm[to] = c.xmm[from];
}

fn xorps(c: &mut CpuAbi, register: usize) {
    c.xmm[register] = [0; 16];
}

/// `comiss` or `ucomiss xmm, source` at `pc`.
fn compare(c: &mut CpuAbi, pc: u32, op: SseOp, register: usize, source: u32) -> Step {
    let value = u128::from_le_bytes(c.xmm[register]);
    let flags = sse_value(c, pc, op, &[value, source.into()])? as u32;
    c.eflags = c.eflags & !STATUS | flags;
    c.eflags_defined |= STATUS;
    Ok(())
}

/// Whether `ja` is taken.
fn above(c: &CpuAbi) -> bool {
    c.eflags & (CF | ZF) == 0
}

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

    // The stores here are dwords.
    fn write(&mut self, addr: u32, buf: &[u8]) -> Result<(), u32> {
        let bytes: [u8; 4] = buf.try_into().map_err(|_| addr)?;
        self.m.write(addr, bytes).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }
}

/// The x87 instruction `bytes` at `pc`; `operand` is its memory address.
fn x87(c: &mut CpuAbi, m: &mut Guest, pc: u32, bytes: &[u8], operand: Option<u32>) -> Step {
    // Every x87 instruction in these routines waits before reading its operand.
    if c.x87.status & SW_ES != 0 {
        return Err(Trap::Event {
            pc,
            code: ShimEvent::FP_ERROR,
            arg: c.x87.status.into(),
        });
    }
    let ins = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(c);
    let mut io = Operands { m, fault: None };
    if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
        if let Some(fault) = io.fault {
            return Err(Trap::Memory(fault));
        }
        return Err(Trap::Event {
            pc,
            code: ShimEvent::UNMODELLED,
            arg: 0,
        });
    }
    interp.x87.instruction_pointer = pc;
    interp.x87.instruction_selector = GUEST_CS;
    interp.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
    if let Some(operand) = operand {
        interp.x87.data_pointer = operand;
        interp.x87.data_selector = GUEST_DS;
    }
    let after = lifted::cpu::from_interp(&interp);
    c.x87 = after.x87;
    c.eflags = after.eflags;
    c.eflags_defined = after.eflags_defined;
    Ok(())
}

/// `movss [esp + from], xmm; fld [esp + from]; fistp [esp + to]`.
fn round(c: &mut CpuAbi, m: &mut Guest, pc: [u32; 2], register: usize, from: u8, to: u8) -> Step {
    let (source, dest) = (at(c.esp, from.into()), at(c.esp, to.into()));
    save(c, m, register, source)?;
    let fld: &[u8] = if from == 0 {
        &[0xd9, 0x04, 0x24]
    } else {
        &[0xd9, 0x44, 0x24, from]
    };
    x87(c, m, pc[0], fld, Some(source))?;
    let fistp: &[u8] = if to == 0 {
        &[0xdb, 0x1c, 0x24]
    } else {
        &[0xdb, 0x5c, 0x24, to]
    };
    x87(c, m, pc[1], fistp, Some(dest))
}

// Map and structure resets.

fn manager_new_map(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x12_5690 => {
            c.eax = m.u32(0x004e_034c)?;
            c.ecx = m.u32(at(c.eax, 0xc0))?;
            logic_flags(c, c.ecx);
            c.eax = if c.ecx != 0 {
                m.u32(at(c.eax, 0xc4))?
            } else {
                zero(c)
            };
            c.eax = m.u32(at(c.eax, 0x20))?;
            c.ecx = m.u32(TAGS)?;
            load(c, m, 0, ONE)?;
            c.eax = row16(c, c.eax);
            c.edx = m.u32(at(c.eax, c.ecx).wrapping_add(8))?;
            c.eax = m.u32(MANAGER)?;
            push(c, m, c.esi)?;
            m.set_u32(0x0051_ebd4, c.edx)?;
            save(c, m, 0, at(c.eax, 0x1e4))?;
            m.set_u8(at(c.eax, 0x7a), 1)?;
            call(c, m, 0x33_14b0, 0x12_56e3)
        }
        0x12_56e3 => {
            c.ecx = m.u32(MANAGER)?;
            xorps(c, 0);
            load(c, m, 1, 0x0043_f17c)?;
            m.set_u32(at(c.ecx, 0x80), c.eax)?;
            m.set_u32(at(c.ecx, 0x84), 0)?;
            c.esi = logic(c, NONE);
            m.set_u32(at(c.ecx, 0x1f8), c.esi)?;
            m.set_u32(at(c.ecx, 0x200), c.esi)?;
            save(c, m, 0, at(c.ecx, 0x1ac))?;
            m.set_u32(at(c.ecx, 0x1b0), c.esi)?;
            save(c, m, 0, at(c.ecx, 0x1b4))?;
            save(c, m, 1, at(c.ecx, 0x1b8))?;
            save(c, m, 0, at(c.ecx, 0x1c8))?;
            m.set_u32(at(c.ecx, 0x1cc), c.esi)?;
            save(c, m, 0, at(c.ecx, 0x1d0))?;
            save(c, m, 0, at(c.ecx, 0x1d4))?;
            c.eax = at(c.ecx, 0x8e);
            c.ecx = 4;
            while c.ecx != 0 {
                m.set_u8(c.eax, 0)?;
                c.eax = add(c, c.eax, 0x48);
                c.ecx = dec(c, c.ecx);
            }
            call(c, m, 0x12_5df0, 0x12_576e)
        }
        0x12_576e => call(c, m, 0x19_1270, 0x12_5773),
        _ => {
            c.eax = m.u32(DRIVER)?;
            c.ecx = m.u32(0x004e_6948)?;
            m.set_u32(at(c.eax, 0x2a98), c.esi)?;
            m.set_u32(at(c.eax, 0x2a9c), c.esi)?;
            c.edx = m.u32(at(c.ecx, 8))?;
            c.eax = zero(c);
            cmp(c, c.edx, 3);
            c.eax = u32::from(c.edx != 3);
            c.esi = pop(c, m)?;
            c.eax = dec(c, c.eax);
            c.eax = logic(c, c.eax & 0xc000);
            c.eax = add(c, c.eax, 0x4000);
            m.set_u32(0x0047_f0e0, c.eax)?;
            ret(c, m, 0)
        }
    }
}

/// The fill word for a zero tick: its low half twice.
fn tick_pair(c: &mut CpuAbi, mut reg: u32) -> u32 {
    reg = low16(reg, c.eax as u16);
    reg = shl(c, reg, 0x10);
    low16(reg, c.eax as u16)
}

fn game_sound_new_map(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_8870 => {
            sub_esp(c, 8);
            push(c, m, c.esi)?;
            c.esi = m.u32(GAME_SOUND)?;
            push(c, m, c.edi)?;
            c.edi = zero(c);
            cmp(c, c.esi, c.edi);
            if c.esi != c.edi {
                m.set_u8(at(c.esi, 0x29), 1)?;
                return call(c, m, 0x16_b7a0, 0x18_888e);
            }
        }
        0x18_888e => {
            c.edx = m.u32(SCRIPT_SOUND)?;
            xorps(c, 1);
            c.eax = logic(c, NONE);
            c.ecx = c.edx;
            for offset in (0..0x20).step_by(4) {
                m.set_u32(at(c.ecx, offset), c.eax)?;
            }
            m.set_u32(at(c.edx, 0x20), c.edi)?;
            m.set_u32(at(c.edx, 0x24), c.edi)?;
            round(c, m, [0x18_88bf, 0x18_88c3], 1, 8, 0xc)?;
            c.eax = stack(c, m, 0xc)?;
            load(c, m, 0, ONE)?;
            c.edi = at(c.edx, 0x28);
            c.ecx = 0x40;
            c.esi = tick_pair(c, c.esi);
            c.eax = c.esi;
            fill(c, m)?;
            c.eax = logic(c, NONE);
            c.edi = at(c.edx, 0x128);
            c.ecx = 0x40;
            fill(c, m)?;
            c.eax = at(c.edx, 0x228);
            save(c, m, 0, c.eax)?;
            for offset in [0x22c, 0x230, 0x234] {
                save(c, m, 0, at(c.edx, offset))?;
            }
            m.set_u32(at(c.edx, 0x238), 0x1f40)?;
            save(c, m, 1, at(c.edx, 0x23c))?;
            return call(c, m, 0x22_0fd0, 0x18_8931);
        }
        _ => {}
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    add_esp(c, 8);
    Ok(TransferAbi::jump(0x18_8d60))
}

fn game_sound_new_bsp(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x18_8980 {
        c.eax = m.u32(SCRIPT_SOUND)?;
        sub_esp(c, 8);
        logic_flags(c, c.eax);
        if c.eax != 0 {
            push(c, m, c.edi)?;
            push(c, m, 0)?;
            return call(c, m, 0x18_bb80, 0x18_8994);
        }
    } else {
        xorps(c, 0);
        round(c, m, [0x18_899d, 0x18_89a1], 0, 4, 8)?;
        c.eax = stack(c, m, 8)?;
        c.edi = m.u32(SCRIPT_SOUND)?;
        c.edx = low16(c.edx, c.eax as u16);
        c.edi = add(c, c.edi, 0x28);
        c.ecx = 0x40;
        c.edx = shl(c, c.edx, 0x10);
        c.edx = low16(c.edx, c.eax as u16);
        c.eax = c.edx;
        fill(c, m)?;
        c.edi = pop(c, m)?;
    }
    add_esp(c, 8);
    ret(c, m, 0)
}

// Gain and direction math.

/// Where `value` lies between `from` and `to`, clamped to 0..1; with the two
/// equal, a step at `value` chosen by CL.
fn linear_between(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    let (from, to, value) = (at(c.esp, 4), at(c.esp, 8), at(c.esp, 0xc));
    x87(c, m, 0x12_aff0, &[0xd9, 0x44, 0x24, 0x04], Some(from))?;
    x87(c, m, 0x12_aff4, &[0xd8, 0x64, 0x24, 0x08], Some(to))?;
    x87(c, m, 0x12_aff8, &[0xd9, 0xe1], None)?;
    x87(
        c,
        m,
        0x12_affa,
        &[0xd9, 0x05, 0xdc, 0xdb, 0x45, 0x00],
        Some(0x0045_dbdc),
    )?;
    x87(c, m, 0x12_b000, &[0xdf, 0xf1], None)?;
    x87(c, m, 0x12_b002, &[0xdd, 0xd8], None)?;
    if above(c) {
        load(c, m, 0, from)?;
        let limit = m.u32(value)?;
        compare(c, 0x12_b045, Comiss, 0, limit)?;
        c.eax = if above(c) { 1 } else { zero(c) };
        c.ecx &= 0xff;
        cmp(c, c.eax, c.ecx);
        if c.eax == c.ecx {
            xorps(c, 0);
        } else {
            load(c, m, 0, ONE)?;
        }
        return ret(c, m, 0xc);
    }
    load(c, m, 1, from)?;
    load(c, m, 0, value)?;
    load(c, m, 2, to)?;
    sse(c, 0x12_b018, SubSs, 0, low(c, 1))?;
    sse(c, 0x12_b01c, SubSs, 2, low(c, 1))?;
    xorps(c, 1);
    sse(c, 0x12_b023, DivSs, 0, low(c, 2))?;
    compare(c, 0x12_b027, Comiss, 1, low(c, 0))?;
    if !above(c) {
        load(c, m, 1, ONE)?;
        compare(c, 0x12_b034, Comiss, 0, low(c, 1))?;
        if !above(c) {
            return ret(c, m, 0xc);
        }
    }
    movaps(c, 0, 1);
    ret(c, m, 0xc)
}

/// Pack the unit vector at EAX, clamped, into 10, 11 and 11 bits.
fn quantize_normal(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    load(c, m, 3, 0x0045_dbcc)?;
    load(c, m, 0, ONE)?;
    sub_esp(c, 0x10);
    for (register, offset, pc) in [
        (1, 8, [0x18_8de3, 0x18_8df3]),
        (2, 4, [0x18_8e00, 0x18_8e10]),
    ] {
        let axis = at(c.eax, offset);
        let value = m.u32(axis)?;
        compare(c, pc[0], Comiss, 3, value)?;
        if above(c) {
            movaps(c, register, 3);
            continue;
        }
        load(c, m, register, axis)?;
        compare(c, pc[1], Comiss, register, low(c, 0))?;
        movaps(c, register, 0);
        if !above(c) {
            load(c, m, register, axis)?;
        }
    }
    let value = m.u32(c.eax)?;
    compare(c, 0x18_8e1d, Comiss, 3, value)?;
    if above(c) {
        movaps(c, 0, 3);
    } else {
        load(c, m, 4, c.eax)?;
        compare(c, 0x18_8e2b, Comiss, 4, low(c, 0))?;
        if !above(c) {
            movaps(c, 0, 4);
        }
    }
    sse(c, 0x18_8e33, SubSs, 1, low(c, 3))?;
    let wide = m.u32(0x0045_de28)?;
    sse(c, 0x18_8e37, MulSs, 1, wide)?;
    round(c, m, [0x18_8e44, 0x18_8e47], 1, 0, 4)?;
    load(c, m, 1, 0x0045_de2c)?;
    sse(c, 0x18_8e53, SubSs, 2, low(c, 3))?;
    sse(c, 0x18_8e57, MulSs, 2, low(c, 1))?;
    round(c, m, [0x18_8e60, 0x18_8e63], 2, 0, 8)?;
    sse(c, 0x18_8e67, SubSs, 0, low(c, 3))?;
    sse(c, 0x18_8e6b, MulSs, 0, low(c, 1))?;
    round(c, m, [0x18_8e74, 0x18_8e77], 0, 0, 0xc)?;
    c.eax = stack(c, m, 4)?;
    c.ecx = stack(c, m, 8)?;
    c.eax = shl(c, c.eax, 0xb);
    c.eax = logic(c, c.eax | c.ecx);
    c.ecx = stack(c, m, 0xc)?;
    c.eax = shl(c, c.eax, 0xb);
    c.eax = logic(c, c.eax | c.ecx);
    add_esp(c, 0x10);
    ret(c, m, 0)
}

/// Move the unit's mouth aperture toward XMM0, at a limited rate.
fn mouth_aperture(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x18_c9b0 {
        push(c, m, c.esi)?;
        c.esi = c.eax;
        c.eax = m.u32(GAME_SOUND)?;
        c.ecx = low8(c.ecx, m.u8(at(c.eax, 0x29))?);
        if test8(c, c.ecx as u8) {
            push(c, m, 3)?;
            c.eax = c.esi;
            return call(c, m, 0x0b_adc0, 0x18_c9c8);
        }
    } else {
        logic_flags(c, c.eax);
        if c.eax != 0 {
            c.edx = m.u32(0x004e_0300)?;
            c.eax = m.u32(at(c.edx, 0x44))?;
            load(c, m, 1, 0x0045_df30)?;
            c.esi = logic(c, c.esi & 0xffff);
            c.ecx = c.esi.wrapping_mul(3);
            c.eax = m.u32(at(c.eax, c.ecx.wrapping_mul(4)).wrapping_add(8))?;
            let aperture = m.u32(at(c.eax, 0x208))?;
            sse(c, 0x18_c9ea, SubSs, 0, aperture)?;
            c.eax = add(c, c.eax, 0x208);
            compare(c, 0x18_c9f7, Comiss, 1, low(c, 0))?;
            let limited = above(c) || {
                load(c, m, 1, 0x0044_ae90)?;
                compare(c, 0x18_ca04, Comiss, 0, low(c, 1))?;
                above(c)
            };
            if limited {
                movaps(c, 0, 1);
            }
            load(c, m, 1, c.eax)?;
            sse(c, 0x18_ca10, AddSs, 1, low(c, 0))?;
            save(c, m, 1, c.eax)?;
        }
    }
    c.esi = pop(c, m)?;
    ret(c, m, 0)
}

// Script sound times.

fn scripted_time_legacy(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x18_a1c0 {
        sub_esp(c, 8);
        c.ecx = m.u32(TAGS)?;
        load(c, m, 2, TICKS_PER_SECOND)?;
        push(c, m, c.edi)?;
        c.edi = c.eax;
        c.eax = row16(c, c.eax);
        c.edx = m.u32(at(c.eax, c.ecx).wrapping_add(8))?;
        let length = m.u32(at(c.edx, 0x10))?;
        sse(c, 0x18_a1e0, Cvtsi2ss, 0, length)?;
        let scale = m.u32(MILLISECONDS)?;
        sse(c, 0x18_a1e5, MulSs, 0, scale)?;
        sse(c, 0x18_a1ed, MulSs, 0, low(c, 2))?;
        round(c, m, [0x18_a1f7, 0x18_a1fb], 0, 4, 8)?;
        c.eax = stack(c, m, 8)?;
        push(c, m, c.eax)?;
        return call(c, m, 0x18_a2f0, 0x18_a209);
    }
    c.ecx = m.u32(TIME)?;
    sse(c, 0x18_a20f, Cvtsi2ss, 0, c.eax)?;
    let seconds = m.u32(at(c.ecx, 4))?;
    sse(c, 0x18_a213, MulSs, 0, seconds)?;
    sse(c, 0x18_a218, MulSs, 0, low(c, 2))?;
    round(c, m, [0x18_a222, 0x18_a226], 0, 8, 4)?;
    c.eax = stack(c, m, 4)?;
    c.edi = pop(c, m)?;
    add_esp(c, 8);
    ret(c, m, 0)
}

/// Point `EDX` at the script row of the tag `key`, counting in `ECX`.
fn script_row(c: &mut CpuAbi, m: &Guest, key: u32) -> Result<bool, GuestFault> {
    loop {
        let tag = m.u32(c.edx)?;
        cmp(c, tag, key);
        if tag == key {
            return Ok(true);
        }
        c.ecx = inc(c, c.ecx);
        c.edx = add(c, c.edx, 0x10);
        cmp(c, c.ecx, 0x10);
        if c.ecx as i32 >= 0x10 {
            return Ok(false);
        }
    }
}

fn scripted_language_time(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x18_a240 {
        xorps(c, 1);
        sub_esp(c, 8);
        cmp(c, c.eax, NONE);
        movaps(c, 0, 1);
        if c.eax == NONE {
            return remaining(c, m);
        }
        push(c, m, c.esi)?;
        c.esi = m.u32(SCRIPT_SOUND)?;
        c.ecx = zero(c);
        c.edx = at(c.esi, 0x128);
        if script_row(c, m, c.eax)? {
            cmp(c, c.ecx, NONE);
            if c.ecx != NONE {
                c.ecx = shl(c, c.ecx, 4);
                c.esi = at(c.ecx, c.esi).wrapping_add(0x128);
                c.edx = at(c.esi, 0xc);
                return call(c, m, 0x20_b3c0, 0x18_a286);
            }
        }
    } else {
        c.eax = m.u32(TIME)?;
        c.ecx = sx16(m.u16(at(c.eax, 2))?);
        sse(c, 0x18_a28f, Cvtsi2ss, 2, c.ecx)?;
        sse(c, 0x18_a293, MulSs, 2, low(c, 0))?;
        round(c, m, [0x18_a29d, 0x18_a2a1], 2, 4, 8)?;
        c.edx = m.u32(at(c.esi, 4))?;
        c.esi = m.u32(at(c.eax, 8))?;
        c.ecx = stack(c, m, 8)?;
        c.edx = sub(c, c.edx, c.esi);
        c.edx = add(c, c.edx, c.ecx);
        sse(c, 0x18_a2b3, Cvtsi2ss, 0, c.edx)?;
        let seconds = m.u32(at(c.eax, 4))?;
        sse(c, 0x18_a2b7, MulSs, 0, seconds)?;
        compare(c, 0x18_a2bc, Comiss, 0, low(c, 1))?;
        if !above(c) {
            movaps(c, 0, 1);
        }
    }
    c.esi = pop(c, m)?;
    remaining(c, m)
}

/// `0x18a2c5`: XMM0 seconds as ticks.
fn remaining(c: &mut CpuAbi, m: &mut Guest) -> Out {
    let rate = m.u32(TICKS_PER_SECOND)?;
    sse(c, 0x18_a2c5, MulSs, 0, rate)?;
    round(c, m, [0x18_a2d3, 0x18_a2d7], 0, 4, 0)?;
    c.eax = stack(c, m, 0)?;
    add_esp(c, 8);
    ret(c, m, 0)
}

fn scripted_time(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    push(c, m, c.ecx)?;
    c.eax = zero(c);
    cmp(c, c.edi, NONE);
    if c.edi != NONE {
        push(c, m, c.esi)?;
        c.esi = m.u32(SCRIPT_SOUND)?;
        c.ecx = zero(c);
        c.edx = at(c.esi, 0x128);
        push(c, m, c.ebx)?;
        if script_row(c, m, c.edi)? {
            cmp(c, c.ecx, NONE);
            if c.ecx != NONE {
                c.edx = m.u32(TIME)?;
                c.eax = sx16(m.u16(at(c.edx, 2))?);
                let ticks = stack(c, m, 0x10)?;
                sse(c, 0x18_a32a, Cvtsi2ss, 0, ticks)?;
                let scale = m.u32(0x0045_dc6c)?;
                sse(c, 0x18_a330, MulSs, 0, scale)?;
                sse(c, 0x18_a338, Cvtsi2ss, 1, c.eax)?;
                sse(c, 0x18_a33c, MulSs, 0, low(c, 1))?;
                round(c, m, [0x18_a346, 0x18_a34a], 0, 0x10, 8)?;
                c.ebx = stack(c, m, 8)?;
                c.ecx = shl(c, c.ecx, 4);
                c.eax = m.u32(at(c.ecx, c.esi).wrapping_add(0x12c))?;
                c.eax = sub(c, c.eax, m.u32(at(c.edx, 8))?);
                c.eax = add(c, c.eax, c.ebx);
                c.ecx = zero(c);
                logic_flags(c, c.eax);
                c.ecx = u32::from(c.eax as i32 <= 0);
                c.ecx = dec(c, c.ecx);
                c.eax = logic(c, c.eax & c.ecx);
            }
        }
        c.ebx = pop(c, m)?;
        c.esi = pop(c, m)?;
    }
    c.ecx = pop(c, m)?;
    ret(c, m, 4)
}

// Permutation times.

fn playing_time(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x20_b3c0 => {
            push(c, m, c.ecx)?;
            cmp(c, c.eax, NONE);
            xorps(c, 0);
            if c.eax != NONE {
                c.ecx = c.eax;
                c.ecx = logic(c, c.ecx & 0xffff);
                push(c, m, c.esi)?;
                c.esi = m.u32(TAGS)?;
                c.ecx = shl(c, c.ecx, 4);
                c.esi = m.u32(at(c.ecx, c.esi).wrapping_add(8))?;
                c.ecx = low8(c.ecx, m.u8(at(c.edx, 1))?);
                cmp8(c, c.ecx as u8, 0xff);
                let chosen = c.ecx as u8 != 0xff && {
                    c.edx = low8(c.edx, m.u8(c.edx)?);
                    cmp8(c, c.edx as u8, 0xff);
                    c.edx as u8 != 0xff
                };
                if chosen {
                    c.esi = m.u32(0x004e_6948)?;
                    let kind = m.u32(at(c.esi, 8))?;
                    cmp(c, kind, 1);
                    if kind == 1 {
                        push(c, m, c.ebx)?;
                        c.ebx = low8(c.ebx, m.u8(at(c.esi, 0x134))?);
                        let networked = test8(c, c.ebx as u8);
                        c.ebx = pop(c, m)?;
                        if networked {
                            c.ecx = sx8(c.ecx as u8);
                            c.edx = sx8(c.edx as u8);
                            push(c, m, c.ecx)?;
                            push(c, m, c.edx)?;
                            return call(c, m, 0x21_8c60, 0x20_b413);
                        }
                    }
                    c.ecx = sx8(c.ecx as u8);
                    push(c, m, 0)?;
                    c.edx = sx8(c.edx as u8);
                    push(c, m, c.ecx)?;
                    push(c, m, c.edx)?;
                    return call(c, m, 0x21_8ca0, 0x20_b42d);
                }
                let length = m.u32(at(c.esi, 0x10))?;
                sse(c, 0x20_b440, Cvtsi2ss, 0, length)?;
                c.esi = pop(c, m)?;
            }
            let scale = m.u32(MILLISECONDS)?;
            sse(c, 0x20_b446, MulSs, 0, scale)?;
        }
        0x20_b413 => {
            let scale = m.u32(MILLISECONDS)?;
            sse(c, 0x20_b413, MulSs, 0, scale)?;
            c.esi = pop(c, m)?;
        }
        _ => {
            c.esi = pop(c, m)?;
            x87(c, m, 0x20_b42e, &[0xd9, 0x1c, 0x24], Some(c.esp))?;
            load(c, m, 0, c.esp)?;
            let scale = m.u32(MILLISECONDS)?;
            sse(c, 0x20_b436, MulSs, 0, scale)?;
        }
    }
    c.ecx = pop(c, m)?;
    ret(c, m, 0)
}

/// Set bit `index` of the played bits to `set`, the word's address left in
/// `word` and the mask in `mask`.
fn write_bit(c: &mut CpuAbi, m: &mut Guest, word: u32, mask: u32, set: bool) -> Access {
    c.ecx = m.u32(word)?;
    c.ecx = if set {
        logic(c, c.ecx | mask)
    } else {
        logic(c, c.ecx & !mask)
    };
    m.set_u32(word, c.ecx)
}

/// Mark the five permutations after the chosen one by the bits of the timer.
fn reset_timer(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x20_b450 => {
            xorps(c, 1);
            push(c, m, c.ebx)?;
            c.ebx = low8(c.ebx, logic8(c, 0));
            compare(c, 0x20_b456, Comiss, 1, low(c, 0))?;
            push(c, m, c.ebp)?;
            let clamped = above(c) || {
                load(c, m, 1, 0x0044_5890)?;
                compare(c, 0x20_b464, Comiss, 0, low(c, 1))?;
                above(c)
            };
            if clamped {
                movaps(c, 0, 1);
            }
            cmp(c, c.eax, NONE);
            let scale = m.u32(0x0045_ddf0)?;
            sse(c, 0x20_b46f, MulSs, 0, scale)?;
            c.ebp = sse_value(c, 0x20_b477, Cvttss2si, &[low(c, 0).into()])? as u32;
            if c.eax != NONE {
                c.ecx = m.u32(TAGS)?;
                c.eax = row16(c, c.eax);
                c.eax = m.u32(at(c.eax, c.ecx).wrapping_add(8))?;
                let kind = m.u8(at(c.eax, 0xa))?;
                cmp8(c, kind, 1);
                if kind == 1 {
                    c.ecx = sx16(m.u16(at(c.eax, 8))?);
                    push(c, m, c.esi)?;
                    c.edx = c.ecx.wrapping_mul(3);
                    c.ecx = m.u32(0x0051_ebd4)?;
                    c.ecx = m.u32(at(c.ecx, 0x24))?;
                    push(c, m, c.edi)?;
                    c.esi = at(c.ecx, c.edx.wrapping_mul(4));
                    push(c, m, c.eax)?;
                    push(c, m, c.esi)?;
                    return call(c, m, 0x21_9430, 0x20_b4b9);
                }
            }
            c.ebp = pop(c, m)?;
            c.eax = low8(c.eax, c.ebx as u8);
            c.ebx = pop(c, m)?;
            ret(c, m, 0)
        }
        0x20_b4b9 => {
            c.edi = c.eax;
            cmp(c, c.edi, NONE);
            if c.edi != NONE {
                c.edx = sx16(m.u16(at(c.esi, 0xa))?);
                c.eax = c.edx;
                return call(c, m, 0x13_e3c0, 0x20_b4cf);
            }
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.eax = low8(c.eax, c.ebx as u8);
            c.ebx = pop(c, m)?;
            ret(c, m, 0)
        }
        _ => mark_played(c, m),
    }
}

fn mark_played(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = sx16(c.eax as u16);
    c.eax = add(c, c.eax, c.edx);
    c.edx = m.u32(0x0051_e9ec)?;
    c.eax = add(c, c.eax, c.edi);
    c.ecx = c.eax;
    c.ecx = sar(c, c.ecx, 5);
    c.esi = at(c.edx, c.ecx.wrapping_mul(4));
    c.ecx = c.eax;
    c.ecx = logic(c, c.ecx & 0x1f);
    c.ebx = sx16(c.ebp as u16);
    c.edi = 1;
    c.edi = shl(c, c.edi, c.ecx);
    let set = test8(c, c.ebx as u8 & 1);
    let mask = c.edi;
    if !set {
        c.edi = !c.edi;
    }
    write_bit(c, m, c.esi, mask, set)?;
    for i in 1..4 {
        c.esi = at(c.eax, i);
        c.ecx = c.esi;
        c.ecx = sar(c, c.ecx, 5);
        c.edi = at(c.edx, c.ecx.wrapping_mul(4));
        c.ecx = c.esi;
        c.ecx = logic(c, c.ecx & 0x1f);
        c.esi = 1;
        c.esi = shl(c, c.esi, c.ecx);
        let set = test8(c, c.ebx as u8 & 1 << i);
        let mask = c.esi;
        if !set {
            c.esi = !c.esi;
        }
        write_bit(c, m, c.edi, mask, set)?;
    }
    c.ecx = at(c.eax, 4);
    c.eax = c.ecx;
    c.eax = sar(c, c.eax, 5);
    c.eax = at(c.edx, c.eax.wrapping_mul(4));
    c.ecx = logic(c, c.ecx & 0x1f);
    c.edx = 1;
    c.edx = shl(c, c.edx, c.ecx);
    let set = test8(c, c.ebx as u8 & 0x10);
    c.ecx = m.u32(c.eax)?;
    c.edi = pop(c, m)?;
    if set {
        c.esi = pop(c, m)?;
        c.ecx = logic(c, c.ecx | c.edx);
    } else {
        c.edx = !c.edx;
        c.esi = pop(c, m)?;
        c.ecx = logic(c, c.ecx & c.edx);
    }
    c.ebp = pop(c, m)?;
    m.set_u32(c.eax, c.ecx)?;
    c.eax = low8(c.eax, 1);
    c.ebx = pop(c, m)?;
    ret(c, m, 0)
}

// The sound cache.

fn cache_new(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x21_85d0 => {
            c.ecx = m.u32(0x0046_8758)?;
            c.eax = m.u32(c.ecx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            push(c, m, 0x208c)?;
            c.edi = c.ecx;
            let allocate = m.u32(c.eax)?;
            call(c, m, allocate, 0x21_85e3)
        }
        0x21_85e3 => {
            c.esi = c.eax;
            logic_flags(c, c.esi);
            if c.esi == 0 {
                return cache_pages(c, m);
            }
            push(c, m, c.ebx)?;
            push(c, m, c.edi)?;
            push(c, m, 0x0045_70c4)?;
            push(c, m, c.esi)?;
            c.ecx = zero(c);
            c.edx = 0x10;
            c.ebx = 0x200;
            call(c, m, 0x16_b5f0, 0x21_8602)
        }
        0x21_8602 => {
            byte_op(c, m, at(c.esi, 0x2a), |v| v | 4)?;
            c.ebx = pop(c, m)?;
            cache_pages(c, m)
        }
        0x21_861e => {
            for argument in [c.edi, 0, 0x21_89a0, 0x21_89e0, 0x200, 0xe, 0xc0] {
                push(c, m, argument)?;
            }
            c.esi = c.eax;
            push(c, m, 0x0045_70b0)?;
            push(c, m, c.esi)?;
            call(c, m, 0x13_d170, 0x21_8644)
        }
        0x21_8644 => {
            m.set_u32(at(c.esi, 0x2c), 2)?;
            c.ecx = m.u32(0x004e_6420)?;
            c.edx = at(0x004e_6440, c.ecx.wrapping_mul(4));
            c.eax = m.u32(c.edx)?;
            c.edi = m.u32(at(0x004e_642c, c.ecx.wrapping_mul(4)))?;
            m.set_u32(CACHE_PAGES, c.esi)?;
            c.eax = sub(c, c.eax, 0x30_0000);
            c.esi = zero(c);
            cmp(c, c.eax, c.edi);
            if (c.eax as i32) >= c.edi as i32 {
                logic_flags(c, c.eax);
                m.set_u32(c.edx, c.eax)?;
                if c.eax == 0 {
                    c.edi = pop(c, m)?;
                    m.set_u32(CACHE_MEMORY, c.eax)?;
                    c.esi = pop(c, m)?;
                    return ret(c, m, 0);
                }
                c.eax = logic(c, c.eax | 0x8000_0000);
                c.esi = c.eax;
                push(c, m, 4)?;
                push(c, m, 0x30_0000)?;
                push(c, m, c.esi)?;
                return call(c, m, 0x2d_15da, 0x21_8693);
            }
            cache_placed(c, m)
        }
        _ => cache_placed(c, m),
    }
}

/// `0x218607`: allocate the page table.
fn cache_pages(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = m.u32(0x0046_8758)?;
    c.edx = m.u32(c.ecx)?;
    push(c, m, 0x30fc)?;
    m.set_u32(CACHE, c.esi)?;
    c.edi = c.ecx;
    let allocate = m.u32(c.edx)?;
    call(c, m, allocate, 0x21_861e)
}

fn cache_placed(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    m.set_u32(CACHE_MEMORY, c.esi)?;
    c.esi = pop(c, m)?;
    ret(c, m, 0)
}

fn cache_delete(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x21_86b0 => {
            push(c, m, c.esi)?;
            c.esi = m.u32(CACHE)?;
            c.edx = m.u32(at(c.esi, 0x30))?;
            push(c, m, c.edi)?;
            c.eax = zero(c);
            logic_flags(c, c.edx);
            c.ecx = 0x13;
            c.edi = c.esi;
            fill(c, m)?;
            if c.edx != 0 {
                c.eax = m.u32(c.edx)?;
                push(c, m, c.esi)?;
                c.ecx = c.edx;
                let release = m.u32(at(c.eax, 4))?;
                return call(c, m, release, 0x21_86d2);
            }
        }
        0x21_86d2 => {}
        _ => {
            c.edi = pop(c, m)?;
            m.set_u32(CACHE_MEMORY, 0)?;
            c.esi = pop(c, m)?;
            return ret(c, m, 0);
        }
    }
    c.eax = m.u32(CACHE_PAGES)?;
    c.ecx = m.u32(at(c.eax, 0x6c))?;
    c.edx = m.u32(c.ecx)?;
    push(c, m, c.eax)?;
    let release = m.u32(at(c.edx, 4))?;
    call(c, m, release, 0x21_86e0)
}

/// Wait out every loading sound, for five seconds at most each, then stop.
fn cache_close(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x21_86f0 => {
            sub_esp(c, 0x18);
            for register in [c.ebx, c.ebp, c.esi, c.edi] {
                push(c, m, register)?;
            }
            call(c, m, 0x33_14b0, 0x21_86fc)
        }
        0x21_86fc => {
            c.ebp = m.u32(CACHE)?;
            store(c, m, 0x14, c.eax)?;
            store(c, m, 0x1c, c.ebp)?;
            store(c, m, 0x24, NONE)?;
            store(c, m, 0x10, c.ebp)?;
            close_next(c, m)
        }
        0x21_87ad => {
            c.eax = m.u32(0x004e_28ec)?;
            logic_flags(c, c.eax);
            while c.eax != 0 {
                c.eax = m.u32(at(c.eax, 0x3c))?;
                c.esi = inc(c, c.esi);
                logic_flags(c, c.eax);
            }
            c.eax = m.u32(0x004e_035c)?;
            push(c, m, c.eax)?;
            call(c, m, 0x2d_62c4, 0x21_87c9)
        }
        0x21_87c9 => {
            m.set_u32(0x004e_28f0, c.esi)?;
            call(c, m, 0x33_14b0, 0x21_87d4)
        }
        0x21_87d4 => {
            c.edx = stack(c, m, 0x14)?;
            c.ebp = m.u32(CACHE)?;
            c.eax = sub(c, c.eax, c.edx);
            cmp(c, c.eax, 0x1388);
            if c.eax < 0x1388 {
                return close_wait(c, m);
            }
            close_delete(c, m)
        }
        _ => {
            c.ebp = m.u32(CACHE)?;
            close_next(c, m)
        }
    }
}

/// `0x218716`: find the next live block after the one at `[esp + 0x24]`.
fn close_next(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edx = stack(c, m, 0x24)?;
    c.edx = inc(c, c.edx);
    if (c.edx as i32) >= 0 {
        c.eax = stack(c, m, 0x1c)?;
        c.esi = m.u32(at(c.eax, 0x38))?;
        cmp(c, c.edx, c.esi);
        if (c.edx as i32) < c.esi as i32 {
            c.eax = m.u32(at(c.eax, 0x48))?;
            loop {
                c.ecx = c.edx;
                c.ecx = logic(c, c.ecx & 0x1f);
                c.edi = 1;
                c.edi = shl(c, c.edi, c.ecx);
                c.ecx = c.edx;
                c.ecx = sar(c, c.ecx, 5);
                let word = m.u32(at(c.eax, c.ecx.wrapping_mul(4)))?;
                if logic(c, word & c.edi) != 0 {
                    cmp(c, c.edx, NONE);
                    if c.edx == NONE {
                        break;
                    }
                    c.eax = stack(c, m, 0x10)?;
                    c.edi = m.u32(at(c.eax, 0x24))?;
                    c.ecx = m.u32(at(c.eax, 0x44))?;
                    c.edi = imul(c, c.edi, c.edx);
                    c.eax = sx16(m.u16(at(c.edi, c.ecx))?);
                    c.edi = add(c, c.edi, c.ecx);
                    c.eax = shl(c, c.eax, 0x10);
                    c.eax = logic(c, c.eax | c.edx);
                    c.eax = row16(c, c.eax);
                    store(c, m, 0x24, c.edx)?;
                    c.ebx = c.eax;
                    return close_wait(c, m);
                }
                c.edx = inc(c, c.edx);
                cmp(c, c.edx, c.esi);
                if (c.edx as i32) >= c.esi as i32 {
                    break;
                }
            }
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.set_u8(at(c.ebp, 0x29), 0)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    add_esp(c, 0x18);
    ret(c, m, 0)
}

/// `0x218782`: sleep while the block `EBX` is still loading.
fn close_wait(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = m.u32(at(c.ebp, 0x44))?;
    c.ecx = low8(c.ecx, m.u8(at(c.eax, c.ebx).wrapping_add(4))?);
    c.eax = add(c, c.eax, c.ebx);
    let mut busy = test8(c, c.ecx as u8);
    if !busy {
        c.ecx = low8(c.ecx, m.u8(at(c.eax, 5))?);
        busy = test8(c, c.ecx as u8);
    }
    if !busy {
        c.ecx = low8(c.ecx, m.u8(at(c.eax, 2))?);
        if test8(c, c.ecx as u8) {
            return close_delete(c, m);
        }
    }
    c.edx = m.u32(0x004e_035c)?;
    push(c, m, NONE)?;
    push(c, m, c.edx)?;
    c.esi = zero(c);
    call(c, m, 0x2d_63fa, 0x21_87ad)
}

/// `0x2187e7`: delete the sound holding this block.
fn close_delete(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = m.u32(at(c.edi, 0xc))?;
    c.ebx = m.u32(at(c.edi, 8))?;
    cmp(c, c.ebx, NONE);
    if c.ebx == NONE {
        return close_next(c, m);
    }
    c.edi = m.u32(CACHE_PAGES)?;
    call(c, m, 0x13_d830, 0x21_8801)
}

/// Request a sound's samples: `(block, sound, flags)`.
fn cache_request(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x21_8850 => {
            sub_esp(c, 8);
            c.eax = stack(c, m, 0x14)?;
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = stack(c, m, 0x1c)?;
            c.esi = m.u32(at(c.edi, 8))?;
            c.ebx = c.eax;
            c.ebx = shr(c, c.ebx, 2);
            c.ecx = low8(c.ecx, c.eax as u8);
            c.edx = zero(c);
            c.ecx = low8(c.ecx, logic8(c, c.ecx as u8 & 1));
            c.ebx = low8(c.ebx, logic8(c, c.ebx as u8 & 1));
            cmp(c, c.esi, NONE);
            store(c, m, 0x10, c.edx)?;
            m.set_u8(at(c.esp, 0x20), c.ecx as u8)?;
            m.set_u8(at(c.esp, 0xf), c.ebx as u8)?;
            if c.esi == NONE {
                c.esi = stack(c, m, 0x18)?;
                cmp(c, c.esi, NONE);
                if c.esi != NONE {
                    c.eax = shr(c, c.eax, 1);
                    if test8(c, c.eax as u8 & 1) {
                        push(c, m, c.esi)?;
                        c.ebx = c.edi;
                        return call(c, m, 0x21_8a10, 0x21_8898);
                    }
                }
            }
        }
        0x21_8898 => {
            c.ecx = low8(c.ecx, m.u8(at(c.esp, 0x20))?);
            c.ebx = low8(c.ebx, m.u8(at(c.esp, 0xf))?);
            c.edx = stack(c, m, 0x10)?;
        }
        _ => {
            c.eax = low8(c.eax, m.u8(at(c.esi, 2))?);
            if !test8(c, c.eax as u8) {
                return call(c, m, 0x2d_2084, 0x21_88f5);
            }
            c.edx = stack(c, m, 0x10)?;
            return request_loaded(c, m);
        }
    }
    c.eax = m.u32(at(c.edi, 8))?;
    cmp(c, c.eax, NONE);
    if c.eax != NONE {
        c.eax = logic(c, c.eax & 0xffff);
        c.esi = c.eax.wrapping_mul(3);
        c.eax = m.u32(CACHE_PAGES)?;
        push(c, m, c.ebp)?;
        c.ebp = m.u32(at(c.eax, 0x64))?;
        c.ebp = m.u32(at(c.ebp, 0x44))?;
        c.eax = m.u32(at(c.eax, 0x38))?;
        m.set_u32(at(c.ebp, c.esi.wrapping_mul(8)).wrapping_add(0x14), c.eax)?;
        c.esi = m.u32(at(c.edi, 8))?;
        c.eax = m.u32(CACHE)?;
        c.ebp = m.u32(at(c.eax, 0x44))?;
        c.esi = row16(c, c.esi);
        c.esi = add(c, c.esi, c.ebp);
        let wait = test8(c, c.ecx as u8);
        c.ebp = pop(c, m)?;
        if wait {
            // Retail reads the loaded byte twice before it sleeps.
            let mut loaded = false;
            for _ in 0..2 {
                c.eax = low8(c.eax, m.u8(at(c.esi, 2))?);
                loaded = test8(c, c.eax as u8);
                if loaded {
                    break;
                }
            }
            if !loaded {
                return call(c, m, 0x2d_2084, 0x21_88f5);
            }
            return request_block(c, m);
        }
        return request_loaded(c, m);
    }
    request_done(c, m)
}

/// `0x218900`: report a loaded block.
fn request_loaded(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = low8(c.eax, m.u8(at(c.esi, 2))?);
    if test8(c, c.eax as u8) {
        return request_block(c, m);
    }
    request_reference(c, m)
}

/// `0x218907`.
fn request_block(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = low8(c.eax, m.u8(at(c.esi, 3))?);
    if !test8(c, c.eax as u8) {
        m.set_u8(at(c.esi, 3), 1)?;
    }
    store(c, m, 0x10, 2)?;
    c.edx = stack(c, m, 0x10)?;
    request_reference(c, m)
}

/// `0x21891e`: count the reference when asked.
fn request_reference(c: &mut CpuAbi, m: &mut Guest) -> Out {
    if test8(c, c.ebx as u8) {
        let count = m.u8(at(c.esi, 4))?;
        m.set_u8(at(c.esi, 4), count.wrapping_add(1))?;
        inc8(c, count);
        c.edx = logic(c, c.edx | 4);
    }
    request_done(c, m)
}

fn request_done(c: &mut CpuAbi, m: &mut Guest) -> Out {
    let mut ready = !test8(c, c.edx as u8 & 2);
    if ready {
        let block = m.u32(at(c.edi, 8))?;
        cmp(c, block, NONE);
        ready = block != NONE;
    }
    c.edi = pop(c, m)?;
    c.edx = if ready {
        logic(c, c.edx | 1)
    } else {
        logic(c, c.edx & !1)
    };
    c.esi = pop(c, m)?;
    c.eax = c.edx;
    c.ebx = pop(c, m)?;
    add_esp(c, 8);
    ret(c, m, 0xc)
}

/// Lock the block of the sound at `EDX` and return its samples' address.
fn hardware_lock(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.eax = m.u32(at(c.edx, 8))?;
    c.ecx = m.u32(CACHE)?;
    c.eax = logic(c, c.eax & 0xffff);
    push(c, m, c.esi)?;
    c.esi = m.u32(at(c.ecx, 0x44))?;
    c.eax = shl(c, c.eax, 4);
    c.ecx = low8(c.ecx, m.u8(at(c.eax, c.esi).wrapping_add(5))?);
    c.eax = add(c, c.eax, c.esi);
    cmp8(c, c.ecx as u8, 0xff);
    if (c.ecx as u8) < 0xff {
        c.ecx = low8(c.ecx, inc8(c, c.ecx as u8));
        m.set_u8(at(c.eax, 5), c.ecx as u8)?;
    }
    c.eax = m.u32(at(c.edx, 8))?;
    c.ecx = m.u32(CACHE_PAGES)?;
    c.esi = m.u32(at(c.ecx, 0x64))?;
    c.ecx = m.u32(at(c.ecx, 0x34))?;
    c.eax = logic(c, c.eax & 0xffff);
    c.edx = c.eax.wrapping_mul(3);
    c.eax = m.u32(at(c.esi, 0x44))?;
    c.eax = m.u32(at(c.eax, c.edx.wrapping_mul(8)).wrapping_add(8))?;
    c.eax = shl(c, c.eax, c.ecx);
    c.ecx = m.u32(CACHE_MEMORY)?;
    c.esi = pop(c, m)?;
    c.eax = add(c, c.eax, c.ecx);
    ret(c, m, 0)
}

/// Whether a block is in use: locked, referenced or still loading.
fn block_locked(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.ecx = stack(c, m, 4)?;
    c.eax = m.u32(CACHE)?;
    c.edx = m.u32(at(c.eax, 0x44))?;
    c.ecx = row16(c, c.ecx);
    c.eax = low8(c.eax, m.u8(at(c.ecx, c.edx).wrapping_add(4))?);
    c.ecx = add(c, c.ecx, c.edx);
    let mut used = test8(c, c.eax as u8);
    if !used {
        c.eax = low8(c.eax, m.u8(at(c.ecx, 5))?);
        used = test8(c, c.eax as u8);
    }
    if !used {
        c.edx = low8(c.edx, m.u8(at(c.ecx, 2))?);
        c.eax = low8(c.eax, logic8(c, 0));
        used = !test8(c, c.edx as u8);
    }
    if used {
        c.eax = low8(c.eax, 1);
    }
    ret(c, m, 4)
}

fn block_deleted(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x21_89e0 {
        c.eax = stack(c, m, 4)?;
        c.edx = m.u32(CACHE)?;
        c.ecx = c.eax;
        c.ecx = logic(c, c.ecx & 0xffff);
        push(c, m, c.esi)?;
        c.esi = m.u32(at(c.edx, 0x44))?;
        c.ecx = shl(c, c.ecx, 4);
        c.ecx = m.u32(at(c.ecx, c.esi).wrapping_add(0xc))?;
        m.set_u32(at(c.ecx, 8), NONE)?;
        return call(c, m, 0x16_ba40, 0x21_8a09);
    }
    c.esi = pop(c, m)?;
    ret(c, m, 4)
}

/// Allocate a block for the sound at `EBX` and read its samples.
fn start_loading(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x21_8a10 => {
            c.eax = m.u32(at(c.ebx, 4))?;
            c.ecx = m.u32(CACHE_PAGES)?;
            push(c, m, c.ebp)?;
            push(c, m, 0)?;
            c.eax = logic(c, c.eax & 0x3fff_ffff);
            push(c, m, c.eax)?;
            push(c, m, c.ecx)?;
            return call(c, m, 0x13_d370, 0x21_8a28);
        }
        0x21_8a28 => {
            c.ebp = c.eax;
            cmp(c, c.ebp, NONE);
            if c.ebp != NONE {
                c.eax = m.u32(CACHE_PAGES)?;
                c.edx = m.u32(at(c.eax, 0x64))?;
                c.edx = m.u32(at(c.edx, 0x44))?;
                push(c, m, c.esi)?;
                c.esi = c.ebp;
                push(c, m, c.edi)?;
                c.esi = logic(c, c.esi & 0xffff);
                c.ecx = c.esi.wrapping_mul(3);
                c.edi = m.u32(at(c.edx, c.ecx.wrapping_mul(8)).wrapping_add(8))?;
                c.ecx = m.u32(at(c.eax, 0x34))?;
                c.edx = m.u32(CACHE_MEMORY)?;
                c.edi = shl(c, c.edi, c.ecx);
                c.eax = c.ebp;
                c.edi = add(c, c.edi, c.edx);
                c.edx = m.u32(CACHE)?;
                return call(c, m, 0x16_b910, 0x21_8a69);
            }
        }
        0x21_8a69 => {
            c.eax = m.u32(at(c.edx, 0x44))?;
            c.esi = shl(c, c.esi, 4);
            c.esi = add(c, c.esi, c.eax);
            c.eax = stack(c, m, 0x10)?;
            m.set_u32(at(c.ebx, 8), c.ebp)?;
            m.set_u32(at(c.esi, 8), c.eax)?;
            m.set_u32(at(c.esi, 0xc), c.ebx)?;
            for offset in [4, 5, 3] {
                m.set_u8(at(c.esi, offset), 0)?;
            }
            c.eax = m.u32(at(c.ebx, 4))?;
            c.eax = logic(c, c.eax & 0x3fff_ffff);
            // Round up to the next 512 bytes.
            if logic(c, c.eax & 0x1ff) != 0 {
                c.eax = logic(c, c.eax | 0x1ff);
                c.eax = inc(c, c.eax);
            }
            c.ecx = m.u32(c.ebx)?;
            push(c, m, 4)?;
            push(c, m, 5)?;
            c.esi = add(c, c.esi, 2);
            push(c, m, c.esi)?;
            push(c, m, 0)?;
            push(c, m, c.edi)?;
            push(c, m, c.eax)?;
            return call(c, m, 0x21_3760, 0x21_8ab2);
        }
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
        }
    }
    c.ebp = pop(c, m)?;
    ret(c, m, 4)
}

// The DirectSound driver.

fn add_mixbin_volume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x21_e230 {
        c.eax = m.u32(at(c.esi, 0x40))?;
        m.set_u32(at(c.esi, c.eax.wrapping_mul(8)), c.ecx)?;
        c.eax = stack(c, m, 4)?;
        push(c, m, c.eax)?;
        push(c, m, 0)?;
        push(c, m, SILENCE)?;
        c.ecx = low8(c.ecx, 1);
        return call(c, m, 0x12_aff0, 0x21_e249);
    }
    c.eax = m.u32(at(c.esi, 0x40))?;
    movaps(c, 1, 0);
    load(c, m, 0, 0x0045_e008)?;
    sse(c, 0x21_e257, MulSs, 1, low(c, 0))?;
    sse(c, 0x21_e25b, SubSs, 1, low(c, 0))?;
    c.edx = sse_value(c, 0x21_e25f, Cvttss2si, &[low(c, 1).into()])? as u32;
    m.set_u32(at(c.esi, c.eax.wrapping_mul(8)).wrapping_add(4), c.edx)?;
    let count = m.u32(at(c.esi, 0x40))?;
    m.set_u32(at(c.esi, 0x40), count.wrapping_add(1))?;
    inc(c, count);
    ret(c, m, 4)
}

fn set_global_mixes(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x21_f6d0 {
        c.eax = m.u32(DRIVER)?;
        push(c, m, c.esi)?;
        c.esi = m.u32(c.edx)?;
        m.set_u32(at(c.eax, 0x2a0c), c.esi)?;
        c.edx = m.u32(at(c.edx, 4))?;
        c.esi = stack(c, m, 8)?;
        m.set_u32(at(c.eax, 0x2a10), c.edx)?;
        c.edx = m.u32(c.ecx)?;
        m.set_u32(at(c.eax, 0x2a14), c.edx)?;
        c.ecx = m.u32(at(c.ecx, 4))?;
        push(c, m, c.edi)?;
        m.set_u32(at(c.eax, 0x2a18), c.ecx)?;
        c.edi = at(c.eax, 0x2a1c);
        c.ecx = 0xc;
        copy(c, m)?;
        c.esi = m.u32(at(c.eax, 0x2ab4))?;
        return call(c, m, 0x21_e3b0, 0x21_f715);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    ret(c, m, 4)
}

/// Stop and release every voice, then the driver's streams and buffers.
fn driver_dispose(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x21_eae0 => {
            for register in [c.ebx, c.ebp, c.esi, c.edi] {
                push(c, m, register)?;
            }
            call(c, m, 0x21_f290, 0x21_eae9)
        }
        0x21_eae9 => {
            c.eax = m.u32(DRIVER)?;
            c.ecx = at(c.eax, 0xc);
            c.ebx = zero(c);
            logic_flags(c, c.ecx);
            if c.ecx == 0 {
                return dispose_streams(c, m);
            }
            c.ebp = zero(c);
            let count = m.u16(at(c.eax, 4))?;
            sub_flags(c, count.into(), c.ebx, 16);
            if count as i16 <= 0 {
                m.set_u16(at(c.eax, 4), c.ebx as u16)?;
                return dispose_streams(c, m);
            }
            c.edi = zero(c);
            release_voice(c, m)
        }
        0x21_eb13 => {
            c.eax = m.u32(DRIVER)?;
            m.set_u32(c.esi, c.ebx)?;
            next_voice(c, m)
        }
        0x21_eb58 => {
            c.eax = m.u32(DRIVER)?;
            m.set_u32(at(c.esi, 0x34), c.ebx)?;
            release_second(c, m)
        }
        0x21_eb6d => {
            c.eax = m.u32(DRIVER)?;
            m.set_u32(at(c.esi, 0x38), c.ebx)?;
            next_stream(c, m)
        }
        0x21_eb91 => {
            c.edx = m.u32(DRIVER)?;
            m.set_u32(at(c.edx, 0x2ab0), c.ebx)?;
            dispose_pool(c, m)
        }
        _ => {
            c.eax = m.u32(DRIVER)?;
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            m.set_u32(0x0051_0c3c, c.ebx)?;
            m.set_u8(c.eax, c.ebx as u8)?;
            c.ebx = pop(c, m)?;
            ret(c, m, 0)
        }
    }
}

fn release_voice(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = m.u32(at(c.edi, c.eax).wrapping_add(0x30))?;
    cmp(c, c.ecx, c.ebx);
    c.esi = at(c.edi, c.eax).wrapping_add(0x30);
    if c.ecx != c.ebx {
        c.edx = m.u32(c.ecx)?;
        push(c, m, c.ecx)?;
        let release = m.u32(at(c.edx, 4))?;
        return call(c, m, release, 0x21_eb13);
    }
    next_voice(c, m)
}

/// `0x21eb1a`.
fn next_voice(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = sx16(m.u16(at(c.eax, 4))?);
    c.ebp = inc(c, c.ebp);
    c.edi = add(c, c.edi, 0x34);
    cmp(c, c.ebp, c.ecx);
    if (c.ebp as i32) < c.ecx as i32 {
        return release_voice(c, m);
    }
    m.set_u16(at(c.eax, 4), c.ebx as u16)?;
    dispose_streams(c, m)
}

/// `0x21eb2a`.
fn dispose_streams(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edx = at(c.eax, 0x1a18);
    logic_flags(c, c.edx);
    if c.edx != 0 {
        c.ebp = zero(c);
        let count = m.u16(at(c.eax, 6))?;
        sub_flags(c, count.into(), c.ebx, 16);
        if count as i16 > 0 {
            c.edi = zero(c);
            return release_stream(c, m);
        }
    }
    dispose_reverb(c, m)
}

fn release_stream(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = m.u32(at(c.edi, c.eax).wrapping_add(0x1a4c))?;
    cmp(c, c.ecx, c.ebx);
    c.esi = at(c.edi, c.eax).wrapping_add(0x1a18);
    if c.ecx != c.ebx {
        push(c, m, c.ecx)?;
        return call(c, m, 0x37_9f45, 0x21_eb58);
    }
    release_second(c, m)
}

/// `0x21eb60`.
fn release_second(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = m.u32(at(c.esi, 0x38))?;
    cmp(c, c.ecx, c.ebx);
    if c.ecx != c.ebx {
        push(c, m, c.ecx)?;
        return call(c, m, 0x37_9f45, 0x21_eb6d);
    }
    next_stream(c, m)
}

/// `0x21eb75`.
fn next_stream(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = sx16(m.u16(at(c.eax, 6))?);
    c.ebp = inc(c, c.ebp);
    c.edi = add(c, c.edi, 0x3c);
    cmp(c, c.ebp, c.ecx);
    if (c.ebp as i32) < c.ecx as i32 {
        return release_stream(c, m);
    }
    dispose_reverb(c, m)
}

/// `0x21eb81`.
fn dispose_reverb(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = m.u32(at(c.eax, 0x2ab0))?;
    cmp(c, c.eax, c.ebx);
    if c.eax != c.ebx {
        push(c, m, c.eax)?;
        return call(c, m, 0x37_9f2a, 0x21_eb91);
    }
    dispose_pool(c, m)
}

fn dispose_pool(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = 0x0047_f0d0;
    call(c, m, 0x2a_e170, 0x21_eba7)
}

/// Call the method at `slot` of the voice interface at `[ESI + field]`, the
/// interface in EAX and its table in ECX.
fn voice_call(c: &mut CpuAbi, m: &mut Guest, out: Option<u32>, slot: u32, resume: u32) -> Out {
    c.eax = m.u32(at(c.esi, 0x24))?;
    c.ecx = m.u32(c.eax)?;
    if let Some(offset) = out {
        c.edx = at(c.esp, offset);
        push(c, m, c.edx)?;
    }
    push(c, m, c.eax)?;
    let method = m.u32(at(c.ecx, slot))?;
    call(c, m, method, resume)
}

fn stream_call(c: &mut CpuAbi, m: &mut Guest, resume: u32) -> Out {
    c.ecx = m.u32(at(c.esi, 0x30))?;
    c.edx = m.u32(c.ecx)?;
    let method = m.u32(at(c.edx, 0x1c))?;
    call(c, m, method, resume)
}

fn release_channel(c: &mut CpuAbi, m: &mut Guest, resume: u32) -> Out {
    byte_op(c, m, at(c.esi, 1), {
        let keep = c.ebx as u8;
        move |v| v & keep
    })?;
    c.ecx = c.esi;
    call(c, m, 0x2a_e8e0, resume)
}

/// Stop every sounding voice.
fn driver_flush(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x21_f290 => {
            sub_esp(c, 0xc);
            c.eax = m.u32(DRIVER)?;
            push(c, m, c.edi)?;
            c.edi = zero(c);
            let count = m.u16(at(c.eax, 4))?;
            sub_flags(c, count.into(), c.edi, 16);
            store(c, m, 4, c.edi)?;
            if count as i16 <= 0 {
                return flushed(c, m);
            }
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.ebx = low8(c.ebx, 0xf8);
            flush_voice(c, m)
        }
        0x21_f2c6 => voice_call(c, m, None, 0x18, 0x21_f2cf),
        0x21_f2cf => stream_call(c, m, 0x21_f2d7),
        0x21_f2d7 => release_channel(c, m, 0x21_f2e1),
        0x21_f2e1 => {
            byte_op(c, m, at(c.esi, 3), |v| v & !4)?;
            c.eax = low8(c.eax, m.u8(at(c.esi, 1))?);
            c.eax = low8(c.eax, logic8(c, c.eax as u8 & 7));
            cmp8(c, c.eax as u8, 1);
            m.set_u32(at(c.esi, 0xc), SILENCE)?;
            if c.eax as u8 == 1 {
                return voice_call(c, m, Some(0x14), 0xc, 0x21_f303);
            }
            flush_next(c, m)
        }
        0x21_f303 => voice_call(c, m, None, 0x18, 0x21_f30c),
        0x21_f30c => stream_call(c, m, 0x21_f314),
        0x21_f314 => release_channel(c, m, 0x21_f31e),
        _ => {
            byte_op(c, m, at(c.esi, 3), |v| v & !4)?;
            flush_next(c, m)
        }
    }
}

/// `0x21f2b0`.
fn flush_voice(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = at(c.edi, c.eax).wrapping_add(0xc);
    byte_op(c, m, at(c.esi, 3), |v| v | 4)?;
    voice_call(c, m, Some(0x10), 0xc, 0x21_f2c6)
}

/// `0x21f322`.
fn flush_next(c: &mut CpuAbi, m: &mut Guest) -> Out {
    for (mask, keep) in [(0x38, 0xc7), (7, c.ebx as u8)] {
        c.eax = low8(c.eax, m.u8(at(c.esi, 2))?);
        if test8(c, c.eax as u8 & mask) {
            c.eax = low8(c.eax, logic8(c, c.eax as u8 & keep));
            m.set_u8(at(c.esi, 2), c.eax as u8)?;
        }
    }
    c.eax = m.u32(DRIVER)?;
    c.ecx = stack(c, m, 0xc)?;
    c.edx = sx16(m.u16(at(c.eax, 4))?);
    c.ecx = inc(c, c.ecx);
    c.edi = add(c, c.edi, 0x34);
    cmp(c, c.ecx, c.edx);
    store(c, m, 0xc, c.ecx)?;
    if (c.ecx as i32) < c.edx as i32 {
        return flush_voice(c, m);
    }
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    flushed(c, m)
}

fn flushed(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    add_esp(c, 0xc);
    ret(c, m, 0)
}

// The sound classes.

fn classes_initialize(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x22_1850 {
        push(c, m, c.ecx)?;
        c.eax = m.u32(ARENA_SIZE)?;
        c.ecx = m.u32(ARENA)?;
        push(c, m, c.esi)?;
        c.esi = at(c.eax, c.ecx);
        c.eax = add(c, c.eax, 0x360);
        push(c, m, c.edi)?;
        m.set_u32(ARENA_SIZE, c.eax)?;
        push(c, m, ARENA_CHECKSUM)?;
        c.edi = 4;
        c.eax = at(c.esp, 0xc);
        store(c, m, 0xc, 0x360)?;
        return call(c, m, 0x16_3ba0, 0x22_1886);
    }
    c.edi = c.esi;
    c.ecx = 0xd8;
    c.eax = zero(c);
    fill(c, m)?;
    c.edi = pop(c, m)?;
    m.set_u32(CLASSES, c.esi)?;
    c.esi = pop(c, m)?;
    c.ecx = pop(c, m)?;
    ret(c, m, 0)
}

fn classes_new_map(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.eax = m.u32(CLASSES)?;
    xorps(c, 0);
    c.eax = add(c, c.eax, 8);
    m.set_u8(CLASSES_LIVE, 1)?;
    c.ecx = 0x36;
    c.edx = zero(c);
    while c.ecx != 0 {
        m.set_u32(c.eax.wrapping_sub(4), c.edx)?;
        m.set_u32(c.eax.wrapping_sub(8), c.edx)?;
        save(c, m, 0, c.eax)?;
        c.eax = add(c, c.eax, 0x10);
        c.ecx = dec(c, c.ecx);
    }
    ret(c, m, 0)
}

fn classes_old_map(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    m.set_u8(CLASSES_LIVE, 0)?;
    ret(c, m, 0)
}

/// Whether the class at `[EDI]` has a name, then ask if it matches `pattern`.
fn class_match(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    c.eax = m.u32(c.edi)?;
    let first = m.u8(c.eax)?;
    cmp8(c, first, 0);
    Ok(first != 0)
}

/// Set every matching class's gain: `(name, gain, seconds)`.
fn class_gain(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x22_1980 {
        push(c, m, c.ebx)?;
        c.ebx = stack(c, m, 0xc)?;
        push(c, m, c.ebp)?;
        c.ebp = stack(c, m, 0xc)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.esi = zero(c);
        c.edi = CLASS_NAMES;
    } else {
        add_esp(c, 8);
        logic_flags(c, c.eax);
        if c.eax != 0 {
            write_gain(c, m)?;
        }
        if !gain_next(c) {
            return gain_done(c, m);
        }
    }
    loop {
        if class_match(c, m)? {
            push(c, m, c.ebp)?;
            push(c, m, c.eax)?;
            return call(c, m, 0x32_17c0, 0x22_19a1);
        }
        if !gain_next(c) {
            return gain_done(c, m);
        }
    }
}

/// Advance to the next class; false after the last.
fn gain_next(c: &mut CpuAbi) -> bool {
    c.edi = add(c, c.edi, 4);
    c.esi = add(c, c.esi, 0x10);
    cmp(c, c.edi, 0x0047_0168);
    (c.edi as i32) < 0x0047_0168
}

fn gain_done(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    ret(c, m, 0xc)
}

fn write_gain(c: &mut CpuAbi, m: &mut Guest) -> Step {
    load(c, m, 0, 0x0044_a0b4)?;
    c.edx = m.u32(CLASSES)?;
    store(c, m, 0x14, c.ebx)?;
    load(c, m, 1, at(c.esp, 0x14))?;
    compare(c, 0x22_19c0, Comiss, 0, low(c, 1))?;
    xorps(c, 0);
    c.ecx = if above(c) {
        SILENCE
    } else {
        compare(c, 0x22_19cf, Comiss, 1, low(c, 0))?;
        if above(c) { zero(c) } else { c.ebx }
    };
    load(c, m, 2, at(c.esp, 0x1c))?;
    compare(c, 0x22_19e0, Comiss, 0, low(c, 2))?;
    let row = at(c.esi, c.edx);
    m.set_u32(row, c.ecx)?;
    movaps(c, 1, 0);
    if !above(c) {
        movaps(c, 1, 2);
    }
    compare(c, 0x22_19ee, Ucomiss, 2, low(c, 0))?;
    let ah = c.eflags & 0xd5 | 2;
    c.eax = c.eax & !0xff00 | ah << 8;
    test8(c, ah as u8 & 0x44);
    save(c, m, 1, at(row, 8))?;
    if c.eflags & PF == 0 {
        m.set_u32(at(row, 4), c.ecx)?;
    }
    Ok(())
}

/// Set (BL clear) or clear every matching class's ducker.
fn class_ducker(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x22_1a20 {
        push(c, m, c.ebp)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.esi = zero(c);
        c.edi = CLASS_NAMES;
        c.ebp = 0x36;
    } else {
        add_esp(c, 8);
        logic_flags(c, c.eax);
        if c.eax != 0 {
            let set = !test8(c, c.ebx as u8);
            c.eax = m.u32(CLASSES)?;
            c.eax = at(c.esi, c.eax).wrapping_add(0xc);
            byte_op(c, m, c.eax, |v| if set { v | 1 } else { v & !1 })?;
        }
        if !ducker_next(c) {
            return ducker_done(c, m);
        }
    }
    loop {
        if class_match(c, m)? {
            c.ecx = stack(c, m, 0x10)?;
            push(c, m, c.ecx)?;
            push(c, m, c.eax)?;
            return call(c, m, 0x32_17c0, 0x22_1a42);
        }
        if !ducker_next(c) {
            return ducker_done(c, m);
        }
    }
}

fn ducker_next(c: &mut CpuAbi) -> bool {
    c.edi = add(c, c.edi, 4);
    c.esi = add(c, c.esi, 0x10);
    c.ebp = dec(c, c.ebp);
    c.ebp != 0
}

fn ducker_done(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    ret(c, m, 4)
}
