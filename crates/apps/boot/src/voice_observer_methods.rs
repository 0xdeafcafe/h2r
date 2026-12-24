//! The voice observer's passes over who is near, muted and heard: proximity
//! masks, effect timers, the per-listener flags and the level mix.
//! Each body runs natively with retail's registers, flags, stack bytes, SSE
//! and x87 state and calls; callees stay as they are. Scalar SSE goes through
//! the reference semantics and x87 through crates/recompiler/x87, so #XM, #MF
//! and the last-instruction record are retail's.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv32, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions, OpKind, Register};
use ir::SseOp::{self, AddSs, Comiss, Cvtsi2ss, Cvttss2si, DivSs, MulSs, SubSs};
use ir::interp::{Cpu, X87};
use ir::x87::{GUEST_CS, GUEST_DS};
use runtime::events::ShimEvent;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:voice_observer";
pub(crate) const NAME: &str = "Voice observer";

/// The two bytes that say voice is enabled and has started.
const ENABLED: u32 = 0x004c_99b8;
const STARTED: u32 = 0x0047_6fcc;
/// Each sound category's channel, and a bit per talker slot present.
const CHANNELS: u32 = 0x004c_99a8;
const PRESENT: u32 = 0x004c_9966;
/// The sound each effect slot plays for a player, and its two tag sources.
const EFFECTS: u32 = 0x004e_61cc;
const OVERRIDDEN: u32 = 0x004e_61b9;
const OVERRIDE_EFFECT: u32 = 0x004e_630c;
const EFFECT_DEFINITIONS: u32 = 0x004e_61dc;
/// The game clock and the players' definition block.
const CLOCK: u32 = 0x0051_0c54;
const PLAYER_BLOCK: u32 = 0x004e_6380;
/// The device that takes speaker flags, and its handle.
const HANDLE: u32 = 0x0047_6fd8;
const SERVICE: u32 = 0x0047_6fc8;
/// The tuning that overrides the voice range, and the default range.
const TUNING: u32 = 0x0051_0c94;
const RANGE: u32 = 0x0045_dc18;
const MARGIN: u32 = 0x0043_ff08;
const HALF: u32 = 0x0043_ff0c;
const ONE: u32 = 0x0045_dbc0;
/// Where an unset position defaults to.
const UNKNOWN: u32 = 0x0045_dbcc;
/// The sound category of each warning, by the jump table it dispatches on.
const WARNINGS: u32 = 0x0005_7610;
/// The level of a slot that is not heard.
const MUTED: u32 = 0xffff_d8f0;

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
type Fault = Result<(), Trap>;
type Body = fn(&mut CpuAbi, &mut Guest, u32) -> Out;

struct Port {
    entry: u32,
    len: usize,
    hash: u32,
    resumes: &'static [u32],
    calls: &'static [u32],
    run: Body,
}

const fn port(entry: u32, len: usize, hash: u32, resumes: &'static [u32], calls: &'static [u32], run: Body) -> Port {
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
    port(0x5_7080, 489, 0x967b_e64b, &[0x5_70a4, 0x5_70b7, 0x5_70eb, 0x5_70fa, 0x5_7109, 0x5_713b, 0x5_7168, 0x5_7177, 0x5_7186, 0x5_71b8], &[0x5_3de0, 0x5_4d20, 0x5_4df0, 0x5_4e60, 0x0c_af90], nearby_talkers),
    // The length covers the four-way jump table behind the body.
    port(0x5_7530, 240, 0xe36d_c406, &[0x5_753f, 0x5_7586, 0x5_75a3, 0x5_75f0, 0x5_7607], &[0x5_4c20, 0x19_06da, 0x18_9760, 0x18_96c0], play_warning),
    port(0x5_7620, 358, 0x4bc3_21b1, &[0x5_766b, 0x5_76c6, 0x5_7704, 0x5_7734, 0x5_7761], &[0x5_89e0, 0x5_74e0, 0x5_3750], update_effect),
    port(0x5_7790, 62, 0xdca0_4adc, &[], &[], effect_expired),
    port(0x5_7a80, 219, 0x69b7_dc35, &[0x5_7abe, 0x5_7acb, 0x5_7af5, 0x5_7afc, 0x5_7b07, 0x5_7b1c], &[0x5_4df0, 0x5_4e60, 0x0c_af90], talker_distance),
    port(0x5_7eb0, 1287, 0x48ba_391c, &[0x5_8295, 0x5_832e, 0x5_8370, 0x5_83ad], &[0x5_83c0, 0x33_2e34, 0x33_2e58, 0x5_8590], apply_ranking),
    port(0x5_8590, 339, 0xa746_150b, &[0x5_862e, 0x5_8639, 0x5_864e, 0x5_8699, 0x5_86ab, 0x5_86db], &[0x5_4df0, 0x5_4e60, 0x0c_af90, 0x5_86f0, 0x5_5250, 0x33_2e58], send_mix),
    port(0x5_86f0, 737, 0x5d58_27b3, &[0x5_86fb, 0x5_874d, 0x5_8855, 0x5_8870], &[0x5_4e60, 0x14_2700, 0x03_0bf0, 0x19_2d40], mix_levels),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    PORTS.iter().flat_map(|port| port.calls.iter().copied())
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

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let port = PORTS
            .iter()
            .find(|port| port.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown voice observer method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none() && !port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate voice observer method at {entry:#x}"
        );
        ensure!(
            fnv32(x.bytes_at(entry, port.len)?) == port.hash,
            "unexpected voice observer method at {entry:#x}"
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

// Integer effects.

const CF: u32 = 1;
const PF: u32 = 4;
const AF: u32 = 0x10;
const ZF: u32 = 0x40;
const SF: u32 = 0x80;
const OF: u32 = 0x800;
const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// `[esp + offset]`.
fn slot(c: &CpuAbi, offset: u32) -> u32 {
    at(c.esp, offset)
}

fn low(reg: &mut u32, byte: u8) {
    *reg = *reg & !0xff | u32::from(byte);
}

fn test(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v);
}

fn test8(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v as u8 as i8 as u32);
}

fn logic(c: &mut CpuAbi, v: u32) -> u32 {
    logic_flags(c, v);
    v
}

fn zero(c: &mut CpuAbi) -> u32 {
    logic(c, 0)
}

fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(c, a, b, 32);
    a.wrapping_sub(b)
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

/// `inc al`, which keeps CF.
fn inc8(c: &mut CpuAbi, a: u8) -> u8 {
    let result = a.wrapping_add(1);
    let mut flags = c.eflags & !(PF | AF | ZF | SF | OF);
    for (bit, set) in [
        (PF, result.count_ones() % 2 == 0),
        (AF, a & 0xf == 0xf),
        (ZF, result == 0),
        (SF, result & 0x80 != 0),
        (OF, a == 0x7f),
    ] {
        if set {
            flags |= bit;
        }
    }
    c.eflags = flags;
    c.eflags_defined |= PF | AF | ZF | SF | OF;
    result
}

/// `shl value, cl`: a zero count changes no flag, OF is defined only for one.
fn bit_shift(c: &mut CpuAbi, value: u32) -> u32 {
    let count = c.ecx & 31;
    if count == 0 {
        return value;
    }
    let (result, carry) = (value << count, (value >> (32 - count)) & 1);
    logic_flags(c, result);
    c.eflags = (c.eflags & !OF) | carry;
    c.eflags_defined |= CF;
    if count == 1 {
        c.eflags |= ((result >> 31) ^ carry) << 11;
        c.eflags_defined |= OF;
    } else {
        c.eflags_defined &= !OF;
    }
    result
}

/// `shl eax, 2` after the index is tripled.
fn shl2(c: &mut CpuAbi, value: u32) -> u32 {
    let saved = c.ecx;
    c.ecx = 2;
    let result = bit_shift(c, value);
    c.ecx = saved;
    result
}

/// `rep stosd`.
fn rep_stos(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    let step = if c.eflags & 0x400 != 0 { 4u32.wrapping_neg() } else { 4 };
    while c.ecx != 0 {
        m.set_u32(c.edi, c.eax)?;
        c.edi = at(c.edi, step);
        c.ecx -= 1;
    }
    Ok(())
}

/// `or dword [address], bits`: a faulting write leaves the flags alone.
fn or_memory(c: &mut CpuAbi, m: &mut Guest, address: u32, bits: u32) -> Fault {
    let value = m.u32(address)? | bits;
    m.set_u32(address, value)?;
    logic_flags(c, value);
    Ok(())
}

// SSE and x87.

fn lane(c: &CpuAbi, n: usize) -> u32 {
    u128::from_le_bytes(c.xmm[n]) as u32
}

/// `movss xmmN, [..]`: the upper lanes are cleared.
fn load_ss(c: &mut CpuAbi, n: usize, value: u32) {
    c.xmm[n] = u128::from(value).to_le_bytes();
}

fn reference(c: &mut CpuAbi, pc: u32, op: SseOp, args: &[u128]) -> Result<u128, Trap> {
    ir::interp::sse_op(&mut c.mxcsr, op, args).map_err(|_| Trap::Event {
        pc,
        code: ShimEvent::SIMD_EXCEPTION,
        arg: 0,
    })
}

/// The scalar instruction `op xmmN, source` at `pc`.
fn sse(c: &mut CpuAbi, pc: u32, op: SseOp, n: usize, source: u32) -> Fault {
    let destination = u128::from_le_bytes(c.xmm[n]);
    c.xmm[n] = reference(c, pc, op, &[destination, source.into()])?.to_le_bytes();
    Ok(())
}

fn comiss(c: &mut CpuAbi, pc: u32, n: usize, source: u32) -> Fault {
    let destination = u128::from_le_bytes(c.xmm[n]);
    let bits = reference(c, pc, Comiss, &[destination, source.into()])? as u32;
    c.eflags = c.eflags & !STATUS | (bits & STATUS);
    c.eflags_defined |= STATUS;
    Ok(())
}

/// `cvttss2si` of register `n`.
fn truncate(c: &mut CpuAbi, pc: u32, n: usize) -> Result<u32, Trap> {
    let value = lane(c, n);
    Ok(reference(c, pc, Cvttss2si, &[value.into()])? as u32)
}

/// `jbe` after a compare.
fn below_equal(c: &CpuAbi) -> bool {
    c.eflags & (CF | ZF) != 0
}

/// Guest memory for `recomp::x87`, keeping the fault of a failed access.
struct Operands<'a>(&'a mut Guest, Option<GuestFault>);

impl recomp::x87::Mem for Operands<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.0.read_bytes(addr, buf, 1).map_err(|fault| {
            self.1 = Some(fault);
            addr
        })
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), u32> {
        self.0.write_bytes(addr, data, 1).map_err(|fault| {
            self.1 = Some(fault);
            addr
        })
    }
}

/// The retail x87 instruction at `pc`, run on crates/recompiler/x87's state
/// machine, with the last-instruction record generated code keeps.
fn fpu(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Fault {
    let mut bytes = [0; 8];
    m.read_bytes(pc, &mut bytes, 1)?;
    let ins = Decoder::with_ip(32, &bytes, pc.into(), DecoderOptions::NONE).decode();
    let x = &c.x87;
    let mut unit = Cpu {
        gpr: [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi],
        eflags: c.eflags,
        flags_valid: c.eflags_defined,
        x87: X87 {
            st: x.st,
            control: x.control,
            status: x.status,
            tag: x.tag,
            opcode: x.opcode,
            instruction_pointer: x.instruction_pointer,
            data_pointer: x.data_pointer,
            instruction_selector: x.instruction_selector,
            data_selector: x.data_selector,
        },
        ..Cpu::default()
    };
    let mut operands = Operands(m, None);
    if recomp::x87::exec(&mut unit, &mut operands, &ins).is_err() {
        if let Some(fault) = operands.1 {
            return Err(Trap::Memory(fault));
        }
        // A helper that refuses leaves the state as it was: an exception was
        // already pending, or it is one generated code stops on.
        let (code, arg) = if c.x87.status & 0x80 != 0 {
            (ShimEvent::FP_ERROR, c.x87.status.into())
        } else {
            (ShimEvent::UNMODELLED, 0)
        };
        return Err(Trap::Event { pc, code, arg });
    }
    c.eflags = unit.eflags;
    c.eflags_defined = unit.flags_valid;
    c.x87.st = unit.x87.st;
    c.x87.status = unit.x87.status;
    c.x87.tag = unit.x87.tag;
    c.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
    c.x87.instruction_pointer = pc;
    c.x87.instruction_selector = GUEST_CS;
    if (0..ins.op_count()).any(|i| ins.op_kind(i) == OpKind::Memory) {
        let base = match ins.memory_base() {
            Register::ECX => c.ecx,
            Register::ESP => c.esp,
            _ => 0,
        };
        c.x87.data_pointer = at(base, ins.memory_displacement32());
        c.x87.data_selector = GUEST_DS;
    }
    Ok(())
}

fn fpu_each(c: &mut CpuAbi, m: &mut Guest, instructions: &[u32]) -> Fault {
    instructions.iter().try_for_each(|&pc| fpu(c, m, pc))
}

// Which talkers each talker is close to.

/// Load `al` from a flag byte and test it.
fn flag(c: &mut CpuAbi, m: &Guest, address: u32) -> Result<bool, GuestFault> {
    let byte = m.u8(address)?;
    low(&mut c.eax, byte);
    test8(c, byte.into());
    Ok(byte != 0)
}

fn nearby_talkers(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_7080 => {
            c.esp = sub(c, c.esp, 0x28);
            low(&mut c.eax, m.u8(ENABLED)?);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = zero(c);
            test8(c, c.eax);
            let enabled = c.eax as u8 != 0;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            m.set_u32(slot(c, 0x10), c.ebp)?;
            if enabled && flag(c, m, STARTED)? {
                return Ok(m.call(c, 0x5_3de0, 0x5_70a4)?);
            }
            Ok(m.call(c, 0x5_4d20, 0x5_70b7)?)
        }
        0x5_70a4 => {
            cmp(c, c.eax, c.ebp);
            if c.eax != c.ebp {
                c.eax = m.u32(at(c.eax, 0x10d0))?;
                m.set_u32(slot(c, 0x10), c.eax)?;
            }
            Ok(m.call(c, 0x5_4d20, 0x5_70b7)?)
        }
        0x5_70b7 => {
            c.edx = m.u32(slot(c, 0x3c))?;
            c.edx = add(c, c.edx, 4);
            m.set_u32(slot(c, 0x14), c.eax)?;
            c.ecx = 0x10;
            c.eax = zero(c);
            c.edi = c.edx;
            rep_stos(c, m)?;
            m.set_u32(slot(c, 0x3c), c.edx)?;
            listener(c, m)
        }
        0x5_70eb => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return next_listener(c, m);
            }
            c.ecx = c.ebp;
            Ok(m.call(c, 0x5_4df0, 0x5_70fa)?)
        }
        0x5_70fa => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return next_listener(c, m);
            }
            c.esi = c.ebp;
            Ok(m.call(c, 0x5_4e60, 0x5_7109)?)
        }
        0x5_7109 => {
            if !unit_of(c, m)? {
                return next_listener(c, m);
            }
            c.esi = slot(c, 0x2c);
            Ok(m.call(c, 0x0c_af90, 0x5_713b)?)
        }
        0x5_713b => {
            c.ebx = zero(c);
            talker(c, m)
        }
        0x5_7168 => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return next_talker(c, m);
            }
            c.ecx = c.ebx;
            Ok(m.call(c, 0x5_4df0, 0x5_7177)?)
        }
        0x5_7177 => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return next_talker(c, m);
            }
            c.esi = c.ebx;
            Ok(m.call(c, 0x5_4e60, 0x5_7186)?)
        }
        0x5_7186 => {
            if !unit_of(c, m)? {
                return next_talker(c, m);
            }
            c.esi = slot(c, 0x20);
            Ok(m.call(c, 0x0c_af90, 0x5_71b8)?)
        }
        _ => {
            compare_range(c, m)?;
            next_talker(c, m)
        }
    }
}

/// The player record's unit, `+0x2c` or else `+0x30`, in `eax`.
fn unit_of(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    test(c, c.eax);
    if c.eax == 0 {
        return Ok(false);
    }
    c.ecx = m.u32(at(c.eax, 0x2c))?;
    cmp(c, c.ecx, u32::MAX);
    if c.ecx != u32::MAX {
        c.eax = c.ecx;
    } else {
        c.eax = m.u32(at(c.eax, 0x30))?;
        cmp(c, c.eax, u32::MAX);
        if c.eax == u32::MAX {
            return Ok(false);
        }
    }
    cmp(c, c.eax, u32::MAX);
    Ok(c.eax != u32::MAX)
}

fn listener(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = m.u32(slot(c, 0x14))?;
    c.edx = 1;
    c.ecx = c.ebp;
    c.edx = bit_shift(c, c.edx);
    test(c, c.eax & c.edx);
    if c.eax & c.edx == 0 {
        return next_listener(c, m);
    }
    Ok(m.call(c, 0x5_4df0, 0x5_70eb)?)
}

fn talker(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = c.ebx;
    c.edi = 1;
    c.edi = bit_shift(c, c.edi);
    c.ecx = m.u32(slot(c, 0x10))?;
    test(c, c.ecx & c.edi);
    if c.ecx & c.edi == 0 {
        return next_talker(c, m);
    }
    c.edx = m.u32(slot(c, 0x14))?;
    test(c, c.edx & c.edi);
    if c.edx & c.edi != 0 {
        return next_talker(c, m);
    }
    c.ecx = c.ebx;
    Ok(m.call(c, 0x5_4df0, 0x5_7168)?)
}

/// Mark the talker when its distance is within the range and a margin.
fn compare_range(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    load_ss(c, 2, m.u32(slot(c, 0x28))?);
    sse(c, 0x5_71be, SubSs, 2, m.u32(slot(c, 0x34))?)?;
    load_ss(c, 0, m.u32(slot(c, 0x20))?);
    sse(c, 0x5_71ca, SubSs, 0, m.u32(slot(c, 0x2c))?)?;
    load_ss(c, 1, m.u32(slot(c, 0x24))?);
    sse(c, 0x5_71d6, SubSs, 1, m.u32(slot(c, 0x30))?)?;
    c.eax = m.u32(TUNING)?;
    test(c, c.eax);
    c.xmm[3] = c.xmm[2];
    sse(c, 0x5_71e6, MulSs, 3, lane(c, 2))?;
    c.xmm[2] = c.xmm[0];
    sse(c, 0x5_71ed, MulSs, 2, lane(c, 0))?;
    c.xmm[0] = c.xmm[1];
    sse(c, 0x5_71f4, MulSs, 0, lane(c, 1))?;
    sse(c, 0x5_71f8, AddSs, 3, lane(c, 2))?;
    sse(c, 0x5_71fc, AddSs, 3, lane(c, 0))?;
    load_ss(c, 0, m.u32(RANGE)?);
    m.set_u32(slot(c, 0x1c), lane(c, 3))?;
    m.set_u32(slot(c, 0x18), lane(c, 0))?;
    if c.eax != 0 {
        load_ss(c, 0, m.u32(at(c.eax, 0x290))?);
        m.set_u32(slot(c, 0x18), lane(c, 0))?;
    }
    fpu_each(c, m, &[0x5_7224, 0x5_7228, 0x5_722a, 0x5_722e, 0x5_7234, 0x5_7236])?;
    if c.eflags & CF == 0 {
        c.eax = m.u32(slot(c, 0x3c))?;
        or_memory(c, m, c.eax, c.edi)?;
    }
    Ok(())
}

fn next_talker(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ebx = inc(c, c.ebx);
    cmp(c, c.ebx, 0x10);
    if (c.ebx as i32) < 0x10 {
        return talker(c, m);
    }
    next_listener(c, m)
}

fn next_listener(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = m.u32(slot(c, 0x3c))?;
    c.ebp = inc(c, c.ebp);
    c.ecx = add(c, c.ecx, 4);
    cmp(c, c.ebp, 0x10);
    m.set_u32(slot(c, 0x3c), c.ecx)?;
    if (c.ebp as i32) < 0x10 {
        return listener(c, m);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x28);
    Ok(m.ret(c, 4)?)
}

// Warning sounds and the effect each slot plays.

/// Play slot `ebx`'s warning, with the sound tag on the stack.
fn play_warning(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_7530 => {
            c.esp = sub(c, c.esp, 0x10);
            push(c, m, c.ebp)?;
            c.ebp = m.u32(slot(c, 0x18))?;
            c.eax = c.ebx;
            Ok(m.call(c, 0x5_4c20, 0x5_753f)?)
        }
        0x5_753f => {
            cmp(c, c.eax, u32::MAX);
            if c.eax == u32::MAX {
                return finish_warning(c, m);
            }
            low(&mut c.ecx, m.u8(ENABLED)?);
            low(&mut c.edx, m.u8(STARTED)?);
            push(c, m, c.esi)?;
            c.esi = zero(c);
            test8(c, c.ecx);
            if c.ecx as u8 != 0 {
                test8(c, c.edx);
                if c.edx as u8 != 0 {
                    c.esi = m.u32(at(CHANNELS, c.eax.wrapping_mul(4)))?;
                }
            }
            push(c, m, c.edi)?;
            c.edi = zero(c);
            test8(c, c.ecx);
            if c.ecx as u8 != 0 {
                test8(c, c.edx);
                if c.edx as u8 != 0 {
                    c.edi = m.u16(PRESENT)?.into();
                }
            }
            cmp(c, c.esi, 3);
            if c.esi == 3 {
                return abandon_warning(c, m);
            }
            Ok(m.call(c, 0x19_06da, 0x5_7586)?)
        }
        0x5_7586 => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return abandon_warning(c, m);
            }
            cmp(c, c.esi, 1);
            if c.esi != 1 {
                c.eax = 1;
                c.ecx = c.ebx;
                c.eax = bit_shift(c, c.eax);
                test(c, c.edi & c.eax);
                if c.edi & c.eax != 0 {
                    c.eax = c.ebx;
                    return Ok(m.call(c, 0x5_4c20, 0x5_75a3)?);
                }
            }
            fallback_warning(c, m)
        }
        0x5_75a3 => {
            cmp(c, c.eax, u32::MAX);
            if c.eax == u32::MAX {
                return abandon_warning(c, m);
            }
            let target = m.u32(at(WARNINGS, c.eax.wrapping_mul(4)))?;
            c.eax = match target {
                0x5_75af => 0x1400_0140,
                0x5_75b6 => 0x1400_0141,
                0x5_75bd => 0x1400_0142,
                0x5_75c4 => 0x1400_0143,
                _ => return Ok(TransferAbi::jump(target)),
            };
            load_ss(c, 0, m.u32(ONE)?);
            c.esi = slot(c, 0xc);
            m.set_u32(slot(c, 0x10), c.ebp)?;
            m.set_u32(slot(c, 0x14), lane(c, 0))?;
            m.set_u32(slot(c, 0x18), 0)?;
            m.set_u32(slot(c, 0xc), c.eax)?;
            Ok(m.call(c, 0x18_9760, 0x5_75f0)?)
        }
        0x5_75f0 => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            finish_warning(c, m)
        }
        _ => abandon_warning(c, m),
    }
}

fn fallback_warning(c: &mut CpuAbi, m: &mut Guest) -> Out {
    load_ss(c, 0, m.u32(ONE)?);
    push(c, m, c.ebp)?;
    Ok(m.call(c, 0x18_96c0, 0x5_7607)?)
}

fn abandon_warning(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    finish_warning(c, m)
}

fn finish_warning(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0x10);
    Ok(m.ret(c, 4)?)
}

/// `[edi + ebx*4 + offset]`: slot `ebx`'s timer.
fn timer(c: &CpuAbi, offset: u32) -> u32 {
    c.edi.wrapping_add(c.ebx.wrapping_mul(4)).wrapping_add(offset)
}

/// Start, repeat or end one slot's effect.
fn update_effect(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_7620 => {
            push(c, m, c.ecx)?;
            push(c, m, c.ebx)?;
            c.ebx = c.eax;
            c.eax = m.u16(slot(c, 0xc))? as i16 as u32;
            c.ecx = m.u32(at(EFFECTS, c.eax.wrapping_mul(4)))?;
            test(c, c.ecx);
            if c.ecx == 0 {
                return finish_effect(c, m);
            }
            low(&mut c.ecx, m.u8(OVERRIDDEN)?);
            test8(c, c.ecx);
            if c.ecx as u8 != 0 {
                m.set_u32(slot(c, 0xc), OVERRIDE_EFFECT)?;
            } else {
                c.eax = c.eax.wrapping_add(c.eax.wrapping_mul(8));
                c.eax = c.eax.wrapping_mul(8).wrapping_add(EFFECT_DEFINITIONS);
                test(c, c.eax);
                m.set_u32(slot(c, 0xc), c.eax)?;
                if c.eax == 0 {
                    return finish_effect(c, m);
                }
            }
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.eax = c.ebx;
            Ok(m.call(c, 0x5_89e0, 0x5_766b)?)
        }
        0x5_766b => time_effect(c, m),
        0x5_76c6 => {
            m.set_u32(timer(c, 0x194), c.ebp)?;
            stamp_effect(c, m)
        }
        0x5_7704 => {
            test8(c, c.eax);
            if c.eax as u8 != 0 {
                return stamp_effect(c, m);
            }
            c.eax = m.u32(timer(c, 0x1d4))?;
            c.edx = m.u32(CLOCK)?;
            c.ebp = sub(c, c.ebp, c.eax);
            sse(c, 0x5_7717, Cvtsi2ss, 0, c.ebp)?;
            sse(c, 0x5_771b, MulSs, 0, m.u32(at(c.edx, 4))?)?;
            comiss(c, 0x5_7720, 0, m.u32(0x4c_f734)?)?;
            if c.eflags & CF != 0 {
                return leave_effect(c, m);
            }
            push(c, m, c.edi)?;
            c.ecx = 1;
            Ok(m.call(c, 0x5_74e0, 0x5_7734)?)
        }
        0x5_7734 => {
            c.esi = pop(c, m)?;
            c.eax = zero(c);
            c.ebp = pop(c, m)?;
            m.set_u32(timer(c, 0x194), c.eax)?;
            m.set_u32(timer(c, 0x1d4), c.eax)?;
            finish_effect(c, m)
        }
        _ => {
            m.set_u32(timer(c, 0x1d4), 0)?;
            end_effect(c, m)
        }
    }
}

fn time_effect(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = m.u32(timer(c, 0x194))?;
    c.ecx = m.u32(slot(c, 0x14))?;
    c.edx = m.u32(CLOCK)?;
    c.ebp = m.u32(at(c.edx, 8))?;
    // neg al; sbb al, al; inc al: whether the player was silent.
    let al = c.eax as u8;
    sub_flags(c, 0, al.into(), 8);
    let carry = u32::from(al != 0);
    sub_flags(c, 0, carry, 8);
    let al = inc8(c, 0u8.wrapping_sub(carry as u8));
    low(&mut c.eax, al);
    test(c, c.esi);
    m.set_u8(slot(c, 0xf), u8::from(c.esi != 0))?;
    let first = m.u8(at(c.ecx, 0x15))?;
    sub_flags(c, first.into(), 0, 8);
    let repeats = first != 0 || {
        let second = m.u8(at(c.ecx, 0x18))?;
        sub_flags(c, second.into(), 0, 8);
        m.set_u8(slot(c, 0x14), 0)?;
        second != 0
    };
    if repeats {
        m.set_u8(slot(c, 0x14), 1)?;
    }
    let byte_value = m.u8(slot(c, 0xf))?;
    low(&mut c.ecx, byte_value);
    test8(c, c.ecx);
    if c.ecx as u8 == 0 {
        let byte_value = m.u8(slot(c, 0x14))?;
        low(&mut c.ecx, byte_value);
        test8(c, c.ecx);
        if c.ecx as u8 == 0 {
            return leave_effect(c, m);
        }
        test8(c, c.eax);
        if c.eax as u8 != 0 {
            return leave_effect(c, m);
        }
        push(c, m, c.edi)?;
        c.ecx = zero(c);
        return Ok(m.call(c, 0x5_74e0, 0x5_76c6)?);
    }
    c.ecx = c.ebp;
    c.ecx = sub(c, c.ecx, c.esi);
    sse(c, 0x5_76df, Cvtsi2ss, 0, c.ecx)?;
    sse(c, 0x5_76e3, MulSs, 0, m.u32(at(c.edx, 4))?)?;
    comiss(c, 0x5_76e8, 0, m.u32(0x4c_f738)?)?;
    let expired = c.eflags & CF == 0 || {
        test8(c, c.eax);
        c.eax as u8 != 0
    };
    if expired {
        c.eax = m.u32(timer(c, 0x1d4))?;
        test(c, c.eax);
        if c.eax != 0 {
            push(c, m, c.edi)?;
            c.ecx = 1;
            return Ok(m.call(c, 0x5_74e0, 0x5_7761)?);
        }
        return end_effect(c, m);
    }
    let byte_value = m.u8(slot(c, 0x14))?;
    low(&mut c.eax, byte_value);
    test8(c, c.eax);
    if c.eax as u8 != 0 {
        return stamp_effect(c, m);
    }
    c.esi = c.ebx;
    Ok(m.call(c, 0x5_3750, 0x5_7704)?)
}

/// `pop esi; mov [timer], ebp` and return.
fn stamp_effect(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = pop(c, m)?;
    m.set_u32(timer(c, 0x1d4), c.ebp)?;
    c.ebp = pop(c, m)?;
    finish_effect(c, m)
}

fn end_effect(c: &mut CpuAbi, m: &mut Guest) -> Out {
    let byte_value = m.u8(slot(c, 0x14))?;
    low(&mut c.eax, byte_value);
    test8(c, c.eax);
    if c.eax as u8 == 0 {
        m.set_u32(timer(c, 0x194), 0)?;
    }
    leave_effect(c, m)
}

fn leave_effect(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    finish_effect(c, m)
}

fn finish_effect(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    Ok(m.ret(c, 4)?)
}

/// Whether slot `ecx`'s effect has run past its time.
fn effect_expired(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    push(c, m, c.ecx)?;
    c.eax = m.u32(c.eax.wrapping_add(c.ecx.wrapping_mul(4)).wrapping_add(0x194))?;
    test(c, c.eax);
    let mut expired = false;
    if c.eax != 0 {
        c.ecx = m.u32(CLOCK)?;
        c.edx = m.u32(at(c.ecx, 8))?;
        c.edx = sub(c, c.edx, c.eax);
        test(c, c.edx);
        let negative = (c.edx as i32) < 0;
        m.set_u32(c.esp, c.edx)?;
        fpu(c, m, 0x5_77ac)?;
        if negative {
            fpu(c, m, 0x5_77b1)?;
        }
        fpu_each(c, m, &[0x5_77b7, 0x5_77ba, 0x5_77c0, 0x5_77c2])?;
        expired = !below_equal(c);
    }
    if expired {
        low(&mut c.eax, 1);
    } else {
        logic_flags(c, 0);
        low(&mut c.eax, 0);
    }
    c.ecx = pop(c, m)?;
    Ok(m.ret(c, 0)?)
}

// How far apart two talkers are.

/// The distance between slots `esi` and `edi` in xmm0, or the far default.
fn talker_distance(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_7a80 => {
            c.esp = sub(c, c.esp, 0x1c);
            c.xmm[0] = [0; 16];
            c.ecx = zero(c);
            push(c, m, c.esi)?;
            c.esi = c.eax;
            m.set_u32(slot(c, 0xc), c.ecx)?;
            c.eax = zero(c);
            m.set_u32(slot(c, 0x18), c.eax)?;
            m.set_u32(slot(c, 0x10), c.ecx)?;
            m.set_u32(slot(c, 0x14), lane(c, 0))?;
            m.set_u32(slot(c, 8), lane(c, 0))?;
            load_ss(c, 0, m.u32(UNKNOWN)?);
            c.ecx = c.esi;
            m.set_u32(slot(c, 0x1c), c.eax)?;
            m.set_u32(slot(c, 4), lane(c, 0))?;
            Ok(m.call(c, 0x5_4df0, 0x5_7abe)?)
        }
        0x5_7abe => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return finish_distance(c, m);
            }
            Ok(m.call(c, 0x5_4e60, 0x5_7acb)?)
        }
        0x5_7acb => {
            if !unit_of(c, m)? {
                return finish_distance(c, m);
            }
            c.esi = slot(c, 0x14);
            Ok(m.call(c, 0x0c_af90, 0x5_7af5)?)
        }
        0x5_7af5 => {
            c.ecx = c.edi;
            Ok(m.call(c, 0x5_4df0, 0x5_7afc)?)
        }
        0x5_7afc => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return distance_answer(c, m);
            }
            c.esi = c.edi;
            Ok(m.call(c, 0x5_4e60, 0x5_7b07)?)
        }
        0x5_7b07 => {
            test(c, c.eax);
            if c.eax == 0 {
                return distance_answer(c, m);
            }
            c.eax = m.u32(at(c.eax, 0x2c))?;
            cmp(c, c.eax, u32::MAX);
            if c.eax == u32::MAX {
                return distance_answer(c, m);
            }
            c.esi = slot(c, 8);
            Ok(m.call(c, 0x0c_af90, 0x5_7b1c)?)
        }
        _ => {
            fpu_each(
                c,
                m,
                &[
                    0x5_7b1c, 0x5_7b20, 0x5_7b24, 0x5_7b28, 0x5_7b2c, 0x5_7b30, 0x5_7b34, 0x5_7b36, 0x5_7b38, 0x5_7b3a,
                    0x5_7b3c, 0x5_7b3e, 0x5_7b40, 0x5_7b42, 0x5_7b44, 0x5_7b46, 0x5_7b48, 0x5_7b4a, 0x5_7b4c,
                ],
            )?;
            distance_answer(c, m)
        }
    }
}

fn distance_answer(c: &mut CpuAbi, m: &mut Guest) -> Out {
    load_ss(c, 0, m.u32(slot(c, 4))?);
    finish_distance(c, m)
}

fn finish_distance(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 0x1c);
    Ok(m.ret(c, 0)?)
}

// Apply the ranking to one listener.

/// Which of the four unrolled records, or the tail's one.
#[derive(Clone, Copy)]
enum Best {
    Unrolled(u32),
    Tail,
}

/// Keep the nearest radio talker: compare `[eax + distance]` with the best.
fn nearest(c: &mut CpuAbi, m: &mut Guest, record: u32, best: Best) -> Fault {
    let byte_value = m.u8(slot(c, 0x13))?;
    low(&mut c.edx, byte_value);
    test8(c, c.edx);
    if c.edx as u8 != 0 {
        return reload_records(c, m, record);
    }
    cmp(c, c.ecx, 3);
    if c.ecx != 3 {
        return reload_records(c, m, record);
    }
    let held = m.u32(slot(c, 0x14))?;
    cmp(c, held, u32::MAX);
    // The fourth record and the tail reload the records pointer first.
    let records = matches!(best, Best::Unrolled(3));
    if records {
        c.edi = m.u32(slot(c, 0x6c))?;
    }
    if held != u32::MAX {
        c.ecx = m.u32(slot(c, 0x20))?;
        let base = match best {
            Best::Unrolled(3) | Best::Tail => c.edi,
            Best::Unrolled(_) => {
                c.edx = m.u32(slot(c, 0x6c))?;
                c.edx
            }
        };
        load_ss(c, 0, m.u32(at(c.ecx, base).wrapping_add(8))?);
        let (other, pc) = match best {
            Best::Unrolled(0) => (at(c.eax, 0u32.wrapping_sub(8)), 0x5_7faa),
            Best::Unrolled(1) => (at(c.eax, 4), 0x5_8032),
            Best::Unrolled(2) => (at(c.eax, 0x10), 0x5_80bd),
            Best::Unrolled(_) => (at(c.eax, 0x1c), 0x5_81ce),
            Best::Tail => (at(c.eax, c.edi).wrapping_add(8), 0x5_8257),
        };
        comiss(c, pc, 0, m.u32(other)?)?;
        if below_equal(c) {
            return Ok(());
        }
    }
    match best {
        Best::Unrolled(0) => {
            c.edx = m.u32(slot(c, 0x24))?;
            c.ecx = m.u32(slot(c, 0x1c))?;
            c.edx = add(c, c.edx, c.eax);
            m.set_u32(slot(c, 0x14), c.ecx)?;
            m.set_u32(slot(c, 0x20), c.edx)?;
        }
        Best::Unrolled(3) => {
            c.edx = m.u32(slot(c, 0x1c))?;
            c.ecx = m.u32(slot(c, 0x30))?;
            c.edx = add(c, c.edx, 3);
            c.ecx = add(c, c.ecx, c.eax);
            m.set_u32(slot(c, 0x14), c.edx)?;
            m.set_u32(slot(c, 0x20), c.ecx)?;
        }
        Best::Unrolled(n) => {
            c.ecx = m.u32(slot(c, 0x1c))?;
            c.edx = m.u32(slot(c, 0x24 + 4 * n))?;
            c.ecx = if n == 1 { inc(c, c.ecx) } else { add(c, c.ecx, 2) };
            c.edx = add(c, c.edx, c.eax);
            m.set_u32(slot(c, 0x14), c.ecx)?;
            m.set_u32(slot(c, 0x20), c.edx)?;
        }
        Best::Tail => {
            c.edx = m.u32(slot(c, 0x1c))?;
            m.set_u32(slot(c, 0x14), c.edx)?;
            m.set_u32(slot(c, 0x20), c.eax)?;
        }
    }
    Ok(())
}

/// The fourth record rejoins before it has reloaded the records pointer.
fn reload_records(c: &mut CpuAbi, m: &mut Guest, record: u32) -> Fault {
    if record == 3 {
        c.edi = m.u32(slot(c, 0x6c))?;
    }
    Ok(())
}

/// `mov reg, [talker]; mov edx, ebp; not edx; and reg, edx; mov [talker], reg`.
fn deafen(c: &mut CpuAbi, m: &mut Guest, edi: bool) -> Fault {
    let talker = c.esi.wrapping_add(c.ecx.wrapping_mul(4)).wrapping_add(0xc8);
    let held = m.u32(talker)?;
    c.edx = !c.ebp;
    let value = logic(c, held & c.edx);
    if edi {
        c.edi = value;
    } else {
        c.ebx = value;
    }
    Ok(m.set_u32(talker, value)?)
}

/// The radio bit of one talker in the unrolled loop, given its level in `edx`
/// and its record's level and distance.
fn radio(c: &mut CpuAbi, m: &mut Guest, record: u32) -> Fault {
    cmp(c, c.edx, 2);
    if record == 3 {
        m.set_u32(slot(c, 0x18), c.edi)?;
    }
    let mut on = c.edx == 2;
    if !on {
        cmp(c, c.edx, 3);
        on = c.edx == 3;
    }
    if !on {
        deafen(c, m, record == 3)?;
        return reload_records(c, m, record);
    }
    let talker = c.esi.wrapping_add(c.ecx.wrapping_mul(4)).wrapping_add(0xc8);
    or_memory(c, m, talker, c.ebp)?;
    let level = [0u32.wrapping_sub(0xc), 0, 0xc, 0x18][record as usize];
    c.ecx = m.u32(at(c.eax, level))?;
    cmp(c, c.ecx, 2);
    if c.ecx == 2 {
        m.set_u8(slot(c, 0x13), 1)?;
        return reload_records(c, m, record);
    }
    nearest(c, m, record, Best::Unrolled(record))
}

/// Four records at once.
fn unrolled(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.ecx = c.ebx;
    c.ebp = 1;
    c.ebp = bit_shift(c, c.ebp);
    for (from, to) in [(0xffff_fffc, 0x28), (8, 0x2c), (0x14, 0x30)] {
        c.ecx = from;
        c.ecx = sub(c, c.ecx, c.edi);
        m.set_u32(slot(c, to), c.ecx)?;
    }
    c.ecx = 0xffff_fff0;
    c.ecx = sub(c, c.ecx, c.edi);
    m.set_u32(slot(c, 0x20), 0xffff_fff4)?;
    c.eax = at(c.edi, 0x10);
    m.set_u32(slot(c, 0x24), c.ecx)?;
    loop {
        c.edx = m.u32(at(c.eax, 0u32.wrapping_sub(0xc)))?;
        cmp(c, c.edx, 1);
        c.ecx = m.u32(at(c.eax, 0u32.wrapping_sub(0x10)))?;
        if c.edx == 1 {
            c.edi = m.u32(slot(c, 0x18))?;
            c.ebx = c.edx;
            c.ebx = bit_shift(c, c.ebx);
            c.edi = logic(c, c.edi | c.ebx);
        } else {
            c.ebx = m.u32(slot(c, 0x18))?;
            c.edi = 1;
            c.edi = bit_shift(c, c.edi);
            c.edi = !c.edi;
            c.ebx = logic(c, c.ebx & c.edi);
            m.set_u32(slot(c, 0x18), c.ebx)?;
            c.edi = c.ebx;
        }
        radio(c, m, 0)?;
        for (record, slot_at, level_at) in [(1, 0u32.wrapping_sub(4), 0), (2, 8, 0xc), (3, 0x14, 0x18)] {
            c.ecx = m.u32(at(c.eax, slot_at))?;
            c.edx = m.u32(at(c.eax, level_at))?;
            c.ebx = 1;
            c.ebx = bit_shift(c, c.ebx);
            cmp(c, c.edx, 1);
            if c.edx == 1 {
                c.edi = logic(c, c.edi | c.ebx);
            } else {
                c.ebx = !c.ebx;
                c.edi = logic(c, c.edi & c.ebx);
            }
            radio(c, m, record)?;
        }
        c.ebx = m.u32(slot(c, 0x1c))?;
        c.ecx = m.u32(slot(c, 0x70))?;
        c.ebx = add(c, c.ebx, 4);
        c.edx = c.ecx.wrapping_sub(3);
        c.eax = add(c, c.eax, 0x30);
        cmp(c, c.ebx, c.edx);
        m.set_u32(slot(c, 0x1c), c.ebx)?;
        if (c.ebx as i32) >= (c.edx as i32) {
            break;
        }
    }
    c.ebx = m.u32(slot(c, 0x68))?;
    c.eax = m.u32(slot(c, 0x14))?;
    c.edx = m.u32(slot(c, 0x1c))?;
    c.ebp = zero(c);
    Ok(())
}

/// The records left over, one at a time.
fn tail(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.eax = c.eax.wrapping_add(c.eax.wrapping_mul(2));
    c.eax = shl2(c, c.eax);
    m.set_u32(slot(c, 0x20), c.eax)?;
    c.ebp = 1;
    c.ecx = c.ebx;
    c.eax = c.edx.wrapping_add(c.edx.wrapping_mul(2));
    c.ebp = bit_shift(c, c.ebp);
    c.eax = shl2(c, c.eax);
    loop {
        c.edx = m.u32(at(c.eax, c.edi).wrapping_add(4))?;
        c.ecx = m.u32(at(c.eax, c.edi))?;
        c.ebx = m.u32(slot(c, 0x18))?;
        c.edi = 1;
        c.edi = bit_shift(c, c.edi);
        cmp(c, c.edx, 1);
        if c.edx == 1 {
            c.ebx = logic(c, c.ebx | c.edi);
        } else {
            c.edi = !c.edi;
            c.ebx = logic(c, c.ebx & c.edi);
        }
        cmp(c, c.edx, 2);
        m.set_u32(slot(c, 0x18), c.ebx)?;
        let mut on = c.edx == 2;
        if !on {
            cmp(c, c.edx, 3);
            on = c.edx == 3;
        }
        if !on {
            deafen(c, m, true)?;
            c.edi = m.u32(slot(c, 0x6c))?;
        } else {
            let talker = c.esi.wrapping_add(c.ecx.wrapping_mul(4)).wrapping_add(0xc8);
            or_memory(c, m, talker, c.ebp)?;
            c.edi = m.u32(slot(c, 0x6c))?;
            c.ecx = m.u32(at(c.eax, c.edi).wrapping_add(4))?;
            cmp(c, c.ecx, 2);
            if c.ecx == 2 {
                m.set_u8(slot(c, 0x13), 1)?;
            } else {
                nearest(c, m, 4, Best::Tail)?;
            }
        }
        c.ecx = m.u32(slot(c, 0x1c))?;
        c.edx = m.u32(slot(c, 0x70))?;
        c.ecx = inc(c, c.ecx);
        c.eax = add(c, c.eax, 0xc);
        cmp(c, c.ecx, c.edx);
        m.set_u32(slot(c, 0x1c), c.ecx)?;
        if (c.ecx as i32) >= (c.edx as i32) {
            break;
        }
    }
    c.ebx = m.u32(slot(c, 0x68))?;
    c.ebp = zero(c);
    Ok(())
}

/// Mark who this listener hears, then tell the voice device.
fn apply_ranking(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_7eb0 => {
            c.esp = sub(c, c.esp, 0x54);
            c.ecx = m.u32(slot(c, 0x60))?;
            push(c, m, c.ebx)?;
            c.ebx = m.u32(slot(c, 0x5c))?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = c.eax;
            c.eax = logic(c, u32::MAX);
            c.ebp = zero(c);
            c.edx = zero(c);
            cmp(c, c.ecx, 4);
            push(c, m, c.edi)?;
            c.edi = m.u32(slot(c, 0x6c))?;
            m.set_u8(slot(c, 0x13), 0)?;
            m.set_u32(slot(c, 0x14), c.eax)?;
            m.set_u32(slot(c, 0x18), c.ebp)?;
            m.set_u32(slot(c, 0x1c), c.edx)?;
            if (c.ecx as i32) >= 4 {
                unrolled(c, m)?;
            }
            cmp(c, c.edx, c.ecx);
            if (c.edx as i32) < (c.ecx as i32) {
                tail(c, m)?;
            }
            c.eax = m.u32(slot(c, 0x18))?;
            push(c, m, c.ebx)?;
            push(c, m, c.eax)?;
            c.edx = c.esi;
            Ok(m.call(c, 0x5_83c0, 0x5_8295)?)
        }
        0x5_8295 => {
            let byte_value = m.u8(slot(c, 0x13))?;
            low(&mut c.eax, byte_value);
            test8(c, c.eax);
            if c.eax as u8 != 0 {
                return send_radio(c, m);
            }
            send_nearest(c, m)
        }
        0x5_832e => {
            if !flag(c, m, STARTED)? {
                return finish_ranking(c, m);
            }
            push(c, m, c.ebp)?;
            c.eax = zero(c);
            push(c, m, 4)?;
            c.esp = sub(c, c.esp, 0xc);
            c.ecx = c.esp;
            m.set_u32(c.ecx, c.esi)?;
            m.set_u32(at(c.ecx, 4), c.edi)?;
            m.set_u32(slot(c, 0x4c), c.eax)?;
            m.set_u32(slot(c, 0x50), c.eax)?;
            m.set_u32(at(c.ecx, 8), c.eax)?;
            send_flags(c, m)
        }
        0x5_8370 => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
            c.esp = add(c, c.esp, 0x54);
            Ok(m.ret(c, 0xc)?)
        }
        _ => finish_ranking(c, m),
    }
}

/// A radio talker was found: give the listener both radio bins.
fn send_radio(c: &mut CpuAbi, m: &mut Guest) -> Out {
    low(&mut c.eax, m.u8(STARTED)?);
    c.ecx = zero(c);
    test8(c, c.eax);
    let started = c.eax as u8 != 0;
    for offset in [0x48, 0x4c, 0x50, 0x54, 0x58, 0x5c] {
        m.set_u32(slot(c, offset), c.ecx)?;
    }
    c.edx = slot(c, 0x44);
    m.set_u32(slot(c, 0x34), c.ebp)?;
    m.set_u32(slot(c, 0x60), c.ecx)?;
    m.set_u32(slot(c, 0x30), 3)?;
    m.set_u32(slot(c, 0x34), c.edx)?;
    for (offset, value) in [
        (0x44, c.ebp),
        (0x4c, 1),
        (0x54, 2),
        (0x48, c.ebp),
        (0x50, c.ebp),
        (0x58, c.ebp),
    ] {
        m.set_u32(slot(c, offset), value)?;
    }
    if !started {
        return finish_ranking(c, m);
    }
    c.eax = c.ebx;
    c.ebx = slot(c, 0x30);
    push(c, m, c.ebx)?;
    c.edx = ((c.eax as i32) >> 31) as u32;
    push(c, m, 4)?;
    c.esp = sub(c, c.esp, 0xc);
    c.ebx = c.esp;
    m.set_u32(c.ebx, c.eax)?;
    c.esi = c.eax;
    c.eax = m.u32(HANDLE)?;
    m.set_u32(at(c.ebx, 4), c.edx)?;
    push(c, m, c.eax)?;
    m.set_u32(slot(c, 0x50), c.ecx)?;
    m.set_u32(slot(c, 0x54), c.ecx)?;
    c.edi = c.edx;
    m.set_u32(at(c.ebx, 8), c.ecx)?;
    Ok(m.call(c, 0x33_2e34, 0x5_832e)?)
}

/// No radio: mix in the nearest talker, or clear the listener's stream.
fn send_nearest(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = m.u32(slot(c, 0x14))?;
    cmp(c, c.eax, u32::MAX);
    if c.eax != u32::MAX {
        c.eax = c.eax.wrapping_add(c.eax.wrapping_mul(2));
        c.ecx = m.u32(c.edi.wrapping_add(c.eax.wrapping_mul(4)))?;
        push(c, m, c.ecx)?;
        push(c, m, c.esi)?;
        c.eax = 3;
        c.edi = c.ebx;
        return Ok(m.call(c, 0x5_8590, 0x5_8370)?);
    }
    if !flag(c, m, STARTED)? {
        return finish_ranking(c, m);
    }
    push(c, m, u32::MAX)?;
    c.ecx = zero(c);
    push(c, m, 4)?;
    c.eax = c.ebx;
    c.edx = ((c.eax as i32) >> 31) as u32;
    c.esp = sub(c, c.esp, 0xc);
    c.esi = c.esp;
    m.set_u32(c.esi, c.eax)?;
    m.set_u32(at(c.esi, 4), c.edx)?;
    m.set_u32(slot(c, 0x4c), c.ecx)?;
    m.set_u32(slot(c, 0x50), c.ecx)?;
    m.set_u32(at(c.esi, 8), c.ecx)?;
    send_flags(c, m)
}

fn send_flags(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edx = m.u32(HANDLE)?;
    push(c, m, c.edx)?;
    Ok(m.call(c, 0x33_2e58, 0x5_83ad)?)
}

fn finish_ranking(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x54);
    Ok(m.ret(c, 0xc)?)
}

// Mix one heard talker.

/// Send the listener in `edi` the bins for mode `eax`.
fn send_mix(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_8590 => {
            c.esp = sub(c, c.esp, 0x34);
            push(c, m, c.ebx)?;
            c.ebx = zero(c);
            cmp(c, c.eax, c.ebx);
            let off = c.eax == c.ebx;
            push(c, m, c.esi)?;
            if off {
                let started = m.u8(STARTED)?;
                sub_flags(c, started.into(), c.ebx & 0xff, 8);
                if started == 0 {
                    return finish_mix(c, m);
                }
                push(c, m, u32::MAX)?;
                return mute_stream(c, m);
            }
            cmp(c, c.eax, 2);
            if c.eax == 2 {
                return radio_bins(c, m);
            }
            cmp(c, c.eax, 3);
            if c.eax != 3 {
                return clear_stream(c, m);
            }
            c.xmm[0] = [0; 16];
            c.ecx = zero(c);
            m.set_u32(slot(c, 0x14), c.ecx)?;
            m.set_u32(slot(c, 0x18), c.ecx)?;
            c.ecx = c.edi;
            m.set_u32(slot(c, 0x10), lane(c, 0))?;
            Ok(m.call(c, 0x5_4df0, 0x5_862e)?)
        }
        0x5_862e => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return clear_stream(c, m);
            }
            c.esi = c.edi;
            Ok(m.call(c, 0x5_4e60, 0x5_8639)?)
        }
        0x5_8639 => {
            cmp(c, c.eax, c.ebx);
            if c.eax == c.ebx {
                return clear_stream(c, m);
            }
            c.eax = m.u32(at(c.eax, 0x2c))?;
            cmp(c, c.eax, u32::MAX);
            if c.eax == u32::MAX {
                return clear_stream(c, m);
            }
            c.esi = slot(c, 0x10);
            Ok(m.call(c, 0x0c_af90, 0x5_864e)?)
        }
        0x5_864e => place_talker(c, m),
        0x5_8699 => {
            c.edx = slot(c, 8);
            push(c, m, c.edx)?;
            push_mix(c, m)
        }
        0x5_86ab => clear_stream(c, m),
        _ => finish_mix(c, m),
    }
}

/// Ask for the mix levels at the talker's position.
fn place_talker(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edx = zero(c);
    for offset in [0x20, 0x24, 0x28, 0x2c, 0x30, 0x34] {
        m.set_u32(slot(c, offset), c.edx)?;
    }
    c.eax = slot(c, 0x1c);
    c.ecx = c.esi;
    push(c, m, c.ecx)?;
    c.ecx = m.u32(slot(c, 0x44))?;
    m.set_u32(slot(c, 0x3c), c.edx)?;
    c.edx = c.eax;
    m.set_u32(slot(c, 0x10), c.ebx)?;
    m.set_u32(slot(c, 0x10), c.eax)?;
    push(c, m, c.edx)?;
    c.eax = slot(c, 0x10);
    push(c, m, c.eax)?;
    c.eax = m.u32(slot(c, 0x50))?;
    push(c, m, c.ecx)?;
    m.set_u32(slot(c, 0x18), c.ebx)?;
    m.set_u32(slot(c, 0x2c), c.ebx)?;
    Ok(m.call(c, 0x5_86f0, 0x5_8699)?)
}

/// Mode 2: the fixed radio bins.
fn radio_bins(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = zero(c);
    for offset in [0x20, 0x24, 0x28, 0x2c, 0x30] {
        m.set_u32(slot(c, offset), c.ecx)?;
    }
    m.set_u32(slot(c, 0x2c), c.eax)?;
    m.set_u32(slot(c, 0x34), c.ecx)?;
    c.edx = slot(c, 0x1c);
    c.eax = slot(c, 8);
    m.set_u32(slot(c, 0xc), c.ebx)?;
    m.set_u32(slot(c, 0x38), c.ecx)?;
    m.set_u32(slot(c, 8), 3)?;
    m.set_u32(slot(c, 0xc), c.edx)?;
    m.set_u32(slot(c, 0x1c), c.ebx)?;
    m.set_u32(slot(c, 0x24), 1)?;
    for offset in [0x20, 0x28, 0x30] {
        m.set_u32(slot(c, offset), c.ebx)?;
    }
    push(c, m, c.eax)?;
    push_mix(c, m)
}

fn push_mix(c: &mut CpuAbi, m: &mut Guest) -> Out {
    push(c, m, 4)?;
    c.esi = SERVICE;
    push(c, m, c.edi)?;
    Ok(m.call(c, 0x5_5250, 0x5_86ab)?)
}

fn clear_stream(c: &mut CpuAbi, m: &mut Guest) -> Out {
    let started = m.u8(STARTED)?;
    sub_flags(c, started.into(), c.ebx & 0xff, 8);
    if started == c.ebx as u8 {
        return finish_mix(c, m);
    }
    push(c, m, c.ebx)?;
    mute_stream(c, m)
}

fn mute_stream(c: &mut CpuAbi, m: &mut Guest) -> Out {
    push(c, m, 4)?;
    c.esp = sub(c, c.esp, 0xc);
    c.eax = c.edi;
    c.edx = ((c.eax as i32) >> 31) as u32;
    c.esi = c.esp;
    m.set_u32(c.esi, c.eax)?;
    c.eax = m.u32(HANDLE)?;
    c.ecx = zero(c);
    m.set_u32(at(c.esi, 4), c.edx)?;
    push(c, m, c.eax)?;
    m.set_u32(at(c.esi, 8), c.ecx)?;
    m.set_u32(slot(c, 0x2c), c.ecx)?;
    m.set_u32(slot(c, 0x28), c.ecx)?;
    Ok(m.call(c, 0x33_2e58, 0x5_86db)?)
}

fn finish_mix(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x34);
    Ok(m.ret(c, 8)?)
}

// Levels for one talker.

/// `movss xmmN, [tuning + 0x290]` when the tuning is set.
fn tuned(c: &mut CpuAbi, m: &Guest, n: usize) -> Fault {
    if c.eax != 0 {
        load_ss(c, n, m.u32(at(c.eax, 0x290))?);
    }
    Ok(())
}

fn mix_levels(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_86f0 => {
            c.esp = sub(c, c.esp, 0x20);
            push(c, m, c.esi)?;
            c.esi = c.eax;
            Ok(m.call(c, 0x5_4e60, 0x5_86fb)?)
        }
        0x5_86fb => {
            test(c, c.eax);
            if c.eax == 0 {
                return silent_mix(c, m);
            }
            let unit = m.u16(at(c.eax, 0x28))?;
            c.eax = c.eax & !0xffff | u32::from(unit);
            sub_flags(c, unit.into(), 0xffff, 16);
            if unit == 0xffff {
                return silent_mix(c, m);
            }
            c.ecx = m.u32(PLAYER_BLOCK)?;
            c.eax = unit as i16 as u32;
            c.eax = c.eax.wrapping_add(c.eax.wrapping_mul(8));
            c.eax = c.ecx.wrapping_add(c.eax.wrapping_mul(8)).wrapping_add(0x88);
            test(c, c.eax);
            if c.eax == 0 {
                return silent_mix(c, m);
            }
            low(&mut c.ecx, m.u8(at(c.eax, 6))?);
            test8(c, c.ecx);
            if c.ecx as u8 == 0 {
                return silent_mix(c, m);
            }
            c.esi = m.u32(slot(c, 0x34))?;
            push(c, m, c.ebp)?;
            push(c, m, c.edi)?;
            c.ecx = at(c.eax, 8);
            c.edx = slot(c, 0x18);
            c.ebp = zero(c);
            c.edi = zero(c);
            Ok(m.call(c, 0x14_2700, 0x5_874d)?)
        }
        0x5_874d => attenuate(c, m),
        0x5_8855 => {
            c.ecx = m.u32(slot(c, 0x34))?;
            c.edx = zero(c);
            low(&mut c.edx, m.u8(at(c.ecx, 0x190))?);
            c.eax = slot(c, 0x10);
            c.ebx = slot(c, 0x1c);
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            Ok(m.call(c, 0x19_2d40, 0x5_8870)?)
        }
        _ => choose_bins(c, m),
    }
}

/// Turn the distance into a volume, then normalize the direction.
fn attenuate(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = m.u32(slot(c, 0x20))?;
    c.eax = m.u32(slot(c, 0x1c))?;
    c.edx = m.u32(slot(c, 0x18))?;
    m.set_u32(slot(c, 0x14), c.ecx)?;
    fpu_each(c, m, &[0x5_875d, 0x5_8761])?;
    m.set_u32(slot(c, 0x10), c.eax)?;
    fpu(c, m, 0x5_8769)?;
    m.set_u32(slot(c, 0xc), c.edx)?;
    fpu(c, m, 0x5_8771)?;
    c.eax = m.u32(TUNING)?;
    test(c, c.eax);
    load_ss(c, 1, m.u32(RANGE)?);
    fpu(c, m, 0x5_8784)?;
    c.xmm[0] = c.xmm[1];
    fpu_each(c, m, &[0x5_8789, 0x5_878d, 0x5_8791, 0x5_8793, 0x5_8795])?;
    tuned(c, m, 0)?;
    load_ss(c, 4, m.u32(slot(c, 0x3c))?);
    comiss(c, 0x5_87a9, 4, lane(c, 0))?;
    if below_equal(c) {
        test(c, c.eax);
        tuned(c, m, 1)?;
        c.eax = m.u32(slot(c, 0x30))?;
        sse(c, 0x5_882d, Cvtsi2ss, 0, m.u32(at(c.eax, 0x188))?)?;
        sse(c, 0x5_8835, AddSs, 1, m.u32(MARGIN)?)?;
        sse(c, 0x5_883d, MulSs, 0, lane(c, 4))?;
        sse(c, 0x5_8841, DivSs, 0, lane(c, 1))?;
        m.set_u32(slot(c, 0x3c), lane(c, 0))?;
    } else {
        test(c, c.eax);
        c.xmm[0] = c.xmm[1];
        tuned(c, m, 0)?;
        test(c, c.eax);
        c.xmm[3] = c.xmm[4];
        sse(c, 0x5_87c2, SubSs, 3, lane(c, 0))?;
        c.xmm[2] = c.xmm[1];
        tuned(c, m, 2)?;
        test(c, c.eax);
        c.xmm[5] = c.xmm[1];
        tuned(c, m, 5)?;
        c.edx = m.u32(slot(c, 0x30))?;
        sse(c, 0x5_87e6, Cvtsi2ss, 0, m.u32(at(c.edx, 0x188))?)?;
        sse(c, 0x5_87ee, AddSs, 2, m.u32(MARGIN)?)?;
        c.xmm[1] = c.xmm[0];
        sse(c, 0x5_87f9, DivSs, 0, lane(c, 5))?;
        sse(c, 0x5_87fd, MulSs, 1, lane(c, 4))?;
        sse(c, 0x5_8801, MulSs, 0, lane(c, 3))?;
        sse(c, 0x5_8805, MulSs, 0, m.u32(HALF)?)?;
        sse(c, 0x5_880d, DivSs, 1, lane(c, 2))?;
        sse(c, 0x5_8811, AddSs, 1, lane(c, 0))?;
        m.set_u32(slot(c, 0x3c), lane(c, 1))?;
    }
    push(c, m, c.ebx)?;
    c.eax = slot(c, 0x10);
    Ok(m.call(c, 0x03_0bf0, 0x5_8855)?)
}

/// Drop the quietest of five directions and level the other four.
fn choose_bins(c: &mut CpuAbi, m: &mut Guest) -> Out {
    load_ss(c, 1, m.u32(slot(c, 0x1c))?);
    comiss(c, 0x5_8876, 1, lane(c, 1))?;
    c.xmm[0] = c.xmm[1];
    let above = !below_equal(c);
    c.ebx = pop(c, m)?;
    if above {
        c.ebp = zero(c);
    }
    load_ss(c, 5, m.u32(slot(c, 0x1c))?);
    comiss(c, 0x5_8887, 1, lane(c, 5))?;
    if !below_equal(c) {
        c.xmm[0] = c.xmm[5];
        c.ebp = 1;
    }
    for (n, offset, index, pc) in [(4, 0x20, 2, 0x5_889a), (2, 0x24, 3, 0x5_88ad)] {
        load_ss(c, n, m.u32(slot(c, offset))?);
        comiss(c, pc, 0, lane(c, n))?;
        if !below_equal(c) {
            c.xmm[0] = c.xmm[n];
            c.ebp = index;
        }
    }
    load_ss(c, 3, m.u32(slot(c, 0x28))?);
    comiss(c, 0x5_88c0, 0, lane(c, 3))?;
    let fifth = !below_equal(c);
    if fifth {
        c.ebp = 4;
    } else {
        test(c, c.ebp);
    }
    if fifth || c.ebp != 0 {
        c.esi = m.u32(slot(c, 0x38))?;
        m.set_u32(slot(c, 0x18), lane(c, 1))?;
        m.set_u32(c.esi, 0)?;
        c.edi = 1;
    } else {
        c.esi = m.u32(slot(c, 0x38))?;
    }
    for (index, n, bin) in [(1, 5, 1), (2, 4, 4), (3, 2, 5), (4, 3, 2)] {
        cmp(c, c.ebp, index);
        if c.ebp != index {
            let level = slot(c, 0x18).wrapping_add(c.edi.wrapping_mul(4));
            m.set_u32(level, lane(c, n))?;
            m.set_u32(c.esi.wrapping_add(c.edi.wrapping_mul(8)), bin)?;
            // Retail counts the first three; `edi` is popped next.
            if index < 4 {
                c.edi = inc(c, c.edi);
            }
        }
    }
    load_ss(c, 0, m.u32(ONE)?);
    c.edi = pop(c, m)?;
    c.ecx = zero(c);
    c.esi = add(c, c.esi, 4);
    c.ebp = pop(c, m)?;
    loop {
        c.edx = m.u32(slot(c, 0x28))?;
        sse(c, 0x5_8954, Cvtsi2ss, 2, m.u32(at(c.edx, 0x18c))?)?;
        c.xmm[1] = c.xmm[0];
        let level = slot(c, 0x10).wrapping_add(c.ecx.wrapping_mul(4));
        sse(c, 0x5_895f, SubSs, 1, m.u32(level)?)?;
        sse(c, 0x5_8965, MulSs, 1, lane(c, 2))?;
        c.eax = truncate(c, 0x5_8969, 1)?;
        sse(c, 0x5_896d, Cvtsi2ss, 1, c.eax)?;
        sse(c, 0x5_8971, AddSs, 1, m.u32(slot(c, 0x34))?)?;
        c.eax = truncate(c, 0x5_8977, 1)?;
        cmp(c, c.eax, MUTED);
        if (c.eax as i32) < (MUTED as i32) {
            c.eax = MUTED;
        } else {
            c.edx = zero(c);
            test(c, c.eax);
            if (c.eax as i32) > 0 {
                low(&mut c.edx, 1);
            }
            c.edx = dec(c, c.edx);
            c.eax = logic(c, c.eax & c.edx);
        }
        m.set_u32(c.esi, c.eax)?;
        c.ecx = inc(c, c.ecx);
        c.esi = add(c, c.esi, 8);
        cmp(c, c.ecx, 4);
        if (c.ecx as i32) >= 4 {
            break;
        }
    }
    c.eax = m.u32(slot(c, 0x2c))?;
    m.set_u32(c.eax, 4)?;
    finish_levels(c, m)
}

/// No unit to place: one bin at full volume.
fn silent_mix(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = m.u32(slot(c, 0x30))?;
    c.ecx = m.u32(slot(c, 0x2c))?;
    m.set_u32(at(c.eax, 4), 0)?;
    m.set_u32(c.eax, 2)?;
    m.set_u32(c.ecx, 1)?;
    finish_levels(c, m)
}

fn finish_levels(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 0x20);
    Ok(m.ret(c, 0x10)?)
}
