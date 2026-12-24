//! Actor steering requests, movement selection and paths. Preserve the
//! original calls between those phases so the guest can resume an in-flight
//! request with its original stack and register state.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::{
    SseOp,
    x87::{GUEST_CS, GUEST_DS},
};
use runtime::{
    CpuAbi, Dispatch, Guest, GuestFault, TransferAbi,
    guest::{Access, FaultReason},
};
use xbe::Xbe;

mod paths;
mod prop;
mod refresh;
mod requests;

pub(crate) const FEATURE: &str = "host:actor_steering_methods";
pub(crate) const NAME: &str = "Actor steering methods";

const ACTORS: u32 = 0x4f_55f0;
const OBJECTS: u32 = 0x4e_0300;
const REFS: u32 = 0x50_2418;
const ACTOR_STRIDE: u32 = 0x888;
const NONE: u32 = u32::MAX;
const EMPTY_POSITION: u32 = 0x47_0fa0;
const MOVE_TOLERANCE: u32 = 0x45_e02c;
const PATH_CLEAR: u32 = 0x1f_86a0;
const PATH_REFRESH: u32 = 0x1f_8a70;
const RELEASE_POSITION: u32 = 0x26_28f0;
const POINT_DISTANCE: u32 = 0x21_0a30;
const FIRING_POSITION: u32 = 0x26_2b40;
const UPDATE_LOCATION: u32 = 0x26_c180;
type Fault = Result<(), GuestFault>;

type Step = Result<TransferAbi, GuestFault>;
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

#[rustfmt::skip]
const CALLEES:&[(u32,u32)]=&[
    (0x0b_af80,0), (0x0b_fe60,4), (0x0e_6900,0), (0x0e_70b0,0), (0x15_e020,8),
    (0x1c_aa40,0), (0x1c_aae0,0), (0x1c_ab80,0),
    (0x1e_3920,0), (0x1e_4990,0), (0x1e_4a50,0), (0x1e_5450,4),
    (0x1f_3230,4), (0x1f_5ef0,4), (PATH_CLEAR,0), (0x1f_8750,0), (0x1f_8780,4), (PATH_REFRESH,8),
    (0x1f_90f0,4), (0x1f_9240,4), (0x1f_9490,4), (0x1f_9580,4),
    (0x21_0970,0), (POINT_DISTANCE,0), (0x21_0ac0,0), (0x25_d690,0),
    (0x26_2590,8), (0x26_2800,4), (RELEASE_POSITION,8), (0x26_2a90,12), (0x26_2af0,8),
    (FIRING_POSITION,4), (0x26_5c30,8), (UPDATE_LOCATION,0), (0x26_c2d0,0),
    (0x27_05c0,12), (0x27_0930,8), (0x27_1300,8), (0x27_13c0,4), (0x27_15a0,0), (0x29_e730,28),
];

#[rustfmt::skip]
static METHODS:&[Method]=&[
    method(0x1f_4280,466,0xc5c2_3896_6cdc_b834,&[0x1f_42f8,0x1f_4315,0x1f_4336,0x1f_435b,0x1f_4373,0x1f_440e,0x1f_442d,0x1f_4449],requests::halt),
    method(0x1f_4460,348,0x57b0_903f_f4d8_abb4,&[0x1f_4497,0x1f_44ab,0x1f_44cf,0x1f_44fa,0x1f_4506,0x1f_45b0],requests::move_to_point),
    method(0x1f_45c0,290,0x9467_58d6_388a_2e4c,&[0x1f_45ec,0x1f_4603,0x1f_462c,0x1f_4639,0x1f_46d4],requests::fly_to_point),
    method(0x1f_46f0,277,0x10ac_3bb4_8f1d_871c,&[0x1f_4757,0x1f_4763,0x1f_4800],requests::firing_position),
    method(0x1f_4810,515,0x2d4a_2cc1_3dd4_30f7,&[0x1f_4848,0x1f_48a7,0x1f_48b0,0x1f_48c8,0x1f_490e,0x1f_4952,0x1f_495d,0x1f_49f6,0x1f_4a0a],prop::move_to_prop),
    method(0x1f_5f30,319,0x05d9_0d30_c276_625e,&[0x1f_5fc6,0x1f_601e,0x1f_6061],requests::movement_type),
    method(0x1f_8780,448,0x00b9_d863_de7d_b9bf,&[0x1f_87e6,0x1f_87f1,0x1f_8803,0x1f_880e,0x1f_889b,0x1f_88c6,0x1f_88db,0x1f_88fe,0x1f_8928],paths::finish_path),
    method(0x1f_8a70,1625,0xcb17_f615_23cf_a008,&[0x1f_8aad,0x1f_8ada,0x1f_8aef,0x1f_8afc,0x1f_8b42,0x1f_8b52,0x1f_8b5b,0x1f_8c20,0x1f_8c68,0x1f_8cee,0x1f_8d00,0x1f_8d67,0x1f_8d9d,0x1f_8da4,0x1f_8e42,0x1f_8e6c,0x1f_8ebd,0x1f_8eea,0x1f_8f27,0x1f_8f55,0x1f_8f6b,0x1f_8f8a,0x1f_8fd1,0x1f_8fdb,0x1f_8fe0,0x1f_8ffc,0x1f_9018,0x1f_901f,0x1f_9039,0x1f_9065,0x1f_9082,0x1f_90bb],refresh::refresh),
    method(0x1f_90f0,330,0xfa14_5fc6_abc6_ec7a,&[0x1f_911a,0x1f_9153,0x1f_9205],paths::input),
    method(0x1f_9490,227,0xbbb3_da23_1a83_763e,&[0x1f_94b7,0x1f_94ca],paths::perch_jump),
];

// Operands.

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// `[base + offset]`.
fn get(m: &Guest, base: u32, offset: u32) -> Result<u32, GuestFault> {
    m.u32(at(base, offset))
}

fn get16(m: &Guest, base: u32, offset: u32) -> Result<u16, GuestFault> {
    m.read(at(base, offset)).map(u16::from_le_bytes)
}

fn get8(m: &Guest, base: u32, offset: u32) -> Result<u8, GuestFault> {
    m.u8(at(base, offset))
}

fn put(m: &mut Guest, base: u32, offset: u32, value: u32) -> Result<(), GuestFault> {
    m.set_u32(at(base, offset), value)
}

fn put16(m: &mut Guest, base: u32, offset: u32, value: u16) -> Result<(), GuestFault> {
    m.write(at(base, offset), value.to_le_bytes())
}

fn put8(m: &mut Guest, base: u32, offset: u32, value: u8) -> Result<(), GuestFault> {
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

/// Pushes `words` in order, then calls `target`.
fn call(c: &mut CpuAbi, m: &mut Guest, words: &[u32], target: u32, resume: u32) -> Step {
    for &word in words {
        push(c, m, word)?;
    }
    m.call(c, target, resume)
}

// Flags.

/// `and`, `or`, `xor` or `test` on 32 bits.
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

fn actor_offset(handle: u32) -> u32 {
    (handle & 0xffff) * ACTOR_STRIDE
}

fn stride(c: &CpuAbi) -> u32 {
    if c.eflags & 0x400 == 0 {
        4
    } else {
        0u32.wrapping_sub(4)
    }
}

fn copy_point(m: &mut Guest, to: u32, from: u32) -> Result<u32, GuestFault> {
    let mut last = 0;
    for offset in [0, 4, 8, 12] {
        last = get(m, from, offset)?;
        put(m, to, offset, last)?;
    }
    Ok(last)
}

fn load_ss(c: &mut CpuAbi, n: usize, value: u32) {
    c.xmm[n] = u128::from(value).to_le_bytes()
}
fn lane(c: &CpuAbi, n: usize) -> u32 {
    u128::from_le_bytes(c.xmm[n]) as u32
}
fn compare(c: &mut CpuAbi, pc: u32, op: SseOp, value: u32) -> Result<u32, GuestFault> {
    let a = lane(c, 0);
    let flags = ir::interp::sse_op(&mut c.mxcsr, op, &[a.into(), value.into()])
        .map_err(|_| simd_fault(pc))? as u32;
    c.eflags = c.eflags & !0x8d5 | flags;
    c.eflags_defined |= 0x8d5;
    Ok(flags)
}
fn simd_fault(pc: u32) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    }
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

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.iter().map(|&(target, _)| target)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        if entry == PATH_REFRESH {
            for (i, dest) in refresh::CASES.iter().enumerate() {
                ensure!(
                    x.bytes_at(0x1f_90cc + 4 * i as u32, 4)? == dest.to_le_bytes(),
                    "unexpected actor path refresh table"
                );
            }
        }
        if entry == 0x1f_5f30 {
            for (i, dest) in requests::MOVEMENT_CASES.iter().enumerate() {
                ensure!(
                    x.bytes_at(0x1f_6070 + 4 * i as u32, 4)? == dest.to_le_bytes(),
                    "unexpected actor movement type table"
                );
            }
        }
        let index = METHODS
            .binary_search_by_key(&entry, |m| m.entry)
            .map_err(|_| anyhow::anyhow!("unknown actor steering method at {entry:#x}"))?;
        let method = &METHODS[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !method.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate actor steering method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected actor steering method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let transfer = (method.run)(method.entry, cpu, &mut ctx.memory());
            finish(cpu, ctx, transfer)
        });
        dispatch.implement_resumes(entry, method.resumes, move |cpu, ctx, pc| {
            let transfer = (method.run)(pc, cpu, &mut ctx.memory());
            finish(cpu, ctx, transfer)
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
