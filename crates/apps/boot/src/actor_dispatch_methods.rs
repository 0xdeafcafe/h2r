//! `actors` and `actor_perception`: actor queries, iterators, input samples
//! and perception tests that retail still reaches through dispatch, as native
//! Rust. Guest memory is read and written in the retail order, registers,
//! flags, XMM, MXCSR and x87 state are left as the original leaves them, and
//! every guest callee stays one guest call or tail jump.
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

pub(crate) const FEATURE: &str = "host:actor_dispatch";
pub(crate) const NAME: &str = "Actor dispatch method";

/// The object data array; its headers are at `+0x44`.
const OBJECTS: u32 = 0x004e_0300;
const TAGS: u32 = 0x004e_3b44;
const RANDOM_SEED: u32 = 0x004e_7408;
const SCENARIO_STRUCTURE: u32 = 0x004f_55d0;
/// The actor data array; its `0x888`-byte actors are at `+0x44`.
const ACTORS: u32 = 0x004f_55f0;
/// The `0x124`-byte, `0x3c`-byte and `0xc4`-byte perception arrays.
const PROPS: u32 = 0x0050_2414;
const REFERENCES: u32 = 0x0050_2418;
const OBSERVATIONS: u32 = 0x0050_241c;
const ACTOR_PROPS: u32 = 0x0050_2420;
const GAME_TIME: u32 = 0x0051_0c54;
/// The swarm data array; its `0x34`-byte swarms are at `+0x44`.
const SWARMS: u32 = 0x0050_44c8;

const ZERO_DAMAGE: u32 = 0x0044_ae90;
const BEHIND: u32 = 0x0044_aed4;
const ONE: u32 = 0x0045_dbc0;
const VEHICLE_TOLERANCE: u32 = 0x0045_dbbc;
const MIN_TOLERANCE: u32 = 0x0045_dc5c;
const CAMO_TIME: u32 = 0x0045_dc20;
const BEHIND_LIMIT: u32 = 0x0045_ddbc;
const SIDE_LIMIT: u32 = 0x0045_ddb8;
const FRONT_LIMIT: u32 = 0x0043_ff08;

const SET_CAMO: u32 = 0x000b_58c0;
const OBJECT_ORIENTATION: u32 = 0x000b_8d30;
const OBJECT_POSITION: u32 = 0x000b_9dd0;
const OBJECT_MOTION: u32 = 0x000b_a1d0;
const ROOT_OBJECT: u32 = 0x000b_af80;
const CLEAR_CAMO: u32 = 0x000d_0e00;
const CREATURE_HEAD: u32 = 0x0011_8e10;
const UNIT_BUSY: u32 = 0x001a_6fe0;
const WEAPON: u32 = 0x001e_1f20;
const ITERATOR_NEXT: u32 = 0x001e_46c0;
const MOVEMENT_PROPERTIES: u32 = 0x001e_4a50;
const VEHICLE_PROPERTIES: u32 = 0x001e_5450;
const LEAVE_COMBAT: u32 = 0x0025_d510;
const ENTER_COMBAT: u32 = 0x0025_d580;
const PROP_GET: u32 = 0x0025_d700;
const IS_MAJORLY_SCARY: u32 = 0x0026_7550;
const HAS_SCARY_WEAPON: u32 = 0x0026_75f0;
const SWARM_SENSE: u32 = 0x0028_fa60;
const SET_SWARM_TEAM: u32 = 0x0029_0bf0;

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
    calling(0x1e06b0, 401, 0xa66d_ce8d_3027_845c, select_variant, &[0x1e072b, 0x1e0776], variant_counted),
    calling(0x1e1150, 84, 0x9d99_d3ff_f95f_4582, set_team, &[0x1e117d], team_set),
    calling(0x1e13f0, 266, 0x9c9a_cba1_16a1_975a, within_structure, &[0x1e1418, 0x1e1475, 0x1e14b2], structure_resume),
    calling(0x1e1de0, 99, 0x0300_d089_8498_0224, in_combat, &[0x1e1e33], combat_busy),
    leaf(0x1e1f20, 161, 0xc7ce_c817_b444_18e4, get_weapon),
    calling(0x1e2030, 126, 0xa415_db15_c5c9_b67b, has_ranged_weapon, &[0x1e204f], weapon_found),
    calling(0x1e32e0, 144, 0x1035_e4e7_59b7_b0c5, set_active_camo, &[0x1e3354, 0x1e3366], camo_set),
    calling(0x1e3920, 212, 0x7a74_073a_2c34_2df2, destination_tolerance,
        &[0x1e398a, 0x1e39b5, 0x1e39d6], tolerance_properties),
    calling(0x1e3a00, 241, 0xe93d_6a39_9806_0477, sample_position,
        &[0x1e3a2b, 0x1e3a66, 0x1e3a9c, 0x1e3ab0], position_sampled),
    calling(0x1e4500, 98, 0x1684_70a6_f5ff_edf0, force_combat_status, &[0x1e4536, 0x1e454f], status_changed),
    leaf(0x1e4650, 107, 0x391f_25ff_0d25_49a7, berserk),
    leaf(0x1e46c0, 173, 0x1aa9_050a_2589_2cce, iterator_next),
    leaf(0x1e4770, 96, 0x5490_715f_5289_b094, nearby_iterator_new),
    calling(0x2640c0, 248, 0x42a2_5b62_4ace_628f, target_data,
        &[0x2640f1, 0x26411e, 0x26416b, 0x264196], target_data_resume),
    calling(0x2641c0, 78, 0x09c4_3b98_eaee_9f87, sense_position, &[0x2641f5], swarm_sensed),
    leaf(0x264260, 205, 0xca36_80d2_b99e_4c5f, facing_category),
    calling(0x2651e0, 163, 0xe367_c3f6_e195_c24e, vehicle_danger, &[0x265230], scan_regions),
    calling(0x265bb0, 124, 0x2c02_c44d_57ec_b94a, forget_recent_damage, &[0x265bd7], forget_props),
    leaf(0x2675b0, 61, 0x014a_7558_a3cf_5e56, prop_is_majorly_scary),
    leaf(0x267680, 72, 0x5480_5698_d630_9a00, prop_has_scary_weapon),
    leaf(0x2676d0, 40, 0x5ce8_fbf3_dbc4_9a61, actor_has_scary_weapon),
    calling(0x2684f0, 28, 0x4380_5df1_3805_aff0, prop_class, &[0x268500], prop_read),
];

fn no_resume(pc: u32, _: &mut CpuAbi, _: &mut Guest) -> Step {
    unreachable!("a leaf has no resume at {pc:#x}")
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    BODIES.iter().map(|b| b.entry)
}

/// The callees and tail targets the lift must keep, those of this group
/// included.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        SET_CAMO,
        OBJECT_ORIENTATION,
        OBJECT_POSITION,
        OBJECT_MOTION,
        ROOT_OBJECT,
        CLEAR_CAMO,
        CREATURE_HEAD,
        UNIT_BUSY,
        WEAPON,
        ITERATOR_NEXT,
        MOVEMENT_PROPERTIES,
        VEHICLE_PROPERTIES,
        LEAVE_COMBAT,
        ENTER_COMBAT,
        PROP_GET,
        IS_MAJORLY_SCARY,
        HAS_SCARY_WEAPON,
        SWARM_SENSE,
        SET_SWARM_TEAM,
    ]
    .into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let body = BODIES
            .iter()
            .find(|b| b.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown actor dispatch body at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && body.resumes.iter().all(|&pc| !dispatch.resume_claimed(pc)),
            "duplicate actor dispatch body or resume at {entry:#x}"
        );
        ensure!(
            hash(x.bytes_at(entry, body.len as usize)?) == body.hash,
            "unexpected actor dispatch body at {entry:#x}"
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

fn sext16(value: u16) -> u32 {
    value as i16 as u32
}

fn sext8(value: u8) -> u32 {
    value as i8 as u32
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

/// `[headers + slot * 4 + 8]`, `slot` three times an object's index.
fn body_at(mem: &Guest, headers: u32, slot: u32) -> Result<u32, GuestFault> {
    field(mem, headers.wrapping_add(slot.wrapping_mul(4)), 8)
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn sub(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(cpu, a, b, 32);
    a.wrapping_sub(b)
}

fn inc(cpu: &mut CpuAbi, value: u32) -> u32 {
    inc_flags(cpu, value);
    value.wrapping_add(1)
}

/// `inc r8`: CF is preserved.
fn inc8(cpu: &mut CpuAbi, value: u8) -> u8 {
    let new = value.wrapping_add(1);
    let flags = u32::from(new.count_ones() % 2 == 0) << 2
        | u32::from(value & 0xf == 0xf) << 4
        | u32::from(new == 0) << 6
        | u32::from(new & 0x80 != 0) << 7
        | u32::from(value == 0x7f) << 11;
    cpu.eflags = (cpu.eflags & !0x8d4) | flags;
    cpu.eflags_defined |= 0x8d4;
    new
}

fn logic(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(cpu, value);
    value
}

/// The flags of an 8-bit result.
fn logic8(cpu: &mut CpuAbi, value: u8) -> u8 {
    logic_flags(cpu, sext8(value));
    value
}

fn logic16(cpu: &mut CpuAbi, value: u16) -> u16 {
    logic_flags(cpu, sext16(value));
    value
}

/// `cmp a, b`, answering whether they were equal.
fn is(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    a == b
}

/// `cmp a, b`, answering the signed ordering.
fn compare(cpu: &mut CpuAbi, a: u32, b: u32) -> std::cmp::Ordering {
    sub_flags(cpu, a, b, 32);
    (a as i32).cmp(&(b as i32))
}

fn compare16(cpu: &mut CpuAbi, a: u16, b: u16) -> std::cmp::Ordering {
    sub_flags(cpu, a.into(), b.into(), 16);
    (a as i16).cmp(&(b as i16))
}

fn and_low(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic(cpu, value & 0xffff)
}

/// `and r, 0xffff; lea r, [r+r*2]`: an object header's slot.
fn slot(cpu: &mut CpuAbi, handle: u32) -> u32 {
    and_low(cpu, handle) * 3
}

fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let product = i64::from(a as i32) * i64::from(b as i32);
    let cut = i64::from(product as i32) != product;
    cpu.eflags = (cpu.eflags & !0x8d5) | if cut { 0x801 } else { 0 };
    cpu.eflags_defined = (cpu.eflags_defined & !0x8d5) | 0x801;
    product as u32
}

/// `and r, 0xffff; imul r, size`: an element's offset in its array.
fn element(cpu: &mut CpuAbi, handle: u32, size: u32) -> u32 {
    let index = and_low(cpu, handle);
    imul(cpu, index, size)
}

/// The flags a shift by two or more leaves: OF undefined.
fn shifted(cpu: &mut CpuAbi, result: u32, carry: u32) -> u32 {
    logic_flags(cpu, result);
    cpu.eflags = (cpu.eflags & !0x800) | (carry & 1);
    cpu.eflags_defined &= !0x800;
    result
}

fn shl(cpu: &mut CpuAbi, value: u32, count: u32) -> u32 {
    shifted(cpu, value << count, value >> (32 - count))
}

fn shr(cpu: &mut CpuAbi, value: u32, count: u32) -> u32 {
    shifted(cpu, value >> count, value >> (count - 1))
}

fn sar(cpu: &mut CpuAbi, value: u32, count: u32) -> u32 {
    shifted(cpu, ((value as i32) >> count) as u32, value >> (count - 1))
}

/// The string instructions' step: down with DF set.
fn step(cpu: &CpuAbi) -> u32 {
    if cpu.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    }
}

/// `rep stosd`.
fn fill(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = step(cpu);
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `rep movsd`.
fn copy(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = step(cpu);
    while cpu.ecx != 0 {
        let value = mem.u32(cpu.esi)?;
        mem.set_u32(cpu.edi, value)?;
        cpu.esi = cpu.esi.wrapping_add(step);
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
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

/// `comiss` or `ucomiss`, answering the flags it left.
fn flags_ss(
    cpu: &mut CpuAbi,
    pc: u32,
    op: SseOp,
    register: usize,
    source: u32,
) -> Result<u32, GuestFault> {
    let flags = scalar(cpu, pc, op, register, source)? as u32;
    cpu.eflags = (cpu.eflags & !0x8d5) | flags;
    cpu.eflags_defined |= 0x8d5;
    Ok(flags)
}

/// `comiss`, answering whether `JA` is taken.
fn above(cpu: &mut CpuAbi, pc: u32, register: usize, source: u32) -> Result<bool, GuestFault> {
    Ok(flags_ss(cpu, pc, SseOp::Comiss, register, source)? == 0)
}

/// `comiss`, answering whether `JB` is taken.
fn below(cpu: &mut CpuAbi, pc: u32, register: usize, source: u32) -> Result<bool, GuestFault> {
    Ok(flags_ss(cpu, pc, SseOp::Comiss, register, source)? & 1 != 0)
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

// ---- character variants ----

/// EAX a character tag: EAX the variant spawned least, ties drawn at random.
fn select_variant(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esp = sub(cpu, cpu.esp, 0x9c);
    cpu.ecx = mem.u32(TAGS)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = cpu.eax;
    cpu.eax = and_low(cpu, cpu.eax);
    cpu.eax = shl(cpu, cpu.eax, 4);
    cpu.ecx = field(mem, cpu.eax.wrapping_add(cpu.ecx), 8)?;
    cpu.eax = field(mem, cpu.ecx, 0x2c)?;
    cpu.edx = logic(cpu, 0);
    let count = compare(cpu, cpu.eax, 1);
    set_field(mem, cpu.esp, 4, cpu.ecx)?;
    if count.is_eq() {
        cpu.edx = field(mem, cpu.ecx, 0x30)?;
        cpu.eax = mem.u32(cpu.edx)?;
        return variant_chosen_early(cpu, mem);
    }
    if count.is_lt() {
        cpu.eax = cpu.edx;
        return variant_chosen_early(cpu, mem);
    }
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.edi)?;
    cpu.eax = logic(cpu, 0);
    cpu.ecx = 0x10;
    cpu.edi = cpu.esp.wrapping_add(0x28);
    fill(cpu, mem)?;
    cpu.eax = mem.u32(SCENARIO_STRUCTURE)?;
    let active = mem.u8(cpu.eax.wrapping_add(1))?;
    set_low8(&mut cpu.ecx, active);
    cpu.ebp = logic(cpu, u32::MAX);
    if logic8(cpu, active) != 0 {
        cpu.ecx = mem.u32(ACTORS)?;
        set_field(mem, cpu.esp, 0x14, cpu.ecx)?;
        set_field(mem, cpu.esp, 0x1c, cpu.ebp)?;
        set_field(mem, cpu.esp, 0x18, cpu.ebp)?;
        mem.set_u8(cpu.esp.wrapping_add(0x20), 0)?;
    }
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.esp.wrapping_add(0x14);
    mem.call(cpu, ITERATOR_NEXT, 0x1e072b)
}

fn variant_chosen_early(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x9c);
    mem.ret(cpu, 0)
}

/// EAX the next actor or zero: counts its unit's variant.
fn variant_counted(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    logic_flags(cpu, cpu.eax);
    if cpu.eax == 0 {
        return pick_variant(cpu, mem);
    }
    if pc == 0x1e072b {
        cpu.edi = mem.u32(OBJECTS)?;
    }
    let tag = field(mem, cpu.eax, 0x54)?;
    if is(cpu, tag, cpu.ebx) {
        cpu.eax = field(mem, cpu.eax, 0x18)?;
        if !is(cpu, cpu.eax, cpu.ebp) {
            cpu.eax = and_low(cpu, cpu.eax);
            cpu.edx = cpu.eax * 3;
            cpu.eax = field(mem, cpu.edi, 0x44)?;
            cpu.ecx = body_at(mem, cpu.eax, cpu.edx)?;
            let variant = mem.u8(cpu.ecx.wrapping_add(0xb1))?;
            set_low8(&mut cpu.eax, variant);
            logic8(cpu, variant);
            if variant as i8 >= 0 {
                sub_flags(cpu, variant.into(), 0x40, 8);
                if (variant as i8) < 0x40 {
                    cpu.eax = sext8(variant);
                    let at = cpu.esp.wrapping_add(cpu.eax).wrapping_add(0x2c);
                    let seen = mem.u8(at)?;
                    set_low8(&mut cpu.ecx, seen);
                    cpu.eax = at;
                    let seen = inc8(cpu, seen);
                    set_low8(&mut cpu.ecx, seen);
                    mem.set_u8(at, seen)?;
                }
            }
        }
    }
    cpu.esi = cpu.esp.wrapping_add(0x14);
    mem.call(cpu, ITERATOR_NEXT, 0x1e0776)
}

fn pick_variant(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebp = field(mem, cpu.esp, 0x10)?;
    cpu.edi = field(mem, cpu.ebp, 0x2c)?;
    cpu.edx = logic(cpu, 0);
    cpu.ecx = logic(cpu, 0);
    cpu.eax = logic(cpu, 0);
    logic_flags(cpu, cpu.edi);
    cpu.esi = 0x7fff;
    if cpu.edi as i32 > 0 {
        cpu.ebx = field(mem, cpu.ebp, 0x30)?;
        loop {
            cpu.eax = cpu.eax.wrapping_mul(3);
            let at = cpu.ebx.wrapping_add(cpu.eax.wrapping_mul(4));
            let tag = mem.u32(at)?;
            sub_flags(cpu, tag, 0, 32);
            cpu.eax = at;
            if tag != 0 {
                cpu.eax = sext16(read16(mem, cpu.eax.wrapping_add(4))?);
                logic16(cpu, cpu.eax as u16);
                if (cpu.eax as i16) >= 0 && compare16(cpu, cpu.eax as u16, 0x40).is_lt() {
                    cpu.eax = sext16(cpu.eax as u16);
                    let used = mem.u8(cpu.esp.wrapping_add(cpu.eax).wrapping_add(0x2c))?;
                    set_low16(&mut cpu.eax, sext8(used) as u16);
                    let order = compare16(cpu, cpu.eax as u16, cpu.esi as u16);
                    if order.is_lt() {
                        mem.set_u8(cpu.esp.wrapping_add(0x6c), cpu.ecx as u8)?;
                        cpu.edx = 1;
                        cpu.esi = cpu.eax;
                    } else if order.is_eq() {
                        cpu.eax = sext16(cpu.edx as u16);
                        let at = cpu.esp.wrapping_add(cpu.eax).wrapping_add(0x6c);
                        mem.set_u8(at, cpu.ecx as u8)?;
                        cpu.edx = inc(cpu, cpu.edx);
                    }
                }
            }
            cpu.ecx = inc(cpu, cpu.ecx);
            cpu.eax = sext16(cpu.ecx as u16);
            if !compare(cpu, cpu.eax, cpu.edi).is_lt() {
                break;
            }
        }
        logic16(cpu, cpu.edx as u16);
        if cpu.edx as i16 <= 0 {
            cpu.esi = pop(cpu, mem)?;
            cpu.edi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            cpu.eax = logic(cpu, 0);
            cpu.ebx = pop(cpu, mem)?;
            cpu.esp = add(cpu, cpu.esp, 0x9c);
            return mem.ret(cpu, 0);
        }
        cpu.ecx = mem.u32(RANDOM_SEED)?;
        cpu.eax = mem.u32(cpu.ecx)?;
        cpu.eax = imul(cpu, cpu.eax, 0x19660d);
        cpu.eax = add(cpu, cpu.eax, 0x3c6e_f35f);
        mem.set_u32(cpu.ecx, cpu.eax)?;
        cpu.eax = shr(cpu, cpu.eax, 16);
        cpu.ecx = sext16(cpu.edx as u16);
        cpu.eax = imul(cpu, cpu.eax, cpu.ecx);
        cpu.ecx = field(mem, cpu.ebp, 0x30)?;
        cpu.eax = shr(cpu, cpu.eax, 16);
        cpu.edx = sext16(cpu.eax as u16);
        let at = cpu.esp.wrapping_add(cpu.edx).wrapping_add(0x6c);
        cpu.eax = sext8(mem.u8(at)?);
        cpu.eax = cpu.eax.wrapping_mul(3);
        cpu.eax = mem.u32(cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4)))?;
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x9c);
    mem.ret(cpu, 0)
}

// ---- actors ----

/// EAX an actor, CX a team.
fn set_team(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = element(cpu, cpu.eax, 0x888);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.ecx;
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    let swarm = mem.u8(cpu.eax.wrapping_add(cpu.edx).wrapping_add(7))?;
    set_low8(&mut cpu.ecx, swarm);
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    logic8(cpu, swarm);
    write16(mem, cpu.eax.wrapping_add(0x24), cpu.esi as u16)?;
    if swarm != 0 {
        cpu.eax = field(mem, cpu.eax, 0x1c)?;
        return mem.call(cpu, SET_SWARM_TEAM, 0x1e117d);
    }
    cpu.eax = field(mem, cpu.eax, 0x18)?;
    if !is(cpu, cpu.eax, u32::MAX) {
        cpu.eax = and_low(cpu, cpu.eax);
        cpu.edx = cpu.eax * 3;
        cpu.eax = mem.u32(OBJECTS)?;
        cpu.ecx = field(mem, cpu.eax, 0x44)?;
        cpu.edx = body_at(mem, cpu.ecx, cpu.edx)?;
        write16(mem, cpu.edx.wrapping_add(0x138), cpu.esi as u16)?;
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn team_set(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX an actor: AL whether it, or every creature of it, is in the BSP.
fn within_structure(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.eax = element(cpu, cpu.eax, 0x888);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = field(mem, cpu.ecx, 0x44)?;
    cpu.ecx = field(mem, cpu.eax.wrapping_add(cpu.esi), 0x18)?;
    cpu.eax = add(cpu, cpu.eax, cpu.esi);
    set_low8(&mut cpu.ebx, 0);
    logic_flags(cpu, 0);
    if !is(cpu, cpu.ecx, u32::MAX) {
        return mem.call(cpu, ROOT_OBJECT, 0x1e1418);
    }
    cpu.eax = field(mem, cpu.eax, 0x1c)?;
    if is(cpu, cpu.eax, u32::MAX) {
        return outside(cpu, mem);
    }
    cpu.ecx = mem.u32(SWARMS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = element(cpu, cpu.eax, 0x34);
    cpu.esi = field(mem, cpu.eax.wrapping_add(cpu.edx), 0x18)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(OBJECTS)?;
    structure_resume(0x1e1475, cpu, mem)
}

// The three inlined parent walks use identical registers. A cycle yields at
// the next MOV ECX,EAX with the same stack and flags as the guest.
fn walk_parents(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    for _ in 0..256 {
        cpu.ecx = cpu.eax;
        cpu.eax = slot(cpu, cpu.eax);
        cpu.eax = body_at(mem, cpu.edx, cpu.eax)?;
        cpu.eax = field(mem, cpu.eax, 0x14)?;
        if is(cpu, cpu.eax, u32::MAX) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn structure_resume(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1e1418 {
        return root_found(pc, cpu, mem);
    }
    for _ in 0..256 {
        if pc == 0x1e1475 {
            if is(cpu, cpu.esi, u32::MAX) {
                cpu.edi = pop(cpu, mem)?;
                return outside(cpu, mem);
            }
            cpu.edx = field(mem, cpu.edi, 0x44)?;
            cpu.eax = cpu.esi;
            cpu.eax = slot(cpu, cpu.eax);
            cpu.ecx = body_at(mem, cpu.edx, cpu.eax)?;
            cpu.eax = cpu.esi;
            cpu.esi = field(mem, cpu.ecx, 0x134)?;
            logic_flags(cpu, cpu.esi);
            let mut next = None;
            if cpu.esi == 0 {
                cpu.esi = sext16(read16(mem, cpu.ecx.wrapping_add(0x13a))?);
                cpu.esi = add(cpu, cpu.esi, cpu.ecx);
                if cpu.esi != 0 {
                    next = Some(field(mem, cpu.esi, 0x0c)?);
                }
            }
            cpu.esi = match next {
                Some(value) => value,
                None => logic(cpu, u32::MAX),
            };
            cpu.ecx = logic(cpu, u32::MAX);
            is(cpu, cpu.eax, u32::MAX);
        }
        if cpu.eax != u32::MAX && !walk_parents(cpu, mem)? {
            return Ok(TransferAbi::resume(0x1e14b2));
        }
        pc = 0x1e1475;
        cpu.ecx = slot(cpu, cpu.ecx);
        cpu.edx = body_at(mem, cpu.edx, cpu.ecx)?;
        cpu.eax = field(mem, cpu.edx, 4)?;
        cpu.edx = shr(cpu, cpu.eax, 0x12);
        if logic8(cpu, cpu.edx as u8 & 1) != 0 {
            continue;
        }
        cpu.eax = shr(cpu, cpu.eax, 7);
        if logic8(cpu, cpu.eax as u8 & 1) != 0 {
            continue;
        }
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        set_low8(&mut cpu.eax, 1);
        cpu.ebx = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    Ok(TransferAbi::resume(0x1e1475))
}

/// The `false` exit: `pop esi; mov al, bl; pop ebx`.
fn outside(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn root_found(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = and_low(cpu, cpu.eax);
    cpu.edx = cpu.eax * 3;
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.ecx = field(mem, cpu.eax, 0x44)?;
    cpu.eax = body_at(mem, cpu.ecx, cpu.edx)?;
    cpu.eax = field(mem, cpu.eax, 4)?;
    cpu.edx = shr(cpu, cpu.eax, 0x12);
    if logic8(cpu, cpu.edx as u8 & 1) == 0 {
        cpu.eax = shr(cpu, cpu.eax, 7);
        if logic8(cpu, cpu.eax as u8 & 1) == 0 {
            cpu.esi = pop(cpu, mem)?;
            set_low8(&mut cpu.eax, 1);
            cpu.ebx = pop(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
    }
    outside(cpu, mem)
}

/// ECX an actor: AL whether it is in a fight.
fn in_combat(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(ACTORS)?;
    cpu.eax = cpu.ecx;
    cpu.eax = element(cpu, cpu.eax, 0x888);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = field(mem, cpu.edx, 0x44)?;
    let awake = mem.u8(cpu.eax.wrapping_add(cpu.edi).wrapping_add(9))?;
    set_low8(&mut cpu.edx, awake);
    cpu.eax = add(cpu, cpu.eax, cpu.edi);
    logic8(cpu, awake);
    set_low8(&mut cpu.ebx, 1);
    if awake != 0 {
        let status = read16(mem, cpu.eax.wrapping_add(0x328))?;
        if compare16(cpu, status, 2).is_gt() {
            cpu.edx = mem.u32(GAME_TIME)?;
            cpu.edx = sext16(read16(mem, cpu.edx.wrapping_add(2))?);
            cpu.eax = sext16(read16(mem, cpu.eax.wrapping_add(0x306))?);
            cpu.edx = cpu.edx.wrapping_mul(5);
            cpu.edx = shl(cpu, cpu.edx, 2);
            if !compare(cpu, cpu.eax, cpu.edx).is_gt() {
                cpu.edi = 0x38;
                return mem.call(cpu, UNIT_BUSY, 0x1e1e33);
            }
        }
    }
    calm(cpu, mem)
}

fn calm(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, 0);
    logic_flags(cpu, 0);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn combat_busy(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if !compare16(cpu, cpu.eax as u16, 0xffff).is_eq() {
        return calm(cpu, mem);
    }
    cpu.edi = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX an actor: EAX its weapon, or -1.
fn get_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = element(cpu, cpu.eax, 0x888);
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    cpu.edx = cpu.eax;
    let driving = mem.u8(cpu.edx.wrapping_add(0x268))?;
    set_low8(&mut cpu.ecx, driving);
    cpu.eax = logic(cpu, u32::MAX);
    logic8(cpu, driving);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(OBJECTS)?;
    if driving != 0 {
        cpu.ecx = field(mem, cpu.edx, 0x274)?;
        if !is(cpu, cpu.ecx, u32::MAX) {
            cpu.ecx = and_low(cpu, cpu.ecx);
            cpu.eax = cpu.ecx * 3;
            cpu.ecx = field(mem, cpu.edi, 0x44)?;
            cpu.eax = body_at(mem, cpu.ecx, cpu.eax)?;
            let held = sext8(mem.u8(cpu.eax.wrapping_add(0x212))?) as u16;
            set_low16(&mut cpu.ecx, held);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = logic(cpu, u32::MAX);
            if !compare16(cpu, held, 0xffff).is_eq() {
                cpu.ecx = sext16(held);
                cpu.esi = field(mem, cpu.eax.wrapping_add(cpu.ecx.wrapping_mul(4)), 0x218)?;
            }
            cpu.eax = cpu.esi;
            let none = is(cpu, cpu.esi, u32::MAX);
            cpu.esi = pop(cpu, mem)?;
            if !none {
                cpu.edi = pop(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
        }
    }
    cpu.ecx = field(mem, cpu.edx, 0x18)?;
    if !is(cpu, cpu.ecx, u32::MAX) {
        cpu.eax = cpu.ecx;
        cpu.eax = and_low(cpu, cpu.eax);
        cpu.edx = cpu.eax * 3;
        cpu.eax = field(mem, cpu.edi, 0x44)?;
        cpu.ecx = body_at(mem, cpu.eax, cpu.edx)?;
        let held = sext8(mem.u8(cpu.ecx.wrapping_add(0x212))?) as u16;
        set_low16(&mut cpu.edx, held);
        cpu.eax = logic(cpu, u32::MAX);
        if !compare16(cpu, held, 0xffff).is_eq() {
            cpu.edx = sext16(held);
            cpu.eax = field(mem, cpu.ecx.wrapping_add(cpu.edx.wrapping_mul(4)), 0x218)?;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX an actor: AL whether its weapon shoots.
fn has_ranged_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax;
    cpu.esi = element(cpu, cpu.esi, 0x888);
    cpu.esi = add(cpu, cpu.esi, cpu.edx);
    mem.call(cpu, WEAPON, 0x1e204f)
}

fn weapon_found(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    set_low8(&mut cpu.ecx, 0);
    logic_flags(cpu, 0);
    if is(cpu, cpu.eax, u32::MAX) {
        set_low8(&mut cpu.eax, cpu.ecx as u8);
    } else {
        cpu.edx = mem.u32(OBJECTS)?;
        cpu.ecx = field(mem, cpu.edx, 0x44)?;
        cpu.eax = slot(cpu, cpu.eax);
        cpu.edx = body_at(mem, cpu.ecx, cpu.eax)?;
        cpu.eax = mem.u32(cpu.edx)?;
        cpu.edx = mem.u32(TAGS)?;
        cpu.eax = and_low(cpu, cpu.eax);
        cpu.eax = shl(cpu, cpu.eax, 4);
        cpu.eax = field(mem, cpu.eax.wrapping_add(cpu.edx), 8)?;
        let flags = mem.u8(cpu.eax.wrapping_add(0x12f))?;
        set_low8(&mut cpu.eax, !flags);
        let ranged = logic8(cpu, !flags & 1);
        set_low8(&mut cpu.eax, ranged);
        if ranged != 0 {
            cpu.esi = field(mem, cpu.esi, 0x18)?;
            if !is(cpu, cpu.esi, u32::MAX) {
                cpu.esi = and_low(cpu, cpu.esi);
                cpu.edx = cpu.esi * 3;
                cpu.ecx = body_at(mem, cpu.ecx, cpu.edx)?;
                let state = mem.u8(cpu.ecx.wrapping_add(0x19))?;
                if logic8(cpu, state & 2) != 0 {
                    set_low8(&mut cpu.eax, 0);
                    logic_flags(cpu, 0);
                }
            }
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX an actor, stack whether to cloak it.
fn set_active_camo(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = element(cpu, cpu.eax, 0x888);
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    cpu.eax = field(mem, cpu.eax, 0x18)?;
    set_low8(&mut cpu.ecx, 0);
    logic_flags(cpu, 0);
    if is(cpu, cpu.eax, u32::MAX) {
        set_low8(&mut cpu.eax, cpu.ecx as u8);
        return mem.ret(cpu, 4);
    }
    let cloak = mem.u8(cpu.esp.wrapping_add(4))?;
    set_low8(&mut cpu.ecx, cloak);
    if logic8(cpu, cloak) == 0 {
        load_ss(cpu, mem, 0, ONE)?;
        return mem.call(cpu, CLEAR_CAMO, 0x1e3366);
    }
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.ecx = field(mem, cpu.edx, 0x44)?;
    load_ss(cpu, mem, 0, CAMO_TIME)?;
    cpu.eax = slot(cpu, cpu.eax);
    cpu.eax = shl(cpu, cpu.eax, 2);
    cpu.ecx = field(mem, cpu.ecx.wrapping_add(cpu.eax), 8)?;
    let at = cpu.ecx.wrapping_add(0x134);
    let flags = mem.u32(at)? | 8;
    mem.set_u32(at, flags)?;
    logic_flags(cpu, flags);
    store_ss(cpu, mem, 0, cpu.ecx.wrapping_add(0x2b8))?;
    cpu.edx = field(mem, cpu.edx, 0x44)?;
    cpu.eax = field(mem, cpu.edx.wrapping_add(cpu.eax), 8)?;
    cpu.eax = field(mem, cpu.eax, 0xd4)?;
    if is(cpu, cpu.eax, u32::MAX) {
        return cloaked(cpu, mem);
    }
    push(cpu, mem, 0x80_0000)?;
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, SET_CAMO, 0x1e3354)
}

fn cloaked(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    set_low8(&mut cpu.eax, 1);
    mem.ret(cpu, 4)
}

fn camo_set(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cloaked(cpu, mem)
}

/// ECX an actor: XMM0 how close counts as there.
fn destination_tolerance(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(ACTORS)?;
    cpu.xmm[1] = [0; 16];
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.ecx;
    cpu.esi = element(cpu, cpu.esi, 0x888);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = field(mem, cpu.eax, 0x44)?;
    load_ss(
        cpu,
        mem,
        0,
        cpu.esi.wrapping_add(cpu.edi).wrapping_add(0x4cc),
    )?;
    cpu.esi = add(cpu, cpu.esi, cpu.edi);
    let source = low_ss(cpu, 1);
    flags_ss(cpu, 0x1e3946, SseOp::Ucomiss, 0, source)?;
    // `lahf; test ah, 0x44; jp`: PF is set unless the two were equal.
    let ah = cpu.eflags & 0xd5 | 2;
    cpu.eax = cpu.eax & !0xff00 | ah << 8;
    logic8(cpu, ah as u8 & 0x44);
    if cpu.eflags & 4 != 0 {
        return clamp_tolerance(cpu, mem);
    }
    cpu.eax = field(mem, cpu.esi, 0x18)?;
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = field(mem, cpu.edx, 0x44)?;
    cpu.eax = slot(cpu, cpu.eax);
    cpu.edi = body_at(mem, cpu.edx, cpu.eax)?;
    cpu.eax = field(mem, cpu.esi, 0x26c)?;
    if !is(cpu, cpu.eax, u32::MAX) {
        cpu.eax = slot(cpu, cpu.eax);
        cpu.edx = body_at(mem, cpu.edx, cpu.eax)?;
        cpu.eax = mem.u32(cpu.edx)?;
        push(cpu, mem, cpu.eax)?;
        return mem.call(cpu, VEHICLE_PROPERTIES, 0x1e398a);
    }
    let seated = mem.u8(cpu.esi.wrapping_add(0x229))?;
    set_low8(&mut cpu.eax, seated);
    if logic8(cpu, seated) != 0 {
        cpu.edx = mem.u32(cpu.edi)?;
        push(cpu, mem, cpu.edx)?;
        return mem.call(cpu, VEHICLE_PROPERTIES, 0x1e39b5);
    }
    movement_tolerance(cpu, mem)
}

fn movement_tolerance(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = field(mem, cpu.esi, 0x54)?;
    mem.call(cpu, MOVEMENT_PROPERTIES, 0x1e39d6)
}

fn tolerance_properties(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    logic_flags(cpu, cpu.eax);
    let found = cpu.eax != 0;
    match pc {
        0x1e398a => {
            if found {
                load_ss(cpu, mem, 0, cpu.eax.wrapping_add(0x18))?;
            }
            let source = low_ss(cpu, 0);
            if below(cpu, 0x1e3993, 1, source)? {
                return clamp_tolerance(cpu, mem);
            }
            load_ss(cpu, mem, 0, VEHICLE_TOLERANCE)?;
            tolerance_done(cpu, mem)
        }
        0x1e39b5 if !found => movement_tolerance(cpu, mem),
        _ => {
            if found {
                let offset = if pc == 0x1e39d6 { 8 } else { 0x18 };
                load_ss(cpu, mem, 0, cpu.eax.wrapping_add(offset))?;
            }
            compare_seated(cpu, mem)
        }
    }
}

/// The float at `+0x18` of the vehicle properties, or the movement's.
fn compare_seated(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let source = low_ss(cpu, 0);
    if below(cpu, 0x1e39be, 1, source)? {
        return clamp_tolerance(cpu, mem);
    }
    load_ss(cpu, mem, 0, ZERO_DAMAGE)?;
    tolerance_done(cpu, mem)
}

fn clamp_tolerance(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    load_ss(cpu, mem, 1, MIN_TOLERANCE)?;
    let source = low_ss(cpu, 1);
    if !above(cpu, 0x1e39e9, 0, source)? {
        cpu.xmm[0] = cpu.xmm[1];
    }
    tolerance_done(cpu, mem)
}

fn tolerance_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EDI a unit, stack the sample: its position, aim and motion.
fn sample_position(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.esp = sub(cpu, cpu.esp, 0x70);
    push(cpu, mem, cpu.ebx)?;
    cpu.eax = cpu.edi;
    cpu.eax = and_low(cpu, cpu.eax);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = field(mem, cpu.esp, 0x7c)?;
    cpu.eax *= 3;
    cpu.ebx = body_at(mem, cpu.edx, cpu.eax)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.ebp.wrapping_add(0x0c);
    cpu.eax = cpu.edi;
    mem.call(cpu, OBJECT_POSITION, 0x1e3a2b)
}

fn position_sampled(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1e3a2b => aim_sampled(cpu, mem),
        0x1e3a66 => {
            cpu.ecx = field(mem, cpu.esp, 0x6c)?;
            cpu.edx = field(mem, cpu.esp, 0x70)?;
            cpu.eax = cpu.ebp;
            mem.set_u32(cpu.eax, cpu.ecx)?;
            cpu.ecx = field(mem, cpu.esp, 0x74)?;
            set_field(mem, cpu.eax, 4, cpu.edx)?;
            set_field(mem, cpu.eax, 8, cpu.ecx)?;
            sample_motion(cpu, mem)
        }
        0x1e3ab0 => sample_root_velocity(cpu, mem),
        _ => velocity_sampled(cpu, mem),
    }
}

fn aim_sampled(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.ebx.wrapping_add(0x70);
    cpu.edx = mem.u32(cpu.eax)?;
    cpu.ecx = cpu.ebp.wrapping_add(0x18);
    mem.set_u32(cpu.ecx, cpu.edx)?;
    cpu.edx = field(mem, cpu.eax, 4)?;
    set_field(mem, cpu.ecx, 4, cpu.edx)?;
    cpu.eax = field(mem, cpu.eax, 8)?;
    set_field(mem, cpu.ecx, 8, cpu.eax)?;
    let kind = mem.u8(cpu.ebx.wrapping_add(0xaa))?;
    set_low8(&mut cpu.ecx, kind);
    cpu.edx = 1u32.wrapping_shl(kind.into());
    if logic8(cpu, cpu.edx as u8 & 3) != 0 {
        push(cpu, mem, 1)?;
        push(cpu, mem, 0x0400_0095)?;
        push(cpu, mem, cpu.edi)?;
        set_low8(&mut cpu.ecx, 0);
        logic_flags(cpu, 0);
        cpu.ebx = cpu.esp.wrapping_add(0x18);
        return mem.call(cpu, OBJECT_ORIENTATION, 0x1e3a66);
    }
    cpu.eax = mem.u32(cpu.esi)?;
    cpu.ecx = field(mem, cpu.esi, 4)?;
    cpu.edx = cpu.ebp;
    mem.set_u32(cpu.edx, cpu.eax)?;
    cpu.eax = field(mem, cpu.esi, 8)?;
    set_field(mem, cpu.edx, 4, cpu.ecx)?;
    set_field(mem, cpu.edx, 8, cpu.eax)?;
    sample_motion(cpu, mem)
}

fn sample_motion(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, 0)?;
    cpu.ecx = cpu.ebp.wrapping_add(0x2c);
    cpu.eax = cpu.edi;
    mem.call(cpu, OBJECT_MOTION, 0x1e3a9c)
}

/// The root object's velocity pair goes to `+0x24`.
fn velocity_sampled(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = logic(cpu, u32::MAX);
    let none = is(cpu, cpu.edi, u32::MAX);
    cpu.eax = cpu.edi;
    if !none {
        cpu.ecx = mem.u32(OBJECTS)?;
        cpu.edx = field(mem, cpu.ecx, 0x44)?;
    }
    sample_root_velocity(cpu, mem)
}

fn sample_root_velocity(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if cpu.eax != u32::MAX && !walk_parents(cpu, mem)? {
        return Ok(TransferAbi::resume(0x1e3ab0));
    }
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.eax = field(mem, cpu.edx, 0x44)?;
    cpu.ecx = slot(cpu, cpu.ecx);
    cpu.ecx = body_at(mem, cpu.eax, cpu.ecx)?;
    cpu.edx = field(mem, cpu.ecx, 0x28)?;
    set_field(mem, cpu.ebp, 0x24, cpu.edx)?;
    cpu.eax = field(mem, cpu.ecx, 0x2c)?;
    cpu.esi = pop(cpu, mem)?;
    set_field(mem, cpu.ebp, 0x28, cpu.eax)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x70);
    mem.ret(cpu, 4)
}

/// EAX an actor, DI a combat status.
fn force_combat_status(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if compare16(cpu, cpu.edi as u16, 3).is_gt() {
        return mem.ret(cpu, 0);
    }
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax;
    cpu.esi = element(cpu, cpu.esi, 0x888);
    cpu.ecx = sext16(cpu.edi as u16);
    cpu.esi = add(cpu, cpu.esi, cpu.edx);
    logic_flags(cpu, cpu.ecx);
    if cpu.ecx as i32 >= 0 {
        if !compare(cpu, cpu.ecx, 1).is_gt() {
            push(cpu, mem, cpu.eax)?;
            return mem.call(cpu, ENTER_COMBAT, 0x1e454f);
        }
        if is(cpu, cpu.ecx, 2) {
            return mem.call(cpu, LEAVE_COMBAT, 0x1e4536);
        }
    }
    status_set(cpu, mem)
}

fn status_changed(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    status_set(cpu, mem)
}

fn status_set(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    write16(mem, cpu.esi.wrapping_add(0x86), cpu.edi as u16)?;
    set_field(mem, cpu.esi, 0x88, 0)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX an actor, DL whether it is berserk.
fn berserk(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.eax = element(cpu, cpu.eax, 0x888);
    push(cpu, mem, cpu.esi)?;
    let actors = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = add(cpu, cpu.eax, actors);
    cpu.ecx = cpu.eax;
    let was = mem.u8(cpu.ecx.wrapping_add(0x225))?;
    sub_flags(cpu, cpu.edx & 0xff, was.into(), 8);
    if cpu.edx as u8 != was {
        let swarm = mem.u8(cpu.ecx.wrapping_add(7))?;
        set_low8(&mut cpu.eax, swarm);
        logic8(cpu, swarm);
        mem.set_u8(cpu.ecx.wrapping_add(0x225), cpu.edx as u8)?;
        if swarm == 0 {
            cpu.eax = field(mem, cpu.ecx, 0x18)?;
            cpu.esi = mem.u32(OBJECTS)?;
            cpu.esi = field(mem, cpu.esi, 0x44)?;
            cpu.eax = slot(cpu, cpu.eax);
            cpu.eax = body_at(mem, cpu.esi, cpu.eax)?;
            cpu.eax = add(cpu, cpu.eax, 0x134);
            let set = logic8(cpu, cpu.edx as u8) != 0;
            cpu.edx = mem.u32(cpu.eax)?;
            cpu.edx = logic(cpu, if set { cpu.edx | 0x20 } else { cpu.edx & !0x20 });
            mem.set_u32(cpu.eax, cpu.edx)?;
            mem.set_u8(cpu.ecx.wrapping_add(0x226), 0)?;
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// ESI an iterator: EAX the next active actor, or zero.
fn iterator_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = mem.u32(SCENARIO_STRUCTURE)?;
    let active = mem.u8(cpu.ecx.wrapping_add(1))?;
    set_low8(&mut cpu.edx, active);
    cpu.eax = logic(cpu, 0);
    logic8(cpu, active);
    set_field(mem, cpu.esp, 0, cpu.eax)?;
    if active == 0 {
        cpu.ecx = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.edi)?;
    loop {
        cpu.edx = field(mem, cpu.esi, 0x0c)?;
        cpu.edx = inc(cpu, cpu.edx);
        cpu.edi = field(mem, cpu.esi, 4)?;
        let found = next_datum(cpu, mem)?;
        if !found {
            cpu.ecx = field(mem, cpu.edi, 0x20)?;
            set_field(mem, cpu.esi, 0x0c, cpu.ecx)?;
            set_field(mem, cpu.esi, 8, u32::MAX)?;
            cpu.ecx = logic(cpu, 0);
        }
        logic_flags(cpu, cpu.ecx);
        mem.set_u32(cpu.esi, cpu.ecx)?;
        if cpu.ecx == 0 {
            cpu.edx = field(mem, cpu.esi, 8)?;
            cpu.eax = field(mem, cpu.esp, 0x0c)?;
            cpu.edi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            set_field(mem, cpu.esi, 0x14, cpu.edx)?;
            break;
        }
        let all = mem.u8(cpu.esi.wrapping_add(0x10))?;
        set_low8(&mut cpu.eax, all);
        if logic8(cpu, all) != 0 {
            let active = mem.u8(cpu.ecx.wrapping_add(9))?;
            set_low8(&mut cpu.eax, active);
            if logic8(cpu, active) == 0 {
                continue;
            }
        }
        cpu.edx = field(mem, cpu.esi, 8)?;
        cpu.edi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        cpu.eax = cpu.ecx;
        set_field(mem, cpu.esi, 0x14, cpu.edx)?;
        break;
    }
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// The data array walk from EDX in the array at EDI; `true` with ECX the
/// datum.
fn next_datum(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    if (cpu.edx as i32) < 0 {
        return Ok(false);
    }
    cpu.ebp = field(mem, cpu.edi, 0x38)?;
    if !compare(cpu, cpu.edx, cpu.ebp).is_lt() {
        return Ok(false);
    }
    cpu.ebx = field(mem, cpu.edi, 0x48)?;
    loop {
        cpu.ecx = cpu.edx;
        cpu.ecx = logic(cpu, cpu.ecx & 0x1f);
        cpu.eax = 1 << cpu.ecx;
        cpu.ecx = cpu.edx;
        cpu.ecx = sar(cpu, cpu.ecx, 5);
        let word = mem.u32(cpu.ebx.wrapping_add(cpu.ecx.wrapping_mul(4)))?;
        if logic(cpu, word & cpu.eax) != 0 {
            break;
        }
        cpu.edx = inc(cpu, cpu.edx);
        if !compare(cpu, cpu.edx, cpu.ebp).is_lt() {
            return Ok(false);
        }
    }
    if is(cpu, cpu.edx, u32::MAX) {
        return Ok(false);
    }
    cpu.ecx = field(mem, cpu.edi, 0x24)?;
    cpu.ebp = field(mem, cpu.edi, 0x44)?;
    cpu.ecx = imul(cpu, cpu.ecx, cpu.edx);
    cpu.ecx = add(cpu, cpu.ecx, cpu.ebp);
    set_field(mem, cpu.esi, 0x0c, cpu.edx)?;
    cpu.eax = sext16(read16(mem, cpu.ecx)?);
    cpu.eax = shl(cpu, cpu.eax, 16);
    cpu.eax = logic(cpu, cpu.eax | cpu.edx);
    set_field(mem, cpu.esi, 8, cpu.eax)?;
    Ok(true)
}

/// EAX an iterator, ECX a point, XMM0 a radius, DX and a stack word.
fn nearby_iterator_new(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    write16(mem, cpu.eax.wrapping_add(0x2e), cpu.edx as u16)?;
    let word = read16(mem, cpu.esp.wrapping_add(4))?;
    set_low16(&mut cpu.edx, word);
    write16(mem, cpu.eax.wrapping_add(0x2c), word)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    store_ss(cpu, mem, 0, cpu.eax.wrapping_add(0x30))?;
    cpu.xmm[1] = cpu.xmm[0];
    ss_reg(cpu, 0x1e4787, SseOp::MulSs, 1, 0)?;
    store_ss(cpu, mem, 1, cpu.eax.wrapping_add(0x34))?;
    cpu.esi = mem.u32(cpu.ecx)?;
    cpu.edx = cpu.eax.wrapping_add(0x3c);
    mem.set_u32(cpu.edx, cpu.esi)?;
    cpu.esi = field(mem, cpu.ecx, 4)?;
    set_field(mem, cpu.edx, 4, cpu.esi)?;
    cpu.ecx = field(mem, cpu.ecx, 8)?;
    set_field(mem, cpu.edx, 8, cpu.ecx)?;
    cpu.edx = mem.u32(SCENARIO_STRUCTURE)?;
    cpu.ecx = logic(cpu, u32::MAX);
    set_field(mem, cpu.eax, 0x38, cpu.ecx)?;
    set_field(mem, cpu.eax, 0x48, cpu.ecx)?;
    let active = mem.u8(cpu.edx.wrapping_add(1))?;
    set_low8(&mut cpu.ebx, active);
    cpu.esi = pop(cpu, mem)?;
    logic8(cpu, active);
    cpu.ebx = pop(cpu, mem)?;
    if active != 0 {
        cpu.edx = mem.u32(ACTOR_PROPS)?;
        set_field(mem, cpu.eax, 0x14, cpu.edx)?;
        set_field(mem, cpu.eax, 0x1c, cpu.ecx)?;
        set_field(mem, cpu.eax, 0x18, cpu.ecx)?;
    }
    set_field(mem, cpu.eax, 0x38, cpu.ecx)?;
    mem.ret(cpu, 4)
}

// ---- perception ----

/// EDI the view out, stack an object: where it is seen from and moving.
fn target_data(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esp = sub(cpu, cpu.esp, 0x74);
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.edx = field(mem, cpu.eax, 0x44)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = field(mem, cpu.esp, 0x80)?;
    cpu.eax = cpu.ebp;
    cpu.eax = and_low(cpu, cpu.eax);
    cpu.ecx = cpu.eax * 3;
    cpu.eax = body_at(mem, cpu.edx, cpu.ecx)?;
    cpu.ecx = logic(cpu, u32::MAX);
    is(cpu, cpu.ebp, u32::MAX);
    set_field(mem, cpu.esp, 8, cpu.eax)?;
    push(cpu, mem, cpu.esi)?;
    cpu.eax = cpu.ebp;
    target_root(cpu, mem)
}

fn target_root(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if cpu.eax != u32::MAX && !walk_parents(cpu, mem)? {
        return Ok(TransferAbi::resume(0x2640f1));
    }
    cpu.ecx = slot(cpu, cpu.ecx);
    cpu.ebx = body_at(mem, cpu.edx, cpu.ecx)?;
    cpu.esi = cpu.edi.wrapping_add(0x0c);
    cpu.eax = cpu.ebp;
    mem.call(cpu, OBJECT_POSITION, 0x26411e)
}

fn target_data_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2640f1 => target_root(cpu, mem),
        0x26411e => target_placed(cpu, mem),
        0x26416b => {
            cpu.ecx = field(mem, cpu.esp, 0x70)?;
            cpu.edx = field(mem, cpu.esp, 0x74)?;
            cpu.eax = field(mem, cpu.esp, 0x78)?;
            cpu.esi = pop(cpu, mem)?;
            mem.set_u32(cpu.edi, cpu.ecx)?;
            cpu.ebp = pop(cpu, mem)?;
            set_field(mem, cpu.edi, 4, cpu.edx)?;
            set_field(mem, cpu.edi, 8, cpu.eax)?;
            target_done(cpu, mem)
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            target_done(cpu, mem)
        }
    }
}

fn target_placed(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = cpu.ebx.wrapping_add(0x88);
    cpu.ecx = mem.u32(cpu.edx)?;
    cpu.eax = cpu.edi.wrapping_add(0x2c);
    mem.set_u32(cpu.eax, cpu.ecx)?;
    cpu.ecx = field(mem, cpu.edx, 4)?;
    set_field(mem, cpu.eax, 4, cpu.ecx)?;
    cpu.edx = field(mem, cpu.edx, 8)?;
    set_field(mem, cpu.eax, 8, cpu.edx)?;
    cpu.eax = field(mem, cpu.ebx, 0x28)?;
    cpu.edx = field(mem, cpu.esp, 0x0c)?;
    set_field(mem, cpu.edi, 0x24, cpu.eax)?;
    cpu.ecx = field(mem, cpu.ebx, 0x2c)?;
    set_field(mem, cpu.edi, 0x28, cpu.ecx)?;
    let kind = mem.u8(cpu.edx.wrapping_add(0xaa))?;
    set_low8(&mut cpu.ecx, kind);
    cpu.eax = 1u32.wrapping_shl(kind.into());
    if logic8(cpu, cpu.eax as u8 & 3) != 0 {
        push(cpu, mem, 1)?;
        push(cpu, mem, 0x0400_0095)?;
        push(cpu, mem, cpu.ebp)?;
        set_low8(&mut cpu.ecx, 0);
        logic_flags(cpu, 0);
        cpu.ebx = cpu.esp.wrapping_add(0x1c);
        return mem.call(cpu, OBJECT_ORIENTATION, 0x26416b);
    }
    sub_flags(cpu, kind.into(), 0x0c, 8);
    if kind == 0x0c {
        cpu.esi = cpu.edi;
        cpu.eax = cpu.ebp;
        return mem.call(cpu, CREATURE_HEAD, 0x264196);
    }
    cpu.ecx = mem.u32(cpu.esi)?;
    cpu.edx = field(mem, cpu.esi, 4)?;
    cpu.eax = field(mem, cpu.esi, 8)?;
    cpu.esi = pop(cpu, mem)?;
    mem.set_u32(cpu.edi, cpu.ecx)?;
    cpu.ebp = pop(cpu, mem)?;
    set_field(mem, cpu.edi, 4, cpu.edx)?;
    set_field(mem, cpu.edi, 8, cpu.eax)?;
    target_done(cpu, mem)
}

fn target_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x74);
    mem.ret(cpu, 4)
}

/// EAX an actor, ECX a view out, stack a point: AL whether there is one.
fn sense_position(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = element(cpu, cpu.eax, 0x888);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.ecx;
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    let swarm = mem.u8(cpu.eax.wrapping_add(cpu.edx).wrapping_add(7))?;
    set_low8(&mut cpu.ecx, swarm);
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    if logic8(cpu, swarm) != 0 {
        cpu.edx = field(mem, cpu.eax, 0x1c)?;
        if !is(cpu, cpu.edx, u32::MAX) {
            cpu.ecx = field(mem, cpu.esp, 8)?;
            push(cpu, mem, cpu.edi)?;
            cpu.eax = cpu.edx;
            return mem.call(cpu, SWARM_SENSE, 0x2641f5);
        }
    }
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax.wrapping_add(0x22c);
    cpu.ecx = 0x0e;
    copy(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, 1);
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn swarm_sensed(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// EAX and ECX vectors, stack a sine limit: EAX how the first faces.
fn facing_category(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ecx)?;
    load_ss(cpu, mem, 1, cpu.ecx.wrapping_add(8))?;
    ss_at(cpu, 0x264266, mem, SseOp::MulSs, 1, cpu.eax.wrapping_add(8))?;
    load_ss(cpu, mem, 0, cpu.ecx.wrapping_add(4))?;
    ss_at(cpu, 0x264270, mem, SseOp::MulSs, 0, cpu.eax.wrapping_add(4))?;
    cpu.xmm[3] = [0; 16];
    ss_reg(cpu, 0x264278, SseOp::AddSs, 1, 0)?;
    load_ss(cpu, mem, 0, cpu.ecx)?;
    ss_at(cpu, 0x264280, mem, SseOp::MulSs, 0, cpu.eax)?;
    ss_reg(cpu, 0x264284, SseOp::AddSs, 1, 0)?;
    cpu.xmm[0] = cpu.xmm[3];
    ss_reg(cpu, 0x26428b, SseOp::SubSs, 0, 1)?;
    let source = low_ss(cpu, 0);
    let behind = !below(cpu, 0x26428f, 3, source)?;
    store_ss(cpu, mem, 0, cpu.esp)?;
    if behind {
        load_ss(cpu, mem, 1, BEHIND)?;
    } else {
        let one = mem.u32(ONE)?;
        if !below(cpu, 0x2642a3, 0, one)? {
            cpu.xmm[1] = cpu.xmm[3];
        } else {
            sideways(cpu, mem)?;
        }
    }
    cpu.eax = facing(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `sqrt(1 - x^2) * limit` on the x87 stack, to XMM1.
fn sideways(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let top = cpu.esp;
    let limit = cpu.esp.wrapping_add(8);
    x87(cpu, mem, 0x2642b1, &[0xd9, 0x04, 0x24], Some(top))?;
    x87(cpu, mem, 0x2642b4, &[0xd8, 0x0c, 0x24], Some(top))?;
    let one = &[0xd8, 0x2d, 0xc0, 0xdb, 0x45, 0x00];
    x87(cpu, mem, 0x2642b7, one, Some(ONE))?;
    x87(cpu, mem, 0x2642bd, &[0xd9, 0xfa], None)?;
    x87(cpu, mem, 0x2642bf, &[0xd8, 0x4c, 0x24, 0x08], Some(limit))?;
    x87(cpu, mem, 0x2642c3, &[0xd9, 0x5c, 0x24, 0x08], Some(limit))?;
    load_ss(cpu, mem, 1, limit)
}

/// XMM0 the sine, XMM1 the limit on it: the category.
fn facing(cpu: &mut CpuAbi, mem: &Guest) -> Result<u32, GuestFault> {
    let zero = |cpu: &mut CpuAbi| logic(cpu, 0);
    let limit = mem.u32(BEHIND_LIMIT)?;
    if above(cpu, 0x2642cd, 0, limit)? {
        return Ok(zero(cpu));
    }
    load_ss(cpu, mem, 2, VEHICLE_TOLERANCE)?;
    let source = low_ss(cpu, 1);
    if above(cpu, 0x2642de, 2, source)? {
        return Ok(zero(cpu));
    }
    let limit = mem.u32(SIDE_LIMIT)?;
    if above(cpu, 0x2642e3, 0, limit)? {
        return Ok(1);
    }
    load_ss(cpu, mem, 4, FRONT_LIMIT)?;
    let source = low_ss(cpu, 1);
    if above(cpu, 0x2642f4, 4, source)? {
        return Ok(1);
    }
    let source = low_ss(cpu, 2);
    if above(cpu, 0x2642f9, 0, source)? {
        return Ok(2);
    }
    let source = low_ss(cpu, 3);
    Ok(if above(cpu, 0x264307, 0, source)? {
        3
    } else {
        4
    })
}

/// EAX an object, stack null or a word out: its dangerous seat.
fn vehicle_danger(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = slot(cpu, cpu.eax);
    cpu.ecx = body_at(mem, cpu.edx, cpu.eax)?;
    let flags = mem.u8(cpu.ecx.wrapping_add(0x10a))?;
    set_low8(&mut cpu.edx, flags);
    push(cpu, mem, cpu.ebx)?;
    set_low8(&mut cpu.edx, flags >> 2);
    set_low8(&mut cpu.eax, 0);
    logic_flags(cpu, 0);
    cpu.ebx = logic(cpu, u32::MAX);
    if logic8(cpu, cpu.edx as u8 & 1) != 0 {
        return dangerous_region(cpu, mem);
    }
    report_danger(cpu, mem)
}

fn report_danger(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = field(mem, cpu.esp, 8)?;
    logic_flags(cpu, cpu.ecx);
    if cpu.ecx != 0 {
        if logic8(cpu, cpu.eax as u8) != 0 {
            write16(mem, cpu.ecx, cpu.ebx as u16)?;
        } else {
            write16(mem, cpu.ecx, 0xffff)?;
        }
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// The first of the damage regions with a nonzero timer.
fn dangerous_region(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = sext16(read16(mem, cpu.ecx.wrapping_add(0x120))?);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = sext16(read16(mem, cpu.ecx.wrapping_add(0x122))?);
    push(cpu, mem, cpu.edi)?;
    cpu.edx = shr(cpu, cpu.edx, 3);
    cpu.esi = add(cpu, cpu.esi, cpu.ecx);
    cpu.edi = logic(cpu, 0);
    logic_flags(cpu, cpu.edx);
    cpu.ebx = 0x7fff;
    if cpu.edx as i32 > 0 {
        cpu.ecx = logic(cpu, 0);
        push(cpu, mem, cpu.ebp)?;
        return scan_regions(0x265230, cpu, mem);
    }
    finish_regions(cpu, mem)
}

// A negative size becomes a large positive limit after SHR. DI can wrap
// before reaching it, so yield at the guest loop header.
fn scan_regions(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    for _ in 0..4096 {
        cpu.ebp = logic(cpu, 0);
        let at = cpu
            .esi
            .wrapping_add(cpu.ecx.wrapping_mul(8))
            .wrapping_add(4);
        let timer = read16(mem, at)?;
        set_low16(&mut cpu.ebp, timer);
        if logic(cpu, cpu.ebp & 0xfff8) != 0 {
            cpu.ecx = read16(mem, at)?.into();
            set_low16(&mut cpu.edx, cpu.ecx as u16);
            let region = shr16(cpu, cpu.edx as u16);
            set_low16(&mut cpu.edx, region);
            sub_flags(cpu, region.into(), 0x7fff, 16);
            if region < 0x7fff {
                let region = shr16(cpu, cpu.ecx as u16);
                set_low16(&mut cpu.ecx, region);
                set_low8(&mut cpu.eax, 1);
                cpu.ebx = cpu.ecx;
            }
            cpu.ebp = pop(cpu, mem)?;
            return finish_regions(cpu, mem);
        }
        cpu.edi = inc(cpu, cpu.edi);
        cpu.ecx = sext16(cpu.edi as u16);
        if !compare(cpu, cpu.ecx, cpu.edx).is_lt() {
            cpu.ebp = pop(cpu, mem)?;
            return finish_regions(cpu, mem);
        }
    }
    Ok(TransferAbi::resume(0x265230))
}

fn finish_regions(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    report_danger(cpu, mem)
}

/// `shr r16, 3`.
fn shr16(cpu: &mut CpuAbi, value: u16) -> u16 {
    let result = value >> 3;
    logic16(cpu, result);
    cpu.eflags = (cpu.eflags & !0x800) | u32::from((value >> 2) & 1);
    cpu.eflags_defined &= !0x800;
    result
}

/// EAX an actor: its props forget the damage they dealt.
fn forget_recent_damage(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = element(cpu, cpu.eax, 0x888);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(PROPS)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = field(mem, cpu.eax.wrapping_add(cpu.edx), 0x58)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(REFERENCES)?;
    forget_props(0x265bd7, cpu, mem)
}

fn forget_props(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    for _ in 0..256 {
        if is(cpu, cpu.esi, u32::MAX) {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
        cpu.edx = field(mem, cpu.edi, 0x44)?;
        cpu.eax = cpu.esi;
        cpu.eax = and_low(cpu, cpu.eax);
        cpu.ecx = cpu.esi;
        cpu.eax = imul(cpu, cpu.eax, 0x3c);
        cpu.esi = field(mem, cpu.eax.wrapping_add(cpu.edx), 0x2c)?;
        cpu.ecx = element(cpu, cpu.ecx, 0x3c);
        cpu.eax = add(cpu, cpu.eax, cpu.edx);
        cpu.eax = field(mem, cpu.ecx.wrapping_add(cpu.edx), 0x14)?;
        cpu.ecx = add(cpu, cpu.ecx, cpu.edx);
        if is(cpu, cpu.eax, u32::MAX) {
            continue;
        }
        cpu.ecx = field(mem, cpu.ebx, 0x44)?;
        cpu.eax = element(cpu, cpu.eax, 0x124);
        cpu.eax = add(cpu, cpu.eax, cpu.ecx);
        if cpu.eax == 0 {
            continue;
        }
        cpu.eax = add(cpu, cpu.eax, 0x70);
        if cpu.eax == 0 {
            continue;
        }
        mem.set_u8(cpu.eax.wrapping_add(0x2a), 0)?;
        write16(mem, cpu.eax.wrapping_add(0x28), 0xffff)?;
    }
    Ok(TransferAbi::resume(0x265bd7))
}

/// EAX a reference: AL whether the actor it observes is majorly scary.
fn prop_is_majorly_scary(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(REFERENCES)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = element(cpu, cpu.eax, 0x3c);
    cpu.ecx = field(mem, cpu.eax.wrapping_add(cpu.edx), 8)?;
    cpu.eax = mem.u32(OBSERVATIONS)?;
    cpu.edx = field(mem, cpu.eax, 0x44)?;
    cpu.ecx = element(cpu, cpu.ecx, 0xc4);
    cpu.ecx = add(cpu, cpu.ecx, cpu.edx);
    cpu.ecx = field(mem, cpu.ecx, 0x1c)?;
    set_low8(&mut cpu.eax, 0);
    logic_flags(cpu, 0);
    if !is(cpu, cpu.ecx, u32::MAX) {
        cpu.eax = cpu.ecx;
        return Ok(TransferAbi::jump(IS_MAJORLY_SCARY));
    }
    mem.ret(cpu, 0)
}

/// EAX a reference: AL whether its unit holds a scary weapon.
fn prop_has_scary_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(REFERENCES)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = element(cpu, cpu.eax, 0x3c);
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    cpu.eax = field(mem, cpu.eax, 0x20)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(OBJECTS)?;
    cpu.esi = field(mem, cpu.esi, 0x44)?;
    cpu.ecx = cpu.eax;
    cpu.ecx = slot(cpu, cpu.ecx);
    let kind = mem.u8(cpu
        .esi
        .wrapping_add(cpu.ecx.wrapping_mul(4))
        .wrapping_add(3))?;
    set_low8(&mut cpu.ecx, kind);
    cpu.ebx = 1u32.wrapping_shl(kind.into());
    set_low8(&mut cpu.edx, 0);
    logic_flags(cpu, 0);
    cpu.esi = pop(cpu, mem)?;
    let unit = logic8(cpu, cpu.ebx as u8 & 3) != 0;
    cpu.ebx = pop(cpu, mem)?;
    if unit {
        return Ok(TransferAbi::jump(HAS_SCARY_WEAPON));
    }
    set_low8(&mut cpu.eax, cpu.edx as u8);
    mem.ret(cpu, 0)
}

/// EAX an actor: AL whether its unit holds a scary weapon.
fn actor_has_scary_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = element(cpu, cpu.eax, 0x888);
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    cpu.eax = field(mem, cpu.eax, 0x18)?;
    set_low8(&mut cpu.ecx, 0);
    logic_flags(cpu, 0);
    if !is(cpu, cpu.eax, u32::MAX) {
        return Ok(TransferAbi::jump(HAS_SCARY_WEAPON));
    }
    set_low8(&mut cpu.eax, cpu.ecx as u8);
    mem.ret(cpu, 0)
}

/// EAX an actor: AX the class of its prop.
fn prop_class(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = field(mem, cpu.eax, 0x338)?;
    if !is(cpu, cpu.ecx, u32::MAX) {
        return mem.call(cpu, PROP_GET, 0x268500);
    }
    no_class(cpu, mem)
}

fn prop_read(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    logic_flags(cpu, cpu.eax);
    if cpu.eax == 0 {
        return no_class(cpu, mem);
    }
    let class = read16(mem, cpu.eax)?;
    set_low16(&mut cpu.eax, class);
    mem.ret(cpu, 0)
}

fn no_class(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    set_low16(&mut cpu.eax, 0);
    logic_flags(cpu, 0);
    mem.ret(cpu, 0)
}
