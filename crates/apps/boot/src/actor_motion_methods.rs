//! `actor_moving`: an actor's path state, destination test, jump and movement
//! words, as native Rust. Guest memory is read and written in the retail
//! order, registers, flags, XMM, MXCSR and x87 state are left as the original
//! leaves them, and every guest callee stays one guest call.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64 as hash, pop, push};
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

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:actor_motion";
pub(crate) const NAME: &str = "Actor motion method";

/// The object data array; its headers are at `+0x44`.
const OBJECTS: u32 = 0x004e_0300;
const SCENARIO: u32 = 0x004e_0350;
const TAGS: u32 = 0x004e_3b44;
/// The actor data array; its `0x888`-byte actors are at `+0x44`.
const ACTORS: u32 = 0x004f_55f0;
/// The squad data array; its `0xd4`-byte squads are at `+0x44`.
const SQUADS: u32 = 0x0050_2408;
/// The data array of `0x98`-byte records an actor's `+0x30` names.
const CLUMPS: u32 = 0x0051_e9d8;
const NO_JUMP_SPEED: u32 = 0x0043_ff08;
/// What the destination test adds to its radius on the second try.
const RADIUS_SLACK: u32 = 0x0045_dbbc;

const MOVEMENT_PROPERTIES: u32 = 0x001e_4a50;
const VEHICLE_PROPERTIES: u32 = 0x001e_5450;
const TRANSFORM_POINT: u32 = 0x0021_04b0;
const POINT_POSITION: u32 = 0x0021_0850;
const VECTOR_BETWEEN: u32 = 0x0021_0be0;
const VECTOR_FROM: u32 = 0x0021_0c90;
const JUMP_VELOCITY: u32 = 0x0026_f290;
const ORDERS_STYLE: u32 = 0x0027_29b0;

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

type Run = fn(&mut CpuAbi, &mut Guest) -> Step;
type Resume = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

struct Body {
    entry: u32,
    /// The retail extent.
    len: u32,
    /// FNV-1a of those bytes.
    hash: u64,
    run: Run,
    resumes: &'static [u32],
    resume: Resume,
}

const fn leaf(entry: u32, len: u32, hash: u64, run: Run) -> Body {
    calling(entry, len, hash, run, &[], no_resume)
}

const fn calling(
    entry: u32,
    len: u32,
    hash: u64,
    run: Run,
    resumes: &'static [u32],
    resume: Resume,
) -> Body {
    Body {
        entry,
        len,
        hash,
        run,
        resumes,
        resume,
    }
}

// In address order.
#[rustfmt::skip]
const BODIES: &[Body] = &[
    calling(0x1f3230, 505, 0x743f_db99_16f7_60c0, test_destination,
        &[0x1f328f, 0x1f3326, 0x1f3333, 0x1f33d5], destination_resume),
    leaf(0x1f34b0, 134, 0x51cd_f059_98de_3f5a, set_movement_override),
    leaf(0x1f3610, 39, 0x3fd1_ac2b_a962_20f0, freeze),
    leaf(0x1f5560, 123, 0x0f02_bfb5_94b8_91d2, aim_jump),
    calling(0x1f8050, 165, 0x4369_e4f3_1632_db95, max_jump_speed, &[0x1f808a, 0x1f80bc], jump_speed_resume),
    leaf(0x1f8640, 28, 0x8ad5_9cb3_35b5_dd3b, has_path),
    leaf(0x1f8660, 51, 0x70ed_e362_9f71_9d06, path_executing),
    leaf(0x1f86a0, 75, 0xeb21_1609_41fe_c9bb, path_clear),
    leaf(0x1f86f0, 37, 0x79e7_ca7b_7df0_7e85, path_finished),
    leaf(0x1f8750, 46, 0x208c_7219_7a8b_785b, path_fail),
    calling(0x1f8940, 299, 0x9f89_5919_6add_e9e0, distance_remaining, &[0x1f89e3], point_transformed),
    calling(0x1f9240, 514, 0x13df_84a7_1d98_dfac, special_movement,
        &[0x1f9346, 0x1f936b, 0x1f93b1], special_movement_resume),
];

fn no_resume(pc: u32, _: &mut CpuAbi, _: &mut Guest) -> Step {
    unreachable!("a leaf has no resume at {pc:#x}")
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    BODIES.iter().map(|b| b.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        MOVEMENT_PROPERTIES,
        VEHICLE_PROPERTIES,
        TRANSFORM_POINT,
        POINT_POSITION,
        VECTOR_BETWEEN,
        VECTOR_FROM,
        JUMP_VELOCITY,
        ORDERS_STYLE,
    ]
    .into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let body = BODIES
            .iter()
            .find(|b| b.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown actor motion body at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && body.resumes.iter().all(|&pc| !dispatch.resume_claimed(pc)),
            "duplicate actor motion body or resume at {entry:#x}"
        );
        ensure!(
            hash(x.bytes_at(entry, body.len as usize)?) == body.hash,
            "unexpected actor motion body at {entry:#x}"
        );
        let (run, resume) = (body.run, body.resume);
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let step = run(cpu, &mut ctx.memory());
            finish(cpu, ctx, step)
        });
        if !body.resumes.is_empty() {
            dispatch.implement_resumes(entry, body.resumes, move |cpu, ctx, pc| {
                let step = resume(pc, cpu, &mut ctx.memory());
                finish(cpu, ctx, step)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

// ---- instruction effects ----

fn read16(mem: &Guest, at: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(at)?))
}

fn write16(mem: &mut Guest, at: u32, value: u16) -> Result<(), GuestFault> {
    mem.write(at, value.to_le_bytes())
}

fn set_low8(register: &mut u32, value: u8) {
    *register = *register & !0xff | u32::from(value);
}

fn set_low16(register: &mut u32, value: u16) {
    *register = *register & !0xffff | u32::from(value);
}

/// The dword at `base + offset`.
fn field(mem: &Guest, base: u32, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(base.wrapping_add(offset))
}

fn set_field(mem: &mut Guest, base: u32, offset: u32, value: u32) -> Result<(), GuestFault> {
    mem.set_u32(base.wrapping_add(offset), value)
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn sub(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(cpu, a, b, 32);
    a.wrapping_sub(b)
}

fn logic(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(cpu, value);
    value
}

/// The flags of an 8-bit result.
fn logic8(cpu: &mut CpuAbi, value: u8) -> u8 {
    logic_flags(cpu, value as i8 as u32);
    value
}

fn logic16(cpu: &mut CpuAbi, value: u16) {
    logic_flags(cpu, value as i16 as u32);
}

/// `cmp a, b`, answering whether they were equal.
fn is(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    a == b
}

/// `cmp a, b`, answering the signed `a <= b`.
fn not_above(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    a as i32 <= b as i32
}

/// `cmp a, b` on words.
fn compare16(cpu: &mut CpuAbi, a: u16, b: u16) -> std::cmp::Ordering {
    sub_flags(cpu, a.into(), b.into(), 16);
    (a as i16).cmp(&(b as i16))
}

fn and_low(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic(cpu, value & 0xffff)
}

fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let product = i64::from(a as i32) * i64::from(b as i32);
    let cut = i64::from(product as i32) != product;
    cpu.eflags = (cpu.eflags & !0x8d5) | if cut { 0x801 } else { 0 };
    cpu.eflags_defined = (cpu.eflags_defined & !0x8d5) | 0x801;
    product as u32
}

/// `shl value, count`, for counts from 1 to 31. OF is defined only for one.
fn shl(cpu: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = value << count;
    let carry = (value >> (32 - count)) & 1;
    logic_flags(cpu, result);
    cpu.eflags = (cpu.eflags & !0x800) | carry;
    if count == 1 {
        cpu.eflags |= ((result >> 31) ^ carry) << 11;
        cpu.eflags_defined |= 0x800;
    } else {
        cpu.eflags_defined &= !0x800;
    }
    result
}

/// `dec`: CF is preserved.
fn dec(cpu: &mut CpuAbi, value: u32) -> u32 {
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    let result = sub(cpu, value, 1);
    cpu.eflags = (cpu.eflags & !1) | carry;
    cpu.eflags_defined = (cpu.eflags_defined & !1) | defined;
    result
}

/// `inc word ptr`: CF is preserved.
fn inc_word(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Result<(), GuestFault> {
    let old = read16(mem, at)?;
    let new = old.wrapping_add(1);
    write16(mem, at, new)?;
    let flags = u32::from((new as u8).count_ones() % 2 == 0) << 2
        | u32::from(old & 0xf == 0xf) << 4
        | u32::from(new == 0) << 6
        | u32::from(new & 0x8000 != 0) << 7
        | u32::from(old == 0x7fff) << 11;
    cpu.eflags = (cpu.eflags & !0x8d4) | flags;
    cpu.eflags_defined |= 0x8d4;
    Ok(())
}

/// `and r, 0xffff; imul r, 0x888`: an actor's offset in the array.
fn actor(cpu: &mut CpuAbi, handle: u32) -> u32 {
    let index = and_low(cpu, handle);
    imul(cpu, index, 0x888)
}

fn invalid(pc: u32) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 1,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    }
}

/// `movss` from memory: the upper lanes clear.
fn load_ss(cpu: &mut CpuAbi, mem: &Guest, register: usize, at: u32) -> Result<(), GuestFault> {
    cpu.xmm[register] = u128::from(mem.u32(at)?).to_le_bytes();
    Ok(())
}

fn store_ss(cpu: &CpuAbi, mem: &mut Guest, register: usize, at: u32) -> Result<(), GuestFault> {
    let [a, b, c, d, ..] = cpu.xmm[register];
    mem.write(at, [a, b, c, d])
}

fn low_ss(cpu: &CpuAbi, register: usize) -> u32 {
    u128::from_le_bytes(cpu.xmm[register]) as u32
}

/// A scalar operation on XMM `register`; an unmasked exception leaves it.
fn scalar(
    cpu: &mut CpuAbi,
    pc: u32,
    op: SseOp,
    register: usize,
    source: u32,
) -> Result<u128, GuestFault> {
    let args = [u128::from_le_bytes(cpu.xmm[register]), source.into()];
    ir::interp::sse_op(&mut cpu.mxcsr, op, &args).map_err(|_| simd_fault(pc))
}

fn ss(
    cpu: &mut CpuAbi,
    pc: u32,
    op: SseOp,
    register: usize,
    source: u32,
) -> Result<(), GuestFault> {
    cpu.xmm[register] = scalar(cpu, pc, op, register, source)?.to_le_bytes();
    Ok(())
}

fn ss_reg(
    cpu: &mut CpuAbi,
    pc: u32,
    op: SseOp,
    register: usize,
    source: usize,
) -> Result<(), GuestFault> {
    let source = low_ss(cpu, source);
    ss(cpu, pc, op, register, source)
}

/// An operation on XMM `register` with the dword at `at`.
fn ss_at(
    cpu: &mut CpuAbi,
    pc: u32,
    mem: &Guest,
    op: SseOp,
    register: usize,
    at: u32,
) -> Result<(), GuestFault> {
    let source = mem.u32(at)?;
    ss(cpu, pc, op, register, source)
}

/// `comiss`, answering whether `JA` is taken.
fn above(cpu: &mut CpuAbi, pc: u32, register: usize, source: usize) -> Result<bool, GuestFault> {
    let source = low_ss(cpu, source);
    let flags = scalar(cpu, pc, SseOp::Comiss, register, source)? as u32;
    cpu.eflags = (cpu.eflags & !0x8d5) | flags;
    cpu.eflags_defined |= 0x8d5;
    Ok(flags == 0)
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

    // The only store here is `fstp`'s dword.
    fn write(&mut self, addr: u32, buf: &[u8]) -> Result<(), u32> {
        let bytes: [u8; 4] = buf.try_into().map_err(|_| addr)?;
        self.mem.write(addr, bytes).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }
}

/// One x87 instruction at `pc`, with its memory operand's address.
fn x87(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    bytes: &[u8],
    operand: Option<u32>,
) -> Result<(), GuestFault> {
    let ins = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(cpu);
    let mut io = Operands { mem, fault: None };
    if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
        return Err(io.fault.unwrap_or_else(|| invalid(pc)));
    }
    interp.x87.instruction_pointer = pc;
    interp.x87.instruction_selector = GUEST_CS;
    interp.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
    if let Some(address) = operand {
        interp.x87.data_pointer = address;
        interp.x87.data_selector = GUEST_DS;
    }
    let after = lifted::cpu::from_interp(&interp);
    cpu.x87 = after.x87;
    cpu.eflags = after.eflags;
    cpu.eflags_defined = after.eflags_defined;
    Ok(())
}

// ---- destination ----

/// EAX an actor, stack a radius: AL whether it counts as arrived.
fn test_destination(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = actor(cpu, cpu.eax);
    cpu.esp = sub(cpu, cpu.esp, 0x1c);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.eax;
    let reference = read16(mem, cpu.edi.wrapping_add(0x4f8))?;
    let none = compare16(cpu, reference, 0xffff).is_eq();
    cpu.ebx = cpu.edi.wrapping_add(0x4ec);
    cpu.ebp = cpu.edi.wrapping_add(0x238);
    if !none {
        cpu.eax = cpu.esp.wrapping_add(0x14);
        cpu.esi = cpu.ebx;
        return mem.call(cpu, POINT_POSITION, 0x1f328f);
    }
    load_position(cpu, mem)?;
    for (register, offset, pc) in [(1, 0, 0x1f3274), (2, 4, 0x1f3278), (0, 8, 0x1f327d)] {
        ss_at(
            cpu,
            pc,
            mem,
            SseOp::SubSs,
            register,
            cpu.ebx.wrapping_add(offset),
        )?;
    }
    measure(cpu, mem)
}

fn load_position(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    for (register, offset) in [(1, 0), (2, 4), (0, 8)] {
        load_ss(cpu, mem, register, cpu.ebp.wrapping_add(offset))?;
    }
    Ok(())
}

fn destination_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1f328f => {
            load_position(cpu, mem)?;
            for (register, offset, pc) in [
                (1, 0x14, 0x1f329e),
                (2, 0x18, 0x1f32a4),
                (0, 0x1c, 0x1f32aa),
            ] {
                ss_at(
                    cpu,
                    pc,
                    mem,
                    SseOp::SubSs,
                    register,
                    cpu.esp.wrapping_add(offset),
                )?;
            }
            measure(cpu, mem)
        }
        // The path's segment is in hand; the offset to the actor next.
        0x1f3326 => {
            cpu.eax = cpu.ebx;
            cpu.edi = cpu.esp.wrapping_add(0x20);
            cpu.ebx = cpu.ebp;
            mem.call(cpu, VECTOR_FROM, 0x1f3333)
        }
        0x1f3333 => {
            load_ss(cpu, mem, 0, cpu.esp.wrapping_add(0x28))?;
            ss_at(
                cpu,
                0x1f3339,
                mem,
                SseOp::MulSs,
                0,
                cpu.esp.wrapping_add(0x1c),
            )?;
            load_ss(cpu, mem, 1, cpu.esp.wrapping_add(0x24))?;
            ss_at(
                cpu,
                0x1f3345,
                mem,
                SseOp::MulSs,
                1,
                cpu.esp.wrapping_add(0x18),
            )?;
            ss_reg(cpu, 0x1f334b, SseOp::AddSs, 0, 1)?;
            load_ss(cpu, mem, 1, cpu.esp.wrapping_add(0x14))?;
            ss_at(
                cpu,
                0x1f3355,
                mem,
                SseOp::MulSs,
                1,
                cpu.esp.wrapping_add(0x20),
            )?;
            ss_reg(cpu, 0x1f335b, SseOp::AddSs, 0, 1)?;
            cpu.xmm[1] = [0; 16];
            if above(cpu, 0x1f3362, 1, 0)? {
                return arrived(cpu, mem);
            }
            restore(cpu, mem)?;
            set_low8(&mut cpu.eax, 0);
            logic_flags(cpu, 0);
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)
        }
        _ => {
            load_ss(cpu, mem, 0, cpu.esi.wrapping_add(0x8c))?;
            ss_at(
                cpu,
                0x1f33dd,
                mem,
                SseOp::MulSs,
                0,
                cpu.esp.wrapping_add(0x24),
            )?;
            load_ss(cpu, mem, 1, cpu.esi.wrapping_add(0x90))?;
            ss_at(
                cpu,
                0x1f33eb,
                mem,
                SseOp::MulSs,
                1,
                cpu.esp.wrapping_add(0x28),
            )?;
            ss_reg(cpu, 0x1f33f1, SseOp::AddSs, 0, 1)?;
            load_ss(cpu, mem, 1, cpu.esi.wrapping_add(0x88))?;
            ss_at(
                cpu,
                0x1f33fd,
                mem,
                SseOp::MulSs,
                1,
                cpu.esp.wrapping_add(0x20),
            )?;
            ss_reg(cpu, 0x1f3403, SseOp::AddSs, 0, 1)?;
            cpu.xmm[1] = [0; 16];
            if above(cpu, 0x1f340a, 1, 0)? {
                return arrived(cpu, mem);
            }
            let answer = mem.u8(cpu.esp.wrapping_add(0x13))?;
            set_low8(&mut cpu.eax, answer);
            not_arrived(cpu, mem)
        }
    }
}

/// XMM1, XMM2 and XMM0 the offset to the destination.
fn measure(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = field(mem, cpu.edi, 0x26c)?;
    cpu.xmm[3] = cpu.xmm[2];
    ss_reg(cpu, 0x1f32b9, SseOp::MulSs, 3, 2)?;
    ss_reg(cpu, 0x1f32bd, SseOp::MulSs, 0, 0)?;
    set_low8(&mut cpu.eax, 0);
    logic_flags(cpu, 0);
    let on_foot = is(cpu, cpu.ecx, u32::MAX);
    cpu.xmm[2] = cpu.xmm[1];
    ss_reg(cpu, 0x1f32c9, SseOp::AddSs, 0, 3)?;
    ss_reg(cpu, 0x1f32cd, SseOp::MulSs, 2, 1)?;
    ss_reg(cpu, 0x1f32d1, SseOp::AddSs, 0, 2)?;
    mem.set_u8(cpu.esp.wrapping_add(0x13), cpu.eax as u8)?;
    if on_foot {
        let flag = mem.u8(cpu.edi.wrapping_add(0x4ae))?;
        set_low8(&mut cpu.ecx, flag);
        if logic8(cpu, flag) != 0 {
            return path_end(cpu, mem);
        }
    }
    within_radius(cpu, mem)
}

/// On a path: only the last step can be arrived at, by passing it.
fn path_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u8(cpu.edi.wrapping_add(0x539))? as i8 as u32;
    cpu.ecx = mem.u8(cpu.edi.wrapping_add(0x53a))? as i8 as u32;
    cpu.edx = dec(cpu, cpu.edx);
    if !is(cpu, cpu.ecx, cpu.edx) {
        return not_arrived(cpu, mem);
    }
    let before = cpu.ecx.wrapping_sub(1);
    logic_flags(cpu, before);
    cpu.eax = cpu.esp.wrapping_add(0x14);
    if (before as i32) < 0 {
        cpu.ecx = cpu.edi.wrapping_add(0x528);
    } else {
        cpu.ecx = imul(cpu, cpu.ecx, 0x1c);
        cpu.ecx = cpu.ecx.wrapping_add(cpu.edi).wrapping_add(0x52c);
    }
    mem.call(cpu, VECTOR_BETWEEN, 0x1f3326)
}

fn within_radius(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    load_ss(cpu, mem, 1, cpu.esp.wrapping_add(0x30))?;
    cpu.xmm[2] = cpu.xmm[1];
    ss_reg(cpu, 0x1f3380, SseOp::MulSs, 2, 1)?;
    if above(cpu, 0x1f3384, 2, 0)? {
        return arrived(cpu, mem);
    }
    let flag = mem.u8(cpu.edi.wrapping_add(0x4ae))?;
    set_low8(&mut cpu.ecx, flag);
    if logic8(cpu, flag) == 0 {
        return not_arrived(cpu, mem);
    }
    ss_at(cpu, 0x1f339b, mem, SseOp::AddSs, 1, RADIUS_SLACK)?;
    cpu.xmm[2] = cpu.xmm[1];
    ss_reg(cpu, 0x1f33a6, SseOp::MulSs, 2, 1)?;
    if !above(cpu, 0x1f33aa, 2, 0)? {
        return not_arrived(cpu, mem);
    }
    cpu.edi = field(mem, cpu.edi, 0x18)?;
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.eax = field(mem, cpu.edx, 0x44)?;
    cpu.edi = and_low(cpu, cpu.edi);
    cpu.ecx = cpu.edi * 3;
    cpu.esi = field(mem, cpu.eax.wrapping_add(cpu.ecx.wrapping_mul(4)), 8)?;
    cpu.eax = cpu.ebx;
    cpu.edi = cpu.esp.wrapping_add(0x20);
    cpu.ebx = cpu.ebp;
    mem.call(cpu, VECTOR_FROM, 0x1f33d5)
}

fn restore(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    Ok(())
}

fn leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esp = add(cpu, cpu.esp, 0x1c);
    mem.ret(cpu, 4)
}

fn arrived(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    restore(cpu, mem)?;
    set_low8(&mut cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)
}

/// AL already holds the answer.
fn not_arrived(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    restore(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)
}

// ---- movement ----

/// EAX an actor, EDX a direction, ESI a position, stack a speed and a word.
fn set_movement_override(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.eax = actor(cpu, cpu.eax);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(cpu.edx)?;
    push(cpu, mem, cpu.edi)?;
    let actors = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = add(cpu, cpu.eax, actors);
    cpu.ecx = cpu.eax.wrapping_add(0x608);
    cpu.edi = cpu.ecx;
    mem.set_u32(cpu.edi, cpu.ebx)?;
    cpu.ebx = field(mem, cpu.edx, 4)?;
    set_field(mem, cpu.edi, 4, cpu.ebx)?;
    cpu.edx = field(mem, cpu.edx, 8)?;
    set_field(mem, cpu.edi, 8, cpu.edx)?;
    load_ss(cpu, mem, 0, cpu.ecx.wrapping_add(8))?;
    ss_at(cpu, 0x1f34e3, mem, SseOp::MulSs, 0, cpu.esi.wrapping_add(8))?;
    load_ss(cpu, mem, 1, cpu.ecx.wrapping_add(4))?;
    ss_at(cpu, 0x1f34ed, mem, SseOp::MulSs, 1, cpu.esi.wrapping_add(4))?;
    ss_reg(cpu, 0x1f34f2, SseOp::AddSs, 0, 1)?;
    load_ss(cpu, mem, 1, cpu.esi)?;
    ss_at(cpu, 0x1f34fa, mem, SseOp::MulSs, 1, cpu.ecx)?;
    ss_reg(cpu, 0x1f34fe, SseOp::AddSs, 0, 1)?;
    store_ss(cpu, mem, 0, cpu.ecx.wrapping_add(0x0c))?;
    let word = read16(mem, cpu.esp.wrapping_add(0x10))?;
    set_low16(&mut cpu.ecx, word);
    load_ss(cpu, mem, 0, cpu.esp.wrapping_add(0x0c))?;
    cpu.edi = pop(cpu, mem)?;
    store_ss(cpu, mem, 0, cpu.eax.wrapping_add(0x618))?;
    write16(mem, cpu.eax.wrapping_add(0x61c), cpu.ecx as u16)?;
    mem.set_u8(cpu.eax.wrapping_add(0x605), 1)?;
    mem.set_u8(cpu.eax.wrapping_add(0x5d8), 0)?;
    set_low8(&mut cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// EAX an actor, CX ticks: holds it at least that long.
fn freeze(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(ACTORS)?;
    cpu.eax = actor(cpu, cpu.eax);
    let actors = field(mem, cpu.edx, 0x44)?;
    cpu.eax = add(cpu, cpu.eax, actors);
    let at = cpu.eax.wrapping_add(0x61e);
    let held = read16(mem, at)?;
    if compare16(cpu, held, cpu.ecx as u16).is_lt() {
        write16(mem, at, cpu.ecx as u16)?;
    }
    set_low8(&mut cpu.eax, 1);
    mem.ret(cpu, 0)
}

/// EAX an actor, ECX a vector: takes its pending jump.
fn aim_jump(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(ACTORS)?;
    cpu.eax = actor(cpu, cpu.eax);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = field(mem, cpu.edx, 0x44)?;
    cpu.edx = field(mem, cpu.eax.wrapping_add(cpu.esi), 0x26c)?;
    cpu.eax = add(cpu, cpu.eax, cpu.esi);
    let on_foot = is(cpu, cpu.edx, u32::MAX);
    cpu.esi = pop(cpu, mem)?;
    let pending = cpu.eax.wrapping_add(0x622);
    if on_foot {
        push(cpu, mem, cpu.ebx)?;
        let flag = mem.u8(pending)?;
        set_low8(&mut cpu.ebx, flag);
        set_low8(&mut cpu.edx, 0);
        sub_flags(cpu, flag.into(), 0, 8);
        cpu.ebx = pop(cpu, mem)?;
        if flag != 0 {
            load_ss(cpu, mem, 0, cpu.eax.wrapping_add(0x628))?;
            load_ss(cpu, mem, 2, cpu.eax.wrapping_add(0x624))?;
            load_ss(cpu, mem, 1, cpu.eax.wrapping_add(0x630))?;
            ss_at(
                cpu,
                0x1f55aa,
                mem,
                SseOp::MulSs,
                0,
                cpu.eax.wrapping_add(0x62c),
            )?;
            ss_at(
                cpu,
                0x1f55b2,
                mem,
                SseOp::MulSs,
                2,
                cpu.eax.wrapping_add(0x62c),
            )?;
            store_ss(cpu, mem, 2, cpu.ecx)?;
            store_ss(cpu, mem, 0, cpu.ecx.wrapping_add(4))?;
            store_ss(cpu, mem, 1, cpu.ecx.wrapping_add(8))?;
        }
        mem.set_u8(pending, cpu.edx as u8)?;
    } else {
        mem.set_u8(pending, 0)?;
    }
    set_low8(&mut cpu.eax, 1);
    mem.ret(cpu, 0)
}

/// EAX an actor, EDI null or a byte: XMM0 its fastest jump.
fn max_jump_speed(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.eax = actor(cpu, cpu.eax);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = field(mem, cpu.ecx, 0x44)?;
    cpu.ecx = field(mem, cpu.eax.wrapping_add(cpu.esi), 0x18)?;
    cpu.eax = add(cpu, cpu.eax, cpu.esi);
    cpu.ecx = and_low(cpu, cpu.ecx);
    cpu.edx = cpu.ecx * 3;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.ecx = field(mem, cpu.ecx, 0x44)?;
    cpu.ebx = field(mem, cpu.ecx.wrapping_add(cpu.edx.wrapping_mul(4)), 8)?;
    cpu.ecx = field(mem, cpu.eax, 0x54)?;
    mem.call(cpu, MOVEMENT_PROPERTIES, 0x1f808a)
}

fn jump_speed_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1f80bc {
        logic_flags(cpu, cpu.edi);
        if cpu.edi != 0 {
            let high = compare16(cpu, cpu.esi as u16, 7).is_ge();
            set_low8(&mut cpu.edx, high.into());
            cpu.esi = pop(cpu, mem)?;
            mem.set_u8(cpu.edi, cpu.edx as u8)?;
            cpu.ebx = pop(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
        return jumped(cpu, mem);
    }
    logic_flags(cpu, cpu.edi);
    load_ss(cpu, mem, 0, NO_JUMP_SPEED)?;
    if cpu.edi != 0 {
        mem.set_u8(cpu.edi, 0)?;
    }
    logic_flags(cpu, cpu.eax);
    if cpu.eax != 0 {
        let level = read16(mem, cpu.eax.wrapping_add(0x1a))?;
        set_low16(&mut cpu.esi, level);
        logic16(cpu, level);
        if level as i16 > 0 {
            let capped = compare16(cpu, level, 6).is_ge();
            cpu.eax = if capped { 6 } else { level as i16 as u32 };
            cpu.ecx = cpu.eax.wrapping_sub(1);
            return mem.call(cpu, JUMP_VELOCITY, 0x1f80bc);
        }
    }
    // Without the property, a biped's own jump velocity.
    let kind = mem.u8(cpu.ebx.wrapping_add(0xaa))?;
    set_low8(&mut cpu.eax, kind);
    if logic8(cpu, kind) == 0 {
        cpu.eax = mem.u32(cpu.ebx)?;
        cpu.ecx = mem.u32(TAGS)?;
        cpu.eax = and_low(cpu, cpu.eax);
        cpu.eax = shl(cpu, cpu.eax, 4);
        cpu.edx = field(mem, cpu.eax.wrapping_add(cpu.ecx), 8)?;
        load_ss(cpu, mem, 0, cpu.edx.wrapping_add(0x1f8))?;
    }
    jumped(cpu, mem)
}

fn jumped(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

// ---- path state ----

/// EAX an actor: AL its path byte.
fn has_path(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = actor(cpu, cpu.eax);
    let path = mem.u8(cpu.eax.wrapping_add(cpu.edx).wrapping_add(0x50c))?;
    set_low8(&mut cpu.eax, path);
    mem.ret(cpu, 0)
}

/// ECX an actor: AL whether it is walking a path.
fn path_executing(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(ACTORS)?;
    cpu.ecx = actor(cpu, cpu.ecx);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = field(mem, cpu.edx, 0x44)?;
    let path = mem.u8(cpu.ecx.wrapping_add(cpu.esi).wrapping_add(0x50c))?;
    set_low8(&mut cpu.edx, path);
    cpu.ecx = add(cpu, cpu.ecx, cpu.esi);
    set_low8(&mut cpu.eax, 0);
    logic8(cpu, path);
    cpu.esi = pop(cpu, mem)?;
    if path != 0 {
        let state = read16(mem, cpu.ecx.wrapping_add(0x504))?;
        if compare16(cpu, state, 1).is_eq() {
            set_low8(&mut cpu.eax, 1);
        }
    }
    mem.ret(cpu, 0)
}

/// EAX an actor.
fn path_clear(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = actor(cpu, cpu.eax);
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    cpu.ecx = logic(cpu, 0);
    cpu.edx = logic(cpu, u32::MAX);
    mem.set_u8(cpu.eax.wrapping_add(0x50c), 0)?;
    set_field(mem, cpu.eax, 0x5ac, cpu.edx)?;
    write16(mem, cpu.eax.wrapping_add(0x5b0), cpu.edx as u16)?;
    for offset in [0x5b4, 0x5b6, 0x4ac, 0x504] {
        write16(mem, cpu.eax.wrapping_add(offset), 0)?;
    }
    mem.ret(cpu, 0)
}

/// EAX an actor: AL whether its path ran out.
fn path_finished(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = actor(cpu, cpu.eax);
    cpu.ecx = logic(cpu, 0);
    let state = read16(mem, cpu.eax.wrapping_add(cpu.edx).wrapping_add(0x504))?;
    let finished = compare16(cpu, state, 2).is_eq();
    set_low8(&mut cpu.ecx, finished.into());
    set_low8(&mut cpu.eax, finished.into());
    mem.ret(cpu, 0)
}

/// EAX an actor.
fn path_fail(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = actor(cpu, cpu.eax);
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    inc_word(cpu, mem, cpu.eax.wrapping_add(0x508))?;
    mem.set_u8(cpu.eax.wrapping_add(0x50c), 0)?;
    write16(mem, cpu.eax.wrapping_add(0x504), 3)?;
    mem.ret(cpu, 0)
}

/// EAX an actor: XMM0 the length of the steps it has yet to walk.
fn distance_remaining(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.xmm[0] = [0; 16];
    cpu.eax = actor(cpu, cpu.eax);
    cpu.esp = sub(cpu, cpu.esp, 0x1c);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.eax.wrapping_add(cpu.edx);
    let path = mem.u8(cpu.ebp.wrapping_add(0x50c))?;
    set_low8(&mut cpu.eax, path);
    if logic8(cpu, path) == 0 {
        return distance_done(cpu, mem);
    }
    let state = read16(mem, cpu.ebp.wrapping_add(0x504))?;
    if !compare16(cpu, state, 1).is_eq() {
        return distance_done(cpu, mem);
    }
    cpu.eax = cpu.ebp.wrapping_add(0x238);
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.edx = field(mem, cpu.eax, 4)?;
    cpu.eax = field(mem, cpu.eax, 8)?;
    push(cpu, mem, cpu.ebx)?;
    let step = mem.u8(cpu.ebp.wrapping_add(0x53a))? as i8 as u16;
    set_low16(&mut cpu.ebx, step);
    set_field(mem, cpu.esp, 0x18, cpu.ecx)?;
    let count = mem.u8(cpu.ebp.wrapping_add(0x539))? as i8 as u16;
    set_low16(&mut cpu.ecx, count);
    let walked = compare16(cpu, step, count).is_ge();
    store_ss(cpu, mem, 0, cpu.esp.wrapping_add(8))?;
    set_field(mem, cpu.esp, 0x1c, cpu.edx)?;
    set_field(mem, cpu.esp, 0x20, cpu.eax)?;
    if walked {
        cpu.ebx = pop(cpu, mem)?;
        return distance_done(cpu, mem);
    }
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    next_step(cpu, mem)
}

fn next_step(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        cpu.edx = cpu.ebx as u16 as i16 as u32;
        cpu.edx = imul(cpu, cpu.edx, 0x1c);
        cpu.esi = cpu.edx.wrapping_add(cpu.ebp).wrapping_add(0x548);
        cpu.eax = logic(cpu, 0);
        let reference = read16(mem, cpu.esi.wrapping_add(0x0c))?;
        set_low16(&mut cpu.eax, reference);
        if !compare16(cpu, reference, 0xffff).is_eq() {
            push(cpu, mem, cpu.esi)?;
            cpu.edi = cpu.esp.wrapping_add(0x18);
            return mem.call(cpu, TRANSFORM_POINT, 0x1f89e3);
        }
        copy_point(cpu, mem)?;
        if !measure_step(cpu, mem)? {
            return finish_distance(cpu, mem);
        }
    }
}

fn point_transformed(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if logic8(cpu, cpu.eax as u8) == 0 {
        copy_point(cpu, mem)?;
    }
    if measure_step(cpu, mem)? {
        next_step(cpu, mem)
    } else {
        finish_distance(cpu, mem)
    }
}

fn copy_point(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.eax = mem.u32(cpu.esi)?;
    cpu.ecx = field(mem, cpu.esi, 4)?;
    cpu.edx = field(mem, cpu.esi, 8)?;
    set_field(mem, cpu.esp, 0x14, cpu.eax)?;
    set_field(mem, cpu.esp, 0x18, cpu.ecx)?;
    set_field(mem, cpu.esp, 0x1c, cpu.edx)
}

/// Adds the step from the last point at `+0x20` to this one at `+0x14`.
fn measure_step(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    let at = |cpu: &CpuAbi, offset: u32| Some(cpu.esp.wrapping_add(offset));
    let operand = at(cpu, 0x20);
    x87(cpu, mem, 0x1f89fb, &[0xd9, 0x44, 0x24, 0x20], operand)?;
    cpu.eax = field(mem, cpu.esp, 0x14)?;
    let operand = at(cpu, 0x14);
    x87(cpu, mem, 0x1f8a03, &[0xd8, 0x64, 0x24, 0x14], operand)?;
    cpu.ecx = field(mem, cpu.esp, 0x18)?;
    let operand = at(cpu, 0x24);
    x87(cpu, mem, 0x1f8a0b, &[0xd9, 0x44, 0x24, 0x24], operand)?;
    cpu.edx = field(mem, cpu.esp, 0x1c)?;
    let operand = at(cpu, 0x18);
    x87(cpu, mem, 0x1f8a13, &[0xd8, 0x64, 0x24, 0x18], operand)?;
    set_field(mem, cpu.esp, 0x20, cpu.eax)?;
    let operand = at(cpu, 0x28);
    x87(cpu, mem, 0x1f8a1b, &[0xd9, 0x44, 0x24, 0x28], operand)?;
    let count = mem.u8(cpu.ebp.wrapping_add(0x539))? as i8 as u16;
    set_low16(&mut cpu.eax, count);
    let operand = at(cpu, 0x1c);
    x87(cpu, mem, 0x1f8a27, &[0xd8, 0x64, 0x24, 0x1c], operand)?;
    inc_flags(cpu, cpu.ebx);
    cpu.ebx = cpu.ebx.wrapping_add(1);
    let more = compare16(cpu, cpu.ebx as u16, count).is_lt();
    set_field(mem, cpu.esp, 0x24, cpu.ecx)?;
    x87(cpu, mem, 0x1f8a33, &[0xd9, 0xc0], None)?;
    set_field(mem, cpu.esp, 0x28, cpu.edx)?;
    for (pc, bytes) in [
        (0x1f8a39, [0xd8, 0xc9]),
        (0x1f8a3b, [0xd9, 0xc3]),
        (0x1f8a3d, [0xd8, 0xcc]),
        (0x1f8a3f, [0xde, 0xc1]),
        (0x1f8a41, [0xd9, 0xc2]),
        (0x1f8a43, [0xd8, 0xcb]),
        (0x1f8a45, [0xde, 0xc1]),
        (0x1f8a47, [0xd9, 0xfa]),
        (0x1f8a49, [0xdd, 0xdb]),
        (0x1f8a4b, [0xdd, 0xd8]),
        (0x1f8a4d, [0xdd, 0xd8]),
    ] {
        x87(cpu, mem, pc, &bytes, None)?;
    }
    let operand = at(cpu, 0x10);
    x87(cpu, mem, 0x1f8a4f, &[0xd8, 0x44, 0x24, 0x10], operand)?;
    x87(cpu, mem, 0x1f8a53, &[0xd9, 0x5c, 0x24, 0x10], operand)?;
    Ok(more)
}

fn finish_distance(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    load_ss(cpu, mem, 0, cpu.esp.wrapping_add(0x10))?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    distance_done(cpu, mem)
}

fn distance_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebp = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x1c);
    mem.ret(cpu, 0)
}

// ---- special movement ----

/// Stack an actor, EDI seven dwords: what movement it may make.
fn special_movement(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(ACTORS)?;
    cpu.ecx = field(mem, cpu.eax, 0x44)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = field(mem, cpu.esp, 0x0c)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = actor(cpu, cpu.ebp);
    cpu.edx = field(mem, cpu.esi.wrapping_add(cpu.ecx), 0x54)?;
    cpu.esi = add(cpu, cpu.esi, cpu.ecx);
    cpu.ecx = mem.u32(TAGS)?;
    cpu.edx = and_low(cpu, cpu.edx);
    cpu.edx = shl(cpu, cpu.edx, 4);
    cpu.eax = field(mem, cpu.edx.wrapping_add(cpu.ecx), 8)?;
    cpu.eax = field(mem, cpu.eax, 0x20)?;
    cpu.ebx = logic(cpu, 0);
    let mut style = 0;
    if !is(cpu, cpu.eax, u32::MAX) {
        cpu.eax = and_low(cpu, cpu.eax);
        cpu.eax = shl(cpu, cpu.eax, 4);
        cpu.eax = field(mem, cpu.eax.wrapping_add(cpu.ecx), 8)?;
        if !is(cpu, cpu.eax, cpu.ebx) {
            style = cpu.eax;
        }
    }
    if style == 0 {
        mem.set_u32(cpu.edi, 0xff)?;
    } else {
        let count = field(mem, cpu.eax, 0x4c)?;
        if not_above(cpu, count, cpu.ebx) {
            mem.set_u32(cpu.edi, cpu.ebx)?;
        } else {
            cpu.eax = field(mem, cpu.eax, 0x50)?;
            cpu.edx = mem.u32(cpu.eax)?;
            cpu.edx = shl(cpu, cpu.edx, 1);
            mem.set_u32(cpu.edi, cpu.edx)?;
        }
    }
    squad_style(cpu, mem)
}

/// The squad's style narrows the flags, or else the clump's orders' style.
fn squad_style(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = field(mem, cpu.esi, 0x858)?;
    if !is(cpu, cpu.eax, u32::MAX) {
        cpu.edx = mem.u32(SQUADS)?;
        cpu.eax = and_low(cpu, cpu.eax);
        cpu.eax = imul(cpu, cpu.eax, 0xd4);
        let squads = field(mem, cpu.edx, 0x44)?;
        cpu.eax = add(cpu, cpu.eax, squads);
        let styled = mem.u8(cpu.eax.wrapping_add(0x86))?;
        sub_flags(cpu, styled.into(), cpu.ebx & 0xff, 8);
        if styled != cpu.ebx as u8 {
            cpu.eax = field(mem, cpu.eax, 0x88)?;
            cpu.eax = and_low(cpu, cpu.eax);
            cpu.eax = shl(cpu, cpu.eax, 4);
            cpu.eax = field(mem, cpu.eax.wrapping_add(cpu.ecx), 8)?;
            let count = field(mem, cpu.eax, 0x4c)?;
            if !not_above(cpu, count, cpu.ebx) {
                cpu.ecx = field(mem, cpu.eax, 0x50)?;
                cpu.edx = mem.u32(cpu.ecx)?;
                cpu.eax = mem.u32(cpu.edi)?;
                cpu.edx = shl(cpu, cpu.edx, 1);
                cpu.eax = logic(cpu, cpu.eax & cpu.edx);
                mem.set_u32(cpu.edi, cpu.eax)?;
                return movement_properties(cpu, mem);
            }
        }
    }
    cpu.eax = field(mem, cpu.esi, 0x30)?;
    if is(cpu, cpu.eax, u32::MAX) {
        return movement_properties(cpu, mem);
    }
    cpu.ecx = mem.u32(CLUMPS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = and_low(cpu, cpu.eax);
    cpu.eax = imul(cpu, cpu.eax, 0x98);
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    let orders = read16(mem, cpu.eax.wrapping_add(0x2a))?;
    set_low16(&mut cpu.eax, orders);
    if compare16(cpu, orders, 0xffff).is_eq() {
        return movement_properties(cpu, mem);
    }
    cpu.edx = mem.u32(SCENARIO)?;
    cpu.ecx = orders as i16 as u32;
    cpu.eax = field(mem, cpu.edx, 0x244)?;
    cpu.ecx = imul(cpu, cpu.ecx, 0x7c);
    cpu.ecx = add(cpu, cpu.ecx, cpu.eax);
    if is(cpu, cpu.ecx, cpu.ebx) {
        return movement_properties(cpu, mem);
    }
    let count = field(mem, cpu.ecx, 0x6c)?;
    if not_above(cpu, count, cpu.ebx) {
        return mem.call(cpu, ORDERS_STYLE, 0x1f9346);
    }
    cpu.eax = field(mem, cpu.ecx, 0x70)?;
    orders_flags(cpu, mem)
}

fn orders_flags(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if !is(cpu, cpu.eax, cpu.ebx) {
        cpu.eax = mem.u32(cpu.eax)?;
        cpu.ecx = mem.u32(cpu.edi)?;
        cpu.eax = shl(cpu, cpu.eax, 1);
        cpu.ecx = logic(cpu, cpu.ecx & cpu.eax);
        mem.set_u32(cpu.edi, cpu.ecx)?;
    }
    movement_properties(cpu, mem)
}

fn movement_properties(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let flags = mem.u32(cpu.edi)? | 1;
    mem.set_u32(cpu.edi, flags)?;
    logic_flags(cpu, flags);
    cpu.ecx = field(mem, cpu.esi, 0x54)?;
    mem.call(cpu, MOVEMENT_PROPERTIES, 0x1f936b)
}

fn special_movement_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1f9346 => {
            if !is(cpu, cpu.eax, cpu.ebx) {
                let count = field(mem, cpu.eax, 0x4c)?;
                if !not_above(cpu, count, cpu.ebx) {
                    cpu.eax = field(mem, cpu.eax, 0x50)?;
                    return orders_flags(cpu, mem);
                }
            }
            movement_properties(cpu, mem)
        }
        0x1f936b => unit_movement(cpu, mem),
        _ => {
            if !is(cpu, cpu.eax, cpu.ebx) {
                let value = read16(mem, cpu.eax.wrapping_add(0xb0))?;
                set_low16(&mut cpu.eax, value);
                write16(mem, cpu.edi.wrapping_add(0x0e), value)?;
            }
            set_field(mem, cpu.edi, 8, 1)?;
            movement_done(cpu, mem)
        }
    }
}

/// EAX the movement properties or zero.
fn unit_movement(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.set_u8(cpu.edi.wrapping_add(0x0c), cpu.ebx as u8)?;
    set_field(mem, cpu.edi, 8, cpu.ebx)?;
    set_field(mem, cpu.edi, 4, cpu.ebx)?;
    for offset in [0x0e, 0x10, 0x12, 0x14] {
        write16(mem, cpu.edi.wrapping_add(offset), cpu.ebx as u16)?;
    }
    let driving = mem.u8(cpu.esi.wrapping_add(0x266))?;
    sub_flags(cpu, driving.into(), cpu.ebx & 0xff, 8);
    if driving != cpu.ebx as u8 {
        cpu.eax = field(mem, cpu.esi, 0x26c)?;
        cpu.edx = mem.u32(OBJECTS)?;
        cpu.eax = and_low(cpu, cpu.eax);
        cpu.ecx = cpu.eax * 3;
        cpu.eax = field(mem, cpu.edx, 0x44)?;
        cpu.ecx = field(mem, cpu.eax.wrapping_add(cpu.ecx.wrapping_mul(4)), 8)?;
        cpu.edx = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.edx)?;
        cpu.ecx = cpu.ebp;
        return mem.call(cpu, VEHICLE_PROPERTIES, 0x1f93b1);
    }
    if !is(cpu, cpu.eax, cpu.ebx) {
        jump_abilities(cpu, mem)?;
    }
    movement_done(cpu, mem)
}

fn jump_abilities(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let level = read16(mem, cpu.eax.wrapping_add(0x1a))?;
    set_low16(&mut cpu.ecx, level);
    if compare16(cpu, level, cpu.ebx as u16).is_gt() {
        if compare16(cpu, level, 6).is_gt() {
            cpu.ecx = 6;
        } else {
            cpu.ecx = level as i16 as u32;
        }
        cpu.edx = shl(cpu, 1, cpu.ecx & 31);
        cpu.edx = dec(cpu, cpu.edx);
        set_field(mem, cpu.edi, 8, cpu.edx)?;
        let level = read16(mem, cpu.eax.wrapping_add(0x1a))?;
        if compare16(cpu, level, 7).is_ge() {
            mem.set_u8(cpu.edi.wrapping_add(0x0c), 1)?;
        }
    }
    cpu.ecx = field(mem, cpu.eax, 0x1c)?;
    set_field(mem, cpu.edi, 4, cpu.ecx)?;
    let value = read16(mem, cpu.eax.wrapping_add(0x14))?;
    set_low16(&mut cpu.edx, value);
    write16(mem, cpu.edi.wrapping_add(0x0e), value)?;
    let value = read16(mem, cpu.eax.wrapping_add(0x16))?;
    set_low16(&mut cpu.ecx, value);
    write16(mem, cpu.edi.wrapping_add(0x10), value)?;
    let value = read16(mem, cpu.eax.wrapping_add(0x10))?;
    set_low16(&mut cpu.edx, value);
    write16(mem, cpu.edi.wrapping_add(0x12), value)?;
    let value = read16(mem, cpu.eax.wrapping_add(0x12))?;
    set_low16(&mut cpu.eax, value);
    write16(mem, cpu.edi.wrapping_add(0x14), value)
}

fn movement_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = field(mem, cpu.esi, 0x300)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    set_field(mem, cpu.edi, 0x18, cpu.ecx)?;
    set_low8(&mut cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}
