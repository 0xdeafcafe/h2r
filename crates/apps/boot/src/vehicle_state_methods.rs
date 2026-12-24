//! Vehicle engine, braking, trick, hover and gravity methods, and the small
//! helpers of the vehicle function import, as native Rust. Guest memory is
//! read and written in retail order, callees stay guest calls with their
//! retail return addresses, and registers, flags, XMM, x87 and MXCSR are left
//! as the original leaves them.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, imul, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::SseOp::{self, AddSs, Comiss, Cvtsi2ss, Cvttss2si, DivSs, MulSs, SubSs, Ucomiss};
use ir::x87::{GUEST_CS, GUEST_DS, SW_ES};
use runtime::events::{GuestException, StopReason};
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:vehicle-state";
pub(crate) const NAME: &str = "Vehicle state method";

const OBJECTS: u32 = 0x4e_0300;
const TAGS: u32 = 0x4e_3b44;
const GAME_TIME: u32 = 0x51_0c54;
const PHYSICS: u32 = 0x51_e9b8;
const NONE: u32 = u32::MAX;

const ONE: u32 = 0x45_dbc0;
const ZERO: u32 = 0x45_dbd8;
const EPSILON: u32 = 0x45_dc70;

const OBJECT_GET: u32 = 0x0b_adc0;
const ROOT_VELOCITY: u32 = 0x0b_a1d0;
const NORMALIZE: u32 = 0x03_0bf0;
const UNIT_SCALE: u32 = 0x0d_1210;
const HOVER_STOP: u32 = 0x1d_1260;
const HOVER_WAKE: u32 = 0x1d_01c0;
const HOVER_SYNC: u32 = 0x1c_f120;
const HOVER_START: u32 = 0x1d_1540;
const GEAR_TORQUE: u32 = 0x0f_1540;
const FLOAT_MOD: u32 = 0x37_3b6a;
const GEAR_POWER: u32 = 0x0f_14f0;
const TRICK_FRACTION: u32 = 0x0f_4250;
const BRAKING: u32 = 0x0f_5d70;

type Step = Result<TransferAbi, GuestFault>;
type Fault<T = ()> = Result<T, GuestFault>;

struct Site {
    entry: u32,
    /// The retail body's length and fingerprint, so only those bytes bind.
    len: usize,
    hash: u64,
    /// The return addresses of the calls, in order.
    resumes: &'static [u32],
    calls: &'static [u32],
    /// Runs from the entry or from a resume address.
    run: fn(&mut Op, u32) -> Step,
}

const fn site(
    entry: u32,
    len: usize,
    hash: u64,
    resumes: &'static [u32],
    calls: &'static [u32],
    run: fn(&mut Op, u32) -> Step,
) -> Site {
    Site {
        entry,
        len,
        hash,
        resumes,
        calls,
        run,
    }
}

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x0f_0fd0, 154, 0xe6fa_3108_88eb_1be1, &[0x0f_1047, 0x0f_104d, 0x0f_1058], &[HOVER_STOP, HOVER_WAKE, HOVER_SYNC, HOVER_START], hover),
    site(0x0f_1380, 368, 0xa399_648a_de64_dad1, &[], &[], acceleration),
    site(0x0f_14f0, 71, 0x8bcb_6e42_7dff_86fa, &[], &[], gear_ratio),
    site(0x0f_1740, 514, 0x7f5d_1257_4905_b87c, &[], &[], desired_gear),
    site(0x0f_1950, 810, 0x3d20_7193_64bd_eb6e, &[0x0f_19aa, 0x0f_19ce, 0x0f_1beb], &[BRAKING, GEAR_POWER, GEAR_TORQUE], update_engine),
    site(0x0f_1c80, 74, 0x2225_9063_3cf1_e016, &[], &[], post_physics_engine),
    site(0x0f_4250, 154, 0x3a0d_4470_442d_29b3, &[], &[], trick_fraction),
    site(0x0f_42f0, 109, 0x8d02_e580_2886_d607, &[], &[], is_running_trick),
    site(0x0f_4360, 309, 0x058b_ff79_eb28_2a56, &[0x0f_440a], &[FLOAT_MOD], new_trick_type),
    site(0x0f_44a0, 806, 0xf702_a4e8_044e_b536, &[0x0f_44c8, 0x0f_4581], &[TRICK_FRACTION, NORMALIZE], trick_rotation),
    site(0x0f_5bf0, 283, 0x3655_d3c2_bd40_0b8d, &[0x0f_5c58, 0x0f_5c61], &[ROOT_VELOCITY, NORMALIZE], update_braking),
    site(0x0f_5d70, 80, 0x21eb_2eff_2291_6087, &[], &[], is_braking),
    site(0x0f_5e00, 209, 0xe786_d4c8_c684_c45b, &[], &[], stopping_fraction),
    site(0x0f_5ee0, 301, 0x1fa2_f5ba_d9ea_6bc0, &[0x0f_5f84], &[BRAKING], update_stopping),
    site(0x0f_78b0, 38, 0x1581_bf2b_d460_a366, &[], &[], safe_divide),
    site(0x0f_78e0, 345, 0xb5ec_86fd_d7f0_5096, &[], &[], function_variable),
    site(0x0f_7ed0, 414, 0x6b9f_248b_967f_7101, &[0x0f_7edb, 0x0f_7f5d], &[OBJECT_GET, UNIT_SCALE], adjust_gravity),
    site(0x0f_8070, 22, 0x79dd_5c90_e14d_c372, &[], &[], test_flag),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep: those this module does not replace.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES
        .iter()
        .flat_map(|s| s.calls.iter().copied())
        .filter(|&t| SITES.binary_search_by_key(&t, |s| s.entry).is_err())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown vehicle state method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate vehicle state method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected vehicle state method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let step = (site.run)(
                &mut Op {
                    c: cpu,
                    m: &mut ctx.memory(),
                },
                site.entry,
            );
            finish(cpu, ctx, step)
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                let step = (site.run)(
                    &mut Op {
                        c: cpu,
                        m: &mut ctx.memory(),
                    },
                    pc,
                );
                finish(cpu, ctx, step)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

// What is raised other than a memory fault travels as a zero-length fetch at
// the instruction, which no access makes, until the memory guard is released.
const SIMD: FaultReason = FaultReason::InvalidOperation;
const PENDING: FaultReason = FaultReason::UnsupportedDevice;
const UNMODELLED: FaultReason = FaultReason::InvalidBuffer;

fn raise(pc: u32, reason: FaultReason) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason,
    }
}

fn finish(cpu: &mut CpuAbi, ctx: &mut ExecCtx, step: Step) -> Step {
    let Err(fault) = &step else { return step };
    if fault.len != 0 || fault.access != Access::Execute {
        return step;
    }
    let pc = fault.addr;
    let exception = match fault.reason {
        SIMD => GuestException::SimdException,
        PENDING => GuestException::FpError {
            status: cpu.x87.status,
        },
        UNMODELLED => {
            cpu.eip = pc;
            return Ok(TransferAbi::stop(ctx.emit(Event::GeneratedStop {
                pc,
                saved_eip: pc,
                reason: StopReason::Unmodelled,
                backtrace: ctx.backtrace(pc),
            })));
        }
        _ => return step,
    };
    cpu.eip = pc;
    Ok(TransferAbi::fault(ctx.emit(Event::GuestException {
        pc,
        saved_eip: pc,
        exception,
        backtrace: ctx.backtrace(pc),
    })))
}

struct Operands<'a> {
    mem: &'a mut Guest,
    fault: Option<GuestFault>,
}

impl recomp::x87::Mem for Operands<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.mem.read_bytes(addr, buf, 1).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), u32> {
        self.mem.write_bytes(addr, data, 1).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }
}

/// The registers and memory a method runs on.
struct Op<'a> {
    c: &'a mut CpuAbi,
    m: &'a mut Guest,
}

impl Op<'_> {
    fn r8(&self, at: u32) -> Fault<u32> {
        self.m.u8(at).map(u32::from)
    }

    fn r16(&self, at: u32) -> Fault<u32> {
        Ok(u32::from(u16::from_le_bytes(self.m.read(at)?)))
    }

    fn r32(&self, at: u32) -> Fault<u32> {
        self.m.u32(at)
    }

    fn w8(&mut self, at: u32, v: u32) -> Fault {
        self.m.set_u8(at, v as u8)
    }

    fn w32(&mut self, at: u32, v: u32) -> Fault {
        self.m.set_u32(at, v)
    }

    fn sp(&self, offset: u32) -> u32 {
        self.c.esp.wrapping_add(offset)
    }

    fn push(&mut self, v: u32) -> Fault {
        push(self.c, self.m, v)
    }

    fn pop(&mut self) -> Fault<u32> {
        pop(self.c, self.m)
    }

    fn call(&mut self, target: u32, resume: u32) -> Step {
        self.m.call(self.c, target, resume)
    }

    fn ret(&mut self, cleanup: u32) -> Step {
        self.m.ret(self.c, cleanup)
    }

    // Integer flags.

    fn logic(&mut self, v: u32) -> u32 {
        logic_flags(self.c, v);
        v
    }

    /// `test`, `and` or `or` of a byte.
    fn logic8(&mut self, v: u32) -> u32 {
        logic_flags(self.c, v as u8 as i8 as u32);
        v & 0xff
    }

    fn cmp(&mut self, a: u32, b: u32) {
        sub_flags(self.c, a, b, 32);
    }

    fn cmp8(&mut self, a: u32, b: u32) {
        sub_flags(self.c, a, b, 8);
    }

    fn cmp16(&mut self, a: u32, b: u32) {
        sub_flags(self.c, a, b, 16);
    }

    fn add(&mut self, a: u32, b: u32) -> u32 {
        add_flags(self.c, a, b);
        a.wrapping_add(b)
    }

    fn sub(&mut self, a: u32, b: u32) -> u32 {
        sub_flags(self.c, a, b, 32);
        a.wrapping_sub(b)
    }

    fn inc(&mut self, a: u32) -> u32 {
        inc_flags(self.c, a);
        a.wrapping_add(1)
    }

    fn inc8(&mut self, a: u32) -> u32 {
        let (carry, defined) = (self.c.eflags & 1, self.c.eflags_defined & 1);
        let r = (a + 1) & 0xff;
        // The overflow and adjust bits of an 8-bit increment.
        self.logic8(r);
        self.c.eflags |= (u32::from(a & 0xff == 0x7f) << 11) | ((a ^ r) & 0x10);
        self.c.eflags_defined |= 0x810;
        self.c.eflags = self.c.eflags & !1 | carry;
        self.c.eflags_defined = self.c.eflags_defined & !1 | defined;
        r
    }

    fn dec(&mut self, a: u32) -> u32 {
        let (carry, defined) = (self.c.eflags & 1, self.c.eflags_defined & 1);
        let r = self.sub(a, 1);
        self.c.eflags = self.c.eflags & !1 | carry;
        self.c.eflags_defined = self.c.eflags_defined & !1 | defined;
        r
    }

    /// A shift's flags: CF the last bit out, OF defined only for one.
    fn shifted(&mut self, r: u32, count: u32, carry: u32, overflow: u32) -> u32 {
        self.logic(r);
        self.c.eflags |= carry;
        if count == 1 {
            self.c.eflags |= overflow << 11;
        } else {
            self.c.eflags_defined &= !0x800;
        }
        r
    }

    /// The two and three operand `imul`.
    fn times(&mut self, a: u32, b: u32) -> u32 {
        imul(self.c, a, b)
    }

    fn shl(&mut self, a: u32, count: u32) -> u32 {
        let n = count & 31;
        if n == 0 {
            return a;
        }
        let carry = a >> (32 - n) & 1;
        self.shifted(a << n, n, carry, (a << n >> 31) ^ carry)
    }

    fn shr(&mut self, a: u32, n: u32) -> u32 {
        self.shifted(a >> n, n, a >> (n - 1) & 1, a >> 31)
    }

    fn sar(&mut self, a: u32, n: u32) -> u32 {
        self.shifted(
            (a as i32 >> n) as u32,
            n,
            (a as i32 >> (n - 1)) as u32 & 1,
            0,
        )
    }

    /// `jbe`.
    fn not_above(&self) -> bool {
        self.c.eflags & 0x41 != 0
    }

    fn zf(&self) -> bool {
        self.c.eflags & 0x40 != 0
    }

    fn cf(&self) -> bool {
        self.c.eflags & 1 != 0
    }

    fn pf(&self) -> bool {
        self.c.eflags & 4 != 0
    }

    /// `jl`.
    fn less(&self) -> bool {
        (self.c.eflags >> 7 ^ self.c.eflags >> 11) & 1 != 0
    }

    /// `jle`.
    fn not_greater(&self) -> bool {
        self.zf() || self.less()
    }

    /// `lahf; test ah,44h`, leaving PF for the parity branch.
    fn parity_of_compare(&mut self) {
        let ah = self.c.eflags & 0xd5 | 2;
        self.c.eax = self.c.eax & !0xff00 | ah << 8;
        self.logic8(ah & 0x44);
    }

    /// `rep movsd`, a fault leaving the count and pointers where it stopped.
    fn copy_dwords(&mut self) -> Fault {
        let step = if self.c.eflags & 0x400 == 0 {
            4
        } else {
            4u32.wrapping_neg()
        };
        while self.c.ecx != 0 {
            let v = self.r32(self.c.esi)?;
            self.w32(self.c.edi, v)?;
            self.c.esi = self.c.esi.wrapping_add(step);
            self.c.edi = self.c.edi.wrapping_add(step);
            self.c.ecx -= 1;
        }
        Ok(())
    }

    // SSE.

    fn low(&self, x: usize) -> u32 {
        u128::from_le_bytes(self.c.xmm[x]) as u32
    }

    /// `movss xmm, m32`: the upper lanes clear.
    fn load(&mut self, x: usize, at: u32) -> Fault {
        self.c.xmm[x] = u128::from(self.r32(at)?).to_le_bytes();
        Ok(())
    }

    /// `movss m32, xmm`.
    fn store(&mut self, at: u32, x: usize) -> Fault {
        self.w32(at, self.low(x))
    }

    fn movaps(&mut self, to: usize, from: usize) {
        self.c.xmm[to] = self.c.xmm[from];
    }

    fn clear(&mut self, x: usize) {
        self.c.xmm[x] = [0; 16];
    }

    fn sse(&mut self, pc: u32, op: SseOp, x: usize, source: u32) -> Fault<u128> {
        let args = [u128::from_le_bytes(self.c.xmm[x]), source.into()];
        ir::interp::sse_op(&mut self.c.mxcsr, op, &args).map_err(|_| raise(pc, SIMD))
    }

    /// A scalar operation on XMM `x`; an unmasked exception leaves it.
    fn ss(&mut self, pc: u32, op: SseOp, x: usize, source: u32) -> Fault {
        self.c.xmm[x] = self.sse(pc, op, x, source)?.to_le_bytes();
        Ok(())
    }

    /// The same with a memory source.
    fn ssm(&mut self, pc: u32, op: SseOp, x: usize, at: u32) -> Fault {
        let v = self.r32(at)?;
        self.ss(pc, op, x, v)
    }

    /// The same with XMM `y` as source.
    fn ssr(&mut self, pc: u32, op: SseOp, x: usize, y: usize) -> Fault {
        self.ss(pc, op, x, self.low(y))
    }

    /// `comiss` or `ucomiss`.
    fn compare(&mut self, pc: u32, op: SseOp, x: usize, source: u32) -> Fault {
        let args = [u128::from(self.low(x)), source.into()];
        let flags =
            ir::interp::sse_op(&mut self.c.mxcsr, op, &args).map_err(|_| raise(pc, SIMD))? as u32;
        self.c.eflags = self.c.eflags & !0x8d5 | flags;
        self.c.eflags_defined |= 0x8d5;
        Ok(())
    }

    fn comm(&mut self, pc: u32, x: usize, at: u32) -> Fault {
        let v = self.r32(at)?;
        self.compare(pc, Comiss, x, v)
    }

    fn comr(&mut self, pc: u32, x: usize, y: usize) -> Fault {
        self.compare(pc, Comiss, x, self.low(y))
    }

    // x87.

    /// The retail instruction `bytes` at `pc`, its memory operand at
    /// `operand`, with its last-instruction record.
    fn x87(&mut self, pc: u32, bytes: &[u8], operand: Option<u32>) -> Fault {
        // Every instruction here waits: check ES before memory.
        if self.c.x87.status & SW_ES != 0 {
            return Err(raise(pc, PENDING));
        }
        let ins = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
        let mut state = lifted::cpu::to_interp(self.c);
        let mut io = Operands {
            mem: self.m,
            fault: None,
        };
        if recomp::x87::exec(&mut state, &mut io, &ins).is_err() {
            return Err(io.fault.unwrap_or_else(|| raise(pc, UNMODELLED)));
        }
        let after = lifted::cpu::from_interp(&state);
        self.c.x87 = after.x87;
        self.c.eflags = after.eflags;
        self.c.eflags_defined = after.eflags_defined;
        self.c.x87.instruction_pointer = pc;
        self.c.x87.instruction_selector = GUEST_CS;
        self.c.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
        if let Some(address) = operand {
            self.c.x87.data_pointer = address;
            self.c.x87.data_selector = GUEST_DS;
        }
        Ok(())
    }

    /// An instruction with a memory operand.
    fn x87m(&mut self, pc: u32, bytes: &[u8], at: u32) -> Fault {
        self.x87(pc, bytes, Some(at))
    }

    fn fpu(&mut self, pc: u32, bytes: &[u8]) -> Fault {
        self.x87(pc, bytes, None)
    }
}

// ---- 0f0fd0: hover ----

fn hover(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x0f_1047 => {
            s.push(s.c.esi)?;
            s.call(HOVER_WAKE, 0x0f_104d)
        }
        0x0f_104d => {
            s.c.eax = s.r32(s.c.edi.wrapping_add(0xb4))?;
            s.call(HOVER_SYNC, 0x0f_1058)
        }
        0x0f_1058 => {
            s.logic8(s.c.ebx);
            if !s.zf() {
                s.c.ecx = s.c.esi;
                s.c.esi = s.pop()?;
                s.c.ebx = s.pop()?;
                s.c.edi = s.pop()?;
                return Ok(TransferAbi::jump(HOVER_START));
            }
            s.c.esi = s.pop()?;
            s.c.ebx = s.pop()?;
            hover_done(s)
        }
        _ => {
            s.cmp(s.c.eax, NONE);
            if s.zf() {
                return s.ret(0);
            }
            s.c.edx = s.r32(OBJECTS)?;
            s.c.edx = s.r32(s.c.edx.wrapping_add(0x44))?;
            s.c.eax = s.logic(s.c.eax & 0xffff);
            s.c.eax = s.c.eax.wrapping_mul(3);
            s.push(s.c.edi)?;
            s.c.edi = s.r32(
                s.c.edx
                    .wrapping_add(s.c.eax.wrapping_mul(4))
                    .wrapping_add(8),
            )?;
            let flags = s.r8(s.c.edi.wrapping_add(0x348))?;
            let was = flags >> 2 & 1;
            s.c.eax = s.c.eax & !0xff | was;
            s.logic8(was);
            s.logic8(s.c.ecx);
            let at = s.c.edi.wrapping_add(0x348);
            let set = !s.zf();
            let v = s.r8(at)?;
            let v = if set { v | 4 } else { v & 0xfb };
            s.w8(at, v)?;
            s.logic8(v);
            s.cmp8(s.c.eax, s.c.ecx);
            if s.zf() {
                return hover_done(s);
            }
            s.c.eax = s.r32(s.c.edi.wrapping_add(0xb4))?;
            s.cmp(s.c.eax, NONE);
            if s.zf() {
                return hover_done(s);
            }
            s.push(s.c.ebx)?;
            s.c.eax = s.logic(s.c.eax & 0xffff);
            s.push(s.c.esi)?;
            s.c.esi = s.c.eax.wrapping_mul(5);
            s.c.eax = s.r32(PHYSICS)?;
            s.c.edx = s.r32(s.c.eax.wrapping_add(0x44))?;
            s.c.esi = s.shl(s.c.esi, 5);
            s.c.ebx = s.r32(s.c.esi.wrapping_add(s.c.edx).wrapping_add(4))?;
            s.c.esi = s.add(s.c.esi, s.c.edx);
            s.c.ebx = s.shr(s.c.ebx, 5);
            let bl = s.logic8(s.c.ebx & 1);
            s.c.ebx = s.c.ebx & !0xff | bl;
            if s.zf() {
                return hover(s, 0x0f_1047);
            }
            s.c.ecx = s.c.esi;
            s.call(HOVER_STOP, 0x0f_1047)
        }
    }
}

fn hover_done(s: &mut Op) -> Step {
    s.c.edi = s.pop()?;
    s.ret(0)
}

// ---- 0f1380: acceleration toward a target ----

fn acceleration(s: &mut Op, _: u32) -> Step {
    let (out, target, current) = (s.c.eax, s.c.ecx, s.c.edx);
    s.c.esp = s.sub(s.c.esp, 8);
    s.load(0, target)?;
    s.ssm(0x0f_1387, SubSs, 0, current)?;
    s.store(out, 0)?;
    s.load(0, target.wrapping_add(4))?;
    s.ssm(0x0f_1394, SubSs, 0, current.wrapping_add(4))?;
    s.load(1, out)?;
    s.store(out.wrapping_add(4), 0)?;
    s.load(0, target.wrapping_add(8))?;
    s.ssm(0x0f_13a7, SubSs, 0, current.wrapping_add(8))?;
    s.load(2, out.wrapping_add(4))?;
    s.store(out.wrapping_add(8), 0)?;
    s.load(0, ONE)?;
    s.ssm(0x0f_13be, DivSs, 0, s.sp(0x14))?;
    s.load(3, out.wrapping_add(8))?;
    s.ssr(0x0f_13c9, MulSs, 1, 0)?;
    s.ssr(0x0f_13cd, MulSs, 3, 0)?;
    s.ssr(0x0f_13d1, MulSs, 2, 0)?;
    s.store(out, 1)?;
    s.store(out.wrapping_add(4), 2)?;
    s.store(out.wrapping_add(8), 3)?;
    s.load(0, target.wrapping_add(4))?;
    s.load(4, target.wrapping_add(8))?;
    s.ssr(0x0f_13ed, MulSs, 4, 3)?;
    s.ssr(0x0f_13f1, MulSs, 0, 2)?;
    s.ssr(0x0f_13f5, AddSs, 0, 4)?;
    s.load(4, target)?;
    s.ssr(0x0f_13fd, MulSs, 4, 1)?;
    s.ssr(0x0f_1401, AddSs, 0, 4)?;
    s.comm(0x0f_1405, 0, 0x45_dbdc)?;
    s.store(s.sp(0x14), 1)?;
    s.store(s.sp(0), 2)?;
    s.store(s.sp(4), 3)?;
    if s.not_above() {
        s.load(0, s.sp(0x10))?;
    } else {
        s.load(5, target.wrapping_add(4))?;
        s.load(4, target.wrapping_add(8))?;
        s.movaps(6, 3);
        s.ssr(0x0f_142c, MulSs, 6, 3)?;
        s.movaps(7, 2);
        s.ssr(0x0f_1433, MulSs, 7, 2)?;
        s.ssr(0x0f_1437, AddSs, 6, 7)?;
        s.ssr(0x0f_143b, MulSs, 0, 0)?;
        s.movaps(7, 1);
        s.ssr(0x0f_1442, MulSs, 7, 1)?;
        s.ssr(0x0f_1446, AddSs, 6, 7)?;
        s.ssr(0x0f_144a, DivSs, 0, 6)?;
        s.movaps(6, 5);
        s.ssr(0x0f_1451, MulSs, 6, 5)?;
        s.movaps(5, 4);
        s.ssr(0x0f_1458, MulSs, 5, 4)?;
        s.load(4, target)?;
        s.ssr(0x0f_1460, AddSs, 6, 5)?;
        s.movaps(5, 4);
        s.ssr(0x0f_1467, MulSs, 5, 4)?;
        s.load(4, s.sp(0x10))?;
        s.ssr(0x0f_1471, AddSs, 6, 5)?;
        s.load(5, s.sp(0x0c))?;
        s.ssr(0x0f_147b, DivSs, 0, 6)?;
        s.ssr(0x0f_147f, SubSs, 5, 4)?;
        s.ssr(0x0f_1483, MulSs, 0, 5)?;
        s.ssr(0x0f_1487, AddSs, 0, 4)?;
    }
    s.movaps(4, 2);
    s.ssr(0x0f_1496, MulSs, 4, 2)?;
    s.movaps(2, 1);
    s.ssr(0x0f_149d, MulSs, 2, 1)?;
    s.ssr(0x0f_14a1, MulSs, 3, 3)?;
    s.ssr(0x0f_14a5, AddSs, 3, 4)?;
    s.ssr(0x0f_14a9, AddSs, 3, 2)?;
    s.movaps(1, 0);
    s.ssr(0x0f_14b0, MulSs, 1, 0)?;
    s.comr(0x0f_14b4, 3, 1)?;
    s.store(s.sp(0x0c), 0)?;
    s.store(s.sp(0x10), 3)?;
    if !s.not_above() {
        s.x87m(0x0f_14c5, &[0xd9, 0x44, 0x24, 0x10], s.sp(0x10))?;
        s.fpu(0x0f_14c9, &[0xd9, 0xfa])?;
        s.x87m(0x0f_14cb, &[0xd8, 0x7c, 0x24, 0x0c], s.sp(0x0c))?;
        s.x87m(0x0f_14cf, &[0xd9, 0x44, 0x24, 0x14], s.sp(0x14))?;
        s.fpu(0x0f_14d3, &[0xd8, 0xc9])?;
        s.x87m(0x0f_14d5, &[0xd9, 0x18], out)?;
        s.x87m(0x0f_14d7, &[0xd9, 0x04, 0x24], s.sp(0))?;
        s.fpu(0x0f_14da, &[0xd8, 0xc9])?;
        s.x87m(0x0f_14dc, &[0xd9, 0x58, 0x04], out.wrapping_add(4))?;
        s.x87m(0x0f_14df, &[0xd9, 0x44, 0x24, 0x04], s.sp(4))?;
        s.fpu(0x0f_14e3, &[0xd8, 0xc9])?;
        s.x87m(0x0f_14e5, &[0xd9, 0x58, 0x08], out.wrapping_add(8))?;
        s.fpu(0x0f_14e8, &[0xdd, 0xd8])?;
    }
    s.c.esp = s.add(s.c.esp, 8);
    s.ret(0x0c)
}

// ---- 0f14f0: gear ratio ----

fn gear_ratio(s: &mut Op, _: u32) -> Step {
    s.c.eax = s.c.eax as u16 as i16 as u32;
    s.cmp(s.c.eax, NONE);
    if s.zf() {
        s.clear(0);
        return s.ret(0);
    }
    s.c.edx = s.r32(OBJECTS)?;
    s.c.edx = s.r32(s.c.edx.wrapping_add(0x44))?;
    s.c.ecx = s.logic(s.c.ecx & 0xffff);
    s.c.ecx = s.c.ecx.wrapping_mul(3);
    s.c.ecx = s.r32(
        s.c.edx
            .wrapping_add(s.c.ecx.wrapping_mul(4))
            .wrapping_add(8),
    )?;
    s.c.edx = s.r32(s.c.ecx)?;
    s.c.ecx = s.r32(TAGS)?;
    s.c.edx = s.logic(s.c.edx & 0xffff);
    s.c.edx = s.shl(s.c.edx, 4);
    s.c.eax = s.times(s.c.eax, 0x44);
    s.c.edx = s.r32(s.c.edx.wrapping_add(s.c.ecx).wrapping_add(8))?;
    s.c.ecx = s.r32(s.c.edx.wrapping_add(0x26c))?;
    s.load(0, s.c.ecx.wrapping_add(s.c.eax).wrapping_add(0x38))?;
    s.ret(0)
}

// ---- 0f1740: desired gear ----

fn desired_gear(s: &mut Op, _: u32) -> Step {
    s.push(s.c.ecx)?;
    s.c.ecx = s.r32(OBJECTS)?;
    s.c.edx = s.r32(s.c.ecx.wrapping_add(0x44))?;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.eax = s.c.eax.wrapping_mul(3);
    s.c.ecx = s.r32(
        s.c.edx
            .wrapping_add(s.c.eax.wrapping_mul(4))
            .wrapping_add(8),
    )?;
    s.c.eax = s.r32(s.c.ecx)?;
    s.c.edx = s.r32(TAGS)?;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.eax = s.shl(s.c.eax, 4);
    s.c.edx = s.r32(s.c.eax.wrapping_add(s.c.edx).wrapping_add(8))?;
    let braking = s.r8(s.c.ecx.wrapping_add(0x384))?;
    s.c.eax = s.c.eax & !0xff | braking;
    s.logic8(braking);
    s.push(s.c.ebx)?;
    s.push(s.c.ebp)?;
    s.c.ebp = s.r32(GAME_TIME)?;
    s.push(s.c.esi)?;
    let (object, def, time) = (s.c.ecx, s.c.edx, s.c.ebp);
    let mut skidding = 0;
    if !s.zf() {
        s.load(1, 0x45_dbbc)?;
        s.c.eax = s.c.eax & 0xff;
        s.ss(0x0f_1788, Cvtsi2ss, 0, s.c.eax)?;
        s.ssm(0x0f_178c, MulSs, 0, time.wrapping_add(4))?;
        s.comr(0x0f_1791, 1, 0)?;
        if !s.not_above() {
            skidding = 1;
        } else {
            let flags = s.r8(object.wrapping_add(0x148))?;
            s.logic8(flags & 2);
            skidding = u32::from(!s.zf());
        }
    }
    s.w8(s.sp(0x0f), skidding)?;
    let gear = s.r8(object.wrapping_add(0x38b))?;
    s.c.ebx = s.c.ebx & !0xff | gear;
    s.load(0, def.wrapping_add(0x264))?;
    s.comm(0x0f_17b9, 0, EPSILON)?;
    s.c.esi = s.c.esi & !0xffff | u32::from(gear as u8 as i8 as u16);
    if !s.cf() {
        let skid = s.r8(s.sp(0x0f))?;
        s.c.eax = s.c.eax & !0xff | skid;
        s.logic8(skid);
        s.clear(1);
        s.movaps(3, 1);
        if s.zf() {
            s.load(3, s.sp(0x14))?;
        }
        s.load(2, object.wrapping_add(0x378))?;
        s.load(4, ONE)?;
        s.movaps(0, 2);
        s.ssm(0x0f_17f1, DivSs, 0, def.wrapping_add(0x264))?;
        s.comr(0x0f_17f9, 1, 0)?;
        if !s.not_above() {
            s.movaps(0, 1);
        } else {
            s.comr(0x0f_1803, 0, 4)?;
            if !s.not_above() {
                s.movaps(0, 4);
            }
        }
        s.compare(0x0f_180b, Ucomiss, 3, s.low(1))?;
        s.parity_of_compare();
        if !s.pf() {
            return idle_gear(s, object, def, time);
        }
        s.cmp16(s.r16(def.wrapping_add(0x1f0))?, 1);
        if s.zf() {
            return drive_gear(s, object, def, time);
        }
    }
    leave_gear(s)
}

/// `0f1814`: no throttle.
fn idle_gear(s: &mut Op, object: u32, def: u32, time: u32) -> Step {
    s.load(0, def.wrapping_add(0x264))?;
    s.ssm(0x0f_181c, MulSs, 0, 0x45_dc20)?;
    s.comr(0x0f_1824, 0, 2)?;
    if !s.not_above() {
        return neutral_gear(s);
    }
    s.cmp(s.r32(object.wrapping_add(0x248))?, NONE);
    if s.zf() {
        s.c.ecx = s.r8(object.wrapping_add(0x386))?;
        s.ss(0x0f_183d, Cvtsi2ss, 0, s.c.ecx)?;
        s.ssm(0x0f_1841, MulSs, 0, time.wrapping_add(4))?;
        s.comr(0x0f_1846, 0, 4)?;
        if !s.not_above() {
            return neutral_gear(s);
        }
    }
    leave_gear(s)
}

fn neutral_gear(s: &mut Op) -> Step {
    s.c.esi = s.logic(s.c.esi | NONE);
    leave_gear(s)
}

/// `0f186a`: a ground vehicle with throttle.
fn drive_gear(s: &mut Op, object: u32, def: u32, time: u32) -> Step {
    s.comr(0x0f_186a, 1, 3)?;
    if !s.not_above() {
        let skid = s.r8(s.sp(0x0f))?;
        s.c.eax = s.c.eax & !0xff | skid;
        s.logic8(skid);
        if !s.zf() {
            return leave_gear(s);
        }
        s.c.esi = s.logic(0);
        return leave_gear(s);
    }
    s.cmp8(s.c.ebx, 1);
    if s.less() {
        let skid = s.r8(s.sp(0x0f))?;
        s.c.eax = s.c.eax & !0xff | skid;
        s.logic8(skid);
        if !s.zf() {
            return leave_gear(s);
        }
        return first_gear(s);
    }
    s.c.ebx = s.c.ebx as u8 as i8 as u32;
    s.c.eax = s.c.ebx;
    s.c.eax = s.times(s.c.eax, 0x44);
    s.push(s.c.edi)?;
    let gears = s.r32(def.wrapping_add(0x26c))?;
    s.c.eax = s.add(s.c.eax, gears);
    let gear = s.c.eax;
    s.c.edi = s.r8(object.wrapping_add(0x387))?;
    s.ss(0x0f_18bd, Cvtsi2ss, 1, s.c.edi)?;
    s.ssm(0x0f_18c1, MulSs, 1, time.wrapping_add(4))?;
    s.comm(0x0f_18c6, 1, gear.wrapping_add(0x30))?;
    'shift: {
        if s.not_above() {
            break 'shift;
        }
        s.comr(0x0f_18cc, 3, 0)?;
        if s.cf() {
            break 'shift;
        }
        s.comm(0x0f_18d1, 0, gear.wrapping_add(0x34))?;
        if s.not_above() {
            break 'shift;
        }
        s.c.esi = s.c.ebx.wrapping_add(1);
        s.cmp(s.c.esi, 1);
        if s.less() {
            s.c.esi = 1;
            break 'shift;
        }
        s.c.edi = s.r32(def.wrapping_add(0x268))?;
        s.c.edi = s.dec(s.c.edi);
        s.cmp(s.c.esi, s.c.edi);
        if !s.not_greater() {
            s.c.esi = s.c.edi;
        }
    }
    s.c.ecx = s.r8(object.wrapping_add(0x388))?;
    s.ss(0x0f_18fa, Cvtsi2ss, 1, s.c.ecx)?;
    s.ssm(0x0f_18fe, MulSs, 1, time.wrapping_add(4))?;
    s.comm(0x0f_1903, 1, gear.wrapping_add(0x3c))?;
    s.c.edi = s.pop()?;
    if s.not_above() {
        return leave_gear(s);
    }
    s.load(1, gear.wrapping_add(0x40))?;
    s.comr(0x0f_190f, 1, 0)?;
    if s.not_above() {
        return leave_gear(s);
    }
    // `test si, si`.
    s.logic(s.c.esi as u16 as i16 as u32);
    if s.not_greater() {
        return first_gear(s);
    }
    s.c.eax = s.c.ebx.wrapping_sub(1);
    s.cmp(s.c.eax, 1);
    if s.less() {
        return first_gear(s);
    }
    s.c.edx = s.r32(def.wrapping_add(0x268))?;
    s.c.esi = s.c.edx.wrapping_sub(1);
    s.cmp(s.c.eax, s.c.esi);
    if s.not_greater() {
        s.c.esi = s.c.eax;
    }
    leave_gear(s)
}

fn first_gear(s: &mut Op) -> Step {
    s.c.esi = 1;
    leave_gear(s)
}

/// `0f1933`: SI is the gear.
fn leave_gear(s: &mut Op) -> Step {
    s.c.eax = s.c.eax & !0xffff | s.c.esi & 0xffff;
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.ebx = s.pop()?;
    s.c.ecx = s.pop()?;
    s.ret(4)
}

// ---- 0f1950: engine update ----

fn update_engine(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x0f_19aa => {
            s.logic8(s.c.eax);
            s.load(1, s.sp(0x10))?;
            if !s.zf() {
                s.movaps(1, 2);
            }
            engine_gear(s)
        }
        0x0f_19ce => engine_target(s),
        0x0f_1beb => engine_speed(s),
        _ => {
            s.c.ecx = s.r32(s.sp(4))?;
            s.c.edx = s.r32(OBJECTS)?;
            s.c.edx = s.r32(s.c.edx.wrapping_add(0x44))?;
            s.c.eax = s.logic(s.c.ecx & 0xffff);
            s.c.eax = s.c.eax.wrapping_mul(3);
            s.push(s.c.ebp)?;
            s.push(s.c.esi)?;
            s.c.esi = s.r32(
                s.c.edx
                    .wrapping_add(s.c.eax.wrapping_mul(4))
                    .wrapping_add(8),
            )?;
            s.c.eax = s.r32(s.c.esi)?;
            s.c.edx = s.r32(TAGS)?;
            s.c.eax = s.logic(s.c.eax & 0xffff);
            s.c.eax = s.shl(s.c.eax, 4);
            s.c.ebp = s.r32(s.c.eax.wrapping_add(s.c.edx).wrapping_add(8))?;
            s.load(0, s.c.ebp.wrapping_add(0x264))?;
            s.comm(0x0f_1989, 0, EPSILON)?;
            if s.not_above() {
                return engine_leave(s);
            }
            let phase = s.r8(s.c.esi.wrapping_add(0x385))?;
            s.c.eax = s.c.eax & !0xff | phase;
            s.logic8(phase);
            s.clear(2);
            if !s.zf() {
                s.movaps(1, 2);
                return engine_gear(s);
            }
            s.c.eax = s.c.ecx;
            s.call(BRAKING, 0x0f_19aa)
        }
    }
}

/// `0f19b7`.
fn engine_gear(s: &mut Op) -> Step {
    s.c.ecx = s.r32(s.sp(0x0c))?;
    s.push(s.c.ebx)?;
    let gear = s.r8(s.c.esi.wrapping_add(0x38b))?;
    s.c.ebx = s.c.ebx & !0xff | gear;
    s.push(s.c.edi)?;
    s.c.edi = s.c.edi & !0xffff | u32::from(gear as u8 as i8 as u16);
    s.c.eax = s.c.edi;
    s.call(GEAR_POWER, 0x0f_19ce)
}

/// `0f19ce`: ease the throttle and choose the new gear.
fn engine_target(s: &mut Op) -> Step {
    let (object, def) = (s.c.esi, s.c.ebp);
    s.store(s.sp(0x18), 0)?;
    s.load(0, def.wrapping_add(0x264))?;
    s.ssm(0x0f_19dc, MulSs, 0, 0x45_dbc4)?;
    s.comm(0x0f_19e4, 0, object.wrapping_add(0x378))?;
    if s.not_above() {
        s.load(0, def.wrapping_add(0x264))?;
        s.ssm(0x0f_19f5, MulSs, 0, 0x43_ff08)?;
        s.load(3, object.wrapping_add(0x378))?;
        s.comr(0x0f_1a05, 3, 0)?;
        if s.not_above() {
            s.movaps(0, 3);
        }
    }
    let wanted = s.r16(s.sp(0x1c))?;
    s.c.edx = s.c.edx & !0xffff | wanted;
    s.cmp16(wanted, 0xfffe);
    let held = s.zf();
    s.ssm(0x0f_1a16, DivSs, 0, def.wrapping_add(0x264))?;
    let mut change = false;
    if !held {
        s.c.eax = s.logic(0);
        s.cmp8(s.c.ebx, 1);
        s.c.eax = u32::from(!s.less());
        s.c.ecx = s.logic(0);
        s.cmp16(wanted, 1);
        s.c.ecx = u32::from(!s.less());
        s.cmp(s.c.ecx, s.c.eax);
        change = !s.zf();
    }
    if change {
        s.c.eax = s.c.eax & !0xff | 1;
    } else {
        let v = s.logic8(0);
        s.c.eax = s.c.eax & !0xff | v;
    }
    s.c.ecx = s.r32(GAME_TIME)?;
    s.load(3, s.c.ecx.wrapping_add(4))?;
    s.ssm(0x0f_1a46, MulSs, 3, 0x45_e228)?;
    s.ssr(0x0f_1a4e, SubSs, 1, 0)?;
    s.ssr(0x0f_1a52, MulSs, 1, 3)?;
    s.ssm(0x0f_1a56, AddSs, 1, object.wrapping_add(0x380))?;
    s.comr(0x0f_1a5e, 2, 1)?;
    s.store(object.wrapping_add(0x380), 1)?;
    if !s.not_above() {
        s.movaps(1, 2);
    } else {
        s.load(2, ONE)?;
        s.comr(0x0f_1a73, 1, 2)?;
        if !s.not_above() {
            s.movaps(1, 2);
        }
    }
    s.logic8(s.c.eax);
    s.store(object.wrapping_add(0x380), 1)?;
    if !s.zf() {
        return engine_engage(s);
    }
    s.cmp8(s.c.ebx, 0xff);
    if s.zf() {
        s.cmp16(s.c.edx, s.c.edi);
        if !s.zf() {
            return engine_engage(s);
        }
    }
    s.cmp8(s.r8(object.wrapping_add(0x38c))?, 0xfe);
    let mut settled = s.zf();
    if settled {
        s.cmp16(s.c.edx, s.c.edi);
        settled = s.zf();
    }
    if settled {
        engine_hold(s)
    } else {
        engine_shift(s)
    }
}

/// `0f1aaf`: in the wanted gear.
fn engine_hold(s: &mut Op) -> Step {
    let (object, def) = (s.c.esi, s.c.ebp);
    s.c.eax = s.r8(object.wrapping_add(0x386))?;
    s.c.eax = s.inc(s.c.eax);
    s.cmp(s.c.eax, 0xff);
    s.w8(object.wrapping_add(0x385), 0)?;
    if !s.not_greater() {
        s.c.eax = 0xff;
    }
    s.logic8(s.c.ebx);
    let negative = s.c.eflags & 0x80 != 0;
    s.w8(object.wrapping_add(0x386), s.c.eax)?;
    if negative {
        return engine_drive(s);
    }
    s.c.ecx = s.r32(def.wrapping_add(0x26c))?;
    s.c.eax = s.c.ebx as u8 as i8 as u32;
    s.c.eax = s.times(s.c.eax, 0x44);
    s.c.eax = s.add(s.c.eax, s.c.ecx);
    let gear = s.c.eax;
    s.comm(0x0f_1ae6, 0, gear.wrapping_add(0x34))?;
    if s.not_above() {
        s.w8(object.wrapping_add(0x387), 0)?;
    } else {
        s.c.ecx = s.r8(object.wrapping_add(0x387))?;
        s.c.ecx = s.inc(s.c.ecx);
        s.cmp(s.c.ecx, 0xff);
        if !s.not_greater() {
            s.c.ecx = 0xff;
        }
        s.w8(object.wrapping_add(0x387), s.c.ecx)?;
    }
    s.load(1, gear.wrapping_add(0x40))?;
    s.comr(0x0f_1b15, 1, 0)?;
    if s.not_above() {
        s.w8(object.wrapping_add(0x388), 0)?;
        return engine_drive(s);
    }
    s.c.eax = s.r8(object.wrapping_add(0x388))?;
    s.c.eax = s.inc(s.c.eax);
    s.cmp(s.c.eax, 0xff);
    if !s.not_greater() {
        s.c.eax = 0xff;
    }
    s.w8(object.wrapping_add(0x388), s.c.eax)?;
    engine_drive(s)
}

/// `0f1b3d`: count up to the shift.
fn engine_shift(s: &mut Op) -> Step {
    let object = s.c.esi;
    s.c.eax = s.r16(s.c.ecx.wrapping_add(2))? as u16 as i16 as u32;
    s.ss(0x0f_1b41, Cvtsi2ss, 0, s.c.eax)?;
    s.ssm(0x0f_1b45, MulSs, 0, 0x45_dc1c)?;
    s.store(s.sp(0x1c), 0)?;
    s.load(0, s.sp(0x1c))?;
    s.c.eax = s.sse(0x0f_1b59, Cvttss2si, 0, s.low(0))? as u32;
    s.cmp(s.c.eax, 1);
    if s.not_greater() {
        s.c.eax = 1;
    }
    let phase = s.r8(object.wrapping_add(0x385))?;
    s.c.ecx = s.c.ecx & !0xff | phase;
    s.logic8(phase);
    if s.zf() {
        s.w8(object.wrapping_add(0x38c), s.c.edx)?;
        s.w8(object.wrapping_add(0x385), 1)?;
        return engine_drive(s);
    }
    s.c.edx = phase;
    s.cmp(s.c.edx, s.c.eax);
    if s.zf() {
        let next = s.r8(object.wrapping_add(0x38c))?;
        s.c.eax = s.c.eax & !0xff | next;
        s.w8(object.wrapping_add(0x38b), next)?;
        return engine_reset(s);
    }
    let next = s.inc8(phase);
    s.c.ecx = s.c.ecx & !0xff | next;
    s.w8(object.wrapping_add(0x385), next)?;
    engine_drive(s)
}

/// `0f1b9f`: take the wanted gear at once.
fn engine_engage(s: &mut Op) -> Step {
    s.w8(s.c.esi.wrapping_add(0x38b), s.c.edx)?;
    engine_reset(s)
}

/// `0f1ba5`.
fn engine_reset(s: &mut Op) -> Step {
    let object = s.c.esi;
    s.w8(object.wrapping_add(0x38c), 0xfe)?;
    for offset in [0x386, 0x387, 0x385, 0x388] {
        s.w8(object.wrapping_add(offset), 0)?;
    }
    engine_drive(s)
}

/// `0f1bc8`: the gear's torque, unless in reverse.
fn engine_drive(s: &mut Op) -> Step {
    let object = s.c.esi;
    let gear = s.r8(object.wrapping_add(0x38b))?;
    s.c.eax = s.c.eax & !0xff | gear;
    s.logic8(gear);
    if s.c.eflags & 0x80 != 0 {
        s.load(0, object.wrapping_add(0x378))?;
        s.ssm(0x0f_1c63, MulSs, 0, 0x45_ddac)?;
        s.c.edi = s.pop()?;
        s.store(object.wrapping_add(0x378), 0)?;
        s.c.ebx = s.pop()?;
        return engine_leave(s);
    }
    s.c.ecx = s.r32(object.wrapping_add(0x378))?;
    s.c.ebx = s.r32(s.sp(0x14))?;
    s.c.edx = s.c.edx & !0xffff | u32::from(gear as u8 as i8 as u16);
    s.push(s.c.ecx)?;
    s.push(s.c.edx)?;
    s.call(GEAR_TORQUE, 0x0f_1beb)
}

/// `0f1beb`: integrate the engine speed.
fn engine_speed(s: &mut Op) -> Step {
    let (object, def) = (s.c.esi, s.c.ebp);
    s.load(1, object.wrapping_add(0x37c))?;
    s.ssm(0x0f_1bf3, MulSs, 1, s.sp(0x18))?;
    s.c.eax = s.r32(GAME_TIME)?;
    s.ssr(0x0f_1bfe, AddSs, 1, 0)?;
    s.ssm(0x0f_1c02, DivSs, 1, def.wrapping_add(0x260))?;
    s.ssm(0x0f_1c0a, MulSs, 1, s.c.eax.wrapping_add(4))?;
    s.ssm(0x0f_1c0f, AddSs, 1, object.wrapping_add(0x378))?;
    s.store(object.wrapping_add(0x378), 1)?;
    s.load(0, def.wrapping_add(0x264))?;
    s.ssm(0x0f_1c27, MulSs, 0, 0x45_dc1c)?;
    s.comr(0x0f_1c2f, 0, 1)?;
    let mut clamp = !s.not_above();
    if !clamp {
        s.load(0, def.wrapping_add(0x264))?;
        s.ssm(0x0f_1c3c, MulSs, 0, 0x45_dff0)?;
        s.comr(0x0f_1c44, 1, 0)?;
        clamp = !s.not_above();
    }
    s.c.edi = s.pop()?;
    if clamp {
        s.store(object.wrapping_add(0x378), 0)?;
        s.c.ebx = s.pop()?;
    } else {
        s.c.ebx = s.pop()?;
        s.movaps(0, 1);
        s.store(object.wrapping_add(0x378), 0)?;
    }
    engine_leave(s)
}

fn engine_leave(s: &mut Op) -> Step {
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.ret(0x0c)
}

// ---- 0f1c80: after physics ----

fn post_physics_engine(s: &mut Op, _: u32) -> Step {
    s.c.ecx = s.r32(OBJECTS)?;
    s.c.ecx = s.r32(s.c.ecx.wrapping_add(0x44))?;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.eax = s.c.eax.wrapping_mul(3);
    s.push(s.c.esi)?;
    s.c.esi = s.r32(
        s.c.ecx
            .wrapping_add(s.c.eax.wrapping_mul(4))
            .wrapping_add(8),
    )?;
    s.c.eax = s.r32(s.c.edx.wrapping_add(0x70))?;
    s.w32(s.c.esi.wrapping_add(0x37c), s.c.eax)?;
    s.c.ecx = s.r32(s.c.edx.wrapping_add(4))?;
    s.c.ecx = s.r32(s.c.ecx.wrapping_add(0x44))?;
    s.c.eax = s.logic(0);
    s.logic(s.c.ecx);
    if !s.not_greater() {
        s.c.edx = s.add(s.c.edx, 0xb90);
        loop {
            s.cmp8(s.r8(s.c.edx)?, 0);
            if !s.zf() {
                s.c.esi = s.pop()?;
                return s.ret(0);
            }
            s.c.eax = s.inc(s.c.eax);
            s.c.edx = s.add(s.c.edx, 0xd8);
            s.cmp(s.c.eax, s.c.ecx);
            if !s.less() {
                break;
            }
        }
    }
    s.w8(s.c.esi.wrapping_add(0x387), 0)?;
    s.c.esi = s.pop()?;
    s.ret(0)
}

// ---- 0f42f0 and 0f4250: tricks ----

/// The trick's duration for its mode in CL: retail's `jbe` chain.
fn trick_length(s: &mut Op, x: usize) -> Fault<bool> {
    s.cmp8(s.c.ecx, 2);
    if s.not_above() {
        s.load(x, 0x46_78c0)?;
        return Ok(true);
    }
    s.cmp8(s.c.ecx, 3);
    if s.zf() {
        s.load(x, 0x46_78bc)?;
        return Ok(true);
    }
    Ok(false)
}

fn is_running_trick(s: &mut Op, _: u32) -> Step {
    s.c.ecx = s.r32(OBJECTS)?;
    s.c.edx = s.r32(s.c.ecx.wrapping_add(0x44))?;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.eax = s.c.eax.wrapping_mul(3);
    s.c.ecx = s.r32(
        s.c.edx
            .wrapping_add(s.c.eax.wrapping_mul(4))
            .wrapping_add(8),
    )?;
    let mode = s.r8(s.c.ecx.wrapping_add(0x350))?;
    s.c.edx = s.c.edx & !0xff | mode;
    let zero = s.logic8(0);
    s.c.eax = s.c.eax & !0xff | zero;
    s.logic8(mode);
    if s.zf() {
        return s.ret(0);
    }
    s.c.eax = s.r8(s.c.ecx.wrapping_add(0x351))?;
    let mode = s.r8(s.c.ecx.wrapping_add(0x350))?;
    s.c.ecx = s.c.ecx & !0xff | mode;
    s.logic8(mode);
    let idle = s.zf();
    s.c.edx = s.r32(GAME_TIME)?;
    s.ss(0x0f_4326, Cvtsi2ss, 1, s.c.eax)?;
    s.ssm(0x0f_432a, MulSs, 1, s.c.edx.wrapping_add(4))?;
    if idle || !trick_length(s, 0)? {
        s.clear(0);
    }
    s.comr(0x0f_4352, 0, 1)?;
    if s.not_above() {
        let v = s.logic8(0);
        s.c.eax = s.c.eax & !0xff | v;
    } else {
        s.c.eax = s.c.eax & !0xff | 1;
    }
    s.ret(0)
}

fn trick_fraction(s: &mut Op, _: u32) -> Step {
    s.c.ecx = s.r32(OBJECTS)?;
    s.c.edx = s.r32(s.c.ecx.wrapping_add(0x44))?;
    s.clear(0);
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.eax = s.c.eax.wrapping_mul(3);
    s.c.eax = s.r32(
        s.c.edx
            .wrapping_add(s.c.eax.wrapping_mul(4))
            .wrapping_add(8),
    )?;
    s.c.ecx = s.r8(s.c.eax.wrapping_add(0x351))?;
    s.c.edx = s.r32(GAME_TIME)?;
    s.ss(0x0f_4275, Cvtsi2ss, 1, s.c.ecx)?;
    let mode = s.r8(s.c.eax.wrapping_add(0x350))?;
    s.c.ecx = s.c.ecx & !0xff | mode;
    s.logic8(mode);
    let idle = s.zf();
    s.ssm(0x0f_4281, MulSs, 1, s.c.edx.wrapping_add(4))?;
    if idle || !trick_length(s, 2)? {
        s.movaps(2, 0);
    }
    s.comr(0x0f_42a9, 2, 1)?;
    if s.not_above() {
        return s.ret(0);
    }
    let mode = s.r8(s.c.eax.wrapping_add(0x350))?;
    s.c.eax = s.c.eax & !0xff | mode;
    s.cmp8(mode, 1);
    let mut eased = s.zf();
    if !eased {
        s.cmp8(mode, 2);
        eased = s.zf();
    }
    if eased {
        s.ssr(0x0f_42c8, DivSs, 1, 2)?;
        s.load(2, ONE)?;
        s.movaps(0, 2);
        s.ssr(0x0f_42d7, SubSs, 0, 1)?;
        s.movaps(1, 0);
        s.ssr(0x0f_42de, MulSs, 1, 0)?;
        s.ssr(0x0f_42e2, SubSs, 2, 1)?;
        s.movaps(0, 2);
    } else {
        s.ssr(0x0f_42bc, DivSs, 1, 2)?;
        s.movaps(0, 1);
        s.ssr(0x0f_42c3, MulSs, 0, 0)?;
    }
    s.ret(0)
}

// ---- 0f4360: which trick to start ----

fn new_trick_type(s: &mut Op, pc: u32) -> Step {
    if pc == 0x0f_440a {
        return trick_angle(s);
    }
    s.push(s.c.ecx)?;
    s.c.ecx = s.r32(OBJECTS)?;
    s.c.edx = s.r32(s.c.ecx.wrapping_add(0x44))?;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.eax = s.c.eax.wrapping_mul(3);
    s.c.eax = s.r32(
        s.c.edx
            .wrapping_add(s.c.eax.wrapping_mul(4))
            .wrapping_add(8),
    )?;
    let flags = s.r8(s.c.eax.wrapping_add(0x348))?;
    s.c.ecx = s.c.ecx & !0xff | flags;
    s.push(s.c.esi)?;
    s.c.ecx = s.c.ecx & !0xff | flags >> 3;
    s.c.esi = s.logic(0);
    s.logic8(flags >> 3 & 1);
    if s.zf() {
        return no_trick(s);
    }
    s.c.ecx = s.r32(s.c.eax.wrapping_add(0x148))?;
    s.logic8(s.c.ecx >> 8 & 8);
    if !s.zf() {
        return no_trick(s);
    }
    let object = s.c.eax;
    s.load(1, object.wrapping_add(0x1b0))?;
    s.clear(0);
    s.comr(0x0f_43a5, 1, 0)?;
    if s.cf() {
        s.movaps(1, 0);
        s.ssm(0x0f_43af, SubSs, 1, object.wrapping_add(0x1b0))?;
    }
    s.load(2, object.wrapping_add(0x1b4))?;
    s.comr(0x0f_43bf, 2, 0)?;
    if s.cf() {
        s.ssm(0x0f_43c9, SubSs, 0, object.wrapping_add(0x1b4))?;
    } else {
        s.movaps(0, 2);
    }
    s.comm(0x0f_43d1, 1, 0x45_dc2c)?;
    if s.not_above() {
        s.comm(0x0f_43da, 0, 0x45_dd1c)?;
        if s.not_above() {
            return no_trick(s);
        }
    }
    s.x87m(
        0x0f_43e7,
        &[0xd9, 0x80, 0xb4, 1, 0, 0],
        object.wrapping_add(0x1b4),
    )?;
    s.x87m(
        0x0f_43ed,
        &[0xd9, 0x80, 0xb0, 1, 0, 0],
        object.wrapping_add(0x1b0),
    )?;
    s.fpu(0x0f_43f3, &[0xd9, 0xf3])?;
    s.x87m(0x0f_43f5, &[0xd9, 0x54, 0x24, 4], s.sp(4))?;
    s.x87m(0x0f_43f9, &[0xd8, 5, 0x90, 0xe0, 0x45, 0], 0x45_e090)?;
    s.x87m(0x0f_43ff, &[0xdd, 5, 0x88, 0xe0, 0x45, 0], 0x45_e088)?;
    s.call(FLOAT_MOD, 0x0f_440a)
}

/// `0f440a`: the quadrant of the wrapped stick angle.
fn trick_angle(s: &mut Op) -> Step {
    s.load(3, 0x45_e084)?;
    s.x87m(0x0f_4412, &[0xd9, 0x54, 0x24, 4], s.sp(4))?;
    s.x87m(0x0f_4416, &[0xd9, 5, 0x84, 0xe0, 0x45, 0], 0x45_e084)?;
    s.load(0, s.sp(4))?;
    s.fpu(0x0f_4422, &[0xdf, 0xf1])?;
    s.fpu(0x0f_4424, &[0xdd, 0xd8])?;
    if s.not_above() {
        s.load(2, 0x45_e080)?;
        s.comr(0x0f_4435, 0, 2)?;
        if s.not_above() {
            s.movaps(2, 0);
        }
    } else {
        s.movaps(2, 3);
    }
    s.compare(0x0f_443d, Ucomiss, 2, s.low(0))?;
    s.parity_of_compare();
    if !s.pf() {
        return trick(s, 3);
    }
    s.load(1, 0x45_e07c)?;
    s.comr(0x0f_4456, 1, 0)?;
    if !s.not_above() {
        return no_trick(s);
    }
    s.comm(0x0f_445b, 0, 0x45_e078)?;
    if !s.not_above() {
        return no_trick(s);
    }
    s.clear(1);
    s.comr(0x0f_4467, 1, 0)?;
    if s.not_above() {
        s.comr(0x0f_446c, 0, 3)?;
        s.movaps(1, 3);
        if s.not_above() {
            s.movaps(1, 0);
        }
    }
    s.compare(0x0f_4477, Ucomiss, 1, s.low(0))?;
    s.parity_of_compare();
    if !s.pf() {
        return trick(s, 1);
    }
    trick(s, 2)
}

fn trick(s: &mut Op, kind: u32) -> Step {
    s.c.eax = kind;
    s.c.esi = s.pop()?;
    s.c.ecx = s.pop()?;
    s.ret(0)
}

fn no_trick(s: &mut Op) -> Step {
    s.c.eax = s.c.esi;
    s.c.esi = s.pop()?;
    s.c.ecx = s.pop()?;
    s.ret(0)
}

// ---- 0f44a0: trick reference frame and rotation ----

fn trick_rotation(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x0f_44c8 => trick_frame(s),
        0x0f_4581 => trick_turn(s),
        _ => {
            s.push(s.c.ecx)?;
            s.c.edx = s.r32(OBJECTS)?;
            s.c.edx = s.r32(s.c.edx.wrapping_add(0x44))?;
            s.push(s.c.ebx)?;
            s.push(s.c.ebp)?;
            s.c.ebp = s.r32(s.sp(0x14))?;
            s.push(s.c.esi)?;
            s.c.esi = s.c.ecx;
            s.c.ecx = s.logic(s.c.eax & 0xffff);
            s.c.ecx = s.c.ecx.wrapping_mul(3);
            s.c.ebx = s.r32(
                s.c.edx
                    .wrapping_add(s.c.ecx.wrapping_mul(4))
                    .wrapping_add(8),
            )?;
            s.push(s.c.edi)?;
            s.call(TRICK_FRACTION, 0x0f_44c8)
        }
    }
}

fn trick_frame(s: &mut Op) -> Step {
    s.comm(0x0f_44c8, 0, ZERO)?;
    s.store(s.sp(0x10), 0)?;
    s.w8(s.sp(0x1c), 1)?;
    if s.not_above() {
        s.w8(s.sp(0x1c), 0)?;
    }
    let out = s.c.esi;
    s.c.eax = s.c.ebx.wrapping_add(0x150);
    s.c.edx = s.r32(s.c.eax)?;
    s.c.edi = out.wrapping_add(0x18);
    s.c.ecx = out;
    s.w32(s.c.ecx, s.c.edx)?;
    s.c.edx = s.r32(s.c.eax.wrapping_add(4))?;
    s.w32(s.c.ecx.wrapping_add(4), s.c.edx)?;
    s.c.eax = s.r32(s.c.eax.wrapping_add(8))?;
    s.w32(s.c.ecx.wrapping_add(8), s.c.eax)?;
    s.c.ecx = s.r32(0x46_87b0)?;
    s.c.eax = s.r32(s.c.ecx)?;
    s.load(2, out.wrapping_add(4))?;
    s.load(3, out.wrapping_add(8))?;
    s.c.edx = s.c.edi;
    s.w32(s.c.edx, s.c.eax)?;
    s.c.eax = s.r32(s.c.ecx.wrapping_add(4))?;
    s.w32(s.c.edx.wrapping_add(4), s.c.eax)?;
    s.c.ecx = s.r32(s.c.ecx.wrapping_add(8))?;
    s.w32(s.c.edx.wrapping_add(8), s.c.ecx)?;
    let up = s.c.edi;
    s.load(0, up.wrapping_add(4))?;
    s.ssm(0x0f_4523, MulSs, 0, out.wrapping_add(4))?;
    s.load(1, up.wrapping_add(8))?;
    s.ssm(0x0f_452d, MulSs, 1, out.wrapping_add(8))?;
    s.ssr(0x0f_4532, AddSs, 0, 1)?;
    s.load(1, up)?;
    s.ssm(0x0f_453a, MulSs, 1, out)?;
    s.ssr(0x0f_453e, AddSs, 0, 1)?;
    s.load(1, out)?;
    s.ssr(0x0f_4546, MulSs, 1, 0)?;
    s.ssr(0x0f_454a, MulSs, 2, 0)?;
    s.ssr(0x0f_454e, MulSs, 3, 0)?;
    for (i, x, pc) in [(0, 1, 0x0f_4556), (4, 2, 0x0f_4563), (8, 3, 0x0f_4571)] {
        s.load(0, up.wrapping_add(i))?;
        s.ssr(pc, SubSs, 0, x)?;
        if i == 8 {
            s.c.eax = up;
        }
        s.store(up.wrapping_add(i), 0)?;
    }
    s.call(NORMALIZE, 0x0f_4581)
}

fn trick_turn(s: &mut Op) -> Step {
    let (out, up) = (s.c.esi, s.c.edi);
    s.clear(2);
    s.compare(0x0f_4584, Ucomiss, 0, s.low(2))?;
    s.parity_of_compare();
    if !s.pf() {
        s.c.edx = s.r32(0x46_87a8)?;
        s.c.ecx = s.r32(s.c.edx)?;
        s.c.eax = up;
        s.w32(s.c.eax, s.c.ecx)?;
        s.c.ecx = s.r32(s.c.edx.wrapping_add(4))?;
        s.w32(s.c.eax.wrapping_add(4), s.c.ecx)?;
        s.c.edx = s.r32(s.c.edx.wrapping_add(8))?;
        s.w32(s.c.eax.wrapping_add(8), s.c.edx)?;
    }
    s.load(0, up)?;
    s.load(1, out)?;
    s.ssm(0x0f_45ad, MulSs, 1, up.wrapping_add(4))?;
    s.ssm(0x0f_45b2, MulSs, 0, out.wrapping_add(4))?;
    s.load(3, out.wrapping_add(8))?;
    s.ssm(0x0f_45bc, MulSs, 3, up)?;
    s.load(4, up.wrapping_add(8))?;
    s.ssm(0x0f_45c5, MulSs, 4, out.wrapping_add(4))?;
    let running = s.r8(s.sp(0x1c))?;
    s.c.edx = s.c.edx & !0xff | running;
    s.logic8(running);
    let idle = s.zf();
    s.ssr(0x0f_45d0, SubSs, 0, 1)?;
    s.load(1, up.wrapping_add(8))?;
    s.ssm(0x0f_45d9, MulSs, 1, out)?;
    s.ssr(0x0f_45dd, SubSs, 1, 3)?;
    s.load(3, out.wrapping_add(8))?;
    s.ssm(0x0f_45e6, MulSs, 3, up.wrapping_add(4))?;
    s.ssr(0x0f_45eb, SubSs, 3, 4)?;
    s.store(out.wrapping_add(0x0c), 3)?;
    s.store(out.wrapping_add(0x10), 1)?;
    s.store(out.wrapping_add(0x14), 0)?;
    s.c.edi = s.c.ebp;
    s.c.ecx = 9;
    if idle {
        s.c.esi = s.r32(s.sp(0x18))?;
        s.c.esi = s.add(s.c.esi, 0x0c);
        s.copy_dwords()?;
        s.c.edi = s.pop()?;
        s.c.esi = s.pop()?;
        s.c.ebp = s.pop()?;
        return trick_end(s);
    }
    s.x87m(0x0f_460b, &[0xd9, 0x44, 0x24, 0x10], s.sp(0x10))?;
    s.copy_dwords()?;
    s.c.eax = s.r8(s.c.ebx.wrapping_add(0x350))?;
    let v = s.c.ebp;
    let at = |i: u32| v.wrapping_add(i);
    s.c.eax = s.dec(s.c.eax);
    let mode_one = s.zf();
    let mut mode_two = false;
    if !mode_one {
        s.c.eax = s.dec(s.c.eax);
        mode_two = s.zf();
    }
    if !mode_one && !mode_two {
        // Mode 3: a roll about the forward axis.
        s.x87m(0x0f_4622, &[0xd8, 0x0d, 0x7c, 0xf1, 0x43, 0], 0x43_f17c)?;
        s.movaps(0, 2);
        s.ssm(0x0f_462b, SubSs, 0, at(0))?;
        s.movaps(1, 2);
        s.fpu(0x0f_4633, &[0xd9, 0xc0])?;
        s.ssm(0x0f_4635, SubSs, 1, at(4))?;
        s.fpu(0x0f_463a, &[0xd9, 0xfe])?;
        s.ssm(0x0f_463c, SubSs, 2, at(8))?;
        s.x87m(0x0f_4641, &[0xd9, 0x5c, 0x24, 0x1c], s.sp(0x1c))?;
        s.fpu(0x0f_4645, &[0xd9, 0xff])?;
        s.x87m(0x0f_4647, &[0xd9, 0x5c, 0x24, 0x18], s.sp(0x18))?;
        s.x87m(0x0f_464b, &[0xd9, 0x44, 0x24, 0x18], s.sp(0x18))?;
        s.load(4, s.sp(0x18))?;
        s.x87m(0x0f_4655, &[0xd8, 0x4d, 0], at(0))?;
        s.movaps(5, 4);
        for (row, pc) in [(0, 0x0f_465b), (1, 0x0f_4667), (2, 0x0f_467a)] {
            trick_row(s, row, pc)?;
        }
        s.ssm(0x0f_468d, MulSs, 5, at(0x18))?;
    } else {
        // Modes 1 and 2: a pitch, the loop either way round.
        if mode_two {
            s.x87m(0x0f_4694, &[0xd8, 0x0d, 0x24, 0xe2, 0x45, 0], 0x45_e224)?;
            s.x87m(0x0f_469a, &[0xd8, 0x25, 0x20, 0xe2, 0x45, 0], 0x45_e220)?;
        } else {
            s.x87m(0x0f_46a2, &[0xd8, 0x0d, 0x24, 0xe2, 0x45, 0], 0x45_e224)?;
            s.x87m(0x0f_46a8, &[0xd8, 0x2d, 0x20, 0xe2, 0x45, 0], 0x45_e220)?;
        }
        s.fpu(0x0f_46ae, &[0xd9, 0xc0])?;
        s.load(0, at(0x20))?;
        s.fpu(0x0f_46b5, &[0xd9, 0xff])?;
        s.load(1, at(0x1c))?;
        s.ssm(0x0f_46bc, MulSs, 1, at(8))?;
        s.ssm(0x0f_46c1, MulSs, 0, at(4))?;
        s.load(2, at(0x20))?;
        s.ssm(0x0f_46cb, MulSs, 2, at(0))?;
        s.load(3, at(0x18))?;
        s.ssm(0x0f_46d5, MulSs, 3, at(4))?;
        s.load(5, at(0x18))?;
        s.ssr(0x0f_46df, SubSs, 0, 1)?;
        s.load(1, at(0x18))?;
        s.ssm(0x0f_46e8, MulSs, 1, at(8))?;
        s.ssr(0x0f_46ed, SubSs, 1, 2)?;
        s.load(2, at(0x1c))?;
        s.ssm(0x0f_46f6, MulSs, 2, at(0))?;
        s.ssr(0x0f_46fb, SubSs, 2, 3)?;
        s.x87m(0x0f_46ff, &[0xd9, 0x5c, 0x24, 0x18], s.sp(0x18))?;
        s.load(4, s.sp(0x18))?;
        s.fpu(0x0f_4709, &[0xd9, 0xfe])?;
        s.ssr(0x0f_470b, MulSs, 5, 4)?;
        s.x87m(0x0f_470f, &[0xd9, 0x5c, 0x24, 0x1c], s.sp(0x1c))?;
    }
    s.load(3, s.sp(0x1c))?;
    s.ssr(0x0f_4719, MulSs, 0, 3)?;
    s.ssr(0x0f_471d, AddSs, 0, 5)?;
    s.store(at(0x18), 0)?;
    s.load(0, at(0x1c))?;
    s.ssr(0x0f_472b, MulSs, 1, 3)?;
    s.ssr(0x0f_472f, MulSs, 0, 4)?;
    s.ssr(0x0f_4733, AddSs, 0, 1)?;
    s.store(at(0x1c), 0)?;
    s.load(0, at(0x20))?;
    s.ssr(0x0f_4741, MulSs, 2, 3)?;
    s.ssr(0x0f_4745, MulSs, 0, 4)?;
    s.ssr(0x0f_4749, AddSs, 0, 2)?;
    s.store(at(0x20), 0)?;
    s.load(0, at(0x18))?;
    s.load(1, at(0x1c))?;
    s.ssm(0x0f_475c, MulSs, 1, at(0))?;
    s.ssm(0x0f_4761, MulSs, 0, at(4))?;
    s.load(2, at(0x18))?;
    s.ssm(0x0f_476b, MulSs, 2, at(8))?;
    s.load(3, at(0x20))?;
    s.ssm(0x0f_4775, MulSs, 3, at(4))?;
    s.ssr(0x0f_477a, SubSs, 0, 1)?;
    s.load(1, at(0x20))?;
    s.ssm(0x0f_4783, MulSs, 1, at(0))?;
    s.ssr(0x0f_4788, SubSs, 1, 2)?;
    s.load(2, at(0x1c))?;
    s.ssm(0x0f_4791, MulSs, 2, at(8))?;
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.ssr(0x0f_4798, SubSs, 2, 3)?;
    s.store(at(0x0c), 2)?;
    s.store(at(0x10), 1)?;
    s.store(at(0x14), 0)?;
    s.c.ebp = s.pop()?;
    trick_end(s)
}

/// One row of the roll: v[i] = cos * v[i] + sin * v[6 + i]. The first row's
/// cosine term is already on the stack.
fn trick_row(s: &mut Op, row: u8, pc: u32) -> Fault {
    let v = s.c.ebp;
    let (own, other) = (row * 4, 0x18 + row * 4);
    let at = |offset: u8| v.wrapping_add(offset.into());
    s.x87m(pc, &[0xd9, 0x44, 0x24, 0x1c], s.sp(0x1c))?;
    s.x87m(pc + 4, &[0xd8, 0x4d, other], at(other))?;
    let mut next = pc + 7;
    if row != 0 {
        s.x87m(next, &[0xd9, 0x44, 0x24, 0x18], s.sp(0x18))?;
        s.x87m(next + 4, &[0xd8, 0x4d, own], at(own))?;
        next += 7;
    }
    s.fpu(next, &[0xde, 0xc1])?;
    s.x87m(next + 2, &[0xd9, 0x5d, own], at(own))
}

fn trick_end(s: &mut Op) -> Step {
    s.c.eax = s.c.eax & !0xff | s.c.edx & 0xff;
    s.c.ebx = s.pop()?;
    s.c.ecx = s.pop()?;
    s.ret(8)
}

// ---- 0f5bf0 and 0f5d70: braking ----

fn update_braking(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x0f_5c58 => {
            s.c.eax = s.sp(4);
            s.call(NORMALIZE, 0x0f_5c61)
        }
        0x0f_5c61 => {
            let object = s.c.esi;
            s.comm(0x0f_5c61, 0, ONE)?;
            if s.not_above() {
                return braking_over(s);
            }
            s.clear(0);
            s.comm(0x0f_5c6d, 0, object.wrapping_add(0x1b0))?;
            let reversing = !s.not_above();
            if !reversing {
                s.load(1, object.wrapping_add(0x1b0))?;
                s.comr(0x0f_5cb9, 1, 0)?;
                if s.not_above() {
                    return braking_over(s);
                }
            }
            s.load(1, object.wrapping_add(0x74))?;
            s.ssm(
                if reversing { 0x0f_5c7b } else { 0x0f_5cc3 },
                MulSs,
                1,
                s.sp(8),
            )?;
            s.load(2, object.wrapping_add(0x78))?;
            s.ssm(
                if reversing { 0x0f_5c86 } else { 0x0f_5cce },
                MulSs,
                2,
                s.sp(0x0c),
            )?;
            s.ssr(if reversing { 0x0f_5c8c } else { 0x0f_5cd4 }, AddSs, 1, 2)?;
            if reversing {
                s.load(2, object.wrapping_add(0x70))?;
                s.ssm(0x0f_5c95, MulSs, 2, s.sp(4))?;
                s.ssr(0x0f_5c9b, AddSs, 1, 2)?;
                s.comr(0x0f_5c9f, 1, 0)?;
            } else {
                s.load(2, s.sp(4))?;
                s.ssm(0x0f_5cde, MulSs, 2, object.wrapping_add(0x70))?;
                s.ssr(0x0f_5ce3, AddSs, 1, 2)?;
                s.comr(0x0f_5ce7, 0, 1)?;
            }
            if s.not_above() {
                braking_over(s)
            } else {
                braking_count(s)
            }
        }
        _ => {
            s.c.ecx = s.r32(OBJECTS)?;
            s.c.ecx = s.r32(s.c.ecx.wrapping_add(0x44))?;
            s.c.eax = s.c.edx;
            s.c.eax = s.logic(s.c.eax & 0xffff);
            s.c.eax = s.c.eax.wrapping_mul(3);
            s.c.esp = s.sub(s.c.esp, 0x0c);
            s.push(s.c.esi)?;
            s.c.esi = s.r32(
                s.c.ecx
                    .wrapping_add(s.c.eax.wrapping_mul(4))
                    .wrapping_add(8),
            )?;
            s.c.eax = s.r32(s.c.esi)?;
            s.c.ecx = s.r32(TAGS)?;
            s.c.eax = s.logic(s.c.eax & 0xffff);
            s.c.eax = s.shl(s.c.eax, 4);
            s.c.eax = s.r32(s.c.eax.wrapping_add(s.c.ecx).wrapping_add(8))?;
            s.cmp16(s.r16(s.c.eax.wrapping_add(0x1f0))?, 1);
            if !s.zf() {
                return braking_over(s);
            }
            let flags = s.r8(s.c.esi.wrapping_add(0x148))?;
            s.logic8(flags & 2);
            if !s.zf() {
                return braking_count(s);
            }
            s.load(0, s.c.esi.wrapping_add(0x1b0))?;
            let zero = s.r32(ZERO)?;
            s.compare(0x0f_5c3e, Ucomiss, 0, zero)?;
            s.parity_of_compare();
            if !s.pf() {
                return braking_over(s);
            }
            s.push(0)?;
            s.c.ecx = s.sp(8);
            s.c.eax = s.c.edx;
            s.call(ROOT_VELOCITY, 0x0f_5c58)
        }
    }
}

fn braking_over(s: &mut Op) -> Step {
    s.c.eax = s.logic(0);
    braking_store(s)
}

fn braking_count(s: &mut Op) -> Step {
    s.c.eax = s.r8(s.c.esi.wrapping_add(0x384))?;
    s.c.eax = s.inc(s.c.eax);
    s.cmp(s.c.eax, 0xfe);
    if !s.not_greater() {
        s.c.eax = 0xfe;
    }
    braking_store(s)
}

fn braking_store(s: &mut Op) -> Step {
    s.w8(s.c.esi.wrapping_add(0x384), s.c.eax)?;
    s.c.esi = s.pop()?;
    s.c.esp = s.add(s.c.esp, 0x0c);
    s.ret(0)
}

fn is_braking(s: &mut Op, _: u32) -> Step {
    s.c.ecx = s.r32(OBJECTS)?;
    s.c.edx = s.r32(s.c.ecx.wrapping_add(0x44))?;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.eax = s.c.eax.wrapping_mul(3);
    s.c.ecx = s.r32(
        s.c.edx
            .wrapping_add(s.c.eax.wrapping_mul(4))
            .wrapping_add(8),
    )?;
    let ticks = s.r8(s.c.ecx.wrapping_add(0x384))?;
    s.c.eax = s.c.eax & !0xff | ticks;
    s.logic8(ticks);
    let mut braking = false;
    if !s.zf() {
        s.c.edx = s.r32(GAME_TIME)?;
        s.load(1, 0x45_dbbc)?;
        s.c.eax = ticks;
        s.ss(0x0f_5da0, Cvtsi2ss, 0, s.c.eax)?;
        s.ssm(0x0f_5da4, MulSs, 0, s.c.edx.wrapping_add(4))?;
        s.comr(0x0f_5da9, 1, 0)?;
        braking = !s.not_above();
        if !braking {
            let flags = s.r8(s.c.ecx.wrapping_add(0x148))?;
            s.logic8(flags & 2);
            braking = !s.zf();
        }
    }
    s.c.eax = if braking { 1 } else { s.logic(0) };
    s.ret(0)
}

// ---- 0f5e00 and 0f5ee0: coming to rest ----

fn stopping_fraction(s: &mut Op, _: u32) -> Step {
    s.c.esp = s.sub(s.c.esp, 8);
    s.c.ecx = s.r32(OBJECTS)?;
    s.c.edx = s.r32(s.c.ecx.wrapping_add(0x44))?;
    s.load(5, 0x45_de20)?;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.eax = s.c.eax.wrapping_mul(3);
    s.c.eax = s.r32(
        s.c.edx
            .wrapping_add(s.c.eax.wrapping_mul(4))
            .wrapping_add(8),
    )?;
    s.c.edx = s.r32(GAME_TIME)?;
    s.c.ecx = s.r16(s.c.edx.wrapping_add(2))? as u16 as i16 as u32;
    s.ss(0x0f_5e2a, Cvtsi2ss, 0, s.c.ecx)?;
    s.ssr(0x0f_5e2e, MulSs, 0, 5)?;
    s.store(s.sp(0), 0)?;
    s.x87m(0x0f_5e37, &[0xd9, 4, 0x24], s.sp(0))?;
    s.x87m(0x0f_5e3a, &[0xdb, 0x5c, 0x24, 4], s.sp(4))?;
    s.c.ecx = s.r8(s.c.eax.wrapping_add(0x34a))? as u8 as i8 as u32;
    s.cmp(s.c.ecx, s.r32(s.sp(4))?);
    let early = s.not_greater();
    s.clear(4);
    s.movaps(0, 4);
    let object = s.c.eax;
    'still: {
        if early {
            break 'still;
        }
        s.cmp(s.r32(object.wrapping_add(0x248))?, NONE);
        if !s.zf() {
            s.load(3, object.wrapping_add(0x88))?;
            s.load(2, object.wrapping_add(0x8c))?;
            s.load(1, object.wrapping_add(0x90))?;
            s.movaps(6, 3);
            s.ssr(0x0f_5e75, MulSs, 6, 3)?;
            s.movaps(3, 2);
            s.ssr(0x0f_5e7c, MulSs, 3, 2)?;
            s.movaps(2, 1);
            s.ssr(0x0f_5e83, MulSs, 2, 1)?;
            s.load(1, 0x45_df18)?;
            s.ssr(0x0f_5e8f, AddSs, 6, 3)?;
            s.ssr(0x0f_5e93, AddSs, 6, 2)?;
            s.comr(0x0f_5e97, 1, 6)?;
            if s.not_above() {
                break 'still;
            }
        }
        s.ss(0x0f_5e9c, Cvtsi2ss, 0, s.c.ecx)?;
        s.ssm(0x0f_5ea0, MulSs, 0, s.c.edx.wrapping_add(4))?;
        s.ssr(0x0f_5ea5, SubSs, 0, 5)?;
        s.ssm(0x0f_5ea9, MulSs, 0, 0x45_dc88)?;
        s.comr(0x0f_5eb1, 4, 0)?;
        if !s.not_above() {
            s.movaps(0, 4);
            break 'still;
        }
        s.load(1, ONE)?;
        s.comr(0x0f_5ec5, 0, 1)?;
        if !s.not_above() {
            s.movaps(0, 1);
        }
    }
    s.c.esp = s.add(s.c.esp, 8);
    s.ret(0)
}

fn update_stopping(s: &mut Op, pc: u32) -> Step {
    if pc == 0x0f_5f84 {
        s.logic8(s.c.eax);
        return if s.zf() { stop_reset(s) } else { stop_count(s) };
    }
    s.c.edx = s.r32(OBJECTS)?;
    s.c.edx = s.r32(s.c.edx.wrapping_add(0x44))?;
    s.c.ecx = s.c.eax;
    s.c.ecx = s.logic(s.c.ecx & 0xffff);
    s.c.ecx = s.c.ecx.wrapping_mul(3);
    s.push(s.c.esi)?;
    s.c.esi = s.r32(
        s.c.edx
            .wrapping_add(s.c.ecx.wrapping_mul(4))
            .wrapping_add(8),
    )?;
    s.c.ecx = s.r32(s.c.esi)?;
    s.c.edx = s.r32(TAGS)?;
    s.c.ecx = s.logic(s.c.ecx & 0xffff);
    s.c.ecx = s.shl(s.c.ecx, 4);
    s.push(s.c.edi)?;
    s.c.edi = s.r32(s.c.ecx.wrapping_add(s.c.edx).wrapping_add(8))?;
    let (object, def) = (s.c.esi, s.c.edi);
    s.cmp16(s.r16(def.wrapping_add(0x1f0))?, 1);
    let fast = if s.zf() {
        s.load(1, object.wrapping_add(0x1b0))?;
        s.clear(0);
        s.comr(0x0f_5f24, 1, 0)?;
        if s.cf() {
            s.ssm(0x0f_5f2e, SubSs, 0, object.wrapping_add(0x1b0))?;
        } else {
            s.movaps(0, 1);
        }
        s.comm(0x0f_5f36, 0, EPSILON)?;
        !s.not_above()
    } else {
        s.load(2, object.wrapping_add(0x1b0))?;
        s.load(1, object.wrapping_add(0x1b4))?;
        s.load(0, object.wrapping_add(0x1b8))?;
        s.movaps(3, 2);
        s.ssr(0x0f_5f5c, MulSs, 3, 2)?;
        s.movaps(2, 1);
        s.ssr(0x0f_5f63, MulSs, 2, 1)?;
        s.movaps(1, 0);
        s.ssr(0x0f_5f6a, AddSs, 3, 2)?;
        s.ssr(0x0f_5f6e, MulSs, 1, 0)?;
        s.ssr(0x0f_5f72, AddSs, 3, 1)?;
        s.comm(0x0f_5f76, 3, 0x45_df1c)?;
        !s.not_above()
    };
    if fast {
        return s.call(BRAKING, 0x0f_5f84);
    }
    stop_count(s)
}

/// `0f5f88`: count another tick at rest, when the wheels are down.
fn stop_count(s: &mut Op) -> Step {
    let (object, def) = (s.c.esi, s.c.edi);
    s.c.ecx = s.r32(def.wrapping_add(0x2f0))?;
    s.c.eax = 1;
    s.c.eax = s.shl(s.c.eax, s.c.ecx);
    s.c.ecx = s.r16(object.wrapping_add(0x38e))? as u16 as i16 as u32;
    s.c.eax = s.dec(s.c.eax);
    s.cmp(s.c.ecx, s.c.eax);
    if s.zf() {
        return stop_reset(s);
    }
    s.cmp(s.r32(object.wrapping_add(0x248))?, NONE);
    if !s.zf() {
        s.load(2, object.wrapping_add(0x88))?;
        s.load(1, object.wrapping_add(0x8c))?;
        s.load(0, object.wrapping_add(0x90))?;
        s.movaps(3, 2);
        s.ssr(0x0f_5fc5, MulSs, 3, 2)?;
        s.movaps(2, 1);
        s.ssr(0x0f_5fcc, MulSs, 2, 1)?;
        s.movaps(1, 0);
        s.ssr(0x0f_5fd3, AddSs, 3, 2)?;
        s.ssr(0x0f_5fd7, MulSs, 1, 0)?;
        s.ssr(0x0f_5fdb, AddSs, 3, 1)?;
        s.comm(0x0f_5fdf, 3, 0x45_df18)?;
        if !s.not_above() {
            return stop_reset(s);
        }
    }
    s.c.eax = s.r8(object.wrapping_add(0x34a))? as u8 as i8 as u32;
    s.c.eax = s.inc(s.c.eax);
    s.cmp(s.c.eax, 0x7e);
    if !s.not_greater() {
        s.c.eax = 0x7e;
    }
    s.c.edi = s.pop()?;
    s.w8(object.wrapping_add(0x34a), s.c.eax)?;
    s.c.esi = s.pop()?;
    s.ret(0)
}

fn stop_reset(s: &mut Op) -> Step {
    let object = s.c.esi;
    s.c.edi = s.pop()?;
    s.w8(object.wrapping_add(0x34a), 0)?;
    s.c.esi = s.pop()?;
    s.ret(0)
}

// ---- 0f78b0, 0f78e0, 0f8070: function import helpers ----

fn safe_divide(s: &mut Op, _: u32) -> Step {
    s.x87m(0x0f_78b0, &[0xd9, 0x44, 0x24, 8], s.sp(8))?;
    s.clear(0);
    s.fpu(0x0f_78b7, &[0xd9, 0xe1])?;
    s.x87m(0x0f_78b9, &[0xd9, 5, 0x70, 0xdc, 0x45, 0], EPSILON)?;
    s.fpu(0x0f_78bf, &[0xd9, 0xc9])?;
    s.fpu(0x0f_78c1, &[0xdf, 0xf1])?;
    s.fpu(0x0f_78c3, &[0xdd, 0xd8])?;
    if !s.not_above() {
        s.load(0, s.sp(4))?;
        s.ssm(0x0f_78cd, DivSs, 0, s.sp(8))?;
    }
    s.ret(8)
}

/// Retail's jump table of the limit by index.
const LIMIT_CASES: u32 = 0x0f_7a3c;

fn function_variable(s: &mut Op, _: u32) -> Step {
    s.push(s.c.ecx)?;
    s.c.ecx = s.r32(OBJECTS)?;
    s.c.edx = s.r32(s.c.ecx.wrapping_add(0x44))?;
    s.c.ecx = s.r32(TAGS)?;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.eax = s.c.eax.wrapping_mul(3);
    s.c.eax = s.r32(
        s.c.edx
            .wrapping_add(s.c.eax.wrapping_mul(4))
            .wrapping_add(8),
    )?;
    s.c.eax = s.r32(s.c.eax)?;
    s.c.edx = s.r32(s.sp(8))?;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.eax = s.shl(s.c.eax, 4);
    s.c.eax = s.r32(s.c.eax.wrapping_add(s.c.ecx).wrapping_add(8))?;
    let def = s.c.eax;
    let target = s.r32(LIMIT_CASES.wrapping_add(s.c.edx.wrapping_mul(4)))?;
    match target {
        0x0f_7915 => limit_one(s, 0x0f_7915, def.wrapping_add(0x1f4), 0xf4, 1),
        0x0f_792b => limit_one(s, 0x0f_792b, def.wrapping_add(0x1f8), 0xf8, 1),
        0x0f_7975 => limit_one(s, 0x0f_7975, def.wrapping_add(0x22c), 0x2c, 2),
        0x0f_798b => limit_one(s, 0x0f_798b, def.wrapping_add(0x230), 0x30, 2),
        0x0f_7941 => limit_pair(s, 0x0f_7941, def, 0x1f4, false),
        0x0f_79a1 => limit_pair(s, 0x0f_79a1, def, 0x22c, false),
        0x0f_79d5 | 0x0f_79dd => {
            let offset = if target == 0x0f_79d5 { 0x204u32 } else { 0x208 };
            s.x87m(
                target,
                &[0xd9, 0x80, offset as u8, 2, 0, 0],
                def.wrapping_add(offset),
            )?;
            s.x87m(0x0f_79e3, &[0xd8, 0x0d, 0x54, 0xdc, 0x45, 0], 0x45_dc54)?;
            s.fpu(0x0f_79e9, &[0xd9, 0xe1])?;
            limit_take(s, 0x0f_79eb)
        }
        0x0f_79f9 => limit_pair(s, 0x0f_79f9, def, 0x204, true),
        other => Ok(TransferAbi::jump(other)),
    }
}

/// `fld [def+offset]; fabs; fstp [esp+8]; movss xmm0, [esp+8]`.
fn limit_one(s: &mut Op, pc: u32, at: u32, low: u8, high: u8) -> Step {
    s.x87m(pc, &[0xd9, 0x80, low, high, 0, 0], at)?;
    s.fpu(pc + 6, &[0xd9, 0xe1])?;
    limit_take(s, pc + 8)
}

fn limit_take(s: &mut Op, store: u32) -> Step {
    s.x87m(store, &[0xd9, 0x5c, 0x24, 8], s.sp(8))?;
    s.load(0, s.sp(8))?;
    limit_leave(s)
}

fn limit_leave(s: &mut Op) -> Step {
    s.c.ecx = s.pop()?;
    s.ret(4)
}

/// The larger magnitude of two adjacent fields, scaled for the speed pair.
fn limit_pair(s: &mut Op, pc: u32, def: u32, offset: u32, scaled: bool) -> Step {
    let [low, high, ..] = offset.to_le_bytes();
    let [next_low, next_high, ..] = (offset + 4).to_le_bytes();
    let mut at = pc;
    s.x87m(at, &[0xd9, 0x80, low, high, 0, 0], def.wrapping_add(offset))?;
    at += 6;
    let scale = [0xd8, 0x0d, 0x54, 0xdc, 0x45, 0];
    if scaled {
        s.x87m(at, &scale, 0x45_dc54)?;
        at += 6;
    }
    s.fpu(at, &[0xd9, 0xe1])?;
    s.x87m(at + 2, &[0xd9, 0x5c, 0x24, 8], s.sp(8))?;
    at += 6;
    s.x87m(
        at,
        &[0xd9, 0x80, next_low, next_high, 0, 0],
        def.wrapping_add(offset + 4),
    )?;
    at += 6;
    if scaled {
        s.load(0, s.sp(8))?;
        at += 6;
        s.x87m(at, &scale, 0x45_dc54)?;
        at += 6;
    }
    s.fpu(at, &[0xd9, 0xe1])?;
    s.x87m(at + 2, &[0xd9, 0x14, 0x24], s.sp(0))?;
    s.x87m(at + 5, &[0xd9, 0x44, 0x24, 8], s.sp(8))?;
    s.fpu(at + 9, &[0xdf, 0xf1])?;
    s.fpu(at + 11, &[0xdd, 0xd8])?;
    // The scaled pair has the first value in XMM0 already.
    if s.not_above() {
        s.load(0, s.sp(0))?;
    } else if !scaled {
        s.load(0, s.sp(8))?;
    }
    limit_leave(s)
}

fn test_flag(s: &mut Op, _: u32) -> Step {
    s.c.eax = 1;
    s.c.eax = s.shl(s.c.eax, s.c.ecx);
    s.c.ecx = s.r32(s.sp(4))?;
    s.c.edx = s.r16(s.c.ecx)?;
    s.logic(s.c.edx & s.c.eax);
    s.c.eax = s.c.eax & !0xff | u32::from(!s.zf());
    s.ret(4)
}

// ---- 0f7ed0: vehicle gravity ----

fn adjust_gravity(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x0f_7edb => gravity_scaled(s),
        0x0f_7f5d => gravity_tilt(s),
        _ => {
            s.push(s.c.ebx)?;
            s.push(s.c.edi)?;
            s.push(2)?;
            s.c.ebx = s.c.eax;
            s.call(OBJECT_GET, 0x0f_7edb)
        }
    }
}

fn gravity_done(s: &mut Op) -> Step {
    s.c.edi = s.pop()?;
    s.c.ebx = s.pop()?;
    s.ret(0)
}

fn gravity_scale(s: &mut Op, factor: usize, pcs: [u32; 3]) -> Fault {
    for (x, pc) in (2..5).zip(pcs) {
        s.ssr(pc, MulSs, x, factor)?;
    }
    Ok(())
}

fn gravity_store(s: &mut Op) -> Fault {
    s.store(s.c.esi, 2)?;
    s.store(s.c.esi.wrapping_add(4), 3)?;
    s.store(s.c.esi.wrapping_add(8), 4)
}

fn gravity_scaled(s: &mut Op) -> Step {
    s.clear(5);
    s.c.edi = s.c.eax;
    s.load(0, s.c.edi.wrapping_add(0x25c))?;
    s.compare(0x0f_7ee8, Ucomiss, 0, s.low(5))?;
    s.parity_of_compare();
    if !s.pf() {
        return gravity_done(s);
    }
    s.c.eax = s.r32(s.c.edi)?;
    s.c.ecx = s.r32(TAGS)?;
    s.load(2, s.c.esi)?;
    s.load(3, s.c.esi.wrapping_add(4))?;
    s.load(4, s.c.esi.wrapping_add(8))?;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.eax = s.shl(s.c.eax, 4);
    s.c.eax = s.r32(s.c.eax.wrapping_add(s.c.ecx).wrapping_add(8))?;
    s.load(0, s.c.eax.wrapping_add(0x2e0))?;
    gravity_scale(s, 0, [0x0f_7f1f, 0x0f_7f23, 0x0f_7f27])?;
    gravity_store(s)?;
    s.c.ecx = s.r16(s.c.eax.wrapping_add(0x1f0))? as u16 as i16 as u32;
    s.logic(s.c.ecx);
    if s.less() {
        return gravity_done(s);
    }
    s.cmp(s.c.ecx, 1);
    if !s.not_greater() {
        s.cmp(s.c.ecx, 5);
        if !s.zf() {
            return gravity_done(s);
        }
        s.c.eax = s.c.ebx;
        return s.call(UNIT_SCALE, 0x0f_7f5d);
    }
    gravity_wheels(s)
}

/// `0f7f5d`: a flying vehicle loses less gravity the more it thrusts.
fn gravity_tilt(s: &mut Op) -> Step {
    s.comr(0x0f_7f5d, 0, 5)?;
    if s.not_above() {
        return gravity_done(s);
    }
    let thrust = s.c.edi.wrapping_add(0x1b0);
    s.load(0, thrust)?;
    s.comr(0x0f_7f6e, 0, 5)?;
    if s.cf() {
        s.ssm(0x0f_7f78, SubSs, 5, thrust)?;
    } else {
        s.movaps(5, 0);
    }
    s.load(0, ONE)?;
    s.ssr(0x0f_7f88, SubSs, 0, 5)?;
    s.c.edi = s.pop()?;
    gravity_scale(s, 0, [0x0f_7f8d, 0x0f_7f91, 0x0f_7f95])?;
    gravity_store(s)?;
    s.c.ebx = s.pop()?;
    s.ret(0)
}

/// `0f7fa9`: most wheels off the ground, so gravity follows the surface.
fn gravity_wheels(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.eax.wrapping_add(0x2f0))?;
    s.logic(s.c.eax);
    if s.not_greater() {
        return gravity_done(s);
    }
    s.c.ebx = s.logic(0);
    s.c.ecx = s.logic(0);
    s.logic(s.c.eax);
    if !s.not_greater() {
        s.c.edx = s.r16(s.c.edi.wrapping_add(0x38e))? as u16 as i16 as u32;
        s.push(s.c.ebp)?;
        loop {
            s.c.ebp = 1;
            s.c.ebp = s.shl(s.c.ebp, s.c.ecx);
            s.logic(s.c.edx & s.c.ebp);
            if s.zf() {
                s.c.ebx = s.inc(s.c.ebx);
            }
            s.c.ecx = s.inc(s.c.ecx);
            s.cmp(s.c.ecx, s.c.eax);
            if !s.less() {
                break;
            }
        }
        s.c.ebp = s.pop()?;
    }
    s.c.eax = s.sar(s.c.eax, 1);
    s.cmp(s.c.ebx, s.c.eax);
    if s.not_greater() {
        return gravity_done(s);
    }
    let up = |i: u32, base: u32| base.wrapping_add(i);
    let object = s.c.edi;
    s.load(0, up(0x84, object))?;
    s.load(1, up(0x80, object))?;
    s.ssr(0x0f_7ff3, MulSs, 1, 3)?;
    s.ssr(0x0f_7ff7, MulSs, 0, 4)?;
    s.ssr(0x0f_7ffb, AddSs, 0, 1)?;
    s.movaps(1, 2);
    s.ssm(0x0f_8002, MulSs, 1, up(0x7c, object))?;
    s.ssr(0x0f_8007, AddSs, 0, 1)?;
    s.comr(0x0f_800b, 5, 0)?;
    if s.not_above() {
        return gravity_done(s);
    }
    s.load(1, up(0x7c, object))?;
    s.load(5, up(0x80, object))?;
    s.load(6, up(0x84, object))?;
    s.ssr(0x0f_8025, MulSs, 1, 0)?;
    s.ssr(0x0f_8029, MulSs, 5, 0)?;
    s.ssr(0x0f_802d, MulSs, 6, 0)?;
    s.load(0, 0x45_de20)?;
    s.ssr(0x0f_8039, SubSs, 2, 1)?;
    s.ssr(0x0f_803d, SubSs, 3, 5)?;
    s.ssr(0x0f_8041, SubSs, 4, 6)?;
    gravity_scale(s, 0, [0x0f_8045, 0x0f_8049, 0x0f_804d])?;
    s.ssr(0x0f_8051, AddSs, 2, 1)?;
    s.ssr(0x0f_8055, AddSs, 3, 5)?;
    s.ssr(0x0f_8059, AddSs, 4, 6)?;
    gravity_store(s)?;
    gravity_done(s)
}
